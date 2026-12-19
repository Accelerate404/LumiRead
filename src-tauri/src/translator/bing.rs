//! Bing / Edge 免费翻译（`edge.microsoft.com/translate/auth` 令牌 + 认知服务翻译端点）。
//!
//! 令牌为 JWT 纯文本，内存缓存 8 分钟；接口返回 401/403 时失效缓存并刷新令牌重试一次。
//! 无需 API Key，也不需要付费账号。

use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::error::{AppError, AppResult};
use crate::translator::http;
use crate::translator::lang::normalize_lang_code;
use crate::translator::{ProviderTranslation, TranslateProvider};

/// Edge 免费令牌端点（响应体即 JWT 纯文本）。
const BING_AUTH_ENDPOINT: &str = "https://edge.microsoft.com/translate/auth";
/// 认知服务翻译端点。
const BING_TRANSLATE_ENDPOINT: &str =
    "https://api-edge.cognitive.microsofttranslator.com/translate";
/// 错误提示里的服务名。
const SERVICE_NAME: &str = "Bing 翻译";
/// 令牌内存缓存时长。
const TOKEN_TTL: Duration = Duration::from_secs(8 * 60);

/// 内存中的令牌缓存项。
struct CachedToken {
    token: String,
    /// 过期时刻（`Instant` 单调时钟，不受系统时间调整影响）。
    expires_at: Instant,
}

/// Bing 翻译 provider：内部持有令牌缓存。
pub struct BingProvider {
    client: reqwest::Client,
    /// 令牌缓存；用 tokio 异步锁保护，刷新令牌时会短暂持锁跨 await（异步锁允许）。
    token: Mutex<Option<CachedToken>>,
}

impl BingProvider {
    /// 使用共享 HTTP 客户端构造 provider（不发起网络请求）。
    pub fn new(client: reqwest::Client) -> Self {
        Self {
            client,
            token: Mutex::new(None),
        }
    }

    /// 从 Edge 端点获取新的 JWT 令牌（响应体为纯文本）。
    async fn fetch_token(&self) -> AppResult<String> {
        let response = self
            .client
            .get(BING_AUTH_ENDPOINT)
            .timeout(http::request_timeout())
            .send()
            .await
            .map_err(|err| http::map_request_error("Bing 令牌接口", err))?;

        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .map_err(|err| http::map_request_error("Bing 令牌接口", err))?;

        if !(200..300).contains(&status) {
            // 本机实测部分地区会返回 404；这里干净报错，由编排层降级到下一个源。
            return Err(http::map_status_error("Bing 令牌接口", status, &body));
        }
        let token = body.trim().to_string();
        if token.is_empty() {
            return Err(AppError::Translate("Bing 令牌接口返回了空令牌".into()));
        }
        Ok(token)
    }

    /// 获取可用令牌：缓存未过期直接返回，否则重新获取并写入缓存。
    async fn get_token(&self) -> AppResult<String> {
        let mut guard = self.token.lock().await;
        if let Some(cached) = guard.as_ref() {
            if cached.expires_at > Instant::now() {
                return Ok(cached.token.clone());
            }
        }
        let token = self.fetch_token().await?;
        *guard = Some(CachedToken {
            token: token.clone(),
            expires_at: Instant::now() + TOKEN_TTL,
        });
        Ok(token)
    }

    /// 令牌被拒绝后失效缓存（仅当缓存仍是该令牌时才清除，避免把并发刷新好的新令牌清掉）。
    async fn invalidate_token(&self, used_token: &str) {
        let mut guard = self.token.lock().await;
        let should_clear = guard
            .as_ref()
            .map(|cached| cached.token == used_token)
            .unwrap_or(false);
        if should_clear {
            *guard = None;
        }
    }

    /// 携带令牌发起一次翻译请求。
    async fn request_translation(
        &self,
        text: &str,
        bing_target: &str,
        token: &str,
    ) -> Result<ProviderTranslation, BingAttemptError> {
        let response = self
            .client
            .post(BING_TRANSLATE_ENDPOINT)
            .query(&[
                ("api-version", "3.0"),
                ("includeSentenceLength", "true"),
                ("to", bing_target),
            ])
            .header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .json(&json!([{ "Text": text }]))
            .timeout(http::request_timeout())
            .send()
            .await
            .map_err(|err| BingAttemptError::Other(http::map_request_error(SERVICE_NAME, err)))?;

        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .map_err(|err| BingAttemptError::Other(http::map_request_error(SERVICE_NAME, err)))?;

        if status == 401 || status == 403 {
            return Err(BingAttemptError::Unauthorized(http::map_status_error(
                SERVICE_NAME,
                status,
                &body,
            )));
        }
        if !(200..300).contains(&status) {
            return Err(BingAttemptError::Other(http::map_status_error(
                SERVICE_NAME,
                status,
                &body,
            )));
        }
        parse_bing_response(&body).map_err(BingAttemptError::Other)
    }
}

/// 单次 Bing 尝试的错误分类：区分「令牌失效（可刷新重试）」与「其它错误」。
enum BingAttemptError {
    Unauthorized(AppError),
    Other(AppError),
}

impl BingAttemptError {
    fn into_error(self) -> AppError {
        match self {
            Self::Unauthorized(err) | Self::Other(err) => err,
        }
    }
}

#[async_trait]
impl TranslateProvider for BingProvider {
    fn id(&self) -> &'static str {
        "bing"
    }

    async fn translate(&self, text: &str, target_lang: &str) -> AppResult<ProviderTranslation> {
        let bing_target = bing_target_lang(target_lang);
        let token = self.get_token().await?;

        match self.request_translation(text, &bing_target, &token).await {
            Ok(result) => Ok(result),
            Err(BingAttemptError::Unauthorized(_first_err)) => {
                // 令牌可能已过期或被拒：失效缓存、刷新令牌后重试一次。
                self.invalidate_token(&token).await;
                let refreshed = self.get_token().await?;
                self.request_translation(text, &bing_target, &refreshed)
                    .await
                    .map_err(BingAttemptError::into_error)
            }
            Err(other @ BingAttemptError::Other(_)) => Err(other.into_error()),
        }
    }
}

/// 将 LumiRead 的目标语言代码映射为 Bing 的 `to` 参数：
/// `zh-CN → zh-Hans`、`zh-TW → zh-Hant`，其余原样（如 `en`、`ja`、`fr`）。
pub fn bing_target_lang(target_lang: &str) -> String {
    match normalize_lang_code(target_lang).as_str() {
        "zh-CN" => "zh-Hans".to_string(),
        "zh-TW" => "zh-Hant".to_string(),
        other => other.to_string(),
    }
}

/// 解析 Bing 翻译响应：
/// `[{"detectedLanguage":{"language":"ja",...},"translations":[{"text":"...","to":"zh-Hans"}]}]`。
///
/// 取 `translations[]` 的 `text` 顺序拼接；检测语种归一化（`zh-Hans → zh-CN`、`zh-Hant → zh-TW`）。
pub fn parse_bing_response(body: &str) -> AppResult<ProviderTranslation> {
    let root = http::parse_json_body(SERVICE_NAME, body)?;
    let entries = root
        .as_array()
        .ok_or_else(|| AppError::Translate(format!("{SERVICE_NAME}返回格式异常（应为数组）")))?;
    let first = entries
        .first()
        .ok_or_else(|| AppError::Translate(format!("{SERVICE_NAME}返回了空结果")))?;

    let translations = first
        .get("translations")
        .and_then(Value::as_array)
        .ok_or_else(|| AppError::Translate(format!("{SERVICE_NAME}返回格式异常（缺少译文）")))?;

    let mut translated = String::new();
    for translation in translations {
        if let Some(text) = translation.get("text").and_then(Value::as_str) {
            translated.push_str(text);
        }
    }
    if translated.trim().is_empty() {
        return Err(AppError::Translate(format!("{SERVICE_NAME}返回了空译文")));
    }

    let detected_lang = first
        .get("detectedLanguage")
        .and_then(|value| value.get("language"))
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
    fn bing_target_lang_maps_chinese_variants() {
        assert_eq!(bing_target_lang("zh-CN"), "zh-Hans");
        assert_eq!(bing_target_lang("zh-TW"), "zh-Hant");
        assert_eq!(bing_target_lang("zh"), "zh-Hans");
        assert_eq!(bing_target_lang("zh-Hans"), "zh-Hans");
        assert_eq!(bing_target_lang("zh-Hant"), "zh-Hant");
        assert_eq!(bing_target_lang(" ZH-cn "), "zh-Hans");
    }

    #[test]
    fn bing_target_lang_keeps_other_languages() {
        assert_eq!(bing_target_lang("en"), "en");
        assert_eq!(bing_target_lang("ja"), "ja");
        assert_eq!(bing_target_lang("fr"), "fr");
        assert_eq!(bing_target_lang("pt-BR"), "pt-BR");
    }

    #[test]
    fn parse_normal_response_with_japanese_detected() {
        let body = r#"[{"detectedLanguage":{"language":"ja","score":100.0},"translations":[{"text":"你好","to":"zh-Hans"}]}]"#;
        let result = parse_bing_response(body).expect("正常响应应解析成功");
        assert_eq!(result.translated, "你好");
        assert_eq!(result.detected_lang, "ja");
    }

    #[test]
    fn parse_normalizes_zh_hans_and_zh_hant() {
        let hans = r#"[{"detectedLanguage":{"language":"zh-Hans","score":100.0},"translations":[{"text":"Hello","to":"en"}]}]"#;
        let result = parse_bing_response(hans).expect("zh-Hans 应解析成功");
        assert_eq!(result.detected_lang, "zh-CN");
        assert_eq!(result.translated, "Hello");

        let hant = r#"[{"detectedLanguage":{"language":"zh-Hant","score":100.0},"translations":[{"text":"Hello","to":"en"}]}]"#;
        let result = parse_bing_response(hant).expect("zh-Hant 应解析成功");
        assert_eq!(result.detected_lang, "zh-TW");
    }

    #[test]
    fn parse_defaults_detected_to_auto_when_missing() {
        let body = r#"[{"translations":[{"text":"你好","to":"zh-Hans"}]}]"#;
        let result = parse_bing_response(body).expect("缺少 detectedLanguage 时应成功");
        assert_eq!(result.detected_lang, "auto");
    }

    #[test]
    fn parse_concatenates_multiple_translations() {
        let body = r#"[{"detectedLanguage":{"language":"en"},"translations":[{"text":"你好","to":"zh-Hans"},{"text":"世界","to":"zh-Hans"}]}]"#;
        let result = parse_bing_response(body).expect("多译文应成功");
        assert_eq!(result.translated, "你好世界");
    }

    #[test]
    fn parse_rejects_empty_translations() {
        let body = r#"[{"detectedLanguage":{"language":"en"},"translations":[]}]"#;
        let err = parse_bing_response(body).expect_err("空译文必须报错");
        assert!(err.to_string().contains("空译文"));

        let no_field = r#"[{"detectedLanguage":{"language":"en"}}]"#;
        assert!(parse_bing_response(no_field).is_err());
    }

    #[test]
    fn parse_rejects_malformed_payloads() {
        assert!(parse_bing_response("[]").is_err());
        assert!(parse_bing_response("not json at all").is_err());
        assert!(parse_bing_response(r#"{"error":{"code":"401"}}"#).is_err());
        assert!(parse_bing_response("").is_err());
    }
}
