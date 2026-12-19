//! Google 免费翻译端点（`translate.googleapis.com/translate_a/single`，`client=gtx`）。
//!
//! 不依赖任何 API Key；该端点在某些网络环境下会返回 HTML「Sorry」限流页，
//! 解析层会给出明确错误，交由编排层降级到下一个翻译源。

use async_trait::async_trait;
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::translator::http;
use crate::translator::lang::normalize_lang_code;
use crate::translator::{ProviderTranslation, TranslateProvider};

/// Google 免费翻译端点。
const GOOGLE_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";

/// 错误提示里的服务名。
const SERVICE_NAME: &str = "Google 翻译";

/// Google 翻译 provider：GET 请求，目标语言代码原样传入（接受 `zh-CN`/`zh-TW`/`en`/`ja` 等）。
pub struct GoogleProvider {
    client: reqwest::Client,
}

impl GoogleProvider {
    /// 使用共享 HTTP 客户端构造 provider（不发起网络请求）。
    pub fn new(client: reqwest::Client) -> Self {
        Self { client }
    }
}

#[async_trait]
impl TranslateProvider for GoogleProvider {
    fn id(&self) -> &'static str {
        "google"
    }

    async fn translate(&self, text: &str, target_lang: &str) -> AppResult<ProviderTranslation> {
        let target = target_lang.trim();
        // Google 直接接受 zh-CN / zh-TW / en / ja 等代码，原样传入。
        let response = self
            .client
            .get(GOOGLE_ENDPOINT)
            .query(&[
                ("client", "gtx"),
                ("sl", "auto"),
                ("tl", target),
                ("dt", "t"),
                ("q", text),
            ])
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
            return Err(http::map_status_error(SERVICE_NAME, status, &body));
        }
        parse_google_response(&body)
    }
}

/// 解析 Google 免费端点响应：
/// `[[["译文片段1","原文","en",...],[...]], null, "en", ...]`。
///
/// 遍历 `root[0]` 的每个 segment，取 `seg[0]` 顺序拼接为译文；`root[2]` 为检测到的源语言。
/// 非 JSON（如 HTML「Sorry」页）与空译文都返回明确的 `AppError::Translate`。
pub fn parse_google_response(body: &str) -> AppResult<ProviderTranslation> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err(AppError::Translate(format!("{SERVICE_NAME}返回了空响应")));
    }

    // 先拦截 HTML / 纯文本错误页，给出比「JSON 解析失败」更明确的提示。
    if !trimmed.starts_with('[') {
        let lower = trimmed.to_ascii_lowercase();
        if trimmed.starts_with('<') || lower.contains("<html") || lower.contains("sorry") {
            return Err(AppError::Translate(format!(
                "{SERVICE_NAME}返回了异常页面（可能被限流或当前网络不可用）"
            )));
        }
        return Err(AppError::Translate(format!(
            "{SERVICE_NAME}返回了无法解析的响应（应返回 JSON 数组）"
        )));
    }

    let root: Value = serde_json::from_str(trimmed).map_err(|_| {
        AppError::Translate(format!(
            "{SERVICE_NAME}返回了无法解析的响应（JSON 格式异常）"
        ))
    })?;

    let segments = root.get(0).and_then(Value::as_array).ok_or_else(|| {
        AppError::Translate(format!("{SERVICE_NAME}返回格式异常（缺少译文片段）"))
    })?;

    let mut translated = String::new();
    for segment in segments {
        if let Some(piece) = segment.get(0).and_then(Value::as_str) {
            translated.push_str(piece);
        }
    }
    if translated.trim().is_empty() {
        return Err(AppError::Translate(format!("{SERVICE_NAME}返回了空译文")));
    }

    let detected_lang = root
        .get(2)
        .and_then(Value::as_str)
        .map(normalize_lang_code)
        .unwrap_or_else(|| "auto".to_string());

    Ok(ProviderTranslation {
        translated,
        detected_lang,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_concatenates_segments_in_order() {
        let body = r#"[[["你好","Hello","en",null,null,null,null,1],[", 世界"," world","en",null,null,null,null,1]],null,"en",null,null,null,null,null,[]]"#;
        let result = parse_google_response(body).expect("正常响应应解析成功");
        assert_eq!(result.translated, "你好, 世界");
        assert_eq!(result.detected_lang, "en");
    }

    #[test]
    fn parse_reads_detected_language_from_root_third_element() {
        let body = r#"[[["こんにちは","hello","ja"]],null,"ja"]"#;
        let result = parse_google_response(body).expect("正常响应应解析成功");
        assert_eq!(result.translated, "こんにちは");
        assert_eq!(result.detected_lang, "ja");
    }

    #[test]
    fn parse_defaults_detected_language_to_auto_when_missing() {
        let body = r#"[[["你好","hello","en"]]]"#;
        let result = parse_google_response(body).expect("缺少检测语种时仍应成功");
        assert_eq!(result.detected_lang, "auto");
    }

    #[test]
    fn parse_normalizes_detected_chinese_variant() {
        let body = r#"[[["Hello","你好","zh-CN"]],null,"zh-CN"]"#;
        let result = parse_google_response(body).expect("正常响应应解析成功");
        assert_eq!(result.detected_lang, "zh-CN");
    }

    #[test]
    fn parse_rejects_html_sorry_page() {
        let body = "<!DOCTYPE html><html><body><h1>Sorry...</h1><p>Our systems have detected unusual traffic.</p></body></html>";
        let err = parse_google_response(body).expect_err("HTML 页面必须报错");
        assert_eq!(err.kind(), "translate");
        let message = err.to_string();
        assert!(message.contains("异常页面"), "应提示异常页面：{message}");
        assert!(
            message.contains("限流") || message.contains("网络"),
            "应提示限流/网络原因：{message}"
        );
    }

    #[test]
    fn parse_rejects_empty_translation() {
        let body = r#"[[["","Hello","en"]],null,"en"]"#;
        let err = parse_google_response(body).expect_err("空译文必须报错");
        assert!(err.to_string().contains("空译文"));

        let blank = r#"[[["   ","Hello","en"]],null,"en"]"#;
        let err = parse_google_response(blank).expect_err("空白译文必须报错");
        assert!(err.to_string().contains("空译文"));
    }

    #[test]
    fn parse_rejects_malformed_payloads() {
        assert!(parse_google_response("Sorry, something went wrong").is_err());
        assert!(parse_google_response("[not json").is_err());
        assert!(parse_google_response(r#"{"error":"x"}"#).is_err());
        assert!(parse_google_response(r#"[[]]"#).is_err());
        assert!(parse_google_response("").is_err());
    }

    #[test]
    fn parse_success_with_no_detected_and_multiple_segments() {
        let body = r#"[[["A","a","en"],["B","b","en"],["C","c","en"]],null,"en"]"#;
        let result = parse_google_response(body).expect("多片段应成功");
        assert_eq!(result.translated, "ABC");
    }
}
