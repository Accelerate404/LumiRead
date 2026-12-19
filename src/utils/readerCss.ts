/**
 * 阅读器排版引擎的纯计算部分：把当前窗口尺寸与排版偏好换算成
 * iframe 内需要注入的 CSS 与分页度量参数。
 */
import type { ColumnMode, FontChoice, ReadingMode, ThemeId } from "../types";
import type { ReaderSettings } from "../stores/settingsStore";
import { clamp } from "./format";

/** 从宿主 `<html>` 上读取当前主题的 CSS 变量（单一数据源：src/index.css）。 */
export interface ThemeTokens {
  bg: string;
  ink: string;
  muted: string;
  faint: string;
  line: string;
  lineStrong: string;
  accent: string;
  accentSoft: string;
  selection: string;
}

export function readThemeTokens(): ThemeTokens {
  const style = getComputedStyle(document.documentElement);
  const get = (name: string) => style.getPropertyValue(name).trim();
  return {
    bg: get("--bg"),
    ink: get("--ink"),
    muted: get("--muted"),
    faint: get("--faint"),
    line: get("--line"),
    lineStrong: get("--line-strong"),
    accent: get("--accent"),
    accentSoft: get("--accent-soft"),
    selection: get("--selection"),
  };
}

/** 底部进度条占用的高度（px），分页/滚动布局都会为其预留底部留白。 */
export const BOTTOM_BAR_HEIGHT = 40;

export interface LayoutInput {
  width: number;
  height: number;
  mode: ReadingMode;
  columns: ColumnMode;
  fontSize: number;
  pageMargin: number;
  /** 滚动模式阅读栏最大宽度 */
  contentWidth: number;
}

export interface ReaderLayout {
  mode: ReadingMode;
  columns: 1 | 2;
  /** 单页（单栏）宽度 */
  pageWidth: number;
  /** 分页时一屏可见的宽度（单栏 = pageWidth；双栏 = 2 栏 + 间距） */
  spreadWidth: number;
  /** 正文可用高度 */
  contentHeight: number;
  /** 栏间距 */
  gap: number;
  /** 每翻一页容器需要水平位移的距离 */
  step: number;
  padTop: number;
  padRight: number;
  padBottom: number;
  padLeft: number;
  /** 滚动模式正文栏宽度 */
  scrollWidth: number;
}

const SERIF_STACK =
  '"Newsreader", "Iowan Old Style", Georgia, "Songti SC", "SimSun", "Noto Serif CJK SC", serif';
const SANS_STACK =
  '"Inter", "SF Pro Text", "Segoe UI", "PingFang SC", "Microsoft YaHei", "Noto Sans CJK SC", sans-serif';

export function resolveFontCss(choice: FontChoice, customName: string): string {
  if (choice === "sans") {
    return SANS_STACK;
  }
  if (choice === "custom") {
    const cleaned = customName.replace(/["'\\;{}]/g, "").trim();
    if (cleaned) {
      return `"${cleaned}", "Songti SC", "SimSun", Georgia, serif`;
    }
  }
  return SERIF_STACK;
}

/**
 * 根据窗口尺寸与偏好计算布局。
 * - 分页：`#lr-pages` 为多栏容器（`column-width = pageWidth`），左右留白、单栏限宽居中；
 * - 滚动：正文单栏居中，宽度上限由 `contentWidth` 决定。
 */
export function computeReaderLayout(input: LayoutInput): ReaderLayout {
  const width = Math.max(320, input.width);
  const height = Math.max(240, input.height);
  const margin = clamp(input.pageMargin, 16, 140);
  const padTop = clamp(margin, 16, 120);
  const padBottom = padTop + BOTTOM_BAR_HEIGHT;

  if (input.mode === "scroll") {
    const available = Math.max(220, width - margin * 2);
    const scrollWidth = Math.min(available, clamp(input.contentWidth, 420, 1100));
    const extra = Math.max(0, (available - scrollWidth) / 2);
    return {
      mode: "scroll",
      columns: 1,
      pageWidth: scrollWidth,
      spreadWidth: scrollWidth,
      contentHeight: Math.max(160, height - padTop - padBottom),
      gap: 0,
      step: 0,
      padTop,
      padRight: margin + extra,
      padBottom,
      padLeft: margin + extra,
      scrollWidth,
    };
  }

  const available = Math.max(240, width - margin * 2);
  const contentHeight = Math.max(180, height - padTop - padBottom);
  const gap = Math.round(clamp(input.fontSize * 2.6, 36, 90));

  let columns: 1 | 2;
  if (input.columns === "single") {
    columns = 1;
  } else if (input.columns === "double") {
    columns = 2;
  } else {
    // 自动：宽屏（内容区 ≥ 860px）时双栏
    columns = available >= 860 ? 2 : 1;
  }
  // 可用宽度过窄时不允许双栏（每栏至少约 220px）
  if (columns === 2 && available < 560) {
    columns = 1;
  }

  let pageWidth: number;
  let spreadWidth: number;
  if (columns === 2) {
    spreadWidth = available;
    pageWidth = Math.floor((spreadWidth - gap) / 2);
  } else {
    pageWidth = Math.min(available, 720);
    spreadWidth = pageWidth;
  }
  const extra = Math.max(0, (available - spreadWidth) / 2);
  return {
    mode: "paged",
    columns,
    pageWidth,
    spreadWidth,
    contentHeight,
    gap,
    step: columns * (pageWidth + gap),
    padTop,
    padRight: margin + extra,
    padBottom,
    padLeft: margin + extra,
    scrollWidth: spreadWidth,
  };
}

export interface ReaderStyleInput {
  layout: ReaderLayout;
  settings: Pick<
    ReaderSettings,
    "fontFamily" | "customFontName" | "fontSize" | "lineHeight" | "paragraphSpacing"
  >;
  tokens: ThemeTokens;
  theme: ThemeId;
}

/**
 * 生成注入到 iframe `<style id="lr-style">` 的完整 CSS。
 * 所有关键规则带 `!important`，用于覆盖书籍自带的死板配色与字号
 * （例如暗夜主题下强制背景为墨色、正文为浅色，避免黑底黑字）。
 */
export function buildReaderStyle(input: ReaderStyleInput): string {
  const { layout, settings, tokens, theme } = input;
  const fontSize = clamp(settings.fontSize, 14, 28);
  const lineHeight = clamp(settings.lineHeight, 1.4, 2.2);
  const paragraph = clamp(settings.paragraphSpacing, 0, 2);
  const fontCss = resolveFontCss(settings.fontFamily, settings.customFontName);
  const dark = theme === "ink";
  const { bg, ink, lineStrong, accent, selection } = tokens;

  const common = `
:root { color-scheme: ${dark ? "dark" : "light"}; }
html { background: ${bg} !important; }
html, body {
  margin: 0 !important; padding: 0 !important; width: 100% !important; height: 100% !important;
  overflow: hidden !important; background-color: ${bg} !important; color: ${ink} !important;
}
body {
  font-family: ${fontCss} !important; font-size: ${fontSize}px !important;
  line-height: ${lineHeight} !important; font-weight: 400 !important;
  text-align: justify; text-justify: inter-ideograph; overflow-wrap: anywhere; word-break: break-word;
  -webkit-font-smoothing: antialiased; text-rendering: optimizeLegibility; hyphens: auto;
}
body * {
  color: ${ink} !important; background-color: transparent !important;
  font-family: inherit !important; line-height: inherit !important; font-size: 1em !important;
  text-shadow: none !important; letter-spacing: normal !important; text-indent: initial;
}
body h1 { font-size: 1.7em !important; line-height: 1.32 !important; font-weight: 600 !important; margin: 0.2em 0 0.7em !important; }
body h2 { font-size: 1.42em !important; line-height: 1.36 !important; font-weight: 600 !important; margin: 1.1em 0 0.6em !important; }
body h3 { font-size: 1.2em !important; font-weight: 600 !important; margin: 1em 0 0.5em !important; }
body h4 { font-size: 1.08em !important; font-weight: 600 !important; margin: 0.8em 0 0.4em !important; }
body h5, body h6 { font-size: 1em !important; font-weight: 600 !important; margin: 0.7em 0 0.35em !important; }
body small, body sub, body sup { font-size: 0.78em !important; }
body sub, body sup { line-height: 0 !important; }
body code, body pre, body kbd, body samp {
  font-family: ui-monospace, "SF Mono", "Cascadia Code", Consolas, monospace !important; font-size: 0.9em !important;
}
body pre { white-space: pre-wrap !important; }
body p { margin: 0 0 ${paragraph}em 0 !important; text-indent: 0 !important; }
body blockquote {
  margin: 1em 0 !important; padding: 0 0 0 1em !important; border-left: 2px solid ${lineStrong} !important;
}
body ul, body ol { margin: 0 0 ${paragraph}em !important; padding-left: 1.6em !important; }
body li { margin: 0.2em 0 !important; }
body a, body a * { color: ${accent} !important; text-decoration-color: ${accent} !important; cursor: pointer; }
body img, body svg, body video, body canvas, body image { max-width: 100% !important; height: auto !important; }
body img, body svg, body image { break-inside: avoid; }
${dark ? "/* Ink 暗夜：轻微压暗书籍内过亮的图片，与墨色底协调 */\n#lr-pages img, #lr-pages svg, #lr-pages image { filter: brightness(0.88) !important; }" : ""}
body table { max-width: 100% !important; width: auto !important; border-collapse: collapse !important; }
body td, body th { padding: 0.2em 0.45em !important; border-color: ${lineStrong} !important; }
body hr { border: 0 !important; border-top: 1px solid ${lineStrong} !important; margin: 1.2em 0 !important; }
::selection { background: ${selection} !important; color: ${ink} !important; }
`;

  const layoutCss =
    layout.mode === "paged"
      ? `
#lr-viewport {
  position: fixed !important; inset: 0 !important; overflow: hidden !important; box-sizing: border-box !important;
  padding: 0 !important; background: transparent !important;
}
/* 裁剪层：只显示正文内容区，避免相邻页的栏从左右留白处露出 */
#lr-clip {
  position: absolute !important; overflow: hidden !important;
  left: ${layout.padLeft}px !important; top: ${layout.padTop}px !important;
  width: ${layout.spreadWidth}px !important; height: ${layout.contentHeight}px !important;
}
#lr-pages {
  width: ${layout.spreadWidth}px !important; height: ${layout.contentHeight}px !important;
  column-width: ${layout.pageWidth}px !important; column-gap: ${layout.gap}px !important;
  column-fill: auto !important; overflow: visible !important;
  will-change: transform; transform: translateX(0px);
  transition: transform 190ms cubic-bezier(0.22, 0.61, 0.36, 1);
}
#lr-pages > *:first-child { margin-top: 0 !important; }
#lr-pages img, #lr-pages svg, #lr-pages image { max-height: ${layout.contentHeight}px !important; width: auto !important; }
`
      : `
#lr-viewport {
  position: fixed !important; inset: 0 !important; overflow-y: auto !important; overflow-x: hidden !important;
  box-sizing: border-box !important;
  padding: ${layout.padTop}px ${layout.padRight}px ${layout.padBottom}px ${layout.padLeft}px !important;
  background: transparent !important; scrollbar-width: thin; scrollbar-color: ${lineStrong} transparent;
}
#lr-clip { width: ${layout.scrollWidth}px !important; max-width: 100% !important; margin: 0 auto !important; overflow: visible !important; }
#lr-pages { width: 100% !important; margin: 0 !important; }
#lr-pages > *:first-child { margin-top: 0 !important; }
#lr-viewport::-webkit-scrollbar { width: 8px; }
#lr-viewport::-webkit-scrollbar-thumb { background: ${lineStrong}; border-radius: 999px; }
#lr-viewport::-webkit-scrollbar-track { background: transparent; }
`;

  return `${common}\n${layoutCss}\n${HIGHLIGHT_MARK_CSS}`;
}

/**
 * 高亮 mark 样式：4 种低饱和半透明荧光色，在明暗主题上均保持原文字可读。
 * 颜色与 `highlightAnchor.ts` 的 HIGHLIGHT_COLORS.mark 保持一致。
 */
const HIGHLIGHT_MARK_CSS = `
mark.lr-highlight {
  color: inherit !important; background-color: rgba(242, 212, 121, 0.45);
  border-radius: 2px; padding: 0 1px; cursor: pointer;
  box-decoration-break: clone; -webkit-box-decoration-break: clone;
}
mark.lr-highlight[data-color="yellow"] { background-color: rgba(242, 212, 121, 0.45) !important; }
mark.lr-highlight[data-color="mint"] { background-color: rgba(168, 213, 186, 0.45) !important; }
mark.lr-highlight[data-color="blue"] { background-color: rgba(169, 199, 232, 0.45) !important; }
mark.lr-highlight[data-color="pink"] { background-color: rgba(242, 184, 198, 0.45) !important; }
`;
