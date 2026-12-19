//! `META-INF/container.xml` 解析：定位 OPF 包文件。

use quick_xml::events::Event;
use quick_xml::reader::Reader;

use crate::epub::path::resolve_href;
use crate::epub::xml::{attr_value, xml_err};
use crate::error::{AppError, AppResult};

/// 解析 `META-INF/container.xml`，返回 OPF 文件在 ZIP 内的规范路径。
///
/// 若存在多个 `<rootfile>`，优先选择 `media-type="application/oebps-package+xml"` 的项。
/// 路径穿越或非法路径会被拒绝。
pub fn parse_container(xml: &str) -> AppResult<String> {
    let mut reader = Reader::from_str(xml);
    let mut fallback: Option<String> = None;

    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) | Ok(Event::Empty(element)) => {
                if element.local_name().as_ref() != "rootfile" {
                    continue;
                }
                let Some(full_path) = attr_value(&element, "full-path")? else {
                    continue;
                };
                let Some(resolved) = resolve_href("", &full_path) else {
                    return Err(AppError::Epub(format!(
                        "container.xml 中的 rootfile 路径非法：{full_path}"
                    )));
                };
                let media_type = attr_value(&element, "media-type")?;
                if media_type.as_deref() == Some("application/oebps-package+xml") {
                    return Ok(resolved);
                }
                if fallback.is_none() {
                    fallback = Some(resolved);
                }
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(xml_err(err)),
        }
    }

    fallback.ok_or_else(|| AppError::Epub("container.xml 中未找到 rootfile".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTAINER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#;

    #[test]
    fn parses_rootfile_path() {
        assert_eq!(
            parse_container(CONTAINER).expect("解析失败"),
            "OEBPS/content.opf"
        );
    }

    #[test]
    fn prefers_opf_media_type_over_other_rootfiles() {
        let xml = r#"<container><rootfiles>
            <rootfile full-path="other.xml" media-type="application/xml"/>
            <rootfile full-path="OPS/book.opf" media-type="application/oebps-package+xml"/>
        </rootfiles></container>"#;
        assert_eq!(parse_container(xml).expect("解析失败"), "OPS/book.opf");
    }

    #[test]
    fn falls_back_to_first_rootfile_when_media_type_missing() {
        let xml = r#"<container><rootfiles>
            <rootfile full-path="OPS/book.opf"/>
        </rootfiles></container>"#;
        assert_eq!(parse_container(xml).expect("解析失败"), "OPS/book.opf");
    }

    #[test]
    fn rejects_traversal_in_rootfile_path() {
        let xml = r#"<container><rootfiles>
            <rootfile full-path="../../evil.opf" media-type="application/oebps-package+xml"/>
        </rootfiles></container>"#;
        assert!(parse_container(xml).is_err());
    }

    #[test]
    fn errors_when_no_rootfile_present() {
        let err = parse_container("<container><rootfiles/></container>").expect_err("应报错");
        assert_eq!(err.kind(), "epub");
    }
}
