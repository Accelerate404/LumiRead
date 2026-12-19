//! Tauri v2 自定义协议 `epub`：安全、高速地向 WebView 提供 EPUB 内部资源。
//!
//! URL 约定（由 [`asset_url`] 统一生成，前端 `src/utils/epubUrl.ts` 保持一致）：
//! - Windows：`http://epub.localhost/<bookId>/<zip 内路径>`
//! - macOS / Linux：`epub://localhost/<bookId>/<zip 内路径>`
//!
//! 路径保留 `/` 分隔，只对每一段做百分号编码，因此章节 XHTML 内的相对资源
//! （`../styles/main.css`、`images/pic.png`、内嵌字体）可以由 WebView 正常解析。

use std::fs::File;
use std::path::Path;

use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Manager, Runtime};
use zip::ZipArchive;

use crate::epub::path::parse_request_path;
use crate::epub::read_zip_file;
use crate::error::{AppError, AppResult};
use crate::AppState;

/// 自定义协议名，注册在 [`crate::run`] 中。
pub const EPUB_SCHEME: &str = "epub";

/// 各平台下自定义协议 URL 的前缀（不含末尾 `/`）。
///
/// - Windows（WebView2）：`http://epub.localhost`
/// - macOS / Linux：`epub://localhost`
pub fn protocol_base() -> &'static str {
    if cfg!(target_os = "windows") {
        "http://epub.localhost"
    } else {
        "epub://localhost"
    }
}

/// 生成可交给 WebView 直接加载/`fetch` 的 EPUB 资源 URL。
///
/// 每一段路径单独做百分号编码，保留 `/` 分层，使章节内相对链接可以自然解析。
pub fn asset_url(book_id: &str, rel_path: &str) -> String {
    let encoded_path = rel_path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(urlencoding::encode)
        .collect::<Vec<_>>()
        .join("/");
    format!(
        "{}/{}/{}",
        protocol_base(),
        urlencoding::encode(book_id),
        encoded_path
    )
}

/// 根据 ZIP 内资源路径的扩展名返回 MIME Type。
pub fn mime_type_for(path: &str) -> &'static str {
    let extension = match path.rsplit_once('.') {
        Some((_, ext)) => ext.to_ascii_lowercase(),
        None => return "application/octet-stream",
    };
    match extension.as_str() {
        "xhtml" | "xht" => "application/xhtml+xml; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" | "jpe" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "eot" => "application/vnd.ms-fontobject",
        "xml" => "application/xml; charset=utf-8",
        "ncx" => "application/x-dtbncx+xml; charset=utf-8",
        "opf" => "application/oebps-package+xml; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "smil" => "application/smil+xml",
        _ => "application/octet-stream",
    }
}

fn respond(status: StatusCode, content_type: &str, body: Vec<u8>) -> Response<Vec<u8>> {
    let length = body.len();
    Response::builder()
        .status(status)
        // EPUB 资源可能被前端 `fetch()` 读取，统一放开 CORS，避免跨源（tauri:// → epub://）被拦。
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, HEAD, OPTIONS")
        .header(header::ACCESS_CONTROL_ALLOW_HEADERS, "*")
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CONTENT_LENGTH, length.to_string())
        .header(header::CACHE_CONTROL, "no-cache")
        .body(body)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn text_response(status: StatusCode, message: &str) -> Response<Vec<u8>> {
    respond(
        status,
        "text/plain; charset=utf-8",
        message.as_bytes().to_vec(),
    )
}

fn read_resource(book_path: &Path, zip_path: &str) -> AppResult<Vec<u8>> {
    let file =
        File::open(book_path).map_err(|err| AppError::Io(format!("无法打开 EPUB 文件：{err}")))?;
    let mut archive =
        ZipArchive::new(file).map_err(|err| AppError::Epub(format!("EPUB 压缩包损坏：{err}")))?;
    read_zip_file(&mut archive, zip_path)
}

/// 处理一次 `epub://` 资源请求：解析 bookId 与 ZIP 路径 → 从书目数据库找到文件 →
/// 按需读取单个 ZIP 条目 → 带正确 MIME 与 CORS 头返回。
///
/// 任何路径穿越、外部 URL、非法的 bookId 都会在 [`parse_request_path`] 被拒绝（400）；
/// 书籍不存在或资源不存在返回 404；其余异常返回 500。
pub fn handle_request<R: Runtime>(
    app: &AppHandle<R>,
    request: Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let method = request.method().as_str();
    if method == "OPTIONS" {
        return respond(
            StatusCode::NO_CONTENT,
            "text/plain; charset=utf-8",
            Vec::new(),
        );
    }
    if method != "GET" && method != "HEAD" {
        return text_response(StatusCode::METHOD_NOT_ALLOWED, "仅支持 GET / HEAD 请求");
    }

    let Some((book_id, zip_path)) = parse_request_path(request.uri().path()) else {
        return text_response(StatusCode::BAD_REQUEST, "无效的 EPUB 资源路径");
    };

    let file_path = {
        let state = app.state::<AppState>();
        match state.db.get_book(&book_id) {
            Ok(Some(book)) => book.file_path,
            Ok(None) => return text_response(StatusCode::NOT_FOUND, "书籍不存在"),
            Err(err) => return text_response(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
        }
    };

    let mime = mime_type_for(&zip_path);
    match read_resource(Path::new(&file_path), &zip_path) {
        Ok(bytes) => respond(StatusCode::OK, mime, bytes),
        Err(AppError::NotFound(_)) => text_response(StatusCode::NOT_FOUND, "EPUB 资源不存在"),
        Err(err) => text_response(StatusCode::INTERNAL_SERVER_ERROR, &err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_base_matches_platform_convention() {
        if cfg!(target_os = "windows") {
            assert_eq!(protocol_base(), "http://epub.localhost");
        } else {
            assert_eq!(protocol_base(), "epub://localhost");
        }
    }

    #[test]
    fn asset_url_encodes_segments_but_keeps_slashes() {
        let url = asset_url("book-1", "OEBPS/text/Chapter 1.xhtml");
        assert_eq!(
            url,
            format!("{}/book-1/OEBPS/text/Chapter%201.xhtml", protocol_base())
        );
        let url = asset_url("book-1", "OEBPS/images/a#b?c.png");
        assert_eq!(
            url,
            format!("{}/book-1/OEBPS/images/a%23b%3Fc.png", protocol_base())
        );
        let url = asset_url("book-1", "OEBPS/章.xhtml");
        assert_eq!(
            url,
            format!("{}/book-1/OEBPS/%E7%AB%A0.xhtml", protocol_base())
        );
    }

    #[test]
    fn mime_types_cover_common_epub_resources() {
        assert_eq!(
            mime_type_for("a/b.xhtml"),
            "application/xhtml+xml; charset=utf-8"
        );
        assert_eq!(mime_type_for("a/b.HTML"), "text/html; charset=utf-8");
        assert_eq!(mime_type_for("a/b.css"), "text/css; charset=utf-8");
        assert_eq!(mime_type_for("a/b.svg"), "image/svg+xml");
        assert_eq!(mime_type_for("a/b.jpg"), "image/jpeg");
        assert_eq!(mime_type_for("a/b.JPEG"), "image/jpeg");
        assert_eq!(mime_type_for("a/b.png"), "image/png");
        assert_eq!(mime_type_for("a/b.woff2"), "font/woff2");
        assert_eq!(mime_type_for("a/b.ttf"), "font/ttf");
        assert_eq!(mime_type_for("a/b.otf"), "font/otf");
        assert_eq!(
            mime_type_for("a/b.ncx"),
            "application/x-dtbncx+xml; charset=utf-8"
        );
        assert_eq!(mime_type_for("a/b.js"), "text/javascript; charset=utf-8");
        assert_eq!(mime_type_for("a/unknown.xyz"), "application/octet-stream");
        assert_eq!(mime_type_for("a/README"), "application/octet-stream");
    }
}
