//! Bing 中国免费翻译（`www.bing.com/translator` 页面令牌 + `/ttranslatev3` 端点）。
//!
//! 在中国大陆可直连、免费、无需 API Key/账号。与已失效的 Edge `translate/auth` 接口不同，
//! 本 provider 复现 Bing 翻译网页的真实请求：
//!
//! 1. GET 翻译页，从内联脚本提取 `IG`、`data-iid` 与 `params_AbusePreventionHelper = [key, "token", interval]`；
//! 2. POST `/ttranslatev3?isVertical=1&IG=<IG>&IID=<iid>.<n>`，表单携带
//!    `text` / `fromLang=auto-detect` / `to` / **`token=<字符串>` / `key=<数字>`**。
//!
//! 关键点：网页 JS `AbusePreventionHelper.getEndpointAuthParams` 发送的是 `token` 与 `key`
//! 两个字段（**不是 `ts`**）；只发 `token`/`ts` 会被 abuse 校验拒绝（`statusCode 205`）。
//! 实测无需 Cookie 即可成功。页面令牌有效期约 1 小时（interval=3600000ms），内存缓存 50 分钟，
//! 遇 `statusCode 205`/401/403 时刷新页面重试一次。
//!
//! 服务端单次请求文本上限为 **1000 个 UTF-16 码元**（超过返回 `statusCode 400`），
//! 因此长文本按 UTF-16 长度分块（优先在空白/标点处断开）后顺序翻译再拼接。
//!
//! 说明：响应中的 `usedLLM` 仅为 Bing 服务端内部实现标记；本 provider 只调用其免费公开网页
//! 翻译端点，不接入任何 LLM API、不配置任何 Key，符合 SPEC 翻译红线。

use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::Value;
use tokio::sync::Mutex;

use crate::error::{AppError, AppResult};
use crate::translator::bing::bing_target_lang;
use crate::translator::http;
use crate::translator::lang::normalize_lang_code;
use crate::translator::{ProviderTranslation, TranslateProvider};

/// Bing 翻译页（用于提取 IG/IID/令牌）。
const PAGE_URL: &str = "https://www.bing.com/translator";
/// 翻译端点。
const TRANSLATE_ENDPOINT: &str = "https://www.bing.com/ttranslatev3";
/// 错误提示里的服务名。
const SERVICE_NAME: &str = "Bing 中国翻译";
/// 页面令牌内存缓存时长（页面 interval 为 1 小时，保守取 50 分钟）。
const SESSION_TTL: Duration = Duration::from_secs(50 * 60);
/// 单次请求文本上限（服务端按 UTF-16 码元计数）。
const MAX_CHUNK_UTF16: usize = 1000;
/// 请求级浏览器 UA（覆盖共享 client 的 LumiRead 后缀，避免 abuse 校验对 UA 敏感）。
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

/// 从翻译页提取的会话参数。
#[derive(Debug, Clone)]
struct Session {
    ig: String,
    iid: String,
    token: String,
    key: String,
    fetched_at: Instant,
    /// IID 后缀计数器（每次请求自增，对应网页 `si++`）。
    seq: u32,
}

/// 一次请求所需的会话参数快照（脱离锁后使用）。
struct SessionParams {
    ig: String,
    iid: String,
    token: String,
    key: String,
    seq: u32,
}

/// Bing 中国翻译 provider：内部持有页面会话缓存。
pub struct BingCnProvider {
    client: reqwest::Client,
    /// 页面会话缓存；tokio 异步锁，刷新页面时短暂持锁跨 await（异步锁允许）。
    session: Mutex<Option<Session>>,
}

impl BingCnProvider {
    /// 使用共享 HTTP 客户端构造 provider（不发起网络请求）。
    pub fn new(client: reqwest::Client) -> Self {
        Self {
            client,
            session: Mutex::new(None),
        }
    }

    /// 获取一次请求的会话参数：缓存有效则复用并自增序号，否则（或强制）刷新页面。
    async fn session_params(&self, force_refresh: bool) -> AppResult<SessionParams> {
        let mut guard = self.session.lock().await;
        if !force_refresh {
            if let Some(session) = guard.as_mut() {
                if session.fetched_at.elapsed() < SESSION_TTL {
                    session.seq += 1;
                    return Ok(SessionParams {
                        ig: session.ig.clone(),
                        iid: session.iid.clone(),
                        token: session.token.clone(),
                        key: session.key.clone(),
                        seq: session.seq,
                    });
                }
            }
        }
        let html = self.fetch_page().await?;
        let (ig, iid, token, key) = extract_page_params(&html).ok_or_else(|| {
            AppError::Translate(format!(
                "{SERVICE_NAME}无法从翻译页提取令牌（接口可能被限流或页面结构变化）"
            ))
        })?;
        let session = Session {
            ig,
            iid,
            token,
            key,
            fetched_at: Instant::now(),
            seq: 1,
        };
        let params = SessionParams {
            ig: session.ig.clone(),
            iid: session.iid.clone(),
            token: session.token.clone(),
            key: session.key.clone(),
            seq: session.seq,
        };
        *guard = Some(session);
        Ok(params)
    }

    /// 抓取翻译页 HTML（无需 Cookie）。
    async fn fetch_page(&self) -> AppResult<String> {
        let response = self
            .client
            .get(PAGE_URL)
            .header(reqwest::header::USER_AGENT, BROWSER_UA)
            .header(
                reqwest::header::ACCEPT,
                "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
            )
            .header(reqwest::header::ACCEPT_LANGUAGE, "zh-CN,zh;q=0.9,en;q=0.8")
            .timeout(http::request_timeout())
            .send()
            .await
            .map_err(|err| http::map_request_error("Bing 中国翻译页", err))?;
        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .map_err(|err| http::map_request_error("Bing 中国翻译页", err))?;
        if !(200..300).contains(&status) {
            return Err(http::map_status_error("Bing 中国翻译页", status, &body));
        }
        Ok(body)
    }

    /// 令牌被拒后失效缓存（仅当缓存仍是该令牌时才清除，避免清掉并发刷新好的新会话）。
    async fn invalidate_session(&self, used_token: &str) {
        let mut guard = self.session.lock().await;
        let should_clear = guard
            .as_ref()
            .map(|session| session.token == used_token)
            .unwrap_or(false);
        if should_clear {
            *guard = None;
        }
    }

    /// 携带会话参数发起一次翻译请求。
    async fn attempt(
        &self,
        text: &str,
        target: &str,
        force_refresh: bool,
    ) -> Result<ProviderTranslation, BingCnAttemptError> {
        let params = self
            .session_params(force_refresh)
            .await
            .map_err(BingCnAttemptError::Other)?;
        let url = build_translate_url(&params.ig, &params.iid, params.seq);
        let form = [
            ("text", text),
            ("fromLang", "auto-detect"),
            ("to", target),
            ("token", params.token.as_str()),
            ("key", params.key.as_str()),
        ];
        let response = self
            .client
            .post(&url)
            .header(reqwest::header::USER_AGENT, BROWSER_UA)
            .header(reqwest::header::ACCEPT, "*/*")
            .header(reqwest::header::ACCEPT_LANGUAGE, "zh-CN,zh;q=0.9,en;q=0.8")
            .header(reqwest::header::ORIGIN, "https://www.bing.com")
            .header(reqwest::header::REFERER, "https://www.bing.com/translator")
            .form(&form)
            .timeout(http::request_timeout())
            .send()
            .await
            .map_err(|err| BingCnAttemptError::Other(http::map_request_error(SERVICE_NAME, err)))?;

        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .map_err(|err| BingCnAttemptError::Other(http::map_request_error(SERVICE_NAME, err)))?;

        // 令牌失效：HTTP 401/403 或业务 statusCode 205 → 刷新页面重试一次。
        if status == 401 || status == 403 || peek_status_code(&body) == Some(205) {
            self.invalidate_session(&params.token).await;
            return Err(BingCnAttemptError::Refreshable(http::map_status_error(
                SERVICE_NAME,
                if status == 200 { 403 } else { status },
                &body,
            )));
        }
        if !(200..300).contains(&status) {
            return Err(BingCnAttemptError::Other(http::map_status_error(
                SERVICE_NAME,
                status,
                &body,
            )));
        }
        parse_bingcn_response(&body).map_err(BingCnAttemptError::Other)
    }

    /// 翻译单个分块：首次失败若为令牌问题则刷新页面重试一次。
    async fn translate_chunk(&self, text: &str, target: &str) -> AppResult<ProviderTranslation> {
        match self.attempt(text, target, false).await {
            Ok(result) => Ok(result),
            Err(BingCnAttemptError::Refreshable(_first_err)) => self
                .attempt(text, target, true)
                .await
                .map_err(BingCnAttemptError::into_error),
            Err(BingCnAttemptError::Other(err)) => Err(err),
        }
    }
}

/// 单次尝试的错误分类：区分「令牌失效（可刷新重试）」与「其它错误」。
enum BingCnAttemptError {
    Refreshable(AppError),
    Other(AppError),
}

impl BingCnAttemptError {
    fn into_error(self) -> AppError {
        match self {
            Self::Refreshable(err) | Self::Other(err) => err,
        }
    }
}

#[async_trait]
impl TranslateProvider for BingCnProvider {
    fn id(&self) -> &'static str {
        "bingcn"
    }

    async fn translate(&self, text: &str, target_lang: &str) -> AppResult<ProviderTranslation> {
        let target = bing_target_lang(target_lang);
        let chunks = chunk_text(text, MAX_CHUNK_UTF16);
        if chunks.is_empty() {
            return Err(AppError::Translate(format!(
                "{SERVICE_NAME}没有可翻译的文本"
            )));
        }
        let mut translated = String::new();
        let mut detected_lang = "auto".to_string();
        for (index, chunk) in chunks.iter().enumerate() {
            let part = self.translate_chunk(chunk, &target).await?;
            if index == 0 {
                detected_lang = part.detected_lang;
            }
            translated.push_str(&part.translated);
        }
        Ok(ProviderTranslation {
            translated,
            detected_lang,
        })
    }
}

/// 构造 `/ttranslatev3` 请求 URL（纯函数，便于单测）。
pub fn build_translate_url(ig: &str, iid: &str, seq: u32) -> String {
    format!("{TRANSLATE_ENDPOINT}?isVertical=1&IG={ig}&IID={iid}.{seq}")
}

/// 从翻译页 HTML 提取 `(IG, IID, token, key)`；任一缺失返回 `None`。
///
/// 页面内联脚本形如：`IG:"<hex>"`、`data-iid="translator.50xx"`、
/// `var params_AbusePreventionHelper = [<key>,"<token>",<interval>];`。
pub fn extract_page_params(html: &str) -> Option<(String, String, String, String)> {
    let ig = extract_between(html, "IG:\"", "\"")?;
    let iid = extract_between(html, "data-iid=\"", "\"")?;
    let anchor = html.find("params_AbusePreventionHelper")?;
    let rest = &html[anchor..];
    let open = rest.find('[')?;
    let close = rest.find(']')?;
    if close <= open {
        return None;
    }
    let inner = &rest[open + 1..close];
    let comma = inner.find(',')?;
    let key = inner[..comma].trim().to_string();
    let after = &inner[comma + 1..];
    let q1 = after.find('"')?;
    let q2 = after[q1 + 1..].find('"')? + q1 + 1;
    let token = after[q1 + 1..q2].to_string();
    if ig.is_empty() || iid.is_empty() || token.is_empty() || key.is_empty() {
        return None;
    }
    Some((ig, iid, token, key))
}

/// 提取 `prefix` 与 `suffix` 之间的第一段内容。
fn extract_between(html: &str, prefix: &str, suffix: &str) -> Option<String> {
    let start = html.find(prefix)? + prefix.len();
    let rest = &html[start..];
    let end = rest.find(suffix)?;
    Some(rest[..end].to_string())
}

/// 读取业务错误响应里的 `statusCode`（成功响应为数组，无此字段）。
pub fn peek_status_code(body: &str) -> Option<i64> {
    let value = serde_json::from_str::<Value>(body.trim()).ok()?;
    value.get("statusCode")?.as_i64()
}

/// 解析 Bing 中国翻译响应：
/// `[{"detectedLanguage":{"language":"en"},"translations":[{"text":"...","to":"zh-Hans"}]}]`。
///
/// - 业务错误为对象 `{"statusCode":205/400/429,...}`，映射为友好中文错误；
/// - 取 `translations[].text` 顺序拼接；检测语种归一化（`zh-Hans → zh-CN`、`zh-Hant → zh-TW`）；
/// - 译文为空白 → 错误。
pub fn parse_bingcn_response(body: &str) -> AppResult<ProviderTranslation> {
    let root = http::parse_json_body(SERVICE_NAME, body)?;

    if let Some(code) = root.get("statusCode").and_then(Value::as_i64) {
        let message = root
            .get("errorMessage")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let suffix = if message.is_empty() {
            String::new()
        } else {
            format!("：{}", http::truncate(message, 120))
        };
        return Err(AppError::Translate(match code {
            205 => format!("{SERVICE_NAME}令牌校验失败（statusCode 205），请稍后重试"),
            400 => format!("{SERVICE_NAME}请求被拒绝（statusCode 400，文本可能过长）"),
            429 => format!("{SERVICE_NAME}请求过于频繁（statusCode 429），请稍后重试"),
            _ => format!("{SERVICE_NAME}返回错误（statusCode {code}）{suffix}"),
        }));
    }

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

/// 是否为适合断句的标点（CJK 与 ASCII 常见句读）。
fn is_break_punct(ch: char) -> bool {
    matches!(
        ch,
        '.' | ','
            | ';'
            | ':'
            | '!'
            | '?'
            | '。'
            | '，'
            | '、'
            | '；'
            | '：'
            | '？'
            | '！'
            | '…'
            | '—'
            | '）'
            | '》'
            | '」'
            | '』'
            | '"'
            | '\''
    )
}

/// 按 UTF-16 码元上限把文本分块（纯函数，便于单测）。
///
/// - 每块 UTF-16 长度 ≤ `max_utf16`，绝不拆开代理对（emoji 等）；
/// - 优先在空白/标点处断开，避免把英文单词拦腰截断；
/// - 分块无损：`chunks.concat() == text`。
pub fn chunk_text(text: &str, max_utf16: usize) -> Vec<String> {
    if text.is_empty() || max_utf16 == 0 {
        return Vec::new();
    }
    let mut chunks = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        let mut end_byte = 0usize;
        let mut utf16_len = 0usize;
        let mut last_break: Option<usize> = None;
        for (byte_index, ch) in rest.char_indices() {
            let ch_utf16 = ch.len_utf16();
            if utf16_len + ch_utf16 > max_utf16 {
                break;
            }
            utf16_len += ch_utf16;
            end_byte = byte_index + ch.len_utf8();
            if ch.is_whitespace() || is_break_punct(ch) {
                last_break = Some(end_byte);
            }
        }
        // 单个字符就超过上限（理论上 max>=2 不会发生）：至少取一个字符，保证前进。
        if end_byte == 0 {
            end_byte = rest
                .chars()
                .next()
                .map(char::len_utf8)
                .unwrap_or(rest.len());
        } else if let Some(break_byte) = last_break {
            // 仅当断点不会让分块过小（< 半块）时才优先断句，否则硬切以接近上限。
            if break_byte < end_byte && break_byte * 2 >= max_utf16 {
                end_byte = break_byte;
            }
        }
        chunks.push(rest[..end_byte].to_string());
        rest = &rest[end_byte..];
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_PAGE: &str = r#"<html><script>var _G={IG:"8531EDA911D84CC3940DCC17FF0A3452"};</script>
        <div id="b_translator" data-iid="translator.5025"></div>
        <script>var params_AbusePreventionHelper = [1797677116862,"OCYD_qifFdvNWGypeJCW6MY_li0AGYOd",3600000];</script></html>"#;

    #[test]
    fn extract_page_params_reads_ig_iid_token_key() {
        let (ig, iid, token, key) = extract_page_params(SAMPLE_PAGE).expect("应提取成功");
        assert_eq!(ig, "8531EDA911D84CC3940DCC17FF0A3452");
        assert_eq!(iid, "translator.5025");
        assert_eq!(token, "OCYD_qifFdvNWGypeJCW6MY_li0AGYOd");
        assert_eq!(key, "1797677116862");
    }

    #[test]
    fn extract_page_params_returns_none_when_missing() {
        assert!(extract_page_params("<html>no params</html>").is_none());
        // 缺 abuse 数组。
        let partial = r#"IG:"ABC" data-iid="translator.5025""#;
        assert!(extract_page_params(partial).is_none());
        // 空 token。
        let empty_token =
            r#"IG:"ABC" data-iid="translator.5025" params_AbusePreventionHelper=[123,"",3600000]"#;
        assert!(extract_page_params(empty_token).is_none());
    }

    #[test]
    fn build_translate_url_format() {
        let url = build_translate_url("ABC123", "translator.5025", 7);
        assert_eq!(
            url,
            "https://www.bing.com/ttranslatev3?isVertical=1&IG=ABC123&IID=translator.5025.7"
        );
    }

    #[test]
    fn peek_status_code_reads_error_object_only() {
        assert_eq!(
            peek_status_code(r#"{"statusCode":205,"errorMessage":""}"#),
            Some(205)
        );
        assert_eq!(peek_status_code(r#"{"statusCode":400}"#), Some(400));
        assert_eq!(peek_status_code(r#"[{"translations":[]}]"#), None);
        assert_eq!(peek_status_code("not json"), None);
    }

    #[test]
    fn parse_normal_response_with_detected_language() {
        let body = r#"[{"translations":[{"text":"那只敏捷的棕色狐狸跳过懒狗。","to":"zh-Hans"}],"usedLLM":true,"detectedLanguage":{"language":"en"}}]"#;
        let result = parse_bingcn_response(body).expect("正常响应应解析成功");
        assert_eq!(result.translated, "那只敏捷的棕色狐狸跳过懒狗。");
        assert_eq!(result.detected_lang, "en");
    }

    #[test]
    fn parse_normalizes_zh_hans_and_zh_hant_detected() {
        let hans = r#"[{"translations":[{"text":"Hello","to":"en"}],"detectedLanguage":{"language":"zh-Hans"}}]"#;
        assert_eq!(parse_bingcn_response(hans).unwrap().detected_lang, "zh-CN");
        let hant = r#"[{"translations":[{"text":"Hello","to":"en"}],"detectedLanguage":{"language":"zh-Hant"}}]"#;
        assert_eq!(parse_bingcn_response(hant).unwrap().detected_lang, "zh-TW");
    }

    #[test]
    fn parse_defaults_detected_to_auto_when_missing() {
        let body = r#"[{"translations":[{"text":"你好","to":"zh-Hans"}]}]"#;
        assert_eq!(parse_bingcn_response(body).unwrap().detected_lang, "auto");
    }

    #[test]
    fn parse_concatenates_multiple_translations() {
        let body = r#"[{"detectedLanguage":{"language":"en"},"translations":[{"text":"你好","to":"zh-Hans"},{"text":"世界","to":"zh-Hans"}]}]"#;
        assert_eq!(parse_bingcn_response(body).unwrap().translated, "你好世界");
    }

    #[test]
    fn parse_status_code_errors_are_friendly() {
        let err205 = parse_bingcn_response(r#"{"statusCode":205,"errorMessage":""}"#).unwrap_err();
        assert!(err205.to_string().contains("205"), "{err205}");
        let err400 = parse_bingcn_response(r#"{"statusCode":400,"errorMessage":""}"#).unwrap_err();
        assert!(err400.to_string().contains("400"), "{err400}");
        let err429 = parse_bingcn_response(r#"{"statusCode":429}"#).unwrap_err();
        assert!(err429.to_string().contains("429"), "{err429}");
        let other =
            parse_bingcn_response(r#"{"statusCode":500,"errorMessage":"boom"}"#).unwrap_err();
        assert!(other.to_string().contains("500"), "{other}");
        assert!(other.to_string().contains("boom"), "{other}");
    }

    #[test]
    fn parse_rejects_empty_and_malformed() {
        assert!(parse_bingcn_response(r#"[{"translations":[]}]"#).is_err());
        assert!(parse_bingcn_response(r#"[{"translations":[{"text":"  "}]}]"#).is_err());
        assert!(parse_bingcn_response("[]").is_err());
        assert!(parse_bingcn_response("not json").is_err());
        assert!(parse_bingcn_response("<html>Sorry</html>").is_err());
        assert!(parse_bingcn_response("").is_err());
    }

    #[test]
    fn chunk_text_short_and_empty() {
        assert!(chunk_text("", 1000).is_empty());
        assert_eq!(chunk_text("hello world", 1000), vec!["hello world"]);
        // 恰好 1000 ASCII 单块。
        let exact = "a".repeat(1000);
        assert_eq!(chunk_text(&exact, 1000), vec![exact.clone()]);
    }

    #[test]
    fn chunk_text_splits_over_limit_and_is_lossless() {
        let text = "a".repeat(2500);
        let chunks = chunk_text(&text, 1000);
        assert!(chunks.len() >= 3);
        for chunk in &chunks {
            assert!(chunk.encode_utf16().count() <= 1000, "分块超限");
        }
        assert_eq!(chunks.concat(), text, "分块必须无损");
    }

    #[test]
    fn chunk_text_prefers_word_boundary() {
        // 每 5 个字母一个空格，上限 20：应在空格处断开而非词中。
        let text = "aaaaa bbbbb ccccc ddddd eeeee";
        let chunks = chunk_text(text, 20);
        assert!(chunks.len() >= 2);
        for chunk in &chunks {
            assert!(chunk.encode_utf16().count() <= 20);
        }
        assert_eq!(chunks.concat(), text);
        // 首块应在某个空格后结束（不以半个单词结尾）。
        assert!(
            chunks[0].ends_with(' '),
            "首块应在词边界断开：{:?}",
            chunks[0]
        );
    }

    #[test]
    fn chunk_text_does_not_split_surrogate_pairs() {
        // 600 个 emoji = 1200 UTF-16 码元，需分块且不拆代理对。
        let text = "😀".repeat(600);
        let chunks = chunk_text(&text, 1000);
        assert!(chunks.len() >= 2);
        for chunk in &chunks {
            assert!(chunk.encode_utf16().count() <= 1000);
            // 每块都是合法 UTF-8（String 保证），且 emoji 数量完整。
            assert_eq!(chunk.chars().count(), chunk.encode_utf16().count() / 2);
        }
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn chunk_text_cjk_punctuation_boundary() {
        let text = "今天天气很好。我们一起去公园散步吧。明天还要上班呢。";
        let chunks = chunk_text(text, 16);
        for chunk in &chunks {
            assert!(chunk.encode_utf16().count() <= 16);
        }
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn bingcn_target_lang_maps_chinese_variants() {
        assert_eq!(bing_target_lang("zh-CN"), "zh-Hans");
        assert_eq!(bing_target_lang("zh-TW"), "zh-Hant");
        assert_eq!(bing_target_lang("en"), "en");
        assert_eq!(bing_target_lang("ja"), "ja");
    }
}
