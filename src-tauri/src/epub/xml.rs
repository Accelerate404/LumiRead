//! quick-xml 的事件级小工具：属性读取、元素文本收集与实体解码。

use quick_xml::events::{BytesRef, BytesStart, Event};
use quick_xml::reader::Reader;
use quick_xml::XmlVersion;

use crate::error::{AppError, AppResult};

pub(crate) fn xml_err(err: impl std::fmt::Display) -> AppError {
    AppError::Epub(format!("XML 内容格式错误：{err}"))
}

/// 读取 `<name>` 开始标签之后直到对应结束标签之间的全部文本
/// （自动处理 Text、GeneralRef 实体引用与 CDATA）。
pub(crate) fn read_element_text(reader: &mut Reader<&[u8]>, name: &str) -> AppResult<String> {
    let mut out = String::new();
    let mut depth = 1usize;
    loop {
        match reader.read_event() {
            Ok(Event::Text(text)) => out.push_str(&text.into_inner()),
            Ok(Event::CData(cdata)) => out.push_str(&cdata.into_inner()),
            Ok(Event::GeneralRef(reference)) => out.push_str(&resolve_entity(reference)),
            Ok(Event::Start(start)) => {
                if start.local_name().as_ref() == name {
                    depth += 1;
                }
            }
            Ok(Event::End(end)) => {
                if end.local_name().as_ref() == name {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            Ok(Event::Eof) => {
                return Err(AppError::Epub(format!("XML 元素 <{name}> 未正确闭合")));
            }
            Ok(_) => {}
            Err(err) => return Err(xml_err(err)),
        }
    }
    Ok(out)
}

/// 解码 `&amp;`、`&#8212;` 等实体引用（quick-xml 会将其作为 GeneralRef 事件抛出）。
pub(crate) fn resolve_entity(reference: BytesRef<'_>) -> String {
    if let Ok(Some(ch)) = reference.resolve_char_ref() {
        return ch.to_string();
    }
    let name = reference.into_inner();
    match name.as_ref() {
        "amp" => "&".to_string(),
        "lt" => "<".to_string(),
        "gt" => ">".to_string(),
        "quot" => "\"".to_string(),
        "apos" => "'".to_string(),
        other => html_named_entity(other).unwrap_or_else(|| format!("&{other};")),
    }
}

/// XHTML 中常见但非 XML 预定义的命名实体（TOC 标题里可能出现）。
fn html_named_entity(name: &str) -> Option<String> {
    let value = match name {
        "nbsp" | "ensp" | "emsp" | "thinsp" => " ",
        "mdash" => "—",
        "ndash" => "–",
        "hellip" => "…",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "laquo" => "«",
        "raquo" => "»",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "times" => "×",
        "divide" => "÷",
        "middot" => "·",
        "bull" => "•",
        "deg" => "°",
        "sect" => "§",
        "para" => "¶",
        "shy" | "zwnj" | "zwj" => "",
        _ => return None,
    };
    Some(value.to_string())
}

/// 按本地名读取元素属性（忽略命名空间前缀），并解码 XML 实体。
pub(crate) fn attr_value(element: &BytesStart<'_>, local_name: &str) -> AppResult<Option<String>> {
    for attr in element.attributes() {
        let attr = attr.map_err(xml_err)?;
        if attr.key.local_name().as_ref() == local_name {
            let value = attr
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(xml_err)?;
            return Ok(Some(value.into_owned()));
        }
    }
    Ok(None)
}

/// 是否存在某个本地名属性，其值按空白分词后包含 `needle`（大小写不敏感）。
/// 用于识别 `<nav epub:type="toc">`。
pub(crate) fn attr_value_contains(
    element: &BytesStart<'_>,
    local_name: &str,
    needle: &str,
) -> AppResult<bool> {
    for attr in element.attributes() {
        let attr = attr.map_err(xml_err)?;
        if attr.key.local_name().as_ref() == local_name {
            let value = attr
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(xml_err)?;
            if value
                .split_whitespace()
                .any(|part| part.eq_ignore_ascii_case(needle))
            {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// 折叠所有连续空白为单个空格并去掉首尾空白。
pub(crate) fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_text_with_entities_and_cdata() {
        let xml = r#"<root><title>Tom &amp; Jerry &#8212; &lt;Adventures&gt; <![CDATA[& raw]]></title></root>"#;
        let mut reader = Reader::from_str(xml);
        // 前进到 <title>
        loop {
            match reader.read_event().expect("读取事件失败") {
                Event::Start(e) if e.local_name().as_ref() == "title" => break,
                Event::Eof => panic!("未找到 title"),
                _ => {}
            }
        }
        let text = read_element_text(&mut reader, "title").expect("读取文本失败");
        assert_eq!(text, "Tom & Jerry — <Adventures> & raw");
    }

    #[test]
    fn reads_attributes_and_collapses_whitespace() {
        let xml = r#"<item id="c1" href="text/ch%201.xhtml" media-type="application/xhtml+xml" xml:lang="en"/>"#;
        let mut reader = Reader::from_str(xml);
        let Event::Empty(element) = reader.read_event().expect("读取事件失败") else {
            panic!("期望空元素");
        };
        assert_eq!(
            attr_value(&element, "id").expect("读取失败").as_deref(),
            Some("c1")
        );
        assert_eq!(
            attr_value(&element, "media-type")
                .expect("读取失败")
                .as_deref(),
            Some("application/xhtml+xml")
        );
        assert_eq!(
            attr_value(&element, "lang").expect("读取失败").as_deref(),
            Some("en")
        );
        assert_eq!(attr_value(&element, "missing").expect("读取失败"), None);
        assert_eq!(collapse_whitespace("  a \n  b\t c "), "a b c");
    }

    #[test]
    fn detects_attribute_value_tokens() {
        let xml = r#"<nav epub:type="toc landmarks" id="toc"/>"#;
        let mut reader = Reader::from_str(xml);
        let Event::Empty(element) = reader.read_event().expect("读取事件失败") else {
            panic!("期望空元素");
        };
        assert!(attr_value_contains(&element, "type", "toc").expect("读取失败"));
        assert!(!attr_value_contains(&element, "type", "landmarks2").expect("读取失败"));
    }
}
