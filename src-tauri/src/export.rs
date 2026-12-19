//! 导出模块：把高亮 / 生词渲染为 Markdown 精读笔记或 Anki 导入卡片。
//!
//! 设计约束：
//! - 全部渲染逻辑为**纯函数**（无 IO、无网络、无全局状态），便于离线单测；
//!   文件写入由 commands 层完成。
//! - 不引入新依赖：时间格式化用纯整数算法（UTC+8），CSV/TSV 转义手写。
//! - Anki 文件统一带 UTF-8 BOM，声明 `#html:true`，字段内换行转 `<br>`。

use crate::db::{Highlight, VocabItem};

/// 一章的笔记：章节序号（0 起）、章节标题与该章高亮列表。
#[derive(Debug, Clone, PartialEq)]
pub struct ChapterNotes {
    pub chapter_index: i64,
    pub chapter_title: String,
    pub highlights: Vec<Highlight>,
}

/// 一本书的笔记：标题 / 作者 + 按章分组的高亮 + 全书生词。
#[derive(Debug, Clone, PartialEq)]
pub struct BookNotes {
    pub book_title: String,
    pub author: String,
    pub chapters: Vec<ChapterNotes>,
    pub vocabulary: Vec<VocabItem>,
}

/// 一张 Anki 卡片：front / back 允许 HTML（导入头声明 `#html:true`），tags 为空格分隔的标签。
#[derive(Debug, Clone, PartialEq)]
pub struct AnkiCard {
    pub front: String,
    pub back: String,
    pub tags: String,
}

/// Anki 导入文件格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnkiFormat {
    Tsv,
    Csv,
}

/// 把毫秒时间戳格式化为 UTC+8 的 `YYYY-MM-DD HH:mm`（不依赖 chrono，纯整数运算）。
pub fn format_timestamp_utc8(millis: i64) -> String {
    let secs = millis.div_euclid(1000) + 8 * 3600;
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}")
}

/// 「距 1970-01-01 的天数」→ 公历 (年, 月, 日)。
/// Howard Hinnant 的 civil_from_days 算法，对负数（1970 年前）同样成立。
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// 净化 Anki 标签：保留字母 / 数字（含中日韩文字），其余字符折叠为单个 `_`，去掉首尾 `_`。
pub fn sanitize_tag(raw: &str) -> String {
    let mut out = String::new();
    let mut pending_sep = false;
    for ch in raw.chars() {
        if ch.is_alphanumeric() {
            if pending_sep && !out.is_empty() {
                out.push('_');
            }
            pending_sep = false;
            out.push(ch);
        } else {
            pending_sep = true;
        }
    }
    out
}

/// 由书名生成分层标签：`LumiRead::<净化后的书名>`；书名净化后为空时退回 `LumiRead`。
pub fn book_tag(book_title: &str) -> String {
    let sanitized = sanitize_tag(book_title);
    if sanitized.is_empty() {
        "LumiRead".to_string()
    } else {
        format!("LumiRead::{sanitized}")
    }
}

/// 把 `text` 中**首次**出现的 `word` 用 `<b>…</b>` 包裹。
///
/// 优先精确匹配；未命中时按 ASCII 大小写不敏感兜底（句首大写的单词也能命中）。
/// `word` 为空或未出现时原样返回。
pub fn bold_first_occurrence(text: &str, word: &str) -> String {
    if word.is_empty() {
        return text.to_string();
    }
    if let Some(pos) = text.find(word) {
        return format!(
            "{}<b>{}</b>{}",
            &text[..pos],
            word,
            &text[pos + word.len()..]
        );
    }
    // ASCII 大小写不敏感兜底：只在字符边界上比较，避免切坏多字节字符。
    let word_bytes = word.as_bytes();
    let text_bytes = text.as_bytes();
    if word_bytes.len() <= text_bytes.len() {
        for start in 0..=(text_bytes.len() - word_bytes.len()) {
            let end = start + word_bytes.len();
            if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
                continue;
            }
            if text_bytes[start..end].eq_ignore_ascii_case(word_bytes) {
                return format!(
                    "{}<b>{}</b>{}",
                    &text[..start],
                    &text[start..end],
                    &text[end..]
                );
            }
        }
    }
    text.to_string()
}

/// TSV 字段转义：tab → 空格；换行（`\r\n` / `\r` / `\n`）→ `<br>`。
pub fn escape_tsv_field(field: &str) -> String {
    field
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\t', " ")
        .replace('\n', "<br>")
}

/// CSV 字段转义：换行 → `<br>`；含逗号 / 双引号的字段用双引号包裹，内部双引号翻倍。
pub fn escape_csv_field(field: &str) -> String {
    let normalized = field
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "<br>");
    if normalized.contains(',') || normalized.contains('"') {
        format!("\"{}\"", normalized.replace('"', "\"\""))
    } else {
        normalized
    }
}

/// 由生词条目生成卡片：
/// front = 词 +（若有语境）`<br><i>语境（词的首次出现加粗）</i>`；
/// back = 音标（若有）+ 译文，用 `<br>` 连接。
pub fn vocabulary_card(item: &VocabItem, book_title: &str) -> AnkiCard {
    let mut front = item.word_or_phrase.clone();
    if let Some(context) = non_empty(item.context_sentence.as_deref()) {
        front.push_str(&format!(
            "<br><i>{}</i>",
            bold_first_occurrence(context, &item.word_or_phrase)
        ));
    }
    let mut back_parts: Vec<&str> = Vec::new();
    if let Some(phonetic) = non_empty(item.phonetic.as_deref()) {
        back_parts.push(phonetic);
    }
    if let Some(translation) = non_empty(Some(item.translation.as_str())) {
        back_parts.push(translation);
    }
    AnkiCard {
        front,
        back: back_parts.join("<br>"),
        tags: book_tag(book_title),
    }
}

/// 由高亮生成卡片：front = 原文；back = 译文（若有）+ 笔记（若有），用 `<br>` 连接。
pub fn highlight_card(item: &Highlight, book_title: &str) -> AnkiCard {
    let mut back_parts: Vec<&str> = Vec::new();
    if let Some(translation) = non_empty(item.translation.as_deref()) {
        back_parts.push(translation);
    }
    if let Some(note) = non_empty(item.note.as_deref()) {
        back_parts.push(note);
    }
    AnkiCard {
        front: item.text.clone(),
        back: back_parts.join("<br>"),
        tags: book_tag(book_title),
    }
}

/// 把分组笔记展开为卡片列表：每本书先生词卡、再按章节顺序的高亮卡。
pub fn build_cards(groups: &[BookNotes]) -> Vec<AnkiCard> {
    let mut cards = Vec::new();
    for group in groups {
        for item in &group.vocabulary {
            cards.push(vocabulary_card(item, &group.book_title));
        }
        for chapter in &group.chapters {
            for highlight in &chapter.highlights {
                cards.push(highlight_card(highlight, &group.book_title));
            }
        }
    }
    cards
}

/// 渲染 Anki 导入文件（UTF-8 with BOM，便于 Windows 下 Anki / Excel 正确识别编码）。
pub fn render_anki(cards: &[AnkiCard], format: AnkiFormat) -> String {
    let mut out = String::from("\u{FEFF}");
    match format {
        AnkiFormat::Tsv => {
            out.push_str("#separator:tab\n#html:true\n#columns:Front,Back,Tags\n");
            for card in cards {
                out.push_str(&escape_tsv_field(&card.front));
                out.push('\t');
                out.push_str(&escape_tsv_field(&card.back));
                out.push('\t');
                out.push_str(&escape_tsv_field(&card.tags));
                out.push('\n');
            }
        }
        AnkiFormat::Csv => {
            out.push_str("#separator:Comma\n#html:true\n#columns:Front,Back,Tags\n");
            for card in cards {
                out.push_str(&escape_csv_field(&card.front));
                out.push(',');
                out.push_str(&escape_csv_field(&card.back));
                out.push(',');
                out.push_str(&escape_csv_field(&card.tags));
                out.push('\n');
            }
        }
    }
    out
}

/// 渲染 Markdown 精读笔记（Editorial 排版：书 → 章 → 高亮引用块 → 生词表）。
///
/// 空数据（无任何高亮与生词）时输出友好标题 + 「暂无笔记」。
pub fn render_markdown(groups: &[BookNotes], exported_at_millis: i64) -> String {
    let mut blocks: Vec<String> = Vec::new();
    blocks.push("# LumiRead 精读笔记".to_string());
    blocks.push(format!(
        "> 导出于 {}（UTC+8）",
        format_timestamp_utc8(exported_at_millis)
    ));

    let has_content = groups.iter().any(|group| {
        !group.vocabulary.is_empty()
            || group
                .chapters
                .iter()
                .any(|chapter| !chapter.highlights.is_empty())
    });
    if !has_content {
        blocks.push("暂无笔记。打开一本书，划下第一句心动的话吧。".to_string());
        return join_blocks(blocks);
    }

    for group in groups {
        // 跳过既无高亮也无生词的空书分组
        if group.vocabulary.is_empty()
            && group
                .chapters
                .iter()
                .all(|chapter| chapter.highlights.is_empty())
        {
            continue;
        }
        blocks.push(format!("## 《{}》", group.book_title));
        let author = group.author.trim();
        if !author.is_empty() {
            blocks.push(format!("*{author}*"));
        }
        for chapter in &group.chapters {
            if chapter.highlights.is_empty() {
                continue;
            }
            blocks.push(format!(
                "### 第 {} 章 · {}",
                chapter.chapter_index + 1,
                chapter.chapter_title
            ));
            for highlight in &chapter.highlights {
                blocks.push(blockquote(&highlight.text));
                if let Some(translation) = non_empty(highlight.translation.as_deref()) {
                    blocks.push(format!("**译文**：{translation}"));
                }
                if let Some(note) = non_empty(highlight.note.as_deref()) {
                    blocks.push(format!("**笔记**：{note}"));
                }
                blocks.push("---".to_string());
            }
        }
        if !group.vocabulary.is_empty() {
            let mut table = String::from(
                "### 生词本\n\n| 词 | 音标 | 译文 | 语境 |\n| --- | --- | --- | --- |",
            );
            for item in &group.vocabulary {
                table.push_str(&format!(
                    "\n| {} | {} | {} | {} |",
                    md_cell(&item.word_or_phrase),
                    md_cell(item.phonetic.as_deref().unwrap_or("")),
                    md_cell(&item.translation),
                    md_cell(item.context_sentence.as_deref().unwrap_or("")),
                ));
            }
            blocks.push(table);
        }
    }
    join_blocks(blocks)
}

/// 取 trim 后非空的文本，否则 None（统一「空即无」的展示约定）。
fn non_empty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|value| !value.is_empty())
}

/// 块之间以空行分隔，文末保留一个换行。
fn join_blocks(blocks: Vec<String>) -> String {
    let mut out = blocks.join("\n\n");
    out.push('\n');
    out
}

/// Blockquote：每行前加 `> `（空行只保留 `>`），先归一化 CRLF。
fn blockquote(text: &str) -> String {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    normalized
        .split('\n')
        .map(|line| {
            if line.is_empty() {
                ">".to_string()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Markdown 表格单元格转义：竖线 → `\|`，换行 → `<br>`；空内容显示 `—`。
fn md_cell(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return "—".to_string();
    }
    trimmed
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('|', "\\|")
        .replace('\n', "<br>")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn highlight(text: &str, translation: Option<&str>, note: Option<&str>) -> Highlight {
        Highlight {
            id: "h1".to_string(),
            book_id: "b1".to_string(),
            chapter_index: 0,
            text: text.to_string(),
            translation: translation.map(str::to_string),
            note: note.map(str::to_string),
            color: "yellow".to_string(),
            anchor_json: "{}".to_string(),
            created_at: 100,
        }
    }

    fn vocab(
        word: &str,
        phonetic: Option<&str>,
        translation: &str,
        context: Option<&str>,
    ) -> VocabItem {
        VocabItem {
            id: "v1".to_string(),
            word_or_phrase: word.to_string(),
            phonetic: phonetic.map(str::to_string),
            translation: translation.to_string(),
            context_sentence: context.map(str::to_string),
            book_id: Some("b1".to_string()),
            chapter_index: Some(0),
            source_lang: "en".to_string(),
            target_lang: "zh-CN".to_string(),
            created_at: 100,
        }
    }

    fn group(title: &str, chapters: Vec<ChapterNotes>, vocabulary: Vec<VocabItem>) -> BookNotes {
        BookNotes {
            book_title: title.to_string(),
            author: "简·奥斯汀".to_string(),
            chapters,
            vocabulary,
        }
    }

    // ---------- 时间格式化（UTC+8，纯整数算法） ----------

    #[test]
    fn timestamp_formats_known_epochs() {
        // Unix 纪元 + 8 小时时区
        assert_eq!(format_timestamp_utc8(0), "1970-01-01 08:00");
        // 2024-01-01T00:00:00Z = 1704067200s
        assert_eq!(format_timestamp_utc8(1_704_067_200_000), "2024-01-01 08:00");
        // 1970 年前（负毫秒）也要正确
        assert_eq!(format_timestamp_utc8(-86_400_000), "1969-12-31 08:00");
    }

    #[test]
    fn timestamp_handles_leap_day_and_timezone_rollover() {
        // 2024-02-29T23:30:00Z = 1709249400s；UTC+8 已跨月到 3 月 1 日
        assert_eq!(format_timestamp_utc8(1_709_249_400_000), "2024-03-01 07:30");
        // 2024-02-29T00:00:00Z（闰日本体）
        assert_eq!(format_timestamp_utc8(1_709_164_800_000), "2024-02-29 08:00");
    }

    // ---------- Markdown ----------

    #[test]
    fn markdown_empty_groups_is_friendly() {
        let out = render_markdown(&[], 0);
        assert!(out.starts_with("# LumiRead 精读笔记\n"));
        assert!(out.contains("> 导出于 1970-01-01 08:00（UTC+8）"));
        assert!(out.contains("暂无笔记"));
        assert!(out.ends_with('\n'));
    }

    #[test]
    fn markdown_all_empty_group_is_friendly() {
        let empty = group("空书", Vec::new(), Vec::new());
        let out = render_markdown(&[empty], 0);
        assert!(out.contains("暂无笔记"));
        assert!(!out.contains("## 《空书》"), "空书不应输出章节结构");
    }

    #[test]
    fn markdown_blockquote_prefixes_every_line() {
        let chapter = ChapterNotes {
            chapter_index: 1,
            chapter_title: "初识".to_string(),
            highlights: vec![highlight("第一行\n第二行\n\n第四行", None, None)],
        };
        let out = render_markdown(&[group("傲慢与偏见", vec![chapter], Vec::new())], 0);
        assert!(out.contains("### 第 2 章 · 初识"), "章节号应为 index+1");
        assert!(out.contains("> 第一行\n> 第二行\n>\n> 第四行"));
        assert!(out.contains("## 《傲慢与偏见》"));
        assert!(out.contains("*简·奥斯汀*"));
    }

    #[test]
    fn markdown_translation_and_note_only_when_present() {
        let with_both = ChapterNotes {
            chapter_index: 0,
            chapter_title: "第一章".to_string(),
            highlights: vec![highlight("原文", Some("这是译文"), Some("这是笔记"))],
        };
        let out = render_markdown(&[group("书", vec![with_both], Vec::new())], 0);
        assert!(out.contains("**译文**：这是译文"));
        assert!(out.contains("**笔记**：这是笔记"));
        assert!(out.contains("---"));

        let without = ChapterNotes {
            chapter_index: 0,
            chapter_title: "第一章".to_string(),
            highlights: vec![highlight("原文", None, Some("   "))],
        };
        let out = render_markdown(&[group("书", vec![without], Vec::new())], 0);
        assert!(!out.contains("**译文**"), "无译文不应输出译文行");
        assert!(!out.contains("**笔记**"), "纯空白笔记视为无");
    }

    #[test]
    fn markdown_vocab_section_renders_table_and_escapes_pipes() {
        let items = vec![
            vocab("apple", Some("/ˈæp.əl/"), "苹果", Some("An apple a day.")),
            vocab("a|b", None, "", None),
        ];
        let out = render_markdown(&[group("书", Vec::new(), items)], 0);
        assert!(out.contains("### 生词本"));
        assert!(out.contains("| 词 | 音标 | 译文 | 语境 |"));
        assert!(out.contains("| apple | /ˈæp.əl/ | 苹果 | An apple a day. |"));
        // 竖线转义、空单元格用 — 占位
        assert!(out.contains("| a\\|b | — | — | — |"));
        // 无高亮的书只输出生词小节
        assert!(!out.contains("### 第"));
    }

    #[test]
    fn markdown_multiple_books_keep_given_order() {
        let chapter = ChapterNotes {
            chapter_index: 0,
            chapter_title: "甲章".to_string(),
            highlights: vec![highlight("句", None, None)],
        };
        let out = render_markdown(
            &[
                group("甲书", vec![chapter], Vec::new()),
                group("乙书", Vec::new(), vec![vocab("word", None, "词", None)]),
            ],
            0,
        );
        let pos_a = out.find("## 《甲书》").expect("应有甲书");
        let pos_b = out.find("## 《乙书》").expect("应有乙书");
        assert!(pos_a < pos_b, "按传入顺序渲染");
    }

    // ---------- Anki 转义纯函数 ----------

    #[test]
    fn tsv_escape_replaces_tabs_and_newlines() {
        assert_eq!(escape_tsv_field("a\tb"), "a b");
        assert_eq!(escape_tsv_field("a\r\nb\rc\nd"), "a<br>b<br>c<br>d");
        assert_eq!(escape_tsv_field("普通文本"), "普通文本");
    }

    #[test]
    fn csv_escape_quotes_commas_and_doubles_quotes() {
        assert_eq!(escape_csv_field("plain"), "plain");
        assert_eq!(escape_csv_field("a,b"), "\"a,b\"");
        assert_eq!(escape_csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(escape_csv_field("a\nb"), "a<br>b");
        assert_eq!(escape_csv_field("a,\"b\"\nc"), "\"a,\"\"b\"\"<br>c\"");
    }

    #[test]
    fn bold_first_occurrence_wraps_only_first_match() {
        assert_eq!(
            bold_first_occurrence("the cat sat on the cat", "cat"),
            "the <b>cat</b> sat on the cat"
        );
        // ASCII 大小写不敏感兜底（句首大写）
        assert_eq!(
            bold_first_occurrence("Apple pie is nice", "apple"),
            "<b>Apple</b> pie is nice"
        );
        // 未出现 / 空词：原样返回
        assert_eq!(bold_first_occurrence("abc", "xyz"), "abc");
        assert_eq!(bold_first_occurrence("abc", ""), "abc");
        // 多字节字符不被切坏
        assert_eq!(
            bold_first_occurrence("中文词语测试", "词语"),
            "中文<b>词语</b>测试"
        );
    }

    #[test]
    fn sanitize_tag_keeps_alnum_and_collapses_separators() {
        assert_eq!(sanitize_tag("The Great Gatsby"), "The_Great_Gatsby");
        assert_eq!(sanitize_tag("  hello -- world!! "), "hello_world");
        assert_eq!(sanitize_tag("红楼梦（上）"), "红楼梦_上");
        assert_eq!(sanitize_tag("---"), "");
        assert_eq!(sanitize_tag(""), "");
    }

    #[test]
    fn book_tag_prefixes_lumiread() {
        assert_eq!(book_tag("The Great Gatsby"), "LumiRead::The_Great_Gatsby");
        assert_eq!(book_tag("!!!"), "LumiRead");
    }

    // ---------- Anki 卡片构造 ----------

    #[test]
    fn vocabulary_card_front_back_with_context_and_phonetic() {
        let item = vocab(
            "apple",
            Some("/ˈæp.əl/"),
            "苹果",
            Some("An apple a day keeps the doctor away."),
        );
        let card = vocabulary_card(&item, "The Great Gatsby");
        assert_eq!(
            card.front,
            "apple<br><i>An <b>apple</b> a day keeps the doctor away.</i>"
        );
        assert_eq!(card.back, "/ˈæp.əl/<br>苹果");
        assert_eq!(card.tags, "LumiRead::The_Great_Gatsby");
    }

    #[test]
    fn vocabulary_card_without_optional_parts() {
        let item = vocab("apple", None, "苹果", None);
        let card = vocabulary_card(&item, "书");
        assert_eq!(card.front, "apple");
        assert_eq!(card.back, "苹果");
        // 译文为空（允许）时 back 为空串
        let empty = vocab("apple", None, "", None);
        assert_eq!(vocabulary_card(&empty, "书").back, "");
    }

    #[test]
    fn highlight_card_joins_translation_and_note() {
        let item = highlight("原文", Some("译文"), Some("笔记"));
        let card = highlight_card(&item, "书");
        assert_eq!(card.front, "原文");
        assert_eq!(card.back, "译文<br>笔记");
        assert_eq!(card.tags, "LumiRead::书");

        assert_eq!(
            highlight_card(&highlight("原文", None, None), "书").back,
            ""
        );
        assert_eq!(
            highlight_card(&highlight("原文", Some("译文"), None), "书").back,
            "译文"
        );
    }

    #[test]
    fn build_cards_orders_vocab_before_highlights_per_book() {
        let chapter = ChapterNotes {
            chapter_index: 0,
            chapter_title: "章".to_string(),
            highlights: vec![highlight("高亮句", None, None)],
        };
        let groups = vec![group(
            "书",
            vec![chapter],
            vec![vocab("apple", None, "苹果", None)],
        )];
        let cards = build_cards(&groups);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].front, "apple");
        assert_eq!(cards[1].front, "高亮句");
    }

    // ---------- Anki 文件渲染 ----------

    #[test]
    fn anki_tsv_has_bom_headers_and_tab_rows() {
        let cards = vec![AnkiCard {
            front: "front".to_string(),
            back: "back".to_string(),
            tags: "LumiRead::书".to_string(),
        }];
        let out = render_anki(&cards, AnkiFormat::Tsv);
        assert!(out.starts_with("\u{FEFF}#separator:tab\n#html:true\n#columns:Front,Back,Tags\n"));
        assert!(out.ends_with("front\tback\tLumiRead::书\n"));
    }

    #[test]
    fn anki_csv_has_bom_headers_and_quotes_fields() {
        let cards = vec![AnkiCard {
            front: "a,b".to_string(),
            back: "say \"hi\"".to_string(),
            tags: "tag".to_string(),
        }];
        let out = render_anki(&cards, AnkiFormat::Csv);
        assert!(out.starts_with("\u{FEFF}#separator:Comma\n#html:true\n#columns:Front,Back,Tags\n"));
        assert!(out.ends_with("\"a,b\",\"say \"\"hi\"\"\",tag\n"));
    }

    #[test]
    fn anki_render_escapes_field_internal_separators() {
        let cards = vec![AnkiCard {
            front: "line1\nline2\ttab".to_string(),
            back: "back".to_string(),
            tags: "tag".to_string(),
        }];
        let tsv = render_anki(&cards, AnkiFormat::Tsv);
        assert!(tsv.contains("line1<br>line2 tab\tback\ttag\n"));
        let csv = render_anki(&cards, AnkiFormat::Csv);
        // CSV 中 tab 是合法字符，原样保留（只有 TSV 需要把 tab 换成空格）
        assert!(csv.contains("line1<br>line2\ttab,back,tag\n"));
    }

    #[test]
    fn anki_empty_cards_still_have_headers() {
        let tsv = render_anki(&[], AnkiFormat::Tsv);
        assert_eq!(
            tsv,
            "\u{FEFF}#separator:tab\n#html:true\n#columns:Front,Back,Tags\n"
        );
        let csv = render_anki(&[], AnkiFormat::Csv);
        assert_eq!(
            csv,
            "\u{FEFF}#separator:Comma\n#html:true\n#columns:Front,Back,Tags\n"
        );
    }
}
