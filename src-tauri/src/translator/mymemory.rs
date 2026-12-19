//! MyMemory 免费翻译（`api.mymemory.translated.net/get`）。
//!
//! MyMemory 不支持 `langpair=auto|xx`，因此先用 `guess_source_lang_with_confidence` 启发式
//! 猜测源语言再拼 `langpair={src}|{target}`；若猜测出的源语言与目标语言相同则直接返回原文
//! （不联网，避免 MyMemory 对同语言对报 "PLEASE SELECT TWO DISTINCT LANGUAGES"）。
//! 该接口不返回检测语种，`detectedLang` 同样取启发式猜测结果。

use async_trait::async_trait;
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::translator::http;
use crate::translator::lang::{
    guess_source_lang, guess_source_lang_with_confidence, normalize_lang_code,
};
use crate::translator::{ProviderTranslation, TranslateProvider};

/// MyMemory 免费翻译端点。
const MYMEMORY_ENDPOINT: &str = "https://api.mymemory.translated.net/get";
/// 错误提示里的服务名。
const SERVICE_NAME: &str = "MyMemory 翻译";
/// 错误提示里保留的提示文本最大字符数。
const HINT_CHARS: usize = 120;

/// MyMemory 翻译 provider。
pub struct MyMemoryProvider {
    client: reqwest::Client,
}

impl MyMemoryProvider {
    /// 使用共享 HTTP 客户端构造 provider（不发起网络请求）。
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }
}

/// 构造 MyMemory 请求 URL（纯函数，便于单测）。
///
/// `langpair` 中的 `|` 必须正确编码为 `%7C`；这里用 `urlencoding::encode` 处理
/// `q` 与 `langpair` 两个参数（空格 → `%20`、`|` → `%7C`）。
pub fn build_mymemory_url(text: &str, source_lang: &str, target_lang: &str) -> String {
    let langpair = format!("{source_lang}|{target_lang}");
    format!(
        "{MYMEMORY_ENDPOINT}?q={}&langpair={}",
        urlencoding::encode(text),
        urlencoding::encode(&langpair)
    )
}

/// 判断源语言与目标语言是否为同一语种（归一化后忽略大小写比较）。
pub fn same_lang(source_lang: &str, target_lang: &str) -> bool {
    normalize_lang_code(source_lang).eq_ignore_ascii_case(&normalize_lang_code(target_lang))
}

/// 判断 MyMemory 请求是否应直接短路返回原文（不发网络请求）。
///
/// 条件：启发式猜出的源语言与目标语言归一化后相同。MyMemory 对同语言对
/// （如 `en|en`、`fr|fr`）会报错或返回警告文本，直接返回原文更稳定。
///
/// 注意：拉丁文本无法确信语种时（如纯英文词表零命中）仍回落 `en`，因此 `en → en`
/// 也会短路（避免向 MyMemory 发送 `en|en`）；而法语等能识别出 `fr` 的文本翻译为 `en`
/// 时源/目标不同，不会短路（修复旧版把所有拉丁文本都当成 `en` 的问题）。
pub fn mymemory_should_short_circuit(text: &str, target_lang: &str) -> bool {
    same_lang(guess_source_lang(text), target_lang)
}

/// 从非 2xx 的 MyMemory 响应中尽量提取友好提示（配额/语言对错误等）。
fn http_error_from_body(status: u16, body: &str) -> AppError {
    if let Ok(value) = serde_json::from_str::<Value>(body.trim()) {
        let details = value
            .get("responseDetails")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let translated = value
            .pointer("/responseData/translatedText")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(hint) = details.or(translated) {
            return AppError::Translate(format!(
                "{SERVICE_NAME}失败（HTTP {status}）：{}",
                http::truncate(hint, HINT_CHARS)
            ));
        }
    }
    http::map_status_error(SERVICE_NAME, status, body)
}

#[async_trait]
impl TranslateProvider for MyMemoryProvider {
    fn id(&self) -> &'static str {
        "mymemory"
    }

    async fn translate(&self, text: &str, target_lang: &str) -> AppResult<ProviderTranslation> {
        let (source, _confident) = guess_source_lang_with_confidence(text);
        let target = target_lang.trim();

        // 同语种短路：MyMemory 对同语种语言对会返回警告文本甚至 403，直接返回原文更稳定。
        if mymemory_should_short_circuit(text, target) {
            return Ok(ProviderTranslation {
                translated: text.to_string(),
                detected_lang: source.to_string(),
            });
        }

        let url = build_mymemory_url(text, source, target);
        let response = self
            .client
            .get(&url)
            .timeout(http::request_timeout())
            .send()
            .await
            .map_err(|err| http::map_request_error(SERVICE_NAME, err))?;

        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .map_err(|err| http::map_request_error(SERVICE_NAME, err))?;

        if !(200..300).contains(&status) {
            return Err(http_error_from_body(status, &body));
        }
        parse_mymemory_response(&body, text)
    }
}

/// 解析 MyMemory 响应：
/// `{"responseData":{"translatedText":"..."},"responseStatus":200,"responseDetails":""}`。
///
/// - `responseStatus` 可能是数字或字符串；非 200（或缺失）→ 错误，附 `responseDetails`
///   或 `responseData.translatedText` 中的提示文本（MyMemory 会把配额警告写在这里）。
/// - 译文为空白 → 错误。
/// - 响应里没有检测语种，`detectedLang` 使用对原文的启发式猜测（`source_text`）。
pub fn parse_mymemory_response(body: &str, source_text: &str) -> AppResult<ProviderTranslation> {
    let value = http::parse_json_body(SERVICE_NAME, body)?;

    // responseStatus 兼容数字（200）与字符串（"200"）两种形态。
    let status_code = match value.get("responseStatus") {
        Some(Value::Number(number)) => {
            if let Some(integer) = number.as_i64() {
                Some(integer.to_string())
            } else {
                number
                    .as_f64()
                    .map(|float| float as i64)
                    .map(|v| v.to_string())
            }
        }
        Some(Value::String(text)) => Some(text.trim().to_string()),
        _ => None,
    };

    let translated_raw = value
        .pointer("/responseData/translatedText")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let details = value
        .get("responseDetails")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();

    if status_code.as_deref() != Some("200") {
        let hint = if !details.is_empty() {
            details
        } else {
            translated_raw
        };
        let label = status_code.as_deref().unwrap_or("未知");
        return Err(AppError::Translate(if hint.is_empty() {
            format!("{SERVICE_NAME}失败（状态 {label}）")
        } else {
            format!(
                "{SERVICE_NAME}失败（状态 {label}）：{}",
                http::truncate(hint, HINT_CHARS)
            )
        }));
    }

    if translated_raw.is_empty() {
        return Err(AppError::Translate(format!("{SERVICE_NAME}返回了空译文")));
    }

    // 配额用尽时接口可能仍返回 200，但把警告文本塞进 translatedText。
    let upper = translated_raw.to_ascii_uppercase();
    if upper.starts_with("MYMEMORY WARNING") || upper.starts_with("MYMEMORY ERROR") {
        return Err(AppError::Translate(format!(
            "{SERVICE_NAME}暂不可用：{}",
            http::truncate(translated_raw, HINT_CHARS)
        )));
    }

    Ok(ProviderTranslation {
        translated: translated_raw.to_string(),
        detected_lang: guess_source_lang(source_text).to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_normal_200_response() {
        let body = r#"{"responseData":{"translatedText":"你好世界","match":1.0,"quality":100},"quotaFinished":false,"responseStatus":200,"responseDetails":"","matches":[]}"#;
        let result = parse_mymemory_response(body, "Hello world").expect("正常响应应解析成功");
        assert_eq!(result.translated, "你好世界");
        // MyMemory 不返回检测语种，使用启发式猜测。
        assert_eq!(result.detected_lang, "en");
    }

    #[test]
    fn parse_accepts_string_response_status() {
        let body = r#"{"responseData":{"translatedText":"こんにちは"},"responseStatus":"200","responseDetails":""}"#;
        let result = parse_mymemory_response(body, "Hello").expect("字符串状态码 200 应解析成功");
        assert_eq!(result.translated, "こんにちは");
    }

    #[test]
    fn parse_detected_lang_comes_from_guessing_source_text() {
        let body = r#"{"responseData":{"translatedText":"Hello"},"responseStatus":200}"#;
        let result = parse_mymemory_response(body, "你好世界").expect("中文原文应解析成功");
        assert_eq!(result.detected_lang, "zh-CN");
    }

    #[test]
    fn parse_403_with_warning_text_is_error() {
        let body = r#"{"responseData":{"translatedText":"MYMEMORY WARNING: YOU USED ALL AVAILABLE FREE TRANSLATIONS FOR TODAY. NEXT AVAILABLE IN 10 HOURS 20 MINUTES 00 SECONDS"},"quotaFinished":true,"responseStatus":403,"responseDetails":""}"#;
        let err = parse_mymemory_response(body, "Hello").expect_err("非 200 必须报错");
        assert_eq!(err.kind(), "translate");
        let message = err.to_string();
        assert!(message.contains("403"), "应带状态码：{message}");
        assert!(
            message.contains("MYMEMORY WARNING"),
            "应带响应中的警告文本：{message}"
        );
    }

    #[test]
    fn parse_403_prefers_response_details() {
        let body = r#"{"responseData":{"translatedText":"PLEASE SELECT TWO DISTINCT LANGUAGES"},"responseStatus":403,"responseDetails":"PLEASE SELECT TWO DISTINCT LANGUAGES"}"#;
        let err = parse_mymemory_response(body, "你好").expect_err("同语种错误应报错");
        assert!(err
            .to_string()
            .contains("PLEASE SELECT TWO DISTINCT LANGUAGES"));
    }

    #[test]
    fn parse_status_200_with_quota_warning_is_error() {
        let body = r#"{"responseData":{"translatedText":"MYMEMORY WARNING: YOU USED ALL AVAILABLE FREE TRANSLATIONS FOR TODAY"},"responseStatus":200,"responseDetails":""}"#;
        let err = parse_mymemory_response(body, "Hello").expect_err("配额警告文本必须识别为错误");
        assert!(err.to_string().contains("暂不可用"));
    }

    #[test]
    fn parse_rejects_empty_translation_and_malformed_json() {
        let empty = r#"{"responseData":{"translatedText":"   "},"responseStatus":200,"responseDetails":""}"#;
        let err = parse_mymemory_response(empty, "Hello").expect_err("空译文应报错");
        assert!(err.to_string().contains("空译文"));

        let missing_status = r#"{"responseData":{"translatedText":"ok"},"responseDetails":"boom"}"#;
        assert!(parse_mymemory_response(missing_status, "Hello").is_err());

        assert!(parse_mymemory_response("<html>blocked</html>", "Hello").is_err());
        assert!(parse_mymemory_response("not json", "Hello").is_err());
    }

    #[test]
    fn build_url_encodes_query_and_langpair() {
        let url = build_mymemory_url("hello world", "en", "zh-CN");
        assert!(
            url.starts_with("https://api.mymemory.translated.net/get?"),
            "端点错误：{url}"
        );
        assert!(url.contains("q=hello%20world"), "q 参数编码错误：{url}");
        assert!(
            url.contains("langpair=en%7Czh-CN"),
            "langpair 的 | 应编码为 %7C：{url}"
        );
        // 中文与特殊字符也应被正确编码，不出现裸的 & 或 |。
        let encoded = build_mymemory_url("你好 & 世界", "zh-CN", "en");
        assert!(
            encoded.contains("langpair=zh-CN%7Cen"),
            "langpair 编码错误：{encoded}"
        );
        assert!(encoded.contains("%26"), "& 应被编码：{encoded}");
    }

    #[test]
    fn same_lang_compares_normalized_codes() {
        assert!(same_lang("zh-CN", "zh"));
        assert!(same_lang("zh-Hans", "zh-CN"));
        assert!(same_lang("en", "EN"));
        assert!(!same_lang("en", "zh-CN"));
        assert!(!same_lang("ja", "zh-CN"));
    }

    #[tokio::test]
    async fn same_language_translate_short_circuits_without_network() {
        // 客户端指向不可达地址也没关系：同语种在发请求之前就返回原文。
        let provider = MyMemoryProvider::new(reqwest::Client::new());
        let result = provider
            .translate("你好，世界", "zh-CN")
            .await
            .expect("同语种应直接返回原文");
        assert_eq!(result.translated, "你好，世界");
        assert_eq!(result.detected_lang, "zh-CN");

        let english = provider
            .translate("Hello", "en")
            .await
            .expect("英文→英文应直接返回原文");
        assert_eq!(english.translated, "Hello");
        assert_eq!(english.detected_lang, "en");
    }

    #[test]
    fn guess_source_lang_drives_langpair_selection() {
        // MyMemory 必须自己猜源语言：ja→zh-CN、zh-CN→en、en→zh-CN、ko→en。
        let cases = [
            ("こんにちは", "zh-CN", "langpair=ja%7Czh-CN"),
            ("你好世界", "en", "langpair=zh-CN%7Cen"),
            ("Hello world", "zh-CN", "langpair=en%7Czh-CN"),
            ("안녕하세요", "en", "langpair=ko%7Cen"),
            ("Привет", "zh-CN", "langpair=ru%7Czh-CN"),
            ("مرحبا", "en", "langpair=ar%7Cen"),
        ];
        for (text, target, expected) in cases {
            let url = build_mymemory_url(text, guess_source_lang(text), target);
            assert!(
                url.contains(expected),
                "文本 {text} 的 URL 应包含 {expected}，实际 {url}"
            );
        }
    }

    #[test]
    fn latin_languages_are_not_misdetected_as_english() {
        // 旧版把所有拉丁文本猜成 en，导致 fr→en 被当作 en→en 短路并静默返回原文。
        let cases = [
            ("Bonjour le monde", "fr"),
            ("Guten Morgen, wie geht es dir?", "de"),
            ("Hola, ¿cómo estás?", "es"),
            ("Ciao, come stai?", "it"),
            ("Olá, tudo bem? Obrigado.", "pt"),
            ("Hoi, hoe gaat het met je?", "nl"),
            ("Xin chào, bạn khỏe không?", "vi"),
            ("Hello, how are you?", "en"),
        ];
        for (text, expected) in cases {
            assert_eq!(guess_source_lang(text), expected, "文本：{text}");
        }
        // 法语 → 英文使用 fr|en，而不是短路。
        let url = build_mymemory_url(
            "Bonjour le monde",
            guess_source_lang("Bonjour le monde"),
            "en",
        );
        assert!(url.contains("langpair=fr%7Cen"), "url={url}");
    }

    #[test]
    fn short_circuit_only_when_guessed_source_matches_target() {
        // 法语文本 + target "en" 不短路（必须发请求给 MyMemory）。
        assert!(!mymemory_should_short_circuit("Bonjour le monde", "en"));
        assert!(!mymemory_should_short_circuit(
            "Guten Morgen, wie geht es dir?",
            "en"
        ));
        assert!(!mymemory_should_short_circuit("Olá, tudo bem?", "en"));
        // 英文文本 + target "en" 短路（不向 MyMemory 发送 en|en）。
        assert!(mymemory_should_short_circuit("Hello, how are you?", "en"));
        assert!(mymemory_should_short_circuit("zzzz qqqq", "en"));
        // 中文 → zh-CN 短路；中文 → en 不短路；法文 → fr 短路。
        assert!(mymemory_should_short_circuit("你好世界", "zh-CN"));
        assert!(!mymemory_should_short_circuit("你好世界", "en"));
        assert!(mymemory_should_short_circuit("Bonjour le monde", "fr"));
    }
}
