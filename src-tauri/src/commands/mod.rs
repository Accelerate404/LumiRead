//! 暴露给前端的 Tauri Commands：EPUB 导入 / 书架 / 目录 / spine / 阅读进度 / 设置 / 划词翻译。

use std::path::Path;

use serde::Serialize;
use tauri::State;
use uuid::Uuid;

use crate::db::{now_millis, Book, ReadingProgress};
use crate::epub::protocol::asset_url;
use crate::epub::{EpubPackage, SpineItem, TocEntry};
use crate::error::{AppError, AppResult};
use crate::translator::{translate_with_cache, LanguageOption, TranslateResult};
use crate::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub db_path: String,
}

/// 线性 spine 中的一章，附带可直接交给 WebView 的 EPUB 协议 URL。
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpineChapter {
    pub id: String,
    pub index: usize,
    pub href: String,
    pub title: String,
    pub media_type: String,
    pub url: String,
}

/// 应用元信息与数据库位置，供前端启动自检。
#[tauri::command]
pub fn get_app_info(state: State<'_, AppState>) -> AppResult<AppInfo> {
    Ok(AppInfo {
        name: "LumiRead".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        db_path: state.db_path.display().to_string(),
    })
}

/// 导入 EPUB：校验并解析 → 复制到应用数据目录 `books/<uuid>.epub` → 写入书架。
///
/// 解析或复制失败时不会留下数据库记录；数据库写入失败时会回滚已复制的文件。
#[tauri::command]
pub async fn import_epub(state: State<'_, AppState>, path: String) -> AppResult<Book> {
    let books_dir = state.books_dir.clone();
    let book =
        tauri::async_runtime::spawn_blocking(move || import_epub_blocking(&path, &books_dir))
            .await
            .map_err(|err| AppError::Io(format!("导入任务执行失败：{err}")))??;

    if let Err(err) = state.db.insert_book(&book) {
        let _ = std::fs::remove_file(&book.file_path);
        return Err(err);
    }
    Ok(book)
}

fn import_epub_blocking(path: &str, books_dir: &Path) -> AppResult<Book> {
    let source = Path::new(path);
    let is_epub = source
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("epub"))
        .unwrap_or(false);
    if !is_epub {
        return Err(AppError::InvalidInput(
            "仅支持导入 .epub 格式的电子书".into(),
        ));
    }
    let metadata = std::fs::metadata(source)
        .map_err(|err| AppError::Io(format!("无法读取 EPUB 文件 {}：{err}", source.display())))?;
    if !metadata.is_file() {
        return Err(AppError::InvalidInput("所选路径不是文件".into()));
    }

    let package = EpubPackage::open(source)?;

    let id = Uuid::new_v4().to_string();
    std::fs::create_dir_all(books_dir)?;
    let dest = books_dir.join(format!("{id}.epub"));
    std::fs::copy(source, &dest)
        .map_err(|err| AppError::Io(format!("复制 EPUB 到资料库失败：{err}")))?;

    Ok(Book {
        id,
        title: package.metadata.title,
        author: package.metadata.author,
        language: package.metadata.language,
        file_path: dest.to_string_lossy().into_owned(),
        cover_path: package.cover.map(|cover| cover.href),
        total_chapters: package.spine.len() as i64,
        added_at: now_millis(),
        last_opened_at: None,
    })
}

/// 读取本地书架（最近打开或加入的排前面）。
#[tauri::command]
pub fn list_books(state: State<'_, AppState>) -> AppResult<Vec<Book>> {
    state.db.list_books()
}

/// 删除书籍：移除数据库记录（级联清理进度/高亮，生词本解绑）并删除资料库中的 EPUB 副本。
#[tauri::command]
pub fn delete_book(state: State<'_, AppState>, book_id: String) -> AppResult<()> {
    let book = state
        .db
        .get_book(&book_id)?
        .ok_or_else(|| AppError::NotFound(format!("书籍 {book_id}")))?;
    state.db.delete_book(&book_id)?;
    if let Err(err) = std::fs::remove_file(&book.file_path) {
        if err.kind() != std::io::ErrorKind::NotFound {
            // 数据库记录已删除，文件清理失败只记录日志，不影响调用方。
            eprintln!("[LumiRead] 删除 EPUB 副本失败 {}：{err}", book.file_path);
        }
    }
    Ok(())
}

fn load_package(state: &AppState, book_id: &str) -> AppResult<EpubPackage> {
    let book = state
        .db
        .get_book(book_id)?
        .ok_or_else(|| AppError::NotFound(format!("书籍 {book_id}")))?;
    EpubPackage::open(Path::new(&book.file_path))
}

/// 读取目录（EPUB3 nav / EPUB2 NCX）。目录为空时用线性 spine 生成兜底目录。
#[tauri::command]
pub fn get_book_toc(state: State<'_, AppState>, book_id: String) -> AppResult<Vec<TocEntry>> {
    let package = load_package(&state, &book_id)?;
    if !package.toc.is_empty() {
        return Ok(package.toc);
    }
    Ok(package
        .spine
        .iter()
        .map(|item| TocEntry {
            id: format!("spine-{}", item.index),
            title: item.title.clone(),
            href: item.href.clone(),
            fragment: None,
            depth: 0,
            chapter_index: Some(item.index),
        })
        .collect())
}

/// 读取按线性阅读顺序排列的章节（spine），每章附带统一格式的 EPUB 协议 URL。
#[tauri::command]
pub fn get_book_spine(state: State<'_, AppState>, book_id: String) -> AppResult<Vec<SpineChapter>> {
    let package = load_package(&state, &book_id)?;
    Ok(package
        .spine
        .into_iter()
        .map(
            |SpineItem {
                 id,
                 index,
                 href,
                 media_type,
                 title,
             }| {
                let url = asset_url(&book_id, &href);
                SpineChapter {
                    id,
                    index,
                    href,
                    title,
                    media_type,
                    url,
                }
            },
        )
        .collect())
}

/// 保存（插入或覆盖）阅读进度；同时刷新书籍的最近打开时间。
#[tauri::command]
pub fn save_progress(
    state: State<'_, AppState>,
    book_id: String,
    chapter_index: i64,
    scroll_ratio: f64,
    cfi_or_offset: Option<String>,
) -> AppResult<()> {
    if chapter_index < 0 {
        return Err(AppError::InvalidInput("chapterIndex 不能为负数".into()));
    }
    if !scroll_ratio.is_finite() || !(0.0..=1.0).contains(&scroll_ratio) {
        return Err(AppError::InvalidInput(
            "scrollRatio 必须是 0.0 到 1.0 之间的数值".into(),
        ));
    }
    state.db.save_progress(&ReadingProgress {
        book_id,
        chapter_index,
        scroll_ratio,
        cfi_or_offset,
        updated_at: now_millis(),
    })
}

/// 读取某本书的阅读进度；没有记录时返回 `null`。
#[tauri::command]
pub fn get_progress(
    state: State<'_, AppState>,
    book_id: String,
) -> AppResult<Option<ReadingProgress>> {
    state.db.get_progress(&book_id)
}

/// 读取全部书籍的阅读进度（书架卡片进度条使用）。
#[tauri::command]
pub fn list_progress(state: State<'_, AppState>) -> AppResult<Vec<ReadingProgress>> {
    state.db.list_progress()
}

#[tauri::command]
pub fn get_setting(state: State<'_, AppState>, key: String) -> AppResult<Option<String>> {
    state.db.get_setting(&key)
}

#[tauri::command]
pub fn set_setting(state: State<'_, AppState>, key: String, value: String) -> AppResult<()> {
    state.db.set_setting(&key, &value)
}

/// 划词翻译：优先读取本地缓存；未命中时按多语言免费翻译源链路请求（国内优先 Bing 中国 →
/// Google → Bing → MyMemory，可附 LibreTranslate），英文单词/短语并行查询免费词典。
///
/// `preferred_provider` 为前端选择的偏好源（`bingcn`/`google`/`bing`/`mymemory`/`libre`/`fallback`，
/// 空或 `auto` 表示自动）；`libre_translate_url` 设置非空时才启用自建 LibreTranslate 实例。
#[tauri::command]
pub async fn translate_text(
    state: State<'_, AppState>,
    text: String,
    target_lang: String,
    preferred_provider: Option<String>,
) -> AppResult<TranslateResult> {
    let target = target_lang.trim();
    if target.is_empty() {
        return Err(AppError::InvalidInput("目标语言不能为空".into()));
    }
    // 读取用户配置的 LibreTranslate 地址（trim 后为空则视为未配置）。
    // 设置读取失败不阻断翻译：记录日志后按「未配置自建实例」继续使用内置免费源。
    let libre_url = state
        .db
        .get_setting("libre_translate_url")
        .map_err(|err| {
            eprintln!("[LumiRead] 读取 libre_translate_url 设置失败，已忽略：{err}");
            err
        })
        .ok()
        .flatten()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());

    translate_with_cache(
        &state.db,
        &state.translator,
        &text,
        target,
        preferred_provider.as_deref(),
        libre_url.as_deref(),
    )
    .await
}

/// 返回可选的翻译目标语言列表（代码 / 中文名 / 母语名）。
#[tauri::command]
pub fn get_supported_languages() -> Vec<LanguageOption> {
    crate::translator::supported_languages()
}

// ==================== 阶段四：高亮 / 生词本 / 导出 ====================

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::db::{is_valid_highlight_color, Db, Highlight, VocabItem};
use crate::export::{
    build_cards, render_anki, render_markdown, AnkiFormat, BookNotes, ChapterNotes,
};

/// 高亮文本锚点（前端构造，camelCase 与前端 `HighlightAnchor` 一一对应）。
/// 三层冗余：结构路径 + 绝对字符偏移 + 选中文本与前后上下文指纹。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightAnchor {
    pub version: i64,
    pub start_path: Vec<i64>,
    pub start_offset: i64,
    pub end_path: Vec<i64>,
    pub end_offset: i64,
    pub start_char: i64,
    pub end_char: i64,
    pub text: String,
    pub prefix: String,
    pub suffix: String,
}

/// 创建高亮的输入（前端构造，后端生成 id / createdAt / anchorJson）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateHighlightInput {
    pub book_id: String,
    pub chapter_index: i64,
    pub text: String,
    pub translation: Option<String>,
    pub note: Option<String>,
    pub color: String,
    pub anchor: HighlightAnchor,
}

/// 收藏生词的输入（幂等：同词同书重复收藏时更新已有条目）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateVocabInput {
    pub word_or_phrase: String,
    pub phonetic: Option<String>,
    /// 必填，允许空字符串（词典暂未给出释义时也可先收藏）。
    pub translation: String,
    pub context_sentence: Option<String>,
    pub book_id: Option<String>,
    pub chapter_index: Option<i64>,
    pub source_lang: String,
    pub target_lang: String,
}

/// 导出结果：写入的文件路径与条目数（camelCase 与前端 `ExportResult` 对应）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub path: String,
    pub highlight_count: usize,
    pub vocab_count: usize,
}

/// trim 后为空 → None；否则存 trim 后的值。
fn trim_to_option(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// 创建高亮的核心逻辑（与 Tauri State 解耦，便于单测）。
fn create_highlight_inner(db: &Db, input: CreateHighlightInput) -> AppResult<Highlight> {
    if db.get_book(&input.book_id)?.is_none() {
        return Err(AppError::NotFound(format!("书籍 {}", input.book_id)));
    }
    if input.chapter_index < 0 {
        return Err(AppError::InvalidInput("chapterIndex 不能为负数".into()));
    }
    let text = input.text.trim();
    if text.is_empty() {
        return Err(AppError::InvalidInput("高亮文本不能为空".into()));
    }
    if !is_valid_highlight_color(&input.color) {
        return Err(AppError::InvalidInput(format!(
            "不支持的高亮颜色 {}（可选 yellow/mint/blue/pink）",
            input.color
        )));
    }
    let anchor_json = serde_json::to_string(&input.anchor)
        .map_err(|err| AppError::InvalidInput(format!("高亮锚点序列化失败：{err}")))?;
    let highlight = Highlight {
        id: Uuid::new_v4().to_string(),
        book_id: input.book_id,
        chapter_index: input.chapter_index,
        text: text.to_string(),
        translation: trim_to_option(input.translation),
        note: trim_to_option(input.note),
        color: input.color,
        anchor_json,
        created_at: now_millis(),
    };
    db.insert_highlight(&highlight)?;
    Ok(highlight)
}

/// 创建高亮：校验书籍存在 / 章节号 / 文本 / 颜色后落库，返回完整记录。
#[tauri::command]
pub fn create_highlight(
    state: State<'_, AppState>,
    input: CreateHighlightInput,
) -> AppResult<Highlight> {
    create_highlight_inner(&state.db, input)
}

/// 列出高亮：可按书与章节过滤，最新的排在前面。
#[tauri::command]
pub fn list_highlights(
    state: State<'_, AppState>,
    book_id: Option<String>,
    chapter_index: Option<i64>,
) -> AppResult<Vec<Highlight>> {
    state.db.list_highlights(book_id.as_deref(), chapter_index)
}

/// 局部更新高亮（颜色 / 笔记 / 译文）：Some("") 清空笔记或译文为 null；不存在 → NotFound。
#[tauri::command]
pub fn update_highlight(
    state: State<'_, AppState>,
    id: String,
    color: Option<String>,
    note: Option<String>,
    translation: Option<String>,
) -> AppResult<Highlight> {
    state
        .db
        .update_highlight(
            &id,
            color.as_deref(),
            note.as_deref(),
            translation.as_deref(),
        )?
        .ok_or_else(|| AppError::NotFound(format!("高亮 {id}")))
}

/// 删除高亮（幂等：不存在也返回成功）。
#[tauri::command]
pub fn delete_highlight(state: State<'_, AppState>, id: String) -> AppResult<()> {
    state.db.delete_highlight(&id)?;
    Ok(())
}

/// 收藏生词的核心逻辑（与 Tauri State 解耦，便于单测）。
///
/// 幂等收藏：同词同书已存在时，更新其释义 / 语境 / 音标 / 章节 / 语言对并返回
/// （保留原 id 与 created_at）；否则新建条目。
fn add_vocabulary_inner(db: &Db, input: CreateVocabInput) -> AppResult<VocabItem> {
    let word = input.word_or_phrase.trim().to_string();
    if word.is_empty() {
        return Err(AppError::InvalidInput("生词不能为空".into()));
    }
    let phonetic = trim_to_option(input.phonetic);
    let translation = input.translation.trim().to_string();
    let context_sentence = trim_to_option(input.context_sentence);

    if let Some(mut existing) = db.find_vocabulary(&word, input.book_id.as_deref())? {
        existing.word_or_phrase = word;
        existing.phonetic = phonetic;
        existing.translation = translation;
        existing.context_sentence = context_sentence;
        existing.chapter_index = input.chapter_index;
        existing.source_lang = input.source_lang;
        existing.target_lang = input.target_lang;
        db.update_vocabulary(&existing)?;
        return Ok(existing);
    }

    let item = VocabItem {
        id: Uuid::new_v4().to_string(),
        word_or_phrase: word,
        phonetic,
        translation,
        context_sentence,
        book_id: input.book_id,
        chapter_index: input.chapter_index,
        source_lang: input.source_lang,
        target_lang: input.target_lang,
        created_at: now_millis(),
    };
    db.insert_vocabulary(&item)?;
    Ok(item)
}

/// 收藏生词（幂等）：同词同书重复收藏时更新已有条目而不是新增。
#[tauri::command]
pub fn add_vocabulary(state: State<'_, AppState>, input: CreateVocabInput) -> AppResult<VocabItem> {
    add_vocabulary_inner(&state.db, input)
}

/// 列出生词：可按书过滤（None 表示全部，含已解绑的），最新的排在前面。
#[tauri::command]
pub fn list_vocabulary(
    state: State<'_, AppState>,
    book_id: Option<String>,
) -> AppResult<Vec<VocabItem>> {
    state.db.list_vocabulary(book_id.as_deref())
}

/// 删除生词（幂等：不存在也返回成功）。
#[tauri::command]
pub fn delete_vocabulary(state: State<'_, AppState>, id: String) -> AppResult<()> {
    state.db.delete_vocabulary(&id)?;
    Ok(())
}

/// 按 id 读取单本书（笔记本跳回阅读用）；不存在时返回 null 而不是报错。
#[tauri::command]
pub fn get_book(state: State<'_, AppState>, book_id: String) -> AppResult<Option<Book>> {
    state.db.get_book(&book_id)
}

/// 收集导出用的分组笔记：按书分组高亮（章节升序）与生词，返回 (分组, 高亮数, 生词数)。
///
/// 章节标题优先取 EPUB spine；打开失败或序号越界时回退「第 N 章」，不阻断导出。
/// 已解绑（book_id 为 NULL）的生词归入末尾的「未绑定书籍的生词」分组。
fn collect_book_notes(db: &Db, book_id: Option<&str>) -> AppResult<(Vec<BookNotes>, usize, usize)> {
    let highlights = db.list_highlights(book_id, None)?;
    let vocabulary = db.list_vocabulary(book_id)?;
    let highlight_count = highlights.len();
    let vocab_count = vocabulary.len();

    #[derive(Default)]
    struct BookGroup {
        /// BTreeMap 保证章节按序号升序输出。
        chapters: BTreeMap<i64, Vec<Highlight>>,
        vocabulary: Vec<VocabItem>,
    }

    let mut by_book: BTreeMap<String, BookGroup> = BTreeMap::new();
    let mut orphan_vocab: Vec<VocabItem> = Vec::new();
    for highlight in highlights {
        by_book
            .entry(highlight.book_id.clone())
            .or_default()
            .chapters
            .entry(highlight.chapter_index)
            .or_default()
            .push(highlight);
    }
    for item in vocabulary {
        match item.book_id.clone() {
            Some(id) => by_book.entry(id).or_default().vocabulary.push(item),
            None => orphan_vocab.push(item),
        }
    }

    let mut groups: Vec<BookNotes> = Vec::new();
    for (id, group) in by_book {
        let book = db.get_book(&id)?;
        let (book_title, author) = match &book {
            Some(book) => (book.title.clone(), book.author.clone()),
            None => (format!("未知书籍（{id}）"), String::new()),
        };
        // 尝试读取 EPUB spine 取章节标题；失败不阻断导出，逐章回退「第 N 章」。
        let spine_titles: Vec<String> = book
            .as_ref()
            .and_then(|book| EpubPackage::open(Path::new(&book.file_path)).ok())
            .map(|package| package.spine.into_iter().map(|item| item.title).collect())
            .unwrap_or_default();
        let chapters = group
            .chapters
            .into_iter()
            .map(|(index, highlights)| {
                let chapter_title = usize::try_from(index)
                    .ok()
                    .and_then(|i| spine_titles.get(i))
                    .filter(|title| !title.trim().is_empty())
                    .cloned()
                    .unwrap_or_else(|| format!("第 {} 章", index + 1));
                ChapterNotes {
                    chapter_index: index,
                    chapter_title,
                    highlights,
                }
            })
            .collect();
        groups.push(BookNotes {
            book_title,
            author,
            chapters,
            vocabulary: group.vocabulary,
        });
    }
    // 按书名排序，保证同一数据多次导出的排版稳定；未绑定分组固定放最后。
    groups.sort_by(|a, b| a.book_title.cmp(&b.book_title));
    if !orphan_vocab.is_empty() {
        groups.push(BookNotes {
            book_title: "未绑定书籍的生词".to_string(),
            author: String::new(),
            chapters: Vec::new(),
            vocabulary: orphan_vocab,
        });
    }
    Ok((groups, highlight_count, vocab_count))
}

/// 校验导出路径（来自前端原生保存对话框）：trim 后不能为空。
fn validate_export_path(path: &str) -> AppResult<&str> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidInput("导出路径不能为空".into()));
    }
    Ok(trimmed)
}

/// 写入导出文件；IO 错误附带路径上下文。
fn write_export_file(path: &str, bytes: &[u8]) -> AppResult<()> {
    std::fs::write(path, bytes)
        .map_err(|err| AppError::Io(format!("写入导出文件 {path} 失败：{err}")))
}

/// 解析 Anki 导出格式（忽略大小写与首尾空白）；仅支持 tsv / csv。
fn parse_anki_format(format: &str) -> AppResult<AnkiFormat> {
    match format.trim().to_ascii_lowercase().as_str() {
        "tsv" => Ok(AnkiFormat::Tsv),
        "csv" => Ok(AnkiFormat::Csv),
        other => Err(AppError::InvalidInput(format!(
            "不支持的 Anki 导出格式 {other}（仅支持 tsv/csv）"
        ))),
    }
}

/// 导出 Markdown 精读笔记：按书分组（章节标题取自 EPUB spine，失败回退「第 N 章」）。
/// book_id 为 None 时导出全部书籍；path 来自前端原生保存对话框。
#[tauri::command]
pub fn export_markdown(
    state: State<'_, AppState>,
    book_id: Option<String>,
    path: String,
) -> AppResult<ExportResult> {
    let target = validate_export_path(&path)?;
    let (groups, highlight_count, vocab_count) = collect_book_notes(&state.db, book_id.as_deref())?;
    let content = render_markdown(&groups, now_millis());
    write_export_file(target, content.as_bytes())?;
    Ok(ExportResult {
        path: target.to_string(),
        highlight_count,
        vocab_count,
    })
}

/// 导出 Anki 卡片（TSV / CSV，UTF-8 with BOM）：生词卡 + 高亮卡，标签按书名净化。
#[tauri::command]
pub fn export_anki(
    state: State<'_, AppState>,
    book_id: Option<String>,
    path: String,
    format: String,
) -> AppResult<ExportResult> {
    let target = validate_export_path(&path)?;
    let anki_format = parse_anki_format(&format)?;
    let (groups, highlight_count, vocab_count) = collect_book_notes(&state.db, book_id.as_deref())?;
    let cards = build_cards(&groups);
    let content = render_anki(&cards, anki_format);
    write_export_file(target, content.as_bytes())?;
    Ok(ExportResult {
        path: target.to_string(),
        highlight_count,
        vocab_count,
    })
}

#[cfg(test)]
mod phase4_tests {
    use super::*;

    fn sample_book(id: &str) -> Book {
        Book {
            id: id.to_string(),
            title: format!("书 {id}"),
            author: "作者".to_string(),
            language: "en".to_string(),
            // 故意指向不存在的文件：导出时章节标题应回退「第 N 章」
            file_path: format!("D:/不存在的目录/{id}.epub"),
            cover_path: None,
            total_chapters: 3,
            added_at: 100,
            last_opened_at: None,
        }
    }

    fn sample_anchor() -> HighlightAnchor {
        HighlightAnchor {
            version: 1,
            start_path: vec![0, 1, 2],
            start_offset: 3,
            end_path: vec![0, 1, 4],
            end_offset: 5,
            start_char: 6,
            end_char: 7,
            text: "selected".to_string(),
            prefix: "before".to_string(),
            suffix: "after".to_string(),
        }
    }

    fn create_input(book_id: &str) -> CreateHighlightInput {
        CreateHighlightInput {
            book_id: book_id.to_string(),
            chapter_index: 1,
            text: "  selected text  ".to_string(),
            translation: Some("  译文  ".to_string()),
            note: Some("   ".to_string()),
            color: "mint".to_string(),
            anchor: sample_anchor(),
        }
    }

    fn vocab_input(word: &str, book_id: Option<&str>) -> CreateVocabInput {
        CreateVocabInput {
            word_or_phrase: word.to_string(),
            phonetic: Some("/ˈæp.əl/".to_string()),
            translation: "苹果".to_string(),
            context_sentence: Some("An apple a day.".to_string()),
            book_id: book_id.map(str::to_string),
            chapter_index: Some(2),
            source_lang: "en".to_string(),
            target_lang: "zh-CN".to_string(),
        }
    }

    #[test]
    fn create_highlight_rejects_missing_book() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let err = create_highlight_inner(&db, create_input("ghost")).expect_err("缺书应报错");
        assert_eq!(err.kind(), "not_found");
    }

    #[test]
    fn create_highlight_rejects_negative_chapter() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        let mut input = create_input("b1");
        input.chapter_index = -1;
        let err = create_highlight_inner(&db, input).expect_err("负章节号应报错");
        assert_eq!(err.kind(), "invalid_input");
    }

    #[test]
    fn create_highlight_rejects_empty_text() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        let mut input = create_input("b1");
        input.text = "   \n  ".to_string();
        let err = create_highlight_inner(&db, input).expect_err("空白文本应报错");
        assert_eq!(err.kind(), "invalid_input");
    }

    #[test]
    fn create_highlight_rejects_invalid_color() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        // amber 为历史遗留默认值，同样不允许新写入
        for bad in ["amber", "red", ""] {
            let mut input = create_input("b1");
            input.color = bad.to_string();
            let err = create_highlight_inner(&db, input).expect_err("非法颜色应报错");
            assert_eq!(err.kind(), "invalid_input");
        }
    }

    #[test]
    fn create_highlight_normalizes_and_persists() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        let created = create_highlight_inner(&db, create_input("b1")).expect("创建失败");

        assert!(!created.id.is_empty(), "应生成 uuid");
        assert!(created.created_at > 0, "应生成时间戳");
        assert_eq!(created.text, "selected text", "text 应 trim");
        assert_eq!(created.translation, Some("译文".to_string()));
        assert_eq!(created.note, None, "纯空白 note 应归一为 None");
        assert_eq!(created.color, "mint");
        // anchor_json 可反序列化回原锚点
        let anchor: HighlightAnchor =
            serde_json::from_str(&created.anchor_json).expect("anchor_json 应可反序列化");
        assert_eq!(anchor, sample_anchor());
        // 已落库且可查回
        assert_eq!(
            db.get_highlight(&created.id).expect("查询失败"),
            Some(created)
        );
    }

    #[test]
    fn add_vocabulary_rejects_empty_word() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let mut input = vocab_input("   ", None);
        input.word_or_phrase = "  \t ".to_string();
        let err = add_vocabulary_inner(&db, input).expect_err("空词应报错");
        assert_eq!(err.kind(), "invalid_input");
    }

    #[test]
    fn add_vocabulary_is_idempotent_per_word_and_book() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        let first = add_vocabulary_inner(&db, vocab_input("apple", Some("b1"))).expect("收藏失败");

        // 第二次收藏：更新释义 / 语境 / 音标 / 章节 / 语言对，保留 id 与 created_at
        let mut second_input = vocab_input("apple", Some("b1"));
        second_input.translation = "苹果（更新）".to_string();
        second_input.context_sentence = Some("New context.".to_string());
        second_input.phonetic = None;
        second_input.chapter_index = Some(9);
        second_input.target_lang = "ja".to_string();
        let second = add_vocabulary_inner(&db, second_input).expect("重复收藏失败");

        assert_eq!(second.id, first.id, "幂等收藏不应新增条目");
        assert_eq!(second.created_at, first.created_at, "保留首次收藏时间");
        assert_eq!(second.translation, "苹果（更新）");
        assert_eq!(second.context_sentence, Some("New context.".to_string()));
        assert_eq!(second.phonetic, None);
        assert_eq!(second.chapter_index, Some(9));
        assert_eq!(second.target_lang, "ja");
        assert_eq!(db.list_vocabulary(None).expect("列出失败").len(), 1);
    }

    #[test]
    fn add_vocabulary_same_word_different_books_stays_separate() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        db.insert_book(&sample_book("b2")).expect("插入失败");
        let in_b1 = add_vocabulary_inner(&db, vocab_input("apple", Some("b1"))).expect("收藏失败");
        let in_b2 = add_vocabulary_inner(&db, vocab_input("apple", Some("b2"))).expect("收藏失败");
        let orphan = add_vocabulary_inner(&db, vocab_input("apple", None)).expect("收藏失败");
        assert_ne!(in_b1.id, in_b2.id);
        assert_ne!(in_b1.id, orphan.id);
        assert_eq!(db.list_vocabulary(None).expect("列出失败").len(), 3);
    }

    #[test]
    fn collect_book_notes_falls_back_chapter_titles_and_groups_orphans() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        // EPUB 文件不存在 → 章节标题回退「第 N 章」，不阻断
        create_highlight_inner(&db, create_input("b1")).expect("创建高亮失败");
        add_vocabulary_inner(&db, vocab_input("apple", Some("b1"))).expect("收藏失败");
        add_vocabulary_inner(&db, vocab_input("orphan", None)).expect("收藏失败");

        let (groups, highlight_count, vocab_count) =
            collect_book_notes(&db, None).expect("收集失败");
        assert_eq!(highlight_count, 1);
        assert_eq!(vocab_count, 2);
        assert_eq!(groups.len(), 2, "一本书 + 未绑定分组");
        assert_eq!(groups[0].book_title, "书 b1");
        assert_eq!(groups[0].chapters.len(), 1);
        assert_eq!(
            groups[0].chapters[0].chapter_title, "第 2 章",
            "index=1 → 第 2 章"
        );
        assert_eq!(groups[0].vocabulary.len(), 1);
        // 未绑定分组固定在最后
        let last = groups.last().expect("应有未绑定分组");
        assert_eq!(last.book_title, "未绑定书籍的生词");
        assert!(last.chapters.is_empty());
        assert_eq!(last.vocabulary.len(), 1);
        assert_eq!(last.vocabulary[0].word_or_phrase, "orphan");
    }

    #[test]
    fn collect_book_notes_respects_book_filter() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        db.insert_book(&sample_book("b2")).expect("插入失败");
        create_highlight_inner(&db, create_input("b1")).expect("创建失败");
        create_highlight_inner(&db, create_input("b2")).expect("创建失败");
        add_vocabulary_inner(&db, vocab_input("apple", None)).expect("收藏失败");

        let (groups, hc, vc) = collect_book_notes(&db, Some("b1")).expect("收集失败");
        assert_eq!(hc, 1);
        assert_eq!(vc, 0, "按书过滤时不含未绑定生词");
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].book_title, "书 b1");
    }

    #[test]
    fn export_helpers_validate_path_and_format() {
        assert_eq!(
            validate_export_path("  D:/notes.md  ").expect("应通过"),
            "D:/notes.md"
        );
        assert_eq!(
            validate_export_path("   ")
                .expect_err("空路径应报错")
                .kind(),
            "invalid_input"
        );

        assert_eq!(parse_anki_format("tsv").expect("应通过"), AnkiFormat::Tsv);
        assert_eq!(parse_anki_format(" CSV ").expect("应通过"), AnkiFormat::Csv);
        assert_eq!(
            parse_anki_format("json")
                .expect_err("非法格式应报错")
                .kind(),
            "invalid_input"
        );
    }

    #[test]
    fn create_highlight_input_deserializes_frontend_camel_case() {
        // 与前端 types/index.ts 的 CreateHighlightInput 形状一致的 JSON
        let json = r#"{
            "bookId": "b1",
            "chapterIndex": 2,
            "text": "hello",
            "translation": null,
            "note": null,
            "color": "blue",
            "anchor": {
                "version": 1,
                "startPath": [0, 1],
                "startOffset": 2,
                "endPath": [0, 3],
                "endOffset": 4,
                "startChar": 5,
                "endChar": 10,
                "text": "hello",
                "prefix": "a",
                "suffix": "b"
            }
        }"#;
        let input: CreateHighlightInput =
            serde_json::from_str(json).expect("camelCase 反序列化失败");
        assert_eq!(input.book_id, "b1");
        assert_eq!(input.chapter_index, 2);
        assert_eq!(input.color, "blue");
        assert_eq!(input.anchor.start_path, vec![0, 1]);
        assert_eq!(input.anchor.end_char, 10);

        let vocab_json = r#"{
            "wordOrPhrase": "apple",
            "phonetic": null,
            "translation": "苹果",
            "contextSentence": null,
            "bookId": null,
            "chapterIndex": null,
            "sourceLang": "en",
            "targetLang": "zh-CN"
        }"#;
        let vocab: CreateVocabInput =
            serde_json::from_str(vocab_json).expect("camelCase 反序列化失败");
        assert_eq!(vocab.word_or_phrase, "apple");
        assert_eq!(vocab.book_id, None);
        assert_eq!(vocab.chapter_index, None);
    }
}
