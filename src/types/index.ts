/** 全局领域类型：与 Rust 侧 serde 输出的 camelCase 结构一一对应。 */

export type ThemeId = "paper" | "sepia" | "sage" | "ink";

/** 阅读模式：仿纸书分页 / 沉浸滚动。 */
export type ReadingMode = "paged" | "scroll";

/** 分页模式下的分栏策略。 */
export type ColumnMode = "auto" | "single" | "double";

/** 阅读字体：系统衬线 / 系统无衬线 / 自定义字体名。 */
export type FontChoice = "serif" | "sans" | "custom";

/** 章节内的一次位置快照（用于底部进度条与恢复阅读）。 */
export interface ReaderPosition {
  /** 章节内位置比例 0..1（分页：page/(pages-1)；滚动：scrollTop/maxScroll），用于恢复。 */
  ratio: number;
  /** 章节阅读完成度 0..1（分页：(page+1)/pages；滚动：ratio）。 */
  completion: number;
  /** 分页模式下的页码（0 起）与总页数；滚动模式为 0 / 1。 */
  page: number;
  pages: number;
  mode: ReadingMode;
}

export interface Book {
  id: string;
  title: string;
  author: string;
  language: string;
  filePath: string;
  /** 封面图片在 EPUB 压缩包内的路径（配合 epubAssetUrl 使用）；无封面为 null。 */
  coverPath: string | null;
  totalChapters: number;
  addedAt: number;
  lastOpenedAt: number | null;
}

/** 目录条目（EPUB3 nav / EPUB2 NCX）。 */
export interface TocEntry {
  id: string;
  title: string;
  href: string;
  fragment: string | null;
  depth: number;
  /** 对应线性 spine 的章节序号；无法对应时为 null。 */
  chapterIndex: number | null;
}

/** 线性阅读顺序中的一章。 */
export interface SpineChapter {
  id: string;
  index: number;
  href: string;
  title: string;
  mediaType: string;
  /** 统一生成的 EPUB 自定义协议 URL，可直接用于 fetch / iframe。 */
  url: string;
}

export interface ReadingProgress {
  bookId: string;
  chapterIndex: number;
  scrollRatio: number;
  cfiOrOffset: string | null;
  updatedAt: number;
}

export interface Highlight {
  id: string;
  bookId: string;
  chapterIndex: number;
  text: string;
  translation: string | null;
  note: string | null;
  color: string;
  anchorJson: string;
  createdAt: number;
}

export interface VocabItem {
  id: string;
  wordOrPhrase: string;
  phonetic: string | null;
  translation: string;
  contextSentence: string | null;
  bookId: string | null;
  chapterIndex: number | null;
  sourceLang: string;
  targetLang: string;
  createdAt: number;
}

/** 4 种低饱和杂志感荧光高亮色。 */
export type HighlightColor = "yellow" | "mint" | "blue" | "pink";

/**
 * 高亮文本锚点：不依赖像素坐标，跨字号 / 窗口尺寸 / 单双栏 / 主题稳定还原。
 *
 * 三层冗余：
 * 1. 结构路径（startPath/endPath，相对 #lr-pages、忽略高亮 mark 的子索引）+ 文本节点内偏移；
 * 2. 绝对字符偏移（startChar/endChar，相对 #lr-pages.textContent；mark 包裹不改变 textContent，故稳定）；
 * 3. 选中文本 + 前后各 20 字符上下文指纹（兜底搜索）。
 */
export interface HighlightAnchor {
  version: 1;
  startPath: number[];
  startOffset: number;
  endPath: number[];
  endOffset: number;
  startChar: number;
  endChar: number;
  text: string;
  prefix: string;
  suffix: string;
}

/** 创建高亮的输入（前端构造，后端生成 id / createdAt / anchorJson）。 */
export interface CreateHighlightInput {
  bookId: string;
  chapterIndex: number;
  text: string;
  translation: string | null;
  note: string | null;
  color: HighlightColor;
  anchor: HighlightAnchor;
}

/** 收藏生词的输入。 */
export interface CreateVocabInput {
  wordOrPhrase: string;
  phonetic: string | null;
  translation: string;
  contextSentence: string | null;
  bookId: string | null;
  chapterIndex: number | null;
  sourceLang: string;
  targetLang: string;
}

/** 导出结果（写入的文件路径与条目数）。 */
export interface ExportResult {
  path: string;
  highlightCount: number;
  vocabCount: number;
}

/** 划词翻译：词典释义条目 */
export interface TranslateDefinition {
  partOfSpeech: string;
  meaning: string;
  example?: string;
}

/** 划词翻译结果（与 Rust translator::TranslateResult 的 camelCase 对应） */
export interface TranslateResult {
  original: string;
  detectedLang: string;      // "en" | "ja" | "zh-CN" | "auto" ...
  targetLang: string;
  translated: string;
  provider: string;          // "bingcn" | "google" | "bing" | "mymemory" | "libre" | "dictionary"
  cached: boolean;
  /**
   * 是否按「单词卡片」展示：后端查词分流命中（英文单词 / 短语）时为 true，整句翻译与画笔模式为 false。
   * 旧缓存 / 旧后端响应可能缺省该字段（serde default → false），使用处（isWordMode）需做运行时兜底。
   */
  wordMode: boolean;
  phonetic?: string;
  audioUrl?: string;
  definitions?: TranslateDefinition[];
  examples?: string[];
  notice?: string;           // 降级/状态提示
}

/** get_supported_languages 返回的语言项 */
export interface LanguageOption {
  code: string;
  name: string;              // 中文名，如 "英语"
  nativeName: string;        // 母语名，如 "English"
}

/** 翻译引擎偏好（自动 / Bing 中国 / Google / Bing / 备用） */
export type TranslateProviderChoice = "auto" | "bingcn" | "google" | "bing" | "fallback";

/** 选区矩形（宿主窗口客户区坐标 px） */
export interface SelectionRect {
  left: number; top: number; right: number; bottom: number; width: number; height: number;
}

/** iframe 内划选的文本与锚点（坐标已由 ChapterCanvas 换算为宿主窗口坐标） */
export interface TextSelection {
  text: string;              // 已 trim；超过 1500 字时已截断
  /**
   * 所有可见选区行矩形的并集（宿主窗口客户区坐标）：
   * left=min(left)、top=min(top)、right=max(right)、bottom=max(bottom)。
   * 单行选区时与 rect 相同；悬浮窗以它作为定位锚点，多行选区靠底部翻转时才能位于整个选区之上。
   */
  bounds: SelectionRect;
  rect: SelectionRect;       // 选区最后一行（可见行）相对宿主窗口的包围盒
  truncated: boolean;        // 是否因超过 1500 字而截断
  /** 当前选区的稳定文本锚点（用于一键高亮）；readSelection 时序列化。 */
  anchor: HighlightAnchor;
  /** 选区所在的完整上下文原句（用于收藏至生词本）。 */
  contextSentence: string;
}

export interface AppInfo {
  name: string;
  version: string;
  dbPath: string;
}

/** Rust AppError 序列化后的形状。 */
export interface AppErrorPayload {
  kind: string;
  message: string;
}
