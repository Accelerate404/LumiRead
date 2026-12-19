//! LibreTranslate 自建/公共实例翻译（`POST {base}/translate`）。
//!
//! 地址由用户在设置中提供（`libre_translate_url`），默认不启用；仅当用户配置了
//! 合法的 http/https 地址时才加入翻译链路。地址会经 `Url` 规范化：清除 query/fragment，
//! 路径统一以 `/` 结尾，再拼接 `translate`（保留子路径，如 `https://x.example/api` →
//! `https://x.example/api/translate`）。

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::error::{AppError, AppResult};
use crate::translator::http;
use crate::translator::lang::normalize_lang_code;
use crate::translator::{ProviderTranslation, TranslateProvider};

/// 错误提示里的服务名。
const SERVICE_NAME: &str = "LibreTranslate";

/// LibreTranslate provider。
#[derive(Debug)]
pub struct LibreTranslateProvider {
    client: reqwest::Client,
    /// 规范化后的实例根地址（http/https、无 query/fragment、路径以 `/` 结尾），
    /// 如 `https://libretranslate.example/` 或 `https://x.example/api/`。
    base_url: String,
    /// 完整翻译端点：`{base}/translate`。
    endpoint: String,
}

impl LibreTranslateProvider {
    /// 构造 provider：解析并规范化 `base_url`，校验必须是 http/https 且带主机名的合法地址。
    ///
    /// 规范化步骤：清除 query 与 fragment（避免用户粘贴的查询参数/锚点拼坏端点）；
    /// 去掉路径尾部多余 `/` 后统一补一个 `/`；最终端点 = `base.join("translate")`。
    pub fn new(client: reqwest::Client, base_url: &str) -> AppResult<Self> {
        let trimmed = base_url.trim();
        if trimmed.is_empty() {
            return Err(AppError::InvalidInput("LibreTranslate 地址不能为空".into()));
        }
        let mut url = reqwest::Url::parse(trimmed).map_err(|_| {
            AppError::InvalidInput(format!("LibreTranslate 地址格式无效：{trimmed}"))
        })?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(AppError::InvalidInput(
                "LibreTranslate 地址必须以 http:// 或 https:// 开头".into(),
            ));
        }
        if url.host_str().is_none() {
            return Err(AppError::InvalidInput(format!(
                "LibreTranslate 地址格式无效：{trimmed}"
            )));
        }
        // 清除 query / fragment：端点固定为 `{base}/translate`。
        url.set_query(None);
        url.set_fragment(None);
        // 直接基于已编码的 URL 字符串去掉尾部斜杠再补一个 `/`，避免 set_path 重新编码 `%`。
        let mut base = url.as_str().trim_end_matches('/').to_string();
        base.push('/');
        // base 已确保以 `/` 结尾，字符串拼接与 `base.join("translate")` 等价。
        let endpoint = format!("{base}translate");
        Ok(Self {
            client,
            base_url: base,
            endpoint,
        })
    }

    /// 规范化后的实例根地址（路径以 `/` 结尾）。
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// 完整翻译端点地址。
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }
}

#[async_trait]
impl TranslateProvider for LibreTranslateProvider {
    fn id(&self) -> &'static str {
        "libre"
    }

    async fn translate(&self, text: &str, target_lang: &str) -> AppResult<ProviderTranslation> {
        let payload = json!({
            "q": text,
            "source": "auto",
            "target": libre_target_lang(target_lang),
            "format": "text",
        });

        let response = self
            .client
            .post(&self.endpoint)
            .json(&payload)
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
            // 优先提取响应体里的 `error` 字段（自建实例常见 400/500 + {"error": "..."}）。
            if let Ok(value) = serde_json::from_str::<Value>(body.trim()) {
                if let Some(error) = value
                    .get("error")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    return Err(AppError::Translate(format!(
                        "{SERVICE_NAME}错误：{}",
                        http::truncate(error, 120)
                    )));
                }
            }
            return Err(http::map_status_error(SERVICE_NAME, status, &body));
        }
        parse_libre_response(&body)
    }
}

/// 将 LumiRead 的目标语言代码映射为 LibreTranslate 的 `target` 参数：
/// `zh-CN → zh`、`zh-TW → zh-Hant`，其余原样（如 `en`、`ja`、`fr`）。
pub fn libre_target_lang(target_lang: &str) -> String {
    match normalize_lang_code(target_lang).as_str() {
        "zh-CN" => "zh".to_string(),
        "zh-TW" => "zh-Hant".to_string(),
        other => other.to_string(),
    }
}

/// 解析 LibreTranslate 响应：
/// `{"translatedText":"...","detectedLanguage":{"language":"en","confidence":96}}`。
///
/// 响应体带 `error` 字段（或非 2xx 时返回的错误 JSON）→ 友好错误；
/// 检测语种归一化（`zh → zh-CN`），缺失时回退 `auto`。
pub fn parse_libre_response(body: &str) -> AppResult<ProviderTranslation> {
    let value = http::parse_json_body(SERVICE_NAME, body)?;

    if let Some(error) = value
        .get("error")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Err(AppError::Translate(format!(
            "{SERVICE_NAME}错误：{}",
            http::truncate(error, 120)
        )));
    }

    let translated = value
        .get("translatedText")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if translated.is_empty() {
        return Err(AppError::Translate(format!("{SERVICE_NAME}返回了空译文")));
    }

    let detected_lang = value
        .get("detectedLanguage")
        .and_then(|detected| detected.get("language"))
        .and_then(Value::as_str)
        .map(normalize_lang_code)
        .unwrap_or_else(|| "auto".to_string());

    Ok(ProviderTranslation {
        translated: translated.to_string(),
        detected_lang,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local_client() -> reqwest::Client {
        reqwest::Client::new()
    }

    #[test]
    fn libre_target_lang_maps_chinese() {
        assert_eq!(libre_target_lang("zh-CN"), "zh");
        assert_eq!(libre_target_lang("zh"), "zh");
        assert_eq!(libre_target_lang("zh-Hans"), "zh");
        assert_eq!(libre_target_lang("zh-TW"), "zh-Hant");
        assert_eq!(libre_target_lang("zh-Hant"), "zh-Hant");
        assert_eq!(libre_target_lang("en"), "en");
        assert_eq!(libre_target_lang("ja"), "ja");
        assert_eq!(libre_target_lang("fr"), "fr");
    }

    #[test]
    fn new_normalizes_trailing_slash_and_builds_endpoint() {
        let provider = LibreTranslateProvider::new(local_client(), "https://libre.example/")
            .expect("合法地址应构造成功");
        assert_eq!(provider.base_url(), "https://libre.example/");
        assert_eq!(provider.endpoint(), "https://libre.example/translate");

        let trimmed = LibreTranslateProvider::new(local_client(), "  http://127.0.0.1:5000///  ")
            .expect("带空白的地址应构造成功");
        assert_eq!(trimmed.endpoint(), "http://127.0.0.1:5000/translate");
    }

    #[test]
    fn new_keeps_subpath_and_strips_query_and_fragment() {
        // 无尾斜杠 + 子路径：端点落在子路径下，不能被 join 吞掉 `/api`。
        let subpath = LibreTranslateProvider::new(local_client(), "https://x.example/api")
            .expect("子路径地址应构造成功");
        assert_eq!(subpath.base_url(), "https://x.example/api/");
        assert_eq!(subpath.endpoint(), "https://x.example/api/translate");

        // query 与 fragment 被清除，不会拼进端点。
        let with_query = LibreTranslateProvider::new(
            local_client(),
            "https://libre.example/api?api_key=secret&source=auto#section",
        )
        .expect("带 query/fragment 的地址应构造成功");
        assert_eq!(with_query.base_url(), "https://libre.example/api/");
        assert_eq!(with_query.endpoint(), "https://libre.example/api/translate");
        assert!(!with_query.endpoint().contains('?'), "端点不应带 query");
        assert!(!with_query.endpoint().contains('#'), "端点不应带 fragment");
        assert!(
            !with_query.endpoint().contains("secret"),
            "query 参数不应出现在端点里"
        );
    }

    #[test]
    fn new_rejects_invalid_urls() {
        for bad in [
            "",
            "   ",
            "libre.example",
            "//libre.example",
            "ftp://libre.example",
            "file:///etc/passwd",
            "data:text/plain,hi",
            "javascript:alert(1)",
        ] {
            let err =
                LibreTranslateProvider::new(local_client(), bad).expect_err("非法地址必须报错");
            assert_eq!(err.kind(), "invalid_input", "输入 {bad:?}");
        }
        // 有协议但主机名明显非法。
        let err = LibreTranslateProvider::new(local_client(), "http://exa mple.com")
            .expect_err("含空格的主机名应被拒绝");
        assert_eq!(err.kind(), "invalid_input");
    }

    #[test]
    fn parse_normal_response_with_detected_language() {
        let body =
            r#"{"translatedText":"你好","detectedLanguage":{"language":"en","confidence":96}}"#;
        let result = parse_libre_response(body).expect("正常响应应解析成功");
        assert_eq!(result.translated, "你好");
        assert_eq!(result.detected_lang, "en");
    }

    #[test]
    fn parse_normalizes_detected_chinese() {
        let body =
            r#"{"translatedText":"Hello","detectedLanguage":{"language":"zh","confidence":96}}"#;
        let result = parse_libre_response(body).expect("zh 应解析成功");
        assert_eq!(result.detected_lang, "zh-CN");
        assert_eq!(result.translated, "Hello");
    }

    #[test]
    fn parse_defaults_detected_to_auto_when_missing() {
        let body = r#"{"translatedText":"Hello"}"#;
        let result = parse_libre_response(body).expect("缺少检测语种时应成功");
        assert_eq!(result.detected_lang, "auto");
    }

    #[test]
    fn parse_error_field_is_friendly_error() {
        let body = r#"{"error":"Invalid target language"}"#;
        let err = parse_libre_response(body).expect_err("error 字段必须报错");
        assert_eq!(err.kind(), "translate");
        let message = err.to_string();
        assert!(message.contains("LibreTranslate"), "应带服务名：{message}");
        assert!(
            message.contains("Invalid target language"),
            "应带原始错误：{message}"
        );
    }

    #[test]
    fn parse_rejects_empty_or_malformed_payloads() {
        assert!(parse_libre_response(r#"{"translatedText":"  "}"#).is_err());
        assert!(parse_libre_response(r#"{}"#).is_err());
        assert!(parse_libre_response("<html>bad gateway</html>").is_err());
        assert!(parse_libre_response("not json").is_err());
        assert!(parse_libre_response("").is_err());
    }
}
