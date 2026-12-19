//! 语言工具：语言代码归一化、源语言启发式猜测、文本归一化、缓存键与支持语言列表。
//!
//! 这些函数都是纯函数（不访问网络/数据库），由各 provider 与编排层共用，并便于离线单测。

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// 默认目标语言：简体中文。
pub const DEFAULT_TARGET_LANG: &str = "zh-CN";

/// 可选的翻译目标语言（前端下拉框使用）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageOption {
    /// 传给后端的语言代码，如 `zh-CN`、`en`、`ja`。
    pub code: String,
    /// 中文名称，如「简体中文」「英语」。
    pub name: String,
    /// 母语名称，如「简体中文」「English」。
    pub native_name: String,
}

/// 将语言代码归一化为内部统一形式。
///
/// - `zh` / `zh-cn` / `zh-hans` / `zh-chs` → `zh-CN`
/// - `zh-tw` / `zh-hk` / `zh-hant` / `zh-cht` → `zh-TW`
/// - `iw` → `he`，`in` → `id`，`jp` → `ja`
/// - `auto` / `auto-detect` → `auto`
/// - 空字符串 → `und`
/// - 其余保留原样（仅去除首尾空白）；匹配不区分大小写。
pub fn normalize_lang_code(code: &str) -> String {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return "und".to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    match lower.as_str() {
        "zh" | "zh-cn" | "zh-hans" | "zh-chs" => "zh-CN".to_string(),
        "zh-tw" | "zh-hk" | "zh-hant" | "zh-cht" => "zh-TW".to_string(),
        "iw" => "he".to_string(),
        "in" => "id".to_string(),
        "jp" => "ja".to_string(),
        "auto" | "auto-detect" => "auto".to_string(),
        _ => trimmed.to_string(),
    }
}

/// 拉丁字母常用词表（按语种打分；单字母词容易造成误判，一律不收）。
const EN_WORDS: &[&str] = &[
    "the", "is", "are", "and", "of", "to", "in", "that", "it", "for", "with", "as", "on", "be",
    "this", "have", "not", "you", "we", "they", "was", "were", "he", "she", "at", "by", "from",
    "or", "an", "hello", "hi", "world", "how", "what", "where", "when", "why", "who", "good",
    "morning", "evening", "please", "thanks", "thank", "yes", "no", "my", "your", "his", "her",
    "our", "their", "do", "does", "did", "can", "will", "would", "should", "could", "there",
    "here", "but", "if", "then", "than", "so", "very", "much", "am", "has", "had", "been", "being",
    "me", "him", "us", "them", "its", "it's", "i'm", "you're", "don't", "that's", "over", "about",
    "after", "before", "just", "like", "more", "some", "any", "all", "one", "two", "today",
    "sorry", "book", "read",
];

const FR_WORDS: &[&str] = &[
    "le",
    "la",
    "les",
    "des",
    "une",
    "un",
    "et",
    "est",
    "je",
    "ne",
    "pas",
    "que",
    "qui",
    "dans",
    "pour",
    "avec",
    "sur",
    "au",
    "aux",
    "du",
    "de",
    "ce",
    "cette",
    "mon",
    "ton",
    "son",
    "bonjour",
    "bonsoir",
    "merci",
    "salut",
    "oui",
    "non",
    "il",
    "elle",
    "nous",
    "vous",
    "ils",
    "elles",
    "suis",
    "es",
    "sommes",
    "êtes",
    "sont",
    "ai",
    "as",
    "avons",
    "avez",
    "ont",
    "comment",
    "ça",
    "va",
    "bien",
    "très",
    "beaucoup",
    "sans",
    "mais",
    "où",
    "quand",
    "aussi",
    "tout",
    "tous",
    "toute",
    "moi",
    "toi",
    "lui",
    "leur",
    "leurs",
    "tu",
    "on",
    "c'est",
    "j'ai",
    "qu'il",
    "qu'elle",
    "n'est",
    "d'un",
    "d'une",
    "l'eau",
    "aujourd'hui",
    "monsieur",
    "madame",
    "plaisir",
    "pardon",
    "voilà",
    "voila",
    "belle",
    "journée",
    "beau",
    "bon",
    "bonne",
    "merci",
];

const DE_WORDS: &[&str] = &[
    "der",
    "die",
    "das",
    "und",
    "ist",
    "ich",
    "nicht",
    "ein",
    "eine",
    "mit",
    "für",
    "auf",
    "zu",
    "den",
    "dem",
    "des",
    "sich",
    "von",
    "guten",
    "morgen",
    "danke",
    "hallo",
    "bitte",
    "ja",
    "nein",
    "wie",
    "geht",
    "es",
    "dir",
    "mir",
    "auch",
    "aber",
    "oder",
    "noch",
    "sehr",
    "gut",
    "tschüss",
    "wiedersehen",
    "bin",
    "bist",
    "sind",
    "habe",
    "hast",
    "hat",
    "wir",
    "sie",
    "er",
    "du",
    "mein",
    "dein",
    "kein",
    "keine",
    "wann",
    "wo",
    "was",
    "wer",
    "warum",
    "schön",
    "tag",
    "abend",
    "nacht",
];

const ES_WORDS: &[&str] = &[
    "el", "la", "los", "las", "de", "que", "y", "en", "un", "una", "es", "por", "para", "con",
    "no", "se", "del", "al", "hola", "gracias", "buenos", "buenas", "días", "dias", "cómo",
    "estás", "estas", "muy", "bien", "quién", "donde", "cuando", "porque", "pero", "más",
    "también", "tambien", "todo", "todos", "toda", "tengo", "tienes", "tiene", "somos", "son",
    "estoy", "está", "esta", "están", "estan", "soy", "eres", "usted", "ustedes", "nosotros",
    "ellos", "ellas", "mi", "tu", "su", "mis", "tus", "sus", "sí", "si", "adiós", "adios",
    "tardes", "noches", "señor", "señora", "hablar", "quiero", "puedo", "hacer", "vamos",
];

const PT_WORDS: &[&str] = &[
    "os", "as", "de", "que", "do", "da", "em", "um", "uma", "para", "com", "não", "nao", "por",
    "se", "na", "no", "obrigado", "obrigada", "olá", "ola", "bom", "dia", "tudo", "bem", "boa",
    "tarde", "noite", "você", "voce", "vocês", "eu", "tu", "ele", "ela", "nós", "nos", "eles",
    "elas", "meu", "minha", "seu", "sua", "são", "sao", "está", "esta", "estou", "foi", "ser",
    "ter", "muito", "muita", "mais", "mas", "também", "tambem", "como", "onde", "quando", "porque",
    "sim", "favor", "desculpe", "oi", "sem", "sobre", "entre", "depois", "antes", "agora", "hoje",
    "amanhã", "amanha",
];

const IT_WORDS: &[&str] = &[
    "il",
    "lo",
    "la",
    "gli",
    "le",
    "di",
    "che",
    "un",
    "una",
    "per",
    "con",
    "non",
    "sono",
    "del",
    "della",
    "dello",
    "dei",
    "degli",
    "delle",
    "ciao",
    "grazie",
    "buongiorno",
    "buonasera",
    "buonanotte",
    "come",
    "stai",
    "sta",
    "stiamo",
    "sto",
    "molto",
    "bene",
    "male",
    "sei",
    "siamo",
    "siete",
    "essere",
    "avere",
    "ho",
    "hai",
    "abbiamo",
    "avete",
    "hanno",
    "questo",
    "questa",
    "questi",
    "queste",
    "quello",
    "quella",
    "mi",
    "ti",
    "si",
    "ci",
    "vi",
    "loro",
    "mio",
    "mia",
    "tuo",
    "tua",
    "suo",
    "sua",
    "noi",
    "voi",
    "perché",
    "perche",
    "quando",
    "dove",
    "chi",
    "cosa",
    "tutto",
    "tutti",
    "tutta",
    "anche",
    "ma",
    "più",
    "piu",
    "prego",
    "scusi",
    "signore",
    "signora",
    "giorno",
    "sera",
    "notte",
    "oggi",
    "domani",
    "adesso",
];

const NL_WORDS: &[&str] = &[
    "de",
    "het",
    "een",
    "en",
    "van",
    "is",
    "dat",
    "niet",
    "ik",
    "je",
    "op",
    "te",
    "met",
    "voor",
    "zijn",
    "hoi",
    "hallo",
    "dank",
    "bedankt",
    "goed",
    "morgen",
    "dag",
    "avond",
    "nacht",
    "hoe",
    "gaat",
    "goedemorgen",
    "goedenavond",
    "als",
    "maar",
    "ook",
    "nog",
    "wel",
    "geen",
    "wat",
    "wie",
    "waar",
    "wanneer",
    "waarom",
    "jij",
    "hij",
    "zij",
    "wij",
    "jullie",
    "mijn",
    "jouw",
    "haar",
    "ons",
    "onze",
    "heb",
    "hebt",
    "heeft",
    "hebben",
    "ben",
    "bent",
    "was",
    "waren",
    "worden",
    "wordt",
    "kan",
    "kunnen",
    "wil",
    "willen",
    "moet",
    "moeten",
    "graag",
    "alsjeblieft",
    "sorry",
    "tot",
    "ziens",
    "doei",
];

/// 越南语常用词（拉丁字母，用于无明显声调符号时的补充识别，如 `Xin chào`）。
const VI_WORDS: &[&str] = &[
    "xin", "chào", "bạn", "khỏe", "không", "cảm", "ơn", "tôi", "người", "yêu", "nhé", "vâng",
    "những", "một", "các", "này", "đó", "gì", "nào", "rất", "lắm", "ơi", "được", "của", "và", "có",
    "là", "ạ",
];

/// 参与拉丁字母打分的语种与词表（顺序无关紧要；并列时统一保守回落 `en`）。
const LATIN_WORD_LISTS: &[(&str, &[&str])] = &[
    ("en", EN_WORDS),
    ("fr", FR_WORDS),
    ("de", DE_WORDS),
    ("es", ES_WORDS),
    ("pt", PT_WORDS),
    ("it", IT_WORDS),
    ("nl", NL_WORDS),
    ("vi", VI_WORDS),
];

/// 脚本判定：返回非拉丁脚本对应的语言；纯拉丁（或无法识别）返回 `None`。
///
/// 优先级：平假名/片假名 → `ja`；谚文 → `ko`；汉字 → `zh-CN`；西里尔 → `ru`；
/// 阿拉伯 → `ar`；希腊 → `el`；希伯来 → `he`；泰文 → `th`；天城文 → `hi`。
fn detect_non_latin_script(text: &str) -> Option<&'static str> {
    let mut has_kana = false;
    let mut has_hangul = false;
    let mut has_han = false;
    let mut has_cyrillic = false;
    let mut has_arabic = false;
    let mut has_greek = false;
    let mut has_hebrew = false;
    let mut has_thai = false;
    let mut has_devanagari = false;

    for ch in text.chars() {
        let code = ch as u32;
        match ch {
            _ if (0x3040..=0x30FF).contains(&code) || (0x31F0..=0x31FF).contains(&code) => {
                has_kana = true;
            }
            _ if (0xAC00..=0xD7AF).contains(&code)
                || (0x1100..=0x11FF).contains(&code)
                || (0x3130..=0x318F).contains(&code) =>
            {
                has_hangul = true;
            }
            _ if (0x4E00..=0x9FFF).contains(&code)
                || (0x3400..=0x4DBF).contains(&code)
                || (0xF900..=0xFAFF).contains(&code) =>
            {
                has_han = true;
            }
            _ if (0x0400..=0x052F).contains(&code) => has_cyrillic = true,
            _ if (0x0600..=0x06FF).contains(&code)
                || (0x0750..=0x077F).contains(&code)
                || (0x08A0..=0x08FF).contains(&code) =>
            {
                has_arabic = true;
            }
            _ if (0x0370..=0x03FF).contains(&code) || (0x1F00..=0x1FFF).contains(&code) => {
                has_greek = true;
            }
            _ if (0x0590..=0x05FF).contains(&code) => has_hebrew = true,
            _ if (0x0E00..=0x0E7F).contains(&code) => has_thai = true,
            _ if (0x0900..=0x097F).contains(&code) => has_devanagari = true,
            _ => {}
        }
    }

    if has_kana {
        Some("ja")
    } else if has_hangul {
        Some("ko")
    } else if has_han {
        Some("zh-CN")
    } else if has_cyrillic {
        Some("ru")
    } else if has_arabic {
        Some("ar")
    } else if has_greek {
        Some("el")
    } else if has_hebrew {
        Some("he")
    } else if has_thai {
        Some("th")
    } else if has_devanagari {
        Some("hi")
    } else {
        None
    }
}

/// 根据特征变音符号识别拉丁字母语言（入参须已小写化）。
///
/// 只收录各语种特有或高度特征化的字符；共享字符（如 `ç`、`é`、`à`）留给词表打分。
fn detect_latin_diacritics(lower: &str) -> Option<&'static str> {
    // 越南语：đ/ơ/ư 与带声调字母（ă 的带声调形式也在其中，故单独的无调 ă 归罗马尼亚语）。
    const VI_MARKERS: &str = "đơưạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵ";
    const PL_MARKERS: &str = "ąćęłńśźż";
    const CS_MARKERS: &str = "řěů";
    const HU_MARKERS: &str = "őű";
    const TR_MARKERS: &str = "ğış";

    if lower.chars().any(|ch| VI_MARKERS.contains(ch)) {
        return Some("vi");
    }
    if lower.chars().any(|ch| PL_MARKERS.contains(ch)) {
        return Some("pl");
    }
    if lower.chars().any(|ch| CS_MARKERS.contains(ch)) {
        return Some("cs");
    }
    if lower.chars().any(|ch| HU_MARKERS.contains(ch)) {
        return Some("hu");
    }
    if lower.chars().any(|ch| matches!(ch, 'ș' | 'ț')) {
        return Some("ro");
    }
    // 单独的 ă：越南语几乎总带声调（已在上面的 VI_MARKERS 中命中），无调 ă 更可能是罗马尼亚语。
    if lower.contains('ă') {
        return Some("ro");
    }
    if lower.chars().any(|ch| TR_MARKERS.contains(ch)) {
        return Some("tr");
    }
    if lower.contains('å') {
        return Some("sv");
    }
    // æ/ø 同时见于丹麦语与挪威语，这里统一归为丹麦语（`da`）。
    if lower.chars().any(|ch| matches!(ch, 'æ' | 'ø')) {
        return Some("da");
    }
    if lower.contains('ß') {
        return Some("de");
    }
    if lower.chars().any(|ch| matches!(ch, 'ñ' | '¿' | '¡')) {
        return Some("es");
    }
    if lower.chars().any(|ch| matches!(ch, 'ã' | 'õ')) {
        return Some("pt");
    }
    if lower.contains('œ') {
        return Some("fr");
    }
    None
}

/// 按常用词命中数给拉丁字母文本打分（入参须已小写化）。
///
/// 空格与标点都按分隔符处理；保留撇号以识别 `c'est`、`it's` 等缩合/缩略形式。
/// 返回得分最高且唯一（≥1 分）的语种；零命中或最高分并列返回 `None`（交由上层回落）。
fn detect_latin_words(lower: &str) -> Option<&'static str> {
    let tokens: Vec<String> = lower
        .split(|ch: char| !ch.is_alphabetic() && ch != '\'' && ch != '’')
        .filter(|token| !token.is_empty())
        .map(|token| token.replace('’', "'"))
        .collect();
    if tokens.is_empty() {
        return None;
    }

    let mut best: Option<(&'static str, usize)> = None;
    let mut tied = false;
    for &(lang, words) in LATIN_WORD_LISTS {
        let score = tokens
            .iter()
            .filter(|token| words.contains(&token.as_str()))
            .count();
        if score == 0 {
            continue;
        }
        match best {
            None => {
                best = Some((lang, score));
                tied = false;
            }
            Some((_, best_score)) if score > best_score => {
                best = Some((lang, score));
                tied = false;
            }
            Some((_, best_score)) if score == best_score => {
                tied = true;
            }
            _ => {}
        }
    }

    match best {
        Some((lang, _)) if !tied => Some(lang),
        _ => None,
    }
}

/// 猜测文本的源语言，并返回是否「有把握」。
///
/// 判定顺序：
/// 1. 非拉丁脚本（假名/谚文/汉字/西里尔/阿拉伯/希腊/希伯来/泰文/天城文）→ 对应语言，`confident = true`；
/// 2. 拉丁字母特征变音符号（越南语、波兰语、捷克语、匈牙利语、罗马尼亚语、土耳其语、瑞典语、
///    丹麦语、德语、西班牙语、葡萄牙语、法语）→ 对应语言，`confident = true`；
/// 3. 常用词/问候语词表打分：最高分唯一且 ≥1 → 对应语言，`confident = true`；
/// 4. 并列或零命中 → 保守回落 `("en", false)`。
pub fn guess_source_lang_with_confidence(text: &str) -> (&'static str, bool) {
    if let Some(lang) = detect_non_latin_script(text) {
        return (lang, true);
    }
    let lower = text.to_lowercase();
    if let Some(lang) = detect_latin_diacritics(&lower) {
        return (lang, true);
    }
    if let Some(lang) = detect_latin_words(&lower) {
        return (lang, true);
    }
    ("en", false)
}

/// 按脚本/变音符号/常用词启发式猜测文本的源语言（MyMemory 等不支持 `auto` 的接口使用）。
///
/// 等价于 `guess_source_lang_with_confidence(text).0`；拉丁字母文本无法确定语种时回落 `en`。
pub fn guess_source_lang(text: &str) -> &'static str {
    guess_source_lang_with_confidence(text).0
}

/// 判断文本是否适合查询免费英文词典；适合时返回规范化后的查询词（token 以单空格拼接）。
///
/// 规则：`trim` 后非空、字节长 ≤ 64；按空白切分为 1–2 个 token；每个 token 先剥离
/// 首尾的标点/符号（不属于字母、`-`、`'`、`’` 的字符，含中文引号、破折号等），
/// 剥离后非空、长度 ≤ 24、只含 ASCII 字母与 `-`、`'`、`’` 且至少包含一个字母。
///
/// 注意：非 ASCII 字母（如 `café` 的 `é`）属于字母，不会被当作标点剥离，因此会因
/// 「含非 ASCII 字符」被拒绝，避免把外文词截断成英文词去查词典。
pub fn dictionary_query(text: &str) -> Option<String> {
    const MAX_BYTES: usize = 64;
    const MAX_TOKENS: usize = 2;
    const MAX_TOKEN_CHARS: usize = 24;

    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_BYTES {
        return None;
    }
    let raw_tokens: Vec<&str> = trimmed.split_whitespace().collect();
    if raw_tokens.is_empty() || raw_tokens.len() > MAX_TOKENS {
        return None;
    }
    let mut tokens: Vec<&str> = Vec::with_capacity(raw_tokens.len());
    for raw in raw_tokens {
        // 只剥离首尾标点/符号；Unicode 字母保留，交给下面的 ASCII 校验拒绝。
        let token =
            raw.trim_matches(|ch: char| !ch.is_alphabetic() && !matches!(ch, '-' | '\'' | '’'));
        if token.is_empty() || token.chars().count() > MAX_TOKEN_CHARS {
            return None;
        }
        let mut has_letter = false;
        for ch in token.chars() {
            if ch.is_ascii_alphabetic() {
                has_letter = true;
            } else if !matches!(ch, '-' | '\'' | '’') {
                return None;
            }
        }
        if !has_letter {
            return None;
        }
        tokens.push(token);
    }
    Some(tokens.join(" "))
}

/// 将文本中的连续空白（含换行、制表符、全角空格）折叠为单个空格并去除首尾空白。
///
/// 注意：只折叠空白，不改变大小写；大小写不同视为不同文本（译文也可能不同）。
pub fn normalize_text(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 翻译缓存键：`SHA256(normalized_text + "|" + target_lang + "|" + provider)` 的十六进制小写摘要。
///
/// `provider` 传请求桶（`auto`/`google`/`bing`/`mymemory`/`libre`/`fallback`），
/// 而不是实际命中的翻译源，这样降级后的结果也能被同一请求桶复用。
pub fn cache_key(normalized_text: &str, target_lang: &str, provider: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(normalized_text.as_bytes());
    hasher.update(b"|");
    hasher.update(target_lang.as_bytes());
    hasher.update(b"|");
    hasher.update(provider.as_bytes());
    let digest = hasher.finalize();

    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// 支持的翻译目标语言列表（中文名 + 母语名）。
pub fn supported_languages() -> Vec<LanguageOption> {
    fn option(code: &str, name: &str, native_name: &str) -> LanguageOption {
        LanguageOption {
            code: code.to_string(),
            name: name.to_string(),
            native_name: native_name.to_string(),
        }
    }

    vec![
        option("zh-CN", "简体中文", "简体中文"),
        option("zh-TW", "繁體中文", "繁體中文"),
        option("en", "英语", "English"),
        option("ja", "日语", "日本語"),
        option("ko", "韩语", "한국어"),
        option("fr", "法语", "Français"),
        option("de", "德语", "Deutsch"),
        option("es", "西班牙语", "Español"),
        option("ru", "俄语", "Русский"),
        option("pt", "葡萄牙语", "Português"),
        option("it", "意大利语", "Italiano"),
        option("ar", "阿拉伯语", "العربية"),
        option("nl", "荷兰语", "Nederlands"),
        option("pl", "波兰语", "Polski"),
        option("tr", "土耳其语", "Türkçe"),
        option("vi", "越南语", "Tiếng Việt"),
        option("th", "泰语", "ไทย"),
        option("id", "印尼语", "Bahasa Indonesia"),
        option("hi", "印地语", "हिन्दी"),
        option("uk", "乌克兰语", "Українська"),
        option("sv", "瑞典语", "Svenska"),
        option("cs", "捷克语", "Čeština"),
        option("el", "希腊语", "Ελληνικά"),
        option("he", "希伯来语", "עברית"),
        option("ro", "罗马尼亚语", "Română"),
        option("hu", "匈牙利语", "Magyar"),
        option("fi", "芬兰语", "Suomi"),
        option("da", "丹麦语", "Dansk"),
        option("no", "挪威语", "Norsk"),
        option("bg", "保加利亚语", "Български"),
    ]
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn normalize_lang_code_maps_chinese_variants() {
        for input in ["zh", "zh-CN", "ZH-cn", "zh-Hans", "zh-chs", " zh "] {
            assert_eq!(normalize_lang_code(input), "zh-CN", "输入 {input}");
        }
        for input in ["zh-TW", "zh-tw", "zh-HK", "zh-Hant", "zh-cht"] {
            assert_eq!(normalize_lang_code(input), "zh-TW", "输入 {input}");
        }
    }

    #[test]
    fn normalize_lang_code_maps_aliases_and_unknown() {
        assert_eq!(normalize_lang_code("iw"), "he");
        assert_eq!(normalize_lang_code("IN"), "id");
        assert_eq!(normalize_lang_code("jp"), "ja");
        assert_eq!(normalize_lang_code("auto"), "auto");
        assert_eq!(normalize_lang_code("Auto-Detect"), "auto");
        assert_eq!(normalize_lang_code(""), "und");
        assert_eq!(normalize_lang_code("   "), "und");
        assert_eq!(normalize_lang_code("  fr  "), "fr");
        // 未列出的地区变体保留原样（仅 trim）。
        assert_eq!(normalize_lang_code("pt-BR"), "pt-BR");
        assert_eq!(normalize_lang_code("en"), "en");
    }

    #[test]
    fn guess_source_lang_detects_major_scripts() {
        assert_eq!(guess_source_lang("The quick brown fox"), "en");
        assert_eq!(guess_source_lang("こんにちは世界"), "ja");
        assert_eq!(guess_source_lang("カタカナ"), "ja");
        assert_eq!(guess_source_lang("你好世界"), "zh-CN");
        assert_eq!(guess_source_lang("안녕하세요"), "ko");
        assert_eq!(guess_source_lang("Привет, мир"), "ru");
        assert_eq!(guess_source_lang("مرحبا بالعالم"), "ar");
        assert_eq!(guess_source_lang("Γειά σου"), "el");
        assert_eq!(guess_source_lang("שלום"), "he");
        assert_eq!(guess_source_lang("สวัสดี"), "th");
        assert_eq!(guess_source_lang("नमस्ते"), "hi");
    }

    #[test]
    fn guess_source_lang_prioritizes_kana_then_hangul_then_han() {
        // 日文里混有汉字时仍判定为日语。
        assert_eq!(guess_source_lang("日本語のテキスト"), "ja");
        // 汉字 + 拉丁 → 中文。
        assert_eq!(guess_source_lang("你好 hello"), "zh-CN");
        // 汉字 + 韩文 → 韩文优先于汉字。
        assert_eq!(guess_source_lang("한국어 中文"), "ko");
        // 西里尔 + 拉丁 → 俄语。
        assert_eq!(guess_source_lang("Привет hello"), "ru");
    }

    #[test]
    fn guess_source_lang_falls_back_to_english() {
        assert_eq!(guess_source_lang(""), "en");
        assert_eq!(guess_source_lang("12345 !!!"), "en");
        // 拉丁字母但无任何词表命中 / 无法确定时：默认 en 且 confidence=false。
        assert_eq!(guess_source_lang_with_confidence(""), ("en", false));
        assert_eq!(
            guess_source_lang_with_confidence("12345 !!!"),
            ("en", false)
        );
        assert_eq!(
            guess_source_lang_with_confidence("zzzz qqqq"),
            ("en", false)
        );
    }

    #[test]
    fn guess_source_lang_detects_latin_languages_by_words_and_greetings() {
        assert_eq!(guess_source_lang("Bonjour le monde"), "fr");
        assert_eq!(guess_source_lang("Guten Morgen, wie geht es dir?"), "de");
        assert_eq!(guess_source_lang("Hola, ¿cómo estás?"), "es");
        assert_eq!(guess_source_lang("Ciao, come stai?"), "it");
        assert_eq!(guess_source_lang("Olá, tudo bem? Obrigado."), "pt");
        assert_eq!(guess_source_lang("Xin chào, bạn khỏe không?"), "vi");
        assert_eq!(guess_source_lang("Hello, how are you?"), "en");
        assert_eq!(guess_source_lang("The quick brown fox"), "en");
        assert_eq!(guess_source_lang("Hoi, hoe gaat het met je?"), "nl");
    }

    #[test]
    fn guess_source_lang_confidence_distinguishes_hits_from_default() {
        // 脚本类：confident = true。
        assert_eq!(
            guess_source_lang_with_confidence("こんにちは"),
            ("ja", true)
        );
        assert_eq!(
            guess_source_lang_with_confidence("你好世界"),
            ("zh-CN", true)
        );
        assert_eq!(guess_source_lang_with_confidence("Привет"), ("ru", true));
        // 拉丁字母词表命中：confident = true。
        assert_eq!(
            guess_source_lang_with_confidence("Bonjour le monde"),
            ("fr", true)
        );
        assert_eq!(
            guess_source_lang_with_confidence("Hello, how are you?"),
            ("en", true)
        );
        assert_eq!(
            guess_source_lang_with_confidence("Olá, tudo bem? Obrigado."),
            ("pt", true)
        );
        // 变音符号：confident = true。
        assert_eq!(guess_source_lang_with_confidence("Xin chào"), ("vi", true));
        // 无命中兜底：en + false。
        assert_eq!(
            guess_source_lang_with_confidence("qwerty zxcv"),
            ("en", false)
        );
    }

    #[test]
    fn guess_source_lang_detects_latin_diacritics() {
        // 越南语：声调符号 / đ / ơ / ư。
        assert_eq!(guess_source_lang("Xin chào, bạn khỏe không?"), "vi");
        assert_eq!(guess_source_lang("Đây là tiếng Việt"), "vi");
        // 波兰语。
        assert_eq!(guess_source_lang("Dzień dobry"), "pl");
        // 捷克语。
        assert_eq!(guess_source_lang("Příliš žluťoučký kůň"), "cs");
        // 匈牙利语。
        assert_eq!(guess_source_lang("Az idő nagyon szép"), "hu");
        // 罗马尼亚语（ș/ț 与单独的 ă）。
        assert_eq!(guess_source_lang("Mulțumesc foarte mult"), "ro");
        assert_eq!(guess_source_lang("Bună ziua"), "ro");
        // 土耳其语。
        assert_eq!(guess_source_lang("Günaydın, nasılsın?"), "tr");
        // 瑞典语。
        assert_eq!(guess_source_lang("Hej då, hur mår du?"), "sv");
        // 丹麦语 / 挪威语（æ/ø 统一归 da）。
        assert_eq!(guess_source_lang("Rød grød med fløde"), "da");
        // 德语 ß。
        assert_eq!(guess_source_lang("Straße"), "de");
        // 西班牙语 ñ / ¿ / ¡。
        assert_eq!(guess_source_lang("¿Cómo estás, señor?"), "es");
        // 葡萄牙语 ã / õ。
        assert_eq!(guess_source_lang("Não, obrigado"), "pt");
        // 法语 œ。
        assert_eq!(guess_source_lang("Cœur d'or"), "fr");
    }

    #[test]
    fn guess_source_lang_breaks_ties_conservatively_to_english() {
        // "la" 同时命中法语与西班牙语/意大利语，并列时保守回落 en 且不算 confident。
        assert_eq!(guess_source_lang_with_confidence("la"), ("en", false));
        // 明确的英语句子即使个别词与其它语种共享，最高分仍是英语。
        assert_eq!(
            guess_source_lang("The quick brown fox jumps over the lazy dog."),
            "en"
        );
    }

    #[test]
    fn dictionary_query_accepts_words_and_short_phrases() {
        assert_eq!(dictionary_query("hello").as_deref(), Some("hello"));
        assert_eq!(dictionary_query("  Hello  ").as_deref(), Some("Hello"));
        assert_eq!(dictionary_query("take off").as_deref(), Some("take off"));
        assert_eq!(dictionary_query("ice-cream").as_deref(), Some("ice-cream"));
        assert_eq!(dictionary_query("don't").as_deref(), Some("don't"));
        assert_eq!(dictionary_query("don’t").as_deref(), Some("don’t"));
        assert_eq!(
            dictionary_query("hello   world").as_deref(),
            Some("hello world")
        );
        assert_eq!(dictionary_query("a\r\nb").as_deref(), Some("a b"));
        // 首尾标点/符号被剥离，内部标点保留。
        assert_eq!(dictionary_query("Hello!").as_deref(), Some("Hello"));
        assert_eq!(
            dictionary_query("hello, world").as_deref(),
            Some("hello world")
        );
        assert_eq!(
            dictionary_query("“serendipity”").as_deref(),
            Some("serendipity")
        );
        assert_eq!(dictionary_query("(hello)?").as_deref(), Some("hello"));
        assert_eq!(
            dictionary_query("—well-known—").as_deref(),
            Some("well-known")
        );
    }

    #[test]
    fn dictionary_query_rejects_non_words() {
        assert_eq!(dictionary_query(""), None);
        assert_eq!(dictionary_query("   "), None);
        assert_eq!(dictionary_query("hello world foo"), None);
        assert_eq!(dictionary_query("a b c"), None);
        assert_eq!(dictionary_query("你好"), None);
        assert_eq!(dictionary_query("..."), None);
        assert_eq!(dictionary_query("—"), None);
        assert_eq!(dictionary_query("“”"), None);
        assert_eq!(
            dictionary_query("café"),
            None,
            "非 ASCII 字母不应进入英文词典查询"
        );
        assert_eq!(dictionary_query("-"), None, "纯连字符不是单词");
        assert_eq!(dictionary_query("'"), None, "纯撇号不是单词");
        assert_eq!(dictionary_query("don t"), Some("don t".to_string()));
        // 超过 24 个字符的 token 拒绝。
        let long_token = "a".repeat(25);
        assert_eq!(dictionary_query(&long_token), None);
        // 49 字节（两个 24 字符 token）在 64 字节限制内，允许查词。
        let long_phrase = format!("{} {}", "a".repeat(24), "b".repeat(24));
        assert_eq!(long_phrase.len(), 49);
        assert_eq!(dictionary_query(&long_phrase), Some(long_phrase.clone()));
        // 超过 64 字节整体拒绝（首尾填充标点使 trim 后仍超长）。
        let long_padded = format!("{}a{}", "!".repeat(40), "!".repeat(40));
        assert!(long_padded.len() > 64);
        assert_eq!(dictionary_query(&long_padded), None);
    }

    #[test]
    fn normalize_text_collapses_whitespace() {
        assert_eq!(normalize_text("  hello   world \n\t"), "hello world");
        assert_eq!(normalize_text("a\tb\nc"), "a b c");
        assert_eq!(normalize_text(""), "");
        assert_eq!(normalize_text("   "), "");
        // 全角空格（U+3000）同样属于 Unicode 空白。
        assert_eq!(normalize_text("你好　世界"), "你好 世界");
        // 大小写保持原样。
        assert_eq!(normalize_text("Hello World"), "Hello World");
    }

    #[test]
    fn cache_key_is_64_hex_and_deterministic() {
        let first = cache_key("hello world", "zh-CN", "auto");
        let second = cache_key("hello world", "zh-CN", "auto");
        assert_eq!(first, second);
        assert_eq!(first.len(), 64);
        assert!(first
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    }

    #[test]
    fn cache_key_is_sensitive_to_text_target_and_provider() {
        let base = cache_key("hello world", "zh-CN", "auto");
        assert_ne!(base, cache_key("hello world!", "zh-CN", "auto"));
        assert_ne!(base, cache_key("hello world", "ja", "auto"));
        assert_ne!(base, cache_key("hello world", "zh-CN", "bing"));
        assert_ne!(base, cache_key("hello world", "zh-CN", "google"));
        // 归一化后的文本命中同一缓存键。
        let normalized = normalize_text("  hello   world ");
        assert_eq!(cache_key(&normalized, "zh-CN", "auto"), base);
    }

    #[test]
    fn cache_key_matches_golden_sha256_values() {
        assert_eq!(
            cache_key("hello world", "zh-CN", "auto"),
            "6f8f7f2b8da4d0cfc3a17a89a992cbccc43f1f314d9fce5cab7861fd94dd6e65"
        );
        assert_eq!(
            cache_key("hello world", "zh-CN", "google"),
            "102b5b9f31a4fececa781f1155884cbce622061259176e0ba031f110597c84b8"
        );
        assert_eq!(
            cache_key("hello world", "en", "bing"),
            "db408c37ef545e286108cabd85217044e6af67ffd3de0774fcaa46181cdc14d8"
        );
    }

    #[test]
    fn supported_languages_are_unique_and_cover_required_codes() {
        let languages = supported_languages();
        assert!(languages.len() >= 28, "语言数量不足：{}", languages.len());
        let codes: HashSet<&str> = languages.iter().map(|l| l.code.as_str()).collect();
        assert_eq!(codes.len(), languages.len(), "语言代码应唯一");
        for code in [
            "zh-CN", "zh-TW", "en", "ja", "ko", "fr", "de", "es", "ru", "ar",
        ] {
            assert!(codes.contains(code), "缺少语言 {code}");
        }
        for language in &languages {
            assert!(!language.name.is_empty(), "{} 缺少中文名", language.code);
            assert!(
                !language.native_name.is_empty(),
                "{} 缺少母语名",
                language.code
            );
        }
        let zh = languages
            .iter()
            .find(|l| l.code == "zh-CN")
            .expect("应包含 zh-CN");
        assert_eq!(zh.name, "简体中文");
        assert_eq!(zh.native_name, "简体中文");
        let en = languages
            .iter()
            .find(|l| l.code == "en")
            .expect("应包含 en");
        assert_eq!(en.name, "英语");
        assert_eq!(en.native_name, "English");
    }

    #[test]
    fn language_option_serializes_as_camel_case() {
        let value = serde_json::to_value(LanguageOption {
            code: "ja".to_string(),
            name: "日语".to_string(),
            native_name: "日本語".to_string(),
        })
        .expect("LanguageOption 应可序列化");
        assert_eq!(value["code"], "ja");
        assert_eq!(value["name"], "日语");
        assert_eq!(value["nativeName"], "日本語");
        assert!(value.get("native_name").is_none());
    }
}
