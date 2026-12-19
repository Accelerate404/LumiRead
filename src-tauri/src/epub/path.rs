//! EPUB 内部路径的解析、规范化与安全校验。
//!
//! 所有来自 EPUB 内容的路径（OPF 中的 href、NCX/nav 中的链接、章节内的相对资源）
//! 都必须经过这里的函数，确保不会逃逸出 ZIP 根目录或指向宿主文件系统。

fn decode_percent(input: &str) -> String {
    urlencoding::decode(input)
        .map(|decoded| decoded.into_owned())
        .unwrap_or_else(|_| input.to_string())
}

fn is_unsafe_segment(segment: &str) -> bool {
    segment.is_empty()
        || segment == "."
        || segment == ".."
        || segment.contains(':')
        || segment.contains('\\')
        || segment.chars().any(char::is_control)
}

/// 把一个已经做过百分号解码的相对路径规范化为 ZIP 内路径（`/` 分隔，无前导 `/`）。
///
/// - 允许中间出现 `.` 与 `..`，但 `..` 越过根目录时返回 `None`（路径穿越防护）；
/// - 以 `/` 开头（绝对路径）、包含盘符（`:`）、反斜杠或控制字符时返回 `None`。
pub fn normalize_path(path: &str) -> Option<String> {
    let unified = path.replace('\\', "/");
    if unified.starts_with('/') {
        return None;
    }
    let mut segments: Vec<&str> = Vec::new();
    for part in unified.split('/') {
        match part {
            "" | "." => continue,
            ".." => {
                segments.pop()?;
            }
            other => {
                if is_unsafe_segment(other) {
                    return None;
                }
                segments.push(other);
            }
        }
    }
    if segments.is_empty() {
        None
    } else {
        Some(segments.join("/"))
    }
}

/// 拆分链接为 `(路径部分, fragment)`：忽略 `?query`，fragment 做百分号解码。
pub fn split_href(href: &str) -> (&str, Option<String>) {
    let (path_with_query, fragment) = match href.split_once('#') {
        Some((path, fragment)) if !fragment.is_empty() => (path, Some(decode_percent(fragment))),
        Some((path, _)) => (path, None),
        None => (href, None),
    };
    let path = match path_with_query.split_once('?') {
        Some((path, _)) => path,
        None => path_with_query,
    };
    (path, fragment)
}

/// 引用路径相对所在文档目录的父目录。根目录下的文档返回 `""`。
pub fn parent_dir(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some((dir, _)) => dir,
        None => "",
    }
}

/// 把 `href`（章节、图片、目录链接等引用）解析为相对 EPUB 根目录的规范 ZIP 路径。
///
/// `base_dir` 为引用所在文档的目录（例如 `OEBPS/text`；根目录传 `""`）。
/// 支持相对路径 `../`、`.`，也接受以 `/` 开头的 ZIP 根相对路径；
/// 任何越界、绝对 URL（含 `:` 协议头）、盘符都会返回 `None`。
pub fn resolve_href(base_dir: &str, href: &str) -> Option<String> {
    let (path_part, _fragment) = split_href(href);
    let unified = decode_percent(path_part).replace('\\', "/");

    let mut segments: Vec<&str> = Vec::new();
    if !unified.starts_with('/') {
        for part in base_dir.split('/') {
            match part {
                "" | "." => continue,
                other if is_unsafe_segment(other) => return None,
                other => segments.push(other),
            }
        }
    }
    for part in unified.split('/') {
        match part {
            "" | "." => continue,
            ".." => {
                segments.pop()?;
            }
            other => {
                if is_unsafe_segment(other) {
                    return None;
                }
                segments.push(other);
            }
        }
    }
    if segments.is_empty() {
        None
    } else {
        Some(segments.join("/"))
    }
}

fn is_safe_book_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// 从自定义协议 URL 的路径部分解析出 `(book_id, ZIP 内资源路径)`。
///
/// 输入形如 `/b1/OEBPS/text/ch1.xhtml`（可带或不带前导 `/`）。
/// 在解码后做路径穿越校验：`..`、`%2e%2e`、绝对路径、盘符、控制字符均会被拒绝。
pub fn parse_request_path(raw_path: &str) -> Option<(String, String)> {
    let trimmed = raw_path.trim_start_matches('/');
    let mut parts = trimmed.splitn(2, '/');
    let book_id = parts.next()?;
    if !is_safe_book_id(book_id) {
        return None;
    }
    let rest = parts.next()?;
    if rest.is_empty() {
        return None;
    }
    let decoded = decode_percent(rest);
    let path = normalize_path(&decoded)?;
    Some((book_id.to_string(), path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_relative_hrefs_against_base_dir() {
        assert_eq!(
            resolve_href("OEBPS/text", "chapter1.xhtml").as_deref(),
            Some("OEBPS/text/chapter1.xhtml")
        );
        assert_eq!(
            resolve_href("OEBPS/text", "../images/cover.jpg").as_deref(),
            Some("OEBPS/images/cover.jpg")
        );
        assert_eq!(
            resolve_href("OEBPS", "./styles/main.css").as_deref(),
            Some("OEBPS/styles/main.css")
        );
        assert_eq!(
            resolve_href("", "content.opf").as_deref(),
            Some("content.opf")
        );
        assert_eq!(
            resolve_href("OEBPS/text", "/OEBPS/images/pic.png").as_deref(),
            Some("OEBPS/images/pic.png")
        );
    }

    #[test]
    fn resolves_percent_encoded_and_special_names() {
        assert_eq!(
            resolve_href("OEBPS/text", "chapter%201.xhtml").as_deref(),
            Some("OEBPS/text/chapter 1.xhtml")
        );
        assert_eq!(
            resolve_href("OEBPS", "Chapter%20One/%E7%AB%A0.xhtml").as_deref(),
            Some("OEBPS/Chapter One/章.xhtml")
        );
    }

    #[test]
    fn strips_fragment_and_query() {
        assert_eq!(
            resolve_href("OEBPS/text", "ch1.xhtml#section-2").as_deref(),
            Some("OEBPS/text/ch1.xhtml")
        );
        assert_eq!(
            resolve_href("OEBPS/text", "ch1.xhtml?foo=bar#x").as_deref(),
            Some("OEBPS/text/ch1.xhtml")
        );
        let (path, fragment) = split_href("ch1.xhtml#part%20one");
        assert_eq!(path, "ch1.xhtml");
        assert_eq!(fragment.as_deref(), Some("part one"));
    }

    #[test]
    fn rejects_traversal_and_absolute_paths() {
        // `..` 只能在 ZIP 内部回退，不能越过 ZIP 根目录。
        assert_eq!(
            resolve_href("OEBPS/text", "../../etc/passwd").as_deref(),
            Some("etc/passwd")
        );
        assert_eq!(resolve_href("", "../etc/passwd"), None);
        assert_eq!(resolve_href("OEBPS", "../../../secret"), None);
        assert_eq!(resolve_href("OEBPS/text", "../../../secret"), None);
        assert_eq!(resolve_href("OEBPS", "%2e%2e/%2e%2e/secret"), None);
        assert_eq!(resolve_href("OEBPS", "..\\..\\secret"), None);
        assert_eq!(normalize_path("C:/Windows/win.ini"), None);
        assert_eq!(normalize_path("//host/share"), None);
        assert_eq!(normalize_path("OEBPS/../../secret"), None);
        assert_eq!(normalize_path(""), None);
        assert_eq!(normalize_path("."), None);
    }

    #[test]
    fn rejects_external_urls() {
        assert_eq!(resolve_href("OEBPS/text", "http://example.com/a.png"), None);
        assert_eq!(
            resolve_href("OEBPS/text", "https://example.com/a.png"),
            None
        );
        assert_eq!(
            resolve_href("OEBPS/text", "data:image/png;base64,AAAA"),
            None
        );
    }

    #[test]
    fn parses_request_path_and_rejects_traversal() {
        assert_eq!(
            parse_request_path("/b1/OEBPS/text/ch1.xhtml"),
            Some(("b1".to_string(), "OEBPS/text/ch1.xhtml".to_string()))
        );
        assert_eq!(
            parse_request_path("/b1/OEBPS/text/Chapter%201.xhtml"),
            Some(("b1".to_string(), "OEBPS/text/Chapter 1.xhtml".to_string()))
        );
        assert_eq!(parse_request_path("/b1/../../secret"), None);
        assert_eq!(parse_request_path("/b1/%2e%2e/%2e%2e/secret"), None);
        assert_eq!(parse_request_path("/b1//etc/passwd"), None);
        assert_eq!(parse_request_path("/b1/C:/Windows/win.ini"), None);
        assert_eq!(parse_request_path("/b1"), None);
        assert_eq!(parse_request_path("/b1/"), None);
        assert_eq!(parse_request_path("/../b1/file"), None);
        assert_eq!(parse_request_path("/bad%2fid/file"), None);
        assert_eq!(parse_request_path("/"), None);
    }

    #[test]
    fn parent_dir_works_for_root_and_nested_paths() {
        assert_eq!(parent_dir("OEBPS/text/ch1.xhtml"), "OEBPS/text");
        assert_eq!(parent_dir("content.opf"), "");
        assert_eq!(parent_dir("a/b/c/d.xhtml"), "a/b/c");
    }
}
