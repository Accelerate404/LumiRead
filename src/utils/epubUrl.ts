/**
 * EPUB 自定义协议 URL 生成工具。
 *
 * 与 Rust 侧 `src-tauri/src/epub/protocol.rs` 的 `asset_url` 保持一致：
 * - Windows（WebView2）：`http://epub.localhost/<bookId>/<zip 内路径>`（HTTPS 方案下为 `https://`）
 * - macOS / Linux：`epub://localhost/<bookId>/<zip 内路径>`
 *
 * 只对每一段做百分号编码、保留 `/` 分层，因此章节 XHTML 内的相对资源
 * （`../styles/main.css`、`images/pic.png`、内嵌字体）能被 WebView 正常解析。
 */

export function epubProtocolBase(): string {
  const isWindows = typeof navigator !== "undefined" && navigator.userAgent.includes("Windows");
  if (!isWindows) {
    return "epub://localhost";
  }
  const isSecure = typeof window !== "undefined" && window.location.protocol === "https:";
  return isSecure ? "https://epub.localhost" : "http://epub.localhost";
}

/** 仅对每一段做百分号编码并保留 `/` 分层。 */
export function encodeEpubPath(path: string): string {
  return path
    .split("/")
    .filter((segment) => segment.length > 0)
    .map((segment) => encodeURIComponent(segment))
    .join("/");
}

/** 章节、图片、样式、字体等 EPUB 内资源的统一 URL。 */
export function epubAssetUrl(bookId: string, relPath: string): string {
  return `${epubProtocolBase()}/${encodeURIComponent(bookId)}/${encodeEpubPath(relPath)}`;
}

/** 章节所在目录的绝对 URL（以 `/` 结尾），可用于注入 `<base>` 或重写相对链接。 */
export function epubChapterBaseUrl(bookId: string, chapterHref: string): string {
  const slash = chapterHref.lastIndexOf("/");
  const dir = slash >= 0 ? chapterHref.slice(0, slash) : "";
  const root = `${epubProtocolBase()}/${encodeURIComponent(bookId)}/`;
  return dir ? `${root}${encodeEpubPath(dir)}/` : root;
}

/** 封面图片 URL：book.coverPath 为空时返回 null。 */
export function epubCoverUrl(bookId: string, coverPath: string | null): string | null {
  return coverPath ? epubAssetUrl(bookId, coverPath) : null;
}
