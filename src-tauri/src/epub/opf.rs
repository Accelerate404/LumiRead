//! OPF（Open Packaging Format）解析：元数据、manifest、spine、封面。

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use serde::{Deserialize, Serialize};

use crate::epub::path::{parent_dir, resolve_href};
use crate::epub::xml::{attr_value, collapse_whitespace, read_element_text, xml_err};
use crate::error::AppResult;

/// 书籍元数据（来自 OPF `<metadata>`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookMetadata {
    pub title: String,
    pub author: String,
    pub language: String,
    pub publisher: Option<String>,
    pub description: Option<String>,
    pub identifier: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ManifestItem {
    pub id: String,
    /// 相对 EPUB 根目录的规范 ZIP 路径。
    pub href: String,
    pub media_type: String,
    /// EPUB 3 `properties` 属性拆分后的小写词列表（如 `nav`、`cover-image`）。
    pub properties: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpineRef {
    pub idref: String,
    /// `linear="no"` 的条目不计入线性阅读顺序。
    pub linear: bool,
}

/// 封面信息：图片在 ZIP 内的路径与 MIME 类型。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverInfo {
    pub href: String,
    pub media_type: String,
}

/// 解析后的 OPF 数据。
#[derive(Debug, Clone)]
pub struct OpfData {
    pub metadata: BookMetadata,
    pub manifest: Vec<ManifestItem>,
    /// 保持 OPF 中出现的原始顺序，包含 `linear="no"` 的条目。
    pub spine: Vec<SpineRef>,
    /// `<spine toc="...">` 指向的 NCX 清单项 id。
    pub spine_toc: Option<String>,
    pub cover: Option<CoverInfo>,
}

fn parse_bool_no(value: &str) -> bool {
    !value.trim().eq_ignore_ascii_case("no")
}

fn manifest_item_from(element: &BytesStart<'_>, opf_dir: &str) -> AppResult<Option<ManifestItem>> {
    let Some(id) = attr_value(element, "id")? else {
        return Ok(None);
    };
    let Some(href_raw) = attr_value(element, "href")? else {
        return Ok(None);
    };
    let Some(href) = resolve_href(opf_dir, &href_raw) else {
        // 外部资源（http://…）或非法路径：不属于 ZIP 内 manifest，直接跳过。
        return Ok(None);
    };
    let media_type = attr_value(element, "media-type")?.unwrap_or_default();
    let properties = attr_value(element, "properties")?
        .map(|raw| {
            raw.split_whitespace()
                .map(|part| part.to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default();
    Ok(Some(ManifestItem {
        id,
        href,
        media_type,
        properties,
    }))
}

fn spine_ref_from(element: &BytesStart<'_>) -> AppResult<Option<SpineRef>> {
    let Some(idref) = attr_value(element, "idref")? else {
        return Ok(None);
    };
    if idref.trim().is_empty() {
        return Ok(None);
    }
    let linear = attr_value(element, "linear")?
        .map(|value| parse_bool_no(&value))
        .unwrap_or(true);
    Ok(Some(SpineRef { idref, linear }))
}

fn cover_id_from_meta(element: &BytesStart<'_>) -> AppResult<Option<String>> {
    let is_cover_name = attr_value(element, "name")?
        .map(|name| name.trim().eq_ignore_ascii_case("cover"))
        .unwrap_or(false);
    if !is_cover_name {
        return Ok(None);
    }
    let content = attr_value(element, "content")?;
    Ok(content.filter(|value| !value.trim().is_empty()))
}

/// 从 `<guide><reference type="cover" href="…"></guide>` 取封面路径。
fn guide_cover_href(element: &BytesStart<'_>, opf_dir: &str) -> AppResult<Option<String>> {
    let is_cover = attr_value(element, "type")?
        .map(|kind| kind.trim().eq_ignore_ascii_case("cover"))
        .unwrap_or(false);
    if !is_cover {
        return Ok(None);
    }
    let Some(href_raw) = attr_value(element, "href")? else {
        return Ok(None);
    };
    Ok(resolve_href(opf_dir, &href_raw))
}

/// 在 manifest 中确定封面图片：EPUB 3 `cover-image` → EPUB 2 `<meta name="cover">`
/// → `<guide>` 中 `type="cover"` 的图片 → 常见命名兜底。
fn select_cover(
    manifest: &[ManifestItem],
    meta_cover_id: Option<&str>,
    guide_href: Option<&str>,
) -> Option<CoverInfo> {
    let to_cover = |item: &ManifestItem| {
        Some(CoverInfo {
            href: item.href.clone(),
            media_type: item.media_type.clone(),
        })
    };

    if let Some(item) = manifest
        .iter()
        .find(|item| item.properties.iter().any(|p| p == "cover-image"))
    {
        return to_cover(item);
    }

    if let Some(id) = meta_cover_id {
        if let Some(item) = manifest
            .iter()
            .find(|item| item.id == id && item.media_type.starts_with("image/"))
        {
            return to_cover(item);
        }
    }

    if let Some(href) = guide_href {
        if let Some(item) = manifest
            .iter()
            .find(|item| item.href == href && item.media_type.starts_with("image/"))
        {
            return to_cover(item);
        }
    }

    manifest
        .iter()
        .find(|item| {
            item.media_type.starts_with("image/")
                && (item.id.eq_ignore_ascii_case("cover")
                    || item.id.eq_ignore_ascii_case("cover-image")
                    || item
                        .href
                        .rsplit('/')
                        .next()
                        .map(|name| name.to_ascii_lowercase().starts_with("cover"))
                        .unwrap_or(false))
        })
        .and_then(to_cover)
}

/// 解析 OPF 文本。`opf_path` 为 OPF 在 ZIP 内的规范路径，用于解析相对 href。
pub fn parse_opf(xml: &str, opf_path: &str) -> AppResult<OpfData> {
    let opf_dir = parent_dir(opf_path);
    let mut reader = Reader::from_str(xml);

    let mut metadata = BookMetadata {
        title: String::new(),
        author: String::new(),
        language: String::new(),
        publisher: None,
        description: None,
        identifier: None,
    };
    let mut creators: Vec<String> = Vec::new();
    let mut languages: Vec<String> = Vec::new();
    let mut manifest: Vec<ManifestItem> = Vec::new();
    let mut spine: Vec<SpineRef> = Vec::new();
    let mut spine_toc: Option<String> = None;
    let mut meta_cover_id: Option<String> = None;
    let mut guide_cover: Option<String> = None;

    let mut in_metadata = false;
    let mut in_manifest = false;
    let mut in_spine = false;
    let mut in_guide = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(element)) => {
                let name = element.local_name().as_ref().to_string();
                match name.as_str() {
                    "metadata" => in_metadata = true,
                    "manifest" => in_manifest = true,
                    "spine" => {
                        in_spine = true;
                        spine_toc = attr_value(&element, "toc")?;
                    }
                    "guide" => in_guide = true,
                    "item" if in_manifest => {
                        if let Some(item) = manifest_item_from(&element, opf_dir)? {
                            manifest.push(item);
                        }
                    }
                    "itemref" if in_spine => {
                        if let Some(itemref) = spine_ref_from(&element)? {
                            spine.push(itemref);
                        }
                    }
                    "meta" if in_metadata => {
                        if let Some(id) = cover_id_from_meta(&element)? {
                            meta_cover_id = Some(id);
                        }
                    }
                    "reference" if in_guide => {
                        if let Some(href) = guide_cover_href(&element, opf_dir)? {
                            guide_cover = Some(href);
                        }
                    }
                    "title" if in_metadata => {
                        let text = collapse_whitespace(&read_element_text(&mut reader, &name)?);
                        if metadata.title.is_empty() && !text.is_empty() {
                            metadata.title = text;
                        }
                    }
                    "creator" if in_metadata => {
                        let text = collapse_whitespace(&read_element_text(&mut reader, &name)?);
                        if !text.is_empty() {
                            creators.push(text);
                        }
                    }
                    "language" if in_metadata => {
                        let text = collapse_whitespace(&read_element_text(&mut reader, &name)?);
                        if !text.is_empty() {
                            languages.push(text);
                        }
                    }
                    "publisher" if in_metadata => {
                        let text = collapse_whitespace(&read_element_text(&mut reader, &name)?);
                        if metadata.publisher.is_none() && !text.is_empty() {
                            metadata.publisher = Some(text);
                        }
                    }
                    "description" if in_metadata => {
                        let text = collapse_whitespace(&read_element_text(&mut reader, &name)?);
                        if metadata.description.is_none() && !text.is_empty() {
                            metadata.description = Some(text);
                        }
                    }
                    "identifier" if in_metadata => {
                        let text = collapse_whitespace(&read_element_text(&mut reader, &name)?);
                        if metadata.identifier.is_none() && !text.is_empty() {
                            metadata.identifier = Some(text);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(element)) => {
                let name = element.local_name().as_ref().to_string();
                match name.as_str() {
                    "item" if in_manifest => {
                        if let Some(item) = manifest_item_from(&element, opf_dir)? {
                            manifest.push(item);
                        }
                    }
                    "itemref" if in_spine => {
                        if let Some(itemref) = spine_ref_from(&element)? {
                            spine.push(itemref);
                        }
                    }
                    "meta" if in_metadata => {
                        if let Some(id) = cover_id_from_meta(&element)? {
                            meta_cover_id = Some(id);
                        }
                    }
                    "reference" if in_guide => {
                        if let Some(href) = guide_cover_href(&element, opf_dir)? {
                            guide_cover = Some(href);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::End(element)) => match element.local_name().as_ref() {
                "metadata" => in_metadata = false,
                "manifest" => in_manifest = false,
                "spine" => in_spine = false,
                "guide" => in_guide = false,
                _ => {}
            },
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(err) => return Err(xml_err(err)),
        }
    }

    if !creators.is_empty() {
        metadata.author = creators.join(", ");
    }
    if let Some(language) = languages.first() {
        metadata.language = language.clone();
    }
    let cover = select_cover(&manifest, meta_cover_id.as_deref(), guide_cover.as_deref());

    Ok(OpfData {
        metadata,
        manifest,
        spine,
        spine_toc,
        cover,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPUB3_OPF: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="pub-id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="pub-id">urn:uuid:1234</dc:identifier>
    <dc:title id="title">The Quiet &amp; Loud</dc:title>
    <dc:creator>Ada Lovelace</dc:creator>
    <dc:creator>Grace Hopper</dc:creator>
    <dc:language>en</dc:language>
    <dc:publisher>Example Press</dc:publisher>
    <dc:description>A short book.</dc:description>
    <meta property="dcterms:modified">2024-01-01T00:00:00Z</meta>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="cover-img" href="images/cover.jpg" media-type="image/jpeg" properties="cover-image"/>
    <item id="css" href="styles/main.css" media-type="text/css"/>
    <item id="c1" href="text/chapter1.xhtml" media-type="application/xhtml+xml"/>
    <item id="c2" href="text/chapter%202.xhtml" media-type="application/xhtml+xml"/>
    <item id="c3" href="text/notes.xhtml" media-type="application/xhtml+xml"/>
    <item id="ext" href="http://example.com/away.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine>
    <itemref idref="c1"/>
    <itemref idref="c2" linear="yes"/>
    <itemref idref="c3" linear="no"/>
  </spine>
</package>"#;

    const EPUB2_OPF: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="2.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:opf="http://www.idpf.org/2007/opf">
    <dc:title>Old Book</dc:title>
    <dc:creator opf:role="aut">Anon</dc:creator>
    <dc:language>zh-CN</dc:language>
    <meta name="cover" content="cover-image"/>
  </metadata>
  <manifest>
    <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
    <item id="cover-image" href="images/cover.png" media-type="image/png"/>
    <item id="ch1" href="ch1.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine toc="ncx">
    <itemref idref="ch1"/>
  </spine>
  <guide>
    <reference type="cover" href="ch1.xhtml"/>
  </guide>
</package>"#;

    #[test]
    fn parses_epub3_metadata_manifest_and_spine() {
        let opf = parse_opf(EPUB3_OPF, "OEBPS/content.opf").expect("解析 OPF 失败");

        assert_eq!(opf.metadata.title, "The Quiet & Loud");
        assert_eq!(opf.metadata.author, "Ada Lovelace, Grace Hopper");
        assert_eq!(opf.metadata.language, "en");
        assert_eq!(opf.metadata.publisher.as_deref(), Some("Example Press"));
        assert_eq!(opf.metadata.description.as_deref(), Some("A short book."));
        assert_eq!(opf.metadata.identifier.as_deref(), Some("urn:uuid:1234"));

        let ids: Vec<&str> = opf.manifest.iter().map(|item| item.id.as_str()).collect();
        assert_eq!(ids, vec!["nav", "cover-img", "css", "c1", "c2", "c3"]);
        let c2 = opf
            .manifest
            .iter()
            .find(|item| item.id == "c2")
            .expect("缺少 c2");
        assert_eq!(c2.href, "OEBPS/text/chapter 2.xhtml");
        let nav = opf
            .manifest
            .iter()
            .find(|item| item.id == "nav")
            .expect("缺少 nav");
        assert_eq!(nav.properties, vec!["nav"]);

        assert_eq!(
            opf.spine,
            vec![
                SpineRef {
                    idref: "c1".into(),
                    linear: true
                },
                SpineRef {
                    idref: "c2".into(),
                    linear: true
                },
                SpineRef {
                    idref: "c3".into(),
                    linear: false
                },
            ]
        );
        assert_eq!(
            opf.cover,
            Some(CoverInfo {
                href: "OEBPS/images/cover.jpg".into(),
                media_type: "image/jpeg".into(),
            })
        );
    }

    #[test]
    fn parses_epub2_meta_cover_and_ncx_toc_reference() {
        let opf = parse_opf(EPUB2_OPF, "content.opf").expect("解析 OPF 失败");
        assert_eq!(opf.metadata.title, "Old Book");
        assert_eq!(opf.metadata.author, "Anon");
        assert_eq!(opf.metadata.language, "zh-CN");
        assert_eq!(opf.spine_toc.as_deref(), Some("ncx"));
        assert_eq!(
            opf.cover,
            Some(CoverInfo {
                href: "images/cover.png".into(),
                media_type: "image/png".into(),
            })
        );
    }

    #[test]
    fn falls_back_to_cover_naming_and_guide() {
        let xml = r#"<package>
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"></metadata>
          <manifest>
            <item id="img" href="img/cover_art.jpg" media-type="image/jpeg"/>
            <item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/>
          </manifest>
          <spine><itemref idref="c1"/></spine>
        </package>"#;
        let opf = parse_opf(xml, "content.opf").expect("解析失败");
        assert_eq!(
            opf.cover.map(|c| c.href),
            Some("img/cover_art.jpg".to_string())
        );
    }

    #[test]
    fn cover_via_guide_image() {
        let xml = r#"<package>
          <metadata/>
          <manifest>
            <item id="pic" href="pics/front.jpg" media-type="image/jpeg"/>
            <item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/>
          </manifest>
          <spine><itemref idref="c1"/></spine>
          <guide><reference type="cover" href="pics/front.jpg"/></guide>
        </package>"#;
        let opf = parse_opf(xml, "content.opf").expect("解析失败");
        assert_eq!(
            opf.cover.map(|c| c.href),
            Some("pics/front.jpg".to_string())
        );
    }

    #[test]
    fn malformed_xml_returns_epub_error() {
        let xml = "<package><manifest><item id=\"a\" href=\"x.xhtml\"</manifest>";
        let err = parse_opf(xml, "content.opf").expect_err("应报错");
        assert_eq!(err.kind(), "epub");
    }
}
