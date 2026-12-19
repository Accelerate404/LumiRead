//! 目录解析：同时兼容 EPUB 3 `nav.xhtml` 与 EPUB 2 `toc.ncx`。

use quick_xml::events::Event;
use quick_xml::reader::Reader;
use serde::{Deserialize, Serialize};

use crate::epub::path::{parent_dir, resolve_href, split_href};
use crate::epub::xml::{
    attr_value, attr_value_contains, collapse_whitespace, read_element_text, xml_err,
};
use crate::error::AppResult;

/// 目录条目。`href` 为相对 EPUB 根目录的规范 ZIP 路径，不含 fragment。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TocEntry {
    pub id: String,
    pub title: String,
    pub href: String,
    /// 目录链接的锚点（`#` 之后部分，百分号解码后）。
    pub fragment: Option<String>,
    /// 嵌套层级，0 为顶层。
    pub depth: usize,
    /// 对应线性 spine 中的章节序号；无法对应时为 None。
    pub chapter_index: Option<usize>,
}

fn make_title(raw: &str, fallback_index: usize) -> String {
    let title = collapse_whitespace(raw);
    if title.is_empty() {
        format!("章节 {}", fallback_index + 1)
    } else {
        title
    }
}

/// 解析 EPUB 3 的 `nav.xhtml`，返回目录条目（按文档顺序）。
///
/// 优先选择 `<nav epub:type="toc">`；若没有带 `toc` 标记的 nav，则回退到第一个非空 nav。
/// 嵌套的 `<ol>` 层级映射为 `depth`。
pub fn parse_nav(xml: &str, nav_path: &str) -> AppResult<Vec<TocEntry>> {
    let nav_dir = parent_dir(nav_path);
    let mut reader = Reader::from_str(xml);

    // 每进入一个 <nav> 收集一组条目：is_toc 标记是否为目录 nav。
    let mut navs: Vec<(bool, Vec<TocEntry>)> = Vec::new();
    let mut current: Option<(bool, Vec<TocEntry>)> = None;
    let mut ol_depth = 0usize;

    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                let name = element.local_name().as_ref().to_string();
                match name.as_str() {
                    "nav" => {
                        if current.is_none() {
                            let is_toc = attr_value_contains(&element, "type", "toc")?;
                            current = Some((is_toc, Vec::new()));
                            ol_depth = 0;
                        }
                    }
                    "ol" => {
                        if current.is_some() {
                            ol_depth += 1;
                        }
                    }
                    "a" => {
                        if let Some((_, entries)) = current.as_mut() {
                            if let Some(href) = attr_value(&element, "href")? {
                                let title =
                                    collapse_whitespace(&read_element_text(&mut reader, "a")?);
                                let index = entries.len();
                                push_anchor_entry(entries, nav_dir, &href, &title, ol_depth, index);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(element)) => {
                if element.local_name().as_ref() == "a" {
                    if let Some((_, entries)) = current.as_mut() {
                        if let Some(href) = attr_value(&element, "href")? {
                            let index = entries.len();
                            push_anchor_entry(entries, nav_dir, &href, "", ol_depth, index);
                        }
                    }
                }
            }
            Ok(Event::End(element)) => match element.local_name().as_ref() {
                "ol" => {
                    if current.is_some() && ol_depth > 0 {
                        ol_depth -= 1;
                    }
                }
                "nav" => {
                    if let Some(nav) = current.take() {
                        navs.push(nav);
                        ol_depth = 0;
                    }
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(xml_err(err)),
        }
    }

    // 优先返回带 toc 标记的非空 nav；否则回退到第一个非空 nav。
    let mut chosen: Option<Vec<TocEntry>> = None;
    for (is_toc, entries) in navs {
        if entries.is_empty() {
            continue;
        }
        if is_toc {
            return Ok(entries);
        }
        if chosen.is_none() {
            chosen = Some(entries);
        }
    }
    Ok(chosen.unwrap_or_default())
}

fn push_anchor_entry(
    entries: &mut Vec<TocEntry>,
    nav_dir: &str,
    href: &str,
    title: &str,
    ol_depth: usize,
    index: usize,
) {
    let (path_part, fragment) = split_href(href);
    // 纯锚点链接（如 #top）无法对应到独立章节，跳过。
    if path_part.trim().is_empty() {
        return;
    }
    let Some(resolved) = resolve_href(nav_dir, href) else {
        return;
    };
    entries.push(TocEntry {
        id: format!("nav-{}", index),
        title: make_title(title, index),
        href: resolved,
        fragment,
        depth: ol_depth.saturating_sub(1),
        chapter_index: None,
    });
}

struct NcxNode {
    id: Option<String>,
    title: String,
    depth: usize,
}

/// 解析 EPUB 2 的 `toc.ncx`，按文档顺序展平 `navPoint` 树。
pub fn parse_ncx(xml: &str, ncx_path: &str) -> AppResult<Vec<TocEntry>> {
    let base_dir = parent_dir(ncx_path);
    let mut reader = Reader::from_str(xml);

    let mut entries: Vec<TocEntry> = Vec::new();
    let mut stack: Vec<NcxNode> = Vec::new();
    let mut in_label = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                let name = element.local_name().as_ref().to_string();
                match name.as_str() {
                    "navPoint" => {
                        let id = attr_value(&element, "id")?;
                        let depth = stack.len();
                        stack.push(NcxNode {
                            id,
                            title: String::new(),
                            depth,
                        });
                    }
                    "navLabel" => in_label = true,
                    "text" if in_label => {
                        let text = collapse_whitespace(&read_element_text(&mut reader, "text")?);
                        if let Some(node) = stack.last_mut() {
                            if node.title.is_empty() {
                                node.title = text;
                            } else if !text.is_empty() {
                                node.title.push(' ');
                                node.title.push_str(&text);
                            }
                        }
                    }
                    "content" => {
                        if let (Some(node), Some(src)) =
                            (stack.last(), attr_value(&element, "src")?)
                        {
                            emit_ncx_entry(&mut entries, base_dir, node, &src);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(element)) => {
                if element.local_name().as_ref() == "content" {
                    if let (Some(node), Some(src)) = (stack.last(), attr_value(&element, "src")?) {
                        emit_ncx_entry(&mut entries, base_dir, node, &src);
                    }
                }
            }
            Ok(Event::End(element)) => match element.local_name().as_ref() {
                "navLabel" => in_label = false,
                "navPoint" => {
                    stack.pop();
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(xml_err(err)),
        }
    }
    Ok(entries)
}

fn emit_ncx_entry(entries: &mut Vec<TocEntry>, base_dir: &str, node: &NcxNode, src: &str) {
    let (path_part, fragment) = split_href(src);
    if path_part.trim().is_empty() {
        return;
    }
    let Some(resolved) = resolve_href(base_dir, src) else {
        return;
    };
    let index = entries.len();
    entries.push(TocEntry {
        id: node.id.clone().unwrap_or_else(|| format!("ncx-{}", index)),
        title: make_title(&node.title, index),
        href: resolved,
        fragment,
        depth: node.depth,
        chapter_index: None,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPUB3_NAV: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
  <body>
    <nav epub:type="landmarks">
      <ol><li><a href="text/chapter1.xhtml">Start</a></li></ol>
    </nav>
    <nav epub:type="toc" id="toc">
      <h1>Contents</h1>
      <ol>
        <li><a href="text/chapter1.xhtml">Chapter One</a></li>
        <li><span>Part Two</span>
          <ol>
            <li><a href="text/chapter%202.xhtml#sec-1">Chapter &amp; Two</a>
              <ol><li><a href="text/chapter2.xhtml#sec-2">Sub two</a></li></ol>
            </li>
          </ol>
        </li>
        <li><a href="text/notes.xhtml">Notes</a></li>
      </ol>
    </nav>
  </body>
</html>"#;

    const EPUB2_NCX: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">
  <head><meta name="dtb:uid" content="abc"/></head>
  <docTitle><text>Book</text></docTitle>
  <navMap>
    <navPoint id="np-1" playOrder="1">
      <navLabel><text>Chapter 1</text></navLabel>
      <content src="text/ch1.xhtml"/>
    </navPoint>
    <navPoint id="np-2" playOrder="2">
      <navLabel><text>Chapter 2</text></navLabel>
      <content src="text/ch2.xhtml"/>
      <navPoint id="np-2-1" playOrder="3">
        <navLabel><text>Section 2.1</text></navLabel>
        <content src="text/ch2.xhtml#s1"/>
      </navPoint>
    </navPoint>
  </navMap>
</ncx>"#;

    #[test]
    fn parses_epub3_nav_and_ignores_landmarks() {
        let entries = parse_nav(EPUB3_NAV, "OEBPS/nav.xhtml").expect("解析 nav 失败");
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].title, "Chapter One");
        assert_eq!(entries[0].href, "OEBPS/text/chapter1.xhtml");
        assert_eq!(entries[0].depth, 0);
        assert_eq!(entries[0].fragment, None);

        assert_eq!(entries[1].title, "Chapter & Two");
        assert_eq!(entries[1].href, "OEBPS/text/chapter 2.xhtml");
        assert_eq!(entries[1].fragment.as_deref(), Some("sec-1"));
        assert_eq!(entries[1].depth, 1);

        assert_eq!(entries[2].title, "Sub two");
        assert_eq!(entries[2].href, "OEBPS/text/chapter2.xhtml");
        assert_eq!(entries[2].fragment.as_deref(), Some("sec-2"));
        assert_eq!(entries[2].depth, 2);

        assert_eq!(entries[3].title, "Notes");
        assert_eq!(entries[3].depth, 0);
    }

    #[test]
    fn falls_back_to_first_nav_when_no_toc_type() {
        let xml = r#"<html><body><nav><ol>
          <li><a href="a.xhtml">A</a></li>
        </ol></nav></body></html>"#;
        let entries = parse_nav(xml, "nav.xhtml").expect("解析失败");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].href, "a.xhtml");
    }

    #[test]
    fn parses_epub2_ncx_with_nesting_in_document_order() {
        let entries = parse_ncx(EPUB2_NCX, "OEBPS/toc.ncx").expect("解析 NCX 失败");
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].id, "np-1");
        assert_eq!(entries[0].title, "Chapter 1");
        assert_eq!(entries[0].href, "OEBPS/text/ch1.xhtml");
        assert_eq!(entries[0].depth, 0);

        assert_eq!(entries[1].id, "np-2");
        assert_eq!(entries[1].title, "Chapter 2");
        assert_eq!(entries[1].href, "OEBPS/text/ch2.xhtml");
        assert_eq!(entries[1].depth, 0);

        assert_eq!(entries[2].id, "np-2-1");
        assert_eq!(entries[2].title, "Section 2.1");
        assert_eq!(entries[2].href, "OEBPS/text/ch2.xhtml");
        assert_eq!(entries[2].fragment.as_deref(), Some("s1"));
        assert_eq!(entries[2].depth, 1);
    }

    #[test]
    fn drops_invalid_or_external_toc_links() {
        let xml = r##"<html><body><nav epub:type="toc"><ol>
          <li><a href="../../etc/passwd">bad</a></li>
          <li><a href="http://example.com/x">ext</a></li>
          <li><a href="#only-fragment">frag</a></li>
          <li><a href="ok.xhtml">ok</a></li>
        </ol></nav></body></html>"##;
        let entries = parse_nav(xml, "nav.xhtml").expect("解析失败");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].href, "ok.xhtml");
    }

    #[test]
    fn malformed_nav_returns_error() {
        let err = parse_nav(
            "<html><body><nav><ol><li><a href=\"a.xhtml\">A</li>",
            "nav.xhtml",
        )
        .expect_err("应报错");
        assert_eq!(err.kind(), "epub");
    }
}
