//! 纯 Rust 的 EPUB 2 / EPUB 3 解析引擎。
//!
//! 设计约束：
//! - 只使用 `zip` + `quick-xml` 按需读取单个 ZIP 条目，**不会**把整本书解压到磁盘；
//! - 所有路径都经 [`path`] 模块规范化并做穿越防护；
//! - 解析流程：`META-INF/container.xml` → OPF → 元数据 / manifest / 线性 spine / 目录（nav 或 NCX）。

pub mod container;
pub mod opf;
pub mod path;
pub mod protocol;
pub mod toc;
mod xml;

use std::fs::File;
use std::io::Read;
use std::path::Path;

use serde::{Deserialize, Serialize};
use zip::result::ZipError;
use zip::ZipArchive;

pub use opf::{BookMetadata, CoverInfo};
pub use toc::TocEntry;

use crate::error::{AppError, AppResult};
use container::parse_container;
use opf::{parse_opf, OpfData};
use toc::{parse_nav, parse_ncx};

/// 单个 EPUB 资源的大小上限（字节），用于防御异常压缩包与解压炸弹。
pub const MAX_RESOURCE_BYTES: u64 = 64 * 1024 * 1024;

/// 线性阅读顺序中的一章（spine 条目）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpineItem {
    pub id: String,
    /// 在**线性** spine 中的序号，从 0 开始。
    pub index: usize,
    /// 相对 EPUB 根目录的规范 ZIP 路径。
    pub href: String,
    pub media_type: String,
    /// 优先取目录中的标题；取不到时为 `第 N 章`。
    pub title: String,
}

/// 完整解析后的 EPUB 包（内存索引，不落盘）。
#[derive(Debug, Clone)]
pub struct EpubPackage {
    pub metadata: BookMetadata,
    /// 线性阅读顺序（`linear="no"` 的条目已剔除）。
    pub spine: Vec<SpineItem>,
    pub toc: Vec<TocEntry>,
    pub cover: Option<CoverInfo>,
    pub opf_path: String,
}

impl EpubPackage {
    /// 打开 EPUB 文件，按需读取并解析 container → OPF → 目录。
    pub fn open(path: &Path) -> AppResult<Self> {
        let file = File::open(path)
            .map_err(|err| AppError::Io(format!("无法打开 EPUB 文件 {}：{err}", path.display())))?;
        let mut archive = ZipArchive::new(file)
            .map_err(|err| AppError::Epub(format!("不是有效的 EPUB（ZIP）文件：{err}")))?;

        // 1) META-INF/container.xml → OPF 路径
        let container_bytes = read_zip_file(&mut archive, "META-INF/container.xml")?;
        let opf_path = parse_container(&decode_xml(&container_bytes))?;

        // 2) OPF → 元数据 / manifest / spine
        let opf_bytes = read_zip_file(&mut archive, &opf_path)?;
        let opf_data = parse_opf(&decode_xml(&opf_bytes), &opf_path)?;

        // 3) 线性 spine（保持 OPF 顺序）
        let mut spine: Vec<SpineItem> = Vec::new();
        for itemref in opf_data.spine.iter().filter(|itemref| itemref.linear) {
            let Some(item) = opf_data
                .manifest
                .iter()
                .find(|item| item.id == itemref.idref)
            else {
                continue;
            };
            let index = spine.len();
            spine.push(SpineItem {
                id: item.id.clone(),
                index,
                href: item.href.clone(),
                media_type: item.media_type.clone(),
                title: String::new(),
            });
        }

        // 4) 目录：优先 EPUB 3 nav，其次 EPUB 2 NCX
        let mut toc = parse_toc(&mut archive, &opf_data);

        // 5) 章节标题：按 href 匹配目录标题，缺失时回退为序号
        for item in spine.iter_mut() {
            if let Some(entry) = toc
                .iter()
                .find(|entry| entry.href == item.href && !entry.title.is_empty())
            {
                item.title = entry.title.clone();
            }
        }
        for item in spine.iter_mut() {
            if item.title.is_empty() {
                item.title = format!("第 {} 章", item.index + 1);
            }
        }

        // 6) 目录 → 线性 spine 序号映射
        for entry in toc.iter_mut() {
            entry.chapter_index = spine.iter().position(|item| item.href == entry.href);
        }

        // 7) 元数据兜底
        let mut metadata = opf_data.metadata.clone();
        if metadata.title.trim().is_empty() {
            metadata.title = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("未命名书籍")
                .to_string();
        }
        if metadata.author.trim().is_empty() {
            metadata.author = "佚名".to_string();
        }

        Ok(Self {
            metadata,
            spine,
            toc,
            cover: opf_data.cover.clone(),
            opf_path,
        })
    }
}

/// 目录解析：优先 EPUB 3 `nav` 清单项，失败或为空时回退 EPUB 2 NCX。
/// 两者都不可用时返回空目录（调用方可用 spine 兜底）。
fn parse_toc(archive: &mut ZipArchive<File>, opf_data: &OpfData) -> Vec<TocEntry> {
    if let Some(nav_item) = opf_data
        .manifest
        .iter()
        .find(|item| item.properties.iter().any(|prop| prop == "nav"))
    {
        if let Ok(bytes) = read_zip_file(archive, &nav_item.href) {
            if let Ok(entries) = parse_nav(&decode_xml(&bytes), &nav_item.href) {
                if !entries.is_empty() {
                    return entries;
                }
            }
        }
    }

    let ncx_item = opf_data
        .spine_toc
        .as_deref()
        .and_then(|id| opf_data.manifest.iter().find(|item| item.id == id))
        .or_else(|| {
            opf_data
                .manifest
                .iter()
                .find(|item| item.media_type == "application/x-dtbncx+xml")
        })
        .or_else(|| {
            opf_data
                .manifest
                .iter()
                .find(|item| item.href.to_ascii_lowercase().ends_with(".ncx"))
        });

    if let Some(item) = ncx_item {
        if let Ok(bytes) = read_zip_file(archive, &item.href) {
            if let Ok(entries) = parse_ncx(&decode_xml(&bytes), &item.href) {
                return entries;
            }
        }
    }

    Vec::new()
}

/// 将 XML 字节解码为字符串（UTF-8，去掉 BOM）。
pub fn decode_xml(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.strip_prefix('\u{feff}').unwrap_or(text.as_ref());
    trimmed.to_string()
}

/// 从已打开的 ZIP 压缩包中按规范路径读取单个文件（按需解压到内存，不落盘）。
pub fn read_zip_file(archive: &mut ZipArchive<File>, path: &str) -> AppResult<Vec<u8>> {
    let mut entry = archive.by_name(path).map_err(|err| match err {
        ZipError::FileNotFound => AppError::NotFound(format!("EPUB 内不存在资源 {path}")),
        other => AppError::Epub(format!("读取 EPUB 资源 {path} 失败：{other}")),
    })?;
    if entry.is_dir() {
        return Err(AppError::NotFound(format!("EPUB 资源 {path} 不是文件")));
    }
    if entry.size() > MAX_RESOURCE_BYTES {
        return Err(AppError::Epub(format!(
            "EPUB 资源 {path} 过大（超过 {} MB）",
            MAX_RESOURCE_BYTES / 1024 / 1024
        )));
    }
    let mut buffer = Vec::with_capacity(entry.size() as usize);
    entry
        .read_to_end(&mut buffer)
        .map_err(|err| AppError::Io(format!("解压 EPUB 资源 {path} 失败：{err}")))?;
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    /// 测试临时文件放在 `target/test-tmp` 下（系统临时目录在部分受限环境不可写）。
    fn test_tmp_dir() -> PathBuf {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test-tmp");
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    fn write_epub(entries: &[(&str, &str)]) -> PathBuf {
        let path = test_tmp_dir().join(format!("lumiread-epub-test-{}.epub", uuid::Uuid::new_v4()));
        let file = File::create(&path).expect("创建临时 EPUB 文件失败");
        let mut zip = ZipWriter::new(file);
        zip.start_file(
            "mimetype",
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .expect("写入 mimetype 失败");
        zip.write_all(b"application/epub+zip").expect("写入失败");
        for (name, content) in entries {
            zip.start_file(
                *name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .expect("写入条目失败");
            zip.write_all(content.as_bytes()).expect("写入失败");
        }
        zip.finish().expect("完成 ZIP 失败");
        path
    }

    fn cleanup(path: &Path) {
        let _ = std::fs::remove_file(path);
    }

    const CONTAINER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#;

    const EPUB3_OPF: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="pub-id">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="pub-id">urn:uuid:1111</dc:identifier>
    <dc:title>Lumi Test</dc:title>
    <dc:creator>Tester</dc:creator>
    <dc:language>en</dc:language>
  </metadata>
  <manifest>
    <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
    <item id="cover" href="images/cover.jpg" media-type="image/jpeg" properties="cover-image"/>
    <item id="ch1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/>
    <item id="ch2" href="text/ch2.xhtml" media-type="application/xhtml+xml"/>
    <item id="notes" href="text/notes.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine>
    <itemref idref="ch1"/>
    <itemref idref="ch2"/>
    <itemref idref="notes" linear="no"/>
  </spine>
</package>"#;

    const EPUB3_NAV: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
  <body>
    <nav epub:type="toc">
      <ol>
        <li><a href="text/ch1.xhtml">First Chapter</a></li>
        <li><a href="text/ch2.xhtml#sec1">Second Chapter</a>
          <ol><li><a href="text/ch2.xhtml#sec2">Section Two</a></li></ol>
        </li>
        <li><a href="text/notes.xhtml">Notes</a></li>
      </ol>
    </nav>
  </body>
</html>"#;

    #[test]
    fn opens_epub3_full_package() {
        let path = write_epub(&[
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/content.opf", EPUB3_OPF),
            ("OEBPS/nav.xhtml", EPUB3_NAV),
            (
                "OEBPS/text/ch1.xhtml",
                "<html><body><p>Chapter One Body</p></body></html>",
            ),
            (
                "OEBPS/text/ch2.xhtml",
                "<html><body><p>Chapter Two Body</p></body></html>",
            ),
            (
                "OEBPS/text/notes.xhtml",
                "<html><body><p>Notes Body</p></body></html>",
            ),
        ]);

        let pkg = EpubPackage::open(&path).expect("解析 EPUB3 失败");
        assert_eq!(pkg.opf_path, "OEBPS/content.opf");
        assert_eq!(pkg.metadata.title, "Lumi Test");
        assert_eq!(pkg.metadata.author, "Tester");
        assert_eq!(pkg.metadata.language, "en");

        // linear="no" 的 notes 不计入线性 spine
        assert_eq!(pkg.spine.len(), 2);
        assert_eq!(pkg.spine[0].href, "OEBPS/text/ch1.xhtml");
        assert_eq!(pkg.spine[0].title, "First Chapter");
        assert_eq!(pkg.spine[1].href, "OEBPS/text/ch2.xhtml");
        assert_eq!(pkg.spine[1].title, "Second Chapter");

        assert_eq!(pkg.toc.len(), 4);
        assert_eq!(pkg.toc[0].chapter_index, Some(0));
        assert_eq!(pkg.toc[1].chapter_index, Some(1));
        assert_eq!(pkg.toc[1].fragment.as_deref(), Some("sec1"));
        assert_eq!(pkg.toc[1].depth, 0);
        assert_eq!(pkg.toc[2].title, "Section Two");
        assert_eq!(pkg.toc[2].depth, 1);
        assert_eq!(pkg.toc[2].chapter_index, Some(1));
        assert_eq!(pkg.toc[3].chapter_index, None, "linear=no 章节不映射序号");

        let cover = pkg.cover.expect("应识别封面");
        assert_eq!(cover.href, "OEBPS/images/cover.jpg");
        assert_eq!(cover.media_type, "image/jpeg");

        cleanup(&path);
    }

    #[test]
    fn reads_single_resource_from_zip_on_demand() {
        let path = write_epub(&[
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/content.opf", EPUB3_OPF),
            (
                "OEBPS/text/ch1.xhtml",
                "<html><body><p>Chapter One Body</p></body></html>",
            ),
        ]);
        let file = File::open(&path).expect("打开失败");
        let mut archive = ZipArchive::new(file).expect("读取 ZIP 失败");
        let bytes = read_zip_file(&mut archive, "OEBPS/text/ch1.xhtml").expect("读取资源失败");
        assert!(String::from_utf8_lossy(&bytes).contains("Chapter One Body"));

        let err = read_zip_file(&mut archive, "OEBPS/missing.xhtml").expect_err("应报错");
        assert_eq!(err.kind(), "not_found");

        cleanup(&path);
    }

    const EPUB2_OPF: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="2.0">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>Old Book</dc:title>
    <dc:creator>Anon</dc:creator>
    <dc:language>zh-CN</dc:language>
    <meta name="cover" content="cover-image"/>
  </metadata>
  <manifest>
    <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
    <item id="cover-image" href="images/cover.png" media-type="image/png"/>
    <item id="ch1" href="ch1.xhtml" media-type="application/xhtml+xml"/>
    <item id="ch2" href="ch2.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine toc="ncx">
    <itemref idref="ch1"/>
    <itemref idref="ch2"/>
  </spine>
</package>"#;

    const EPUB2_NCX: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">
  <head><meta name="dtb:uid" content="old"/></head>
  <docTitle><text>Old Book</text></docTitle>
  <navMap>
    <navPoint id="np-1" playOrder="1">
      <navLabel><text>第一章</text></navLabel>
      <content src="ch1.xhtml"/>
    </navPoint>
    <navPoint id="np-2" playOrder="2">
      <navLabel><text>第二章</text></navLabel>
      <content src="ch2.xhtml#top"/>
    </navPoint>
  </navMap>
</ncx>"#;

    #[test]
    fn opens_epub2_with_ncx_toc_and_meta_cover() {
        let path = write_epub(&[
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/content.opf", EPUB2_OPF),
            ("OEBPS/toc.ncx", EPUB2_NCX),
            ("OEBPS/ch1.xhtml", "<html><body><p>一</p></body></html>"),
            ("OEBPS/ch2.xhtml", "<html><body><p>二</p></body></html>"),
        ]);

        let pkg = EpubPackage::open(&path).expect("解析 EPUB2 失败");
        assert_eq!(pkg.metadata.title, "Old Book");
        assert_eq!(pkg.metadata.language, "zh-CN");
        assert_eq!(pkg.spine.len(), 2);
        assert_eq!(pkg.spine[0].title, "第一章");
        assert_eq!(pkg.spine[1].title, "第二章");
        assert_eq!(pkg.toc.len(), 2);
        assert_eq!(pkg.toc[1].fragment.as_deref(), Some("top"));
        assert_eq!(pkg.toc[1].chapter_index, Some(1));
        assert_eq!(
            pkg.cover.map(|cover| cover.href),
            Some("OEBPS/images/cover.png".to_string())
        );

        cleanup(&path);
    }

    #[test]
    fn falls_back_to_spine_titles_without_toc() {
        let opf = r#"<package xmlns="http://www.idpf.org/2007/opf" version="2.0">
          <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:language>en</dc:language></metadata>
          <manifest><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/></manifest>
          <spine><itemref idref="c1"/></spine>
        </package>"#;
        let path = write_epub(&[
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/content.opf", opf),
            ("OEBPS/c1.xhtml", "<html><body>x</body></html>"),
        ]);
        let pkg = EpubPackage::open(&path).expect("解析失败");
        assert!(pkg.toc.is_empty());
        assert_eq!(pkg.spine.len(), 1);
        assert_eq!(pkg.spine[0].title, "第 1 章");
        assert!(
            pkg.metadata.title.starts_with("lumiread-epub-test-"),
            "无标题时应回退到文件名：{}",
            pkg.metadata.title
        );
        assert_eq!(pkg.metadata.author, "佚名");
        cleanup(&path);
    }

    #[test]
    fn rejects_non_zip_and_incomplete_files() {
        let not_zip = test_tmp_dir().join(format!("lumiread-bad-{}.epub", uuid::Uuid::new_v4()));
        std::fs::write(&not_zip, b"this is not a zip archive").expect("写入失败");
        let err = EpubPackage::open(&not_zip).expect_err("非 ZIP 应报错");
        assert_eq!(err.kind(), "epub");
        cleanup(&not_zip);

        let no_container = write_epub(&[("OEBPS/content.opf", EPUB3_OPF)]);
        let err = EpubPackage::open(&no_container).expect_err("缺少 container.xml 应报错");
        assert_eq!(err.kind(), "not_found");
        cleanup(&no_container);
    }
}
