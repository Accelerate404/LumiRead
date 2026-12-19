/**
 * 章节 XHTML 预处理：把通过 `epub://` 协议取回的章节 HTML 清洗、重写为可注入
 * 受控 `<iframe>`（srcdoc）的安全文档。
 *
 * 处理内容：
 * 1. 移除 `<script>`、表单、`<iframe>`、`meta[http-equiv]` 等可执行/危险元素；
 * 2. 清除所有 `on*` 事件属性与 `javascript:` 伪协议（iframe 与宿主同源，必须严格净化）；
 * 3. 把图片、样式表、字体、SVG 引用等资源地址重写为 `epub://` 绝对 URL；
 * 4. 把 `<a>` 链接改写为 `data-lr-href` / `data-lr-fragment`，由阅读器接管跳转；
 * 5. 注入 `<base href="章节目录/">`，使书籍 CSS 里的相对 `url(...)` 仍能正确解析；
 * 6. 用 `#lr-viewport > #lr-pages` 包裹正文，供分页/滚动布局引擎使用。
 */
import { epubAssetUrl, epubChapterBaseUrl } from "./epubUrl";

export interface PreparedChapterOptions {
  bookId: string;
  chapterHref: string;
}

/** 外部协议（http:、mailto:、data:、// 等）判定；用于区分 EPUB 内部引用。 */
const EXTERNAL_PATTERN = /^(?:[a-z][a-z0-9+.-]*:|\/\/)/i;

/** 需要重写地址的元素属性清单。 */
const RESOURCE_ATTRS: ReadonlyArray<[string, string]> = [
  ["img", "src"],
  ["image", "href"],
  ["image", "xlink:href"],
  ["link", "href"],
  ["source", "src"],
  ["video", "src"],
  ["video", "poster"],
  ["audio", "src"],
  ["track", "src"],
  ["use", "href"],
  ["use", "xlink:href"],
];

const DANGEROUS_SELECTOR = [
  "script",
  "iframe",
  "frame",
  "frameset",
  "object",
  "embed",
  "form",
  "input",
  "button",
  "select",
  "textarea",
  "meta[http-equiv]",
  "base",
  "link[rel~='import']",
].join(", ");

function chapterDir(href: string): string {
  const slash = href.lastIndexOf("/");
  return slash >= 0 ? href.slice(0, slash) : "";
}

export function safeDecode(value: string): string {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

function splitRef(rawRef: string): { path: string; fragment: string | null } {
  const trimmed = rawRef.trim();
  const hashIndex = trimmed.indexOf("#");
  const pathWithQuery = hashIndex >= 0 ? trimmed.slice(0, hashIndex) : trimmed;
  const rawFragment = hashIndex >= 0 ? trimmed.slice(hashIndex + 1) : "";
  const queryIndex = pathWithQuery.indexOf("?");
  const path = queryIndex >= 0 ? pathWithQuery.slice(0, queryIndex) : pathWithQuery;
  return { path, fragment: rawFragment ? rawFragment : null };
}

/**
 * 把 EPUB 内部引用解析为 ZIP 内规范路径；外部 URL、空引用、越界路径返回 null。
 * 与 Rust 侧 `epub::path::resolve_href` 语义一致（`..` 只能回退到 ZIP 根，不可越界）。
 */
export function resolveZipPath(baseDir: string, rawRef: string): string | null {
  const { path } = splitRef(rawRef);
  const trimmed = path.trim();
  if (!trimmed || EXTERNAL_PATTERN.test(trimmed)) {
    return null;
  }
  const decoded = safeDecode(trimmed).replace(/\\/g, "/");
  const segments: string[] = [];
  if (!decoded.startsWith("/")) {
    for (const part of baseDir.split("/")) {
      if (!part || part === ".") {
        continue;
      }
      if (part === ".." || part.includes(":") || /[\u0000-\u001f]/.test(part)) {
        return null;
      }
      segments.push(part);
    }
  }
  for (const part of decoded.split("/")) {
    if (!part || part === ".") {
      continue;
    }
    if (part === "..") {
      if (segments.length === 0) {
        return null;
      }
      segments.pop();
      continue;
    }
    if (part.includes(":") || /[\u0000-\u001f]/.test(part)) {
      return null;
    }
    segments.push(part);
  }
  return segments.length > 0 ? segments.join("/") : null;
}

function escapeAttr(value: string): string {
  return value
    .replace(/&/g, "&amp;")
    .replace(/"/g, "&quot;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
}

/** 生成可直接赋给 `iframe.srcdoc` 的完整 HTML 文档。 */
export function prepareChapterHtml(rawHtml: string, options: PreparedChapterOptions): string {
  const { bookId, chapterHref } = options;
  const baseDir = chapterDir(chapterHref);
  const doc = new DOMParser().parseFromString(rawHtml, "text/html");

  // 1) 移除可执行/危险元素
  doc.querySelectorAll(DANGEROUS_SELECTOR).forEach((el) => el.remove());

  // 2) 清除事件属性与 javascript: 伪协议
  doc.querySelectorAll("*").forEach((el) => {
    for (const attr of Array.from(el.attributes)) {
      const name = attr.name.toLowerCase();
      if (name.startsWith("on") || name === "srcdoc") {
        el.removeAttribute(attr.name);
        continue;
      }
      if (/^\s*javascript:/i.test(attr.value)) {
        el.removeAttribute(attr.name);
      }
    }
  });

  // 3) 重写资源地址为 epub 协议绝对 URL（避免依赖 iframe 当前地址）
  for (const [tag, attr] of RESOURCE_ATTRS) {
    // 注意：`xlink:href` 等带冒号的属性名不能直接写进 CSS 选择器，这里按标签遍历后判断属性。
    doc.querySelectorAll(tag).forEach((el) => {
      if (!el.hasAttribute(attr)) {
        return;
      }
      const raw = el.getAttribute(attr);
      if (!raw) {
        return;
      }
      const value = raw.trim();
      if (value.startsWith("data:") || value.startsWith("#")) {
        return;
      }
      const resolved = resolveZipPath(baseDir, value);
      if (resolved) {
        el.setAttribute(attr, epubAssetUrl(bookId, resolved));
        return;
      }
      // 外部资源离线不可用，且避免向网络泄漏：直接去掉地址。
      if (EXTERNAL_PATTERN.test(value)) {
        el.removeAttribute(attr);
      }
    });
  }

  // 4) 链接改写：内部链接 → data-lr-href；同页锚点 → data-lr-fragment；外部链接 → data-lr-external
  doc.querySelectorAll("a[href]").forEach((anchor) => {
    const raw = anchor.getAttribute("href") ?? "";
    const value = raw.trim();
    if (!value) {
      return;
    }
    if (value.startsWith("#")) {
      const fragment = value.slice(1);
      if (fragment) {
        anchor.setAttribute("data-lr-fragment", fragment);
        anchor.setAttribute("href", "#");
      }
      return;
    }
    const resolved = resolveZipPath(baseDir, value);
    const { fragment } = splitRef(value);
    if (resolved) {
      anchor.setAttribute("data-lr-href", resolved);
      if (fragment) {
        anchor.setAttribute("data-lr-fragment", fragment);
      }
      anchor.setAttribute("href", "#");
      return;
    }
    if (EXTERNAL_PATTERN.test(value)) {
      anchor.setAttribute("data-lr-external", value);
      anchor.setAttribute("href", "#");
    }
  });

  // 5) 收集书籍样式（样式表链接与内联 style）
  const headStyles = Array.from(doc.querySelectorAll("link[rel~='stylesheet'], style"))
    .map((el) => el.outerHTML)
    .join("\n");

  // 保留 body 的 class / id / lang / dir 等属性（部分书籍 CSS 以 body 类名定位），去掉事件与内联样式。
  const bodyAttributes = Array.from(doc.body.attributes)
    .filter((attr) => {
      const name = attr.name.toLowerCase();
      return !name.startsWith("on") && name !== "style";
    })
    .map((attr) => `${attr.name}="${escapeAttr(attr.value)}"`)
    .join(" ");

  const baseHref = epubChapterBaseUrl(bookId, chapterHref);

  return [
    "<!doctype html>",
    '<html lang="zh-CN">',
    "<head>",
    '<meta charset="utf-8">',
    `<base href="${escapeAttr(baseHref)}">`,
    headStyles,
    '<style id="lr-style"></style>',
    "</head>",
    `<body${bodyAttributes ? ` ${bodyAttributes}` : ""}>`,
    '<div id="lr-viewport">',
    '<div id="lr-clip">',
    '<div id="lr-pages">',
    doc.body.innerHTML,
    "</div>",
    "</div>",
    "</div>",
    "</body>",
    "</html>",
  ].join("");
}
