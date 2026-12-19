//! 翻译层公共 HTTP 工具：统一 User-Agent、超时与友好的中文错误映射。
//!
//! 所有免费翻译端点都在 Rust 后端发起请求（绕过 WebView 的 CORS 限制），
//! 网络调用与响应解析彼此分离，便于在单元测试中用内联 JSON 覆盖解析逻辑。

use std::time::Duration;

use reqwest::Client;

use crate::error::{AppError, AppResult};

/// 浏览器风格的 User-Agent：部分免费端点会拒绝默认的 `reqwest` UA。
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36 LumiRead/0.1";

/// 单次网络请求的超时秒数。
pub const REQUEST_TIMEOUT_SECS: u64 = 5;

/// 错误提示里保留的响应体最大字符数（避免超长 HTML 撑爆错误消息）。
const ERROR_EXCERPT_CHARS: usize = 80;

/// 构造翻译层共用的 HTTP 客户端：浏览器 UA + 5 秒超时（连接池由 reqwest 复用）。
pub fn build_client() -> AppResult<Client> {
    Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .build()
        .map_err(|err| AppError::Translate(format!("初始化翻译 HTTP 客户端失败：{err}")))
}

/// 请求级超时（在客户端全局超时之外再保险一层）。
pub fn request_timeout() -> Duration {
    Duration::from_secs(REQUEST_TIMEOUT_SECS)
}

/// 将 reqwest 传输层错误映射为友好的中文提示（超时 / 无法连接单独说明）。
pub fn map_request_error(service: &str, err: reqwest::Error) -> AppError {
    if err.is_timeout() {
        AppError::Translate(format!(
            "{service}请求超时（超过 {REQUEST_TIMEOUT_SECS} 秒），请稍后重试"
        ))
    } else if err.is_connect() {
        AppError::Translate(format!("{service}无法连接，请检查网络连接或代理设置"))
    } else {
        AppError::Translate(format!("{service}请求失败：{err}"))
    }
}

/// 按 HTTP 状态码生成友好错误：429 触发限流提示，401/403 提示拒绝访问，其余附状态码。
pub fn map_status_error(service: &str, status: u16, body: &str) -> AppError {
    match status {
        429 => AppError::Translate(format!("{service}请求过于频繁（HTTP 429），请稍后重试")),
        401 | 403 => AppError::Translate(format!(
            "{service}拒绝访问（HTTP {status}），可能被限流或当前网络不可用"
        )),
        404 => AppError::Translate(format!("{service}暂不可用（HTTP 404）")),
        500..=599 => AppError::Translate(format!("{service}服务端暂时不可用（HTTP {status}）")),
        _ => {
            let excerpt = truncate(body.trim(), ERROR_EXCERPT_CHARS);
            if excerpt.is_empty() {
                AppError::Translate(format!("{service}请求失败（HTTP {status}）"))
            } else {
                AppError::Translate(format!("{service}请求失败（HTTP {status}）：{excerpt}"))
            }
        }
    }
}

/// 按字符数截断文本并追加省略号，用于错误提示。
pub fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

/// 解析 JSON 响应体；非 JSON（例如被限流返回的 HTML「Sorry」页）给出明确错误。
pub fn parse_json_body(service: &str, body: &str) -> AppResult<serde_json::Value> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Err(AppError::Translate(format!("{service}返回了空响应")));
    }
    serde_json::from_str::<serde_json::Value>(trimmed).map_err(|_| {
        if trimmed.starts_with('<') {
            AppError::Translate(format!(
                "{service}返回了网页而非 JSON（接口可能被限流或当前网络不可用）"
            ))
        } else {
            AppError::Translate(format!("{service}返回了无法解析的响应（应返回 JSON）"))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_client_succeeds_with_expected_timeout() {
        let client = build_client().expect("应能构造 HTTP 客户端");
        // 客户端内部超时无法直接读取，这里只验证构造成功与常量一致。
        assert_eq!(REQUEST_TIMEOUT_SECS, 5);
        drop(client);
    }

    #[test]
    fn map_status_error_mentions_rate_limit_and_forbidden() {
        let limited = map_status_error("Google 翻译", 429, "").to_string();
        assert!(limited.contains("429"), "限流提示应带状态码：{limited}");
        assert!(
            limited.contains("稍后重试"),
            "限流提示应给出建议：{limited}"
        );

        let forbidden = map_status_error("Bing 翻译", 403, "").to_string();
        assert!(
            forbidden.contains("拒绝访问"),
            "403 应提示拒绝访问：{forbidden}"
        );

        let not_found = map_status_error("Bing 令牌接口", 404, "").to_string();
        assert!(
            not_found.contains("暂不可用"),
            "404 应提示暂不可用：{not_found}"
        );
    }

    #[test]
    fn map_status_error_truncates_long_body() {
        let body = "x".repeat(500);
        let message = map_status_error("Test 服务", 400, &body).to_string();
        assert!(message.contains("HTTP 400"));
        // 截断后不应把 500 个字符全部带入错误消息。
        assert!(
            message.chars().count() < 120,
            "错误消息过长：{}",
            message.chars().count()
        );
    }

    #[test]
    fn parse_json_body_rejects_html_and_empty() {
        let html = parse_json_body("Google 翻译", "<html><body>Sorry...</body></html>")
            .expect_err("HTML 不应解析成功");
        assert!(
            html.to_string().contains("网页而非 JSON"),
            "错误提示不够明确：{html}"
        );

        let empty = parse_json_body("MyMemory 翻译", "   ").expect_err("空响应应报错");
        assert!(empty.to_string().contains("空响应"));
    }

    #[test]
    fn parse_json_body_accepts_json() {
        let value = parse_json_body("词典", r#"{"ok":true}"#).expect("合法 JSON 应解析成功");
        assert_eq!(value["ok"], true);
    }

    #[test]
    fn truncate_respects_char_boundaries() {
        assert_eq!(truncate("你好世界", 2), "你好…");
        assert_eq!(truncate("abc", 10), "abc");
    }
}
