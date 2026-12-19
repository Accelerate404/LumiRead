/**
 * 稳定文本高亮引擎：不依赖像素坐标的锚点序列化 / 还原 / 渲染。
 *
 * 核心不变性：用 `<mark>` 包裹文本节点**不会改变** `#lr-pages.textContent`，
 * 因此「绝对字符偏移」锚点跨字号 / 窗口尺寸 / 单双栏 / 主题 / 已有高亮都稳定。
 * 另叠加「忽略 mark 的结构路径」与「前后 20 字符上下文指纹」两层兜底。
 *
 * 所有 DOM 操作都作用于 iframe 内的 `#lr-pages` 根节点（传入的 root）。
 */
import type { HighlightAnchor, HighlightColor } from "../types";

/** 高亮 mark 的类名与 data 属性约定（ChapterCanvas / readerCss 共用）。 */
export const HIGHLIGHT_MARK_CLASS = "lr-highlight";
export const HIGHLIGHT_ID_ATTR = "data-highlight-id";
export const HIGHLIGHT_COLOR_ATTR = "data-color";

export interface HighlightColorMeta {
  id: HighlightColor;
  label: string;
  /** 操作条色点用的实色（低饱和）。 */
  swatch: string;
  /** iframe 内 mark 的半透明背景（在明暗主题上均可读）。 */
  mark: string;
}

export const HIGHLIGHT_COLORS: readonly HighlightColorMeta[] = [
  { id: "yellow", label: "淡黄", swatch: "#F2D479", mark: "rgba(242, 212, 121, 0.45)" },
  { id: "mint", label: "薄荷绿", swatch: "#A8D5BA", mark: "rgba(168, 213, 186, 0.45)" },
  { id: "blue", label: "浅雾蓝", swatch: "#A9C7E8", mark: "rgba(169, 199, 232, 0.45)" },
  { id: "pink", label: "樱花粉", swatch: "#F2B8C6", mark: "rgba(242, 184, 198, 0.45)" },
];

export function isHighlightColor(value: unknown): value is HighlightColor {
  return (
    typeof value === "string" &&
    (HIGHLIGHT_COLORS as readonly HighlightColorMeta[]).some((c) => c.id === value)
  );
}

export function highlightColorMeta(color: string): HighlightColorMeta {
  return (
    (HIGHLIGHT_COLORS as readonly HighlightColorMeta[]).find((c) => c.id === color) ??
    HIGHLIGHT_COLORS[0]
  );
}

const CONTEXT_CHARS = 20;
const SENTENCE_MAX_CHARS = 400;

function isMark(node: Node): boolean {
  return (
    node.nodeType === Node.ELEMENT_NODE &&
    (node as Element).classList.contains(HIGHLIGHT_MARK_CLASS)
  );
}

/**
 * 「逻辑子节点」：把 mark 元素视为透明，展平为其子节点。
 * 这样无论是否已存在高亮，同一文本节点的逻辑路径都一致。
 */
function logicalChildren(parent: Node): Node[] {
  const out: Node[] = [];
  for (const child of Array.from(parent.childNodes)) {
    if (isMark(child)) {
      out.push(...logicalChildren(child));
    } else {
      out.push(child);
    }
  }
  return out;
}

/** 最近的「逻辑父节点」：向上跳过 mark，直到 root 或非 mark 元素。 */
function logicalParent(node: Node, root: Node): Node | null {
  let cur: Node | null = node.parentNode;
  while (cur && cur !== root && isMark(cur)) {
    cur = cur.parentNode;
  }
  return cur;
}

/** 计算 node 相对 root 的「忽略 mark」子索引路径。 */
function logicalPath(root: Node, node: Node): number[] | null {
  const path: number[] = [];
  let cur: Node | null = node;
  while (cur && cur !== root) {
    const parent = logicalParent(cur, root);
    if (!parent) {
      return null;
    }
    const index = logicalChildren(parent).indexOf(cur);
    if (index < 0) {
      return null;
    }
    path.push(index);
    cur = parent;
  }
  return cur === root ? path.reverse() : null;
}

/** 按逻辑路径还原节点。 */
function resolveLogicalPath(root: Node, path: number[]): Node | null {
  let cur: Node = root;
  for (const index of path) {
    const children = logicalChildren(cur);
    const next = children[index];
    if (!next) {
      return null;
    }
    cur = next;
  }
  return cur;
}

/** (container, offset) 点相对 root 文本起点的绝对字符偏移。 */
function charOffsetOfPoint(root: Node, container: Node, offset: number): number {
  const doc = root.ownerDocument;
  if (!doc) {
    return 0;
  }
  const range = doc.createRange();
  range.selectNodeContents(root);
  try {
    range.setEnd(container, offset);
  } catch {
    return 0;
  }
  return range.toString().length;
}

function normalizeText(text: string): string {
  return text.replace(/\s+/g, " ").trim();
}

/** 收集 root 下所有文本节点（文档序）。 */
function textNodes(root: Node): Text[] {
  const doc = root.ownerDocument;
  if (!doc) {
    return [];
  }
  const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const out: Text[] = [];
  let node = walker.nextNode();
  while (node) {
    out.push(node as Text);
    node = walker.nextNode();
  }
  return out;
}

/** 由绝对字符偏移构造 Range（mark 不改变 textContent，故偏移稳定）。 */
function rangeFromCharOffsets(root: Node, startChar: number, endChar: number): Range | null {
  const doc = root.ownerDocument;
  if (!doc || endChar <= startChar) {
    return null;
  }
  let cum = 0;
  let startNode: Text | null = null;
  let startOffset = 0;
  let endNode: Text | null = null;
  let endOffset = 0;
  for (const node of textNodes(root)) {
    const len = node.textContent?.length ?? 0;
    if (startNode === null && cum + len >= startChar) {
      startNode = node;
      startOffset = Math.min(startChar - cum, len);
    }
    if (endNode === null && cum + len >= endChar) {
      endNode = node;
      endOffset = Math.min(endChar - cum, len);
      break;
    }
    cum += len;
  }
  if (!startNode || !endNode) {
    return null;
  }
  const range = doc.createRange();
  try {
    range.setStart(startNode, startOffset);
    range.setEnd(endNode, endOffset);
  } catch {
    return null;
  }
  return range.collapsed ? null : range;
}

/** 上下文指纹兜底：优先 prefix+text+suffix 精确匹配，其次按上下文择优选 text 的出现位置。 */
function rangeFromFingerprint(root: Node, anchor: HighlightAnchor): Range | null {
  const full = root.textContent ?? "";
  const text = anchor.text;
  if (!text) {
    return null;
  }
  const exact = anchor.prefix + text + anchor.suffix;
  let startChar = -1;
  const exactIndex = full.indexOf(exact);
  if (exactIndex >= 0) {
    startChar = exactIndex + anchor.prefix.length;
  } else {
    // 收集 text 的所有出现，按前后上下文与指纹的相似度择优
    let best = -1;
    let bestScore = -1;
    let index = full.indexOf(text);
    while (index >= 0) {
      const before = full.slice(Math.max(0, index - CONTEXT_CHARS), index);
      const after = full.slice(index + text.length, index + text.length + CONTEXT_CHARS);
      const score =
        commonSuffixLength(before, anchor.prefix) + commonPrefixLength(after, anchor.suffix);
      if (score > bestScore) {
        bestScore = score;
        best = index;
      }
      index = full.indexOf(text, index + 1);
    }
    startChar = best;
  }
  if (startChar < 0) {
    return null;
  }
  return rangeFromCharOffsets(root, startChar, startChar + text.length);
}

function commonSuffixLength(a: string, b: string): number {
  let n = 0;
  while (n < a.length && n < b.length && a[a.length - 1 - n] === b[b.length - 1 - n]) {
    n += 1;
  }
  return n;
}

function commonPrefixLength(a: string, b: string): number {
  let n = 0;
  while (n < a.length && n < b.length && a[n] === b[n]) {
    n += 1;
  }
  return n;
}

/**
 * 把当前选区 Range 序列化为稳定锚点。失败（空选区 / 无 root）返回 null。
 */
export function serializeRange(root: HTMLElement, range: Range): HighlightAnchor | null {
  if (range.collapsed) {
    return null;
  }
  const text = range.toString();
  if (!text.trim()) {
    return null;
  }
  const startChar = charOffsetOfPoint(root, range.startContainer, range.startOffset);
  const endChar = charOffsetOfPoint(root, range.endContainer, range.endOffset);
  if (endChar <= startChar) {
    return null;
  }
  const full = root.textContent ?? "";
  const startPath = logicalPath(root, range.startContainer) ?? [];
  const endPath = logicalPath(root, range.endContainer) ?? [];
  return {
    version: 1,
    startPath,
    startOffset: range.startOffset,
    endPath,
    endOffset: range.endOffset,
    startChar,
    endChar,
    text,
    prefix: full.slice(Math.max(0, startChar - CONTEXT_CHARS), startChar),
    suffix: full.slice(endChar, endChar + CONTEXT_CHARS),
  };
}

/**
 * 还原锚点为 Range：结构路径 → 绝对字符偏移 → 上下文指纹，三层兜底。
 * 每层都用选中文本（忽略空白差异）校验，确保贴合原文。
 */
export function resolveAnchor(root: HTMLElement, anchor: HighlightAnchor): Range | null {
  const doc = root.ownerDocument;
  if (!doc || !anchor || anchor.version !== 1) {
    return null;
  }
  const expected = normalizeText(anchor.text);
  const matches = (range: Range | null): Range | null => {
    if (!range || range.collapsed) {
      return null;
    }
    return normalizeText(range.toString()) === expected ? range : null;
  };

  // 1) 结构路径（忽略 mark）+ 文本节点内偏移
  if (anchor.startPath.length > 0 && anchor.endPath.length > 0) {
    const startNode = resolveLogicalPath(root, anchor.startPath);
    const endNode = resolveLogicalPath(root, anchor.endPath);
    if (
      startNode &&
      endNode &&
      startNode.nodeType === Node.TEXT_NODE &&
      endNode.nodeType === Node.TEXT_NODE
    ) {
      const range = doc.createRange();
      try {
        range.setStart(startNode, Math.min(anchor.startOffset, startNode.textContent?.length ?? 0));
        range.setEnd(endNode, Math.min(anchor.endOffset, endNode.textContent?.length ?? 0));
        const ok = matches(range);
        if (ok) {
          return ok;
        }
      } catch {
        // 落到下一层
      }
    }
  }

  // 2) 绝对字符偏移
  const byOffset = matches(rangeFromCharOffsets(root, anchor.startChar, anchor.endChar));
  if (byOffset) {
    return byOffset;
  }

  // 3) 上下文指纹
  return matches(rangeFromFingerprint(root, anchor));
}

/** 把 Range 内的文本逐文本节点包裹进 mark（支持跨元素 / 跨节点选区）。 */
export function applyHighlight(
  root: HTMLElement,
  range: Range,
  id: string,
  color: HighlightColor,
): void {
  const doc = root.ownerDocument;
  if (!doc || range.collapsed) {
    return;
  }
  const nodes = textNodes(root).filter(
    (node) => (node.textContent?.length ?? 0) > 0 && range.intersectsNode(node),
  );
  for (const node of nodes) {
    const portion = doc.createRange();
    portion.selectNodeContents(node);
    // 把文本节点范围裁剪到选区之内
    if (portion.compareBoundaryPoints(Range.START_TO_START, range) < 0) {
      portion.setStart(range.startContainer, range.startOffset);
    }
    if (portion.compareBoundaryPoints(Range.END_TO_END, range) > 0) {
      portion.setEnd(range.endContainer, range.endOffset);
    }
    if (portion.collapsed) {
      continue;
    }
    const mark = doc.createElement("mark");
    mark.className = HIGHLIGHT_MARK_CLASS;
    mark.setAttribute(HIGHLIGHT_ID_ATTR, id);
    mark.setAttribute(HIGHLIGHT_COLOR_ATTR, color);
    try {
      portion.surroundContents(mark);
    } catch {
      const frag = portion.extractContents();
      mark.appendChild(frag);
      portion.insertNode(mark);
    }
  }
}

/** 解开某个高亮的所有 mark（合并相邻文本节点，恢复原始结构）。 */
export function removeHighlight(root: HTMLElement, id: string): void {
  const doc = root.ownerDocument;
  if (!doc) {
    return;
  }
  const marks = Array.from(
    root.querySelectorAll(`mark.${HIGHLIGHT_MARK_CLASS}[${HIGHLIGHT_ID_ATTR}="${cssEscape(id)}"]`),
  );
  const parents = new Set<Node>();
  for (const mark of marks) {
    const parent = mark.parentNode;
    if (!parent) {
      continue;
    }
    while (mark.firstChild) {
      parent.insertBefore(mark.firstChild, mark);
    }
    parent.removeChild(mark);
    parents.add(parent);
  }
  for (const parent of parents) {
    parent.normalize();
  }
}

/** 修改某个高亮的颜色（更新所有 mark 的 data-color）。 */
export function updateHighlightColor(root: HTMLElement, id: string, color: HighlightColor): void {
  const marks = root.querySelectorAll(
    `mark.${HIGHLIGHT_MARK_CLASS}[${HIGHLIGHT_ID_ATTR}="${cssEscape(id)}"]`,
  );
  marks.forEach((mark) => mark.setAttribute(HIGHLIGHT_COLOR_ATTR, color));
}

export interface HighlightRenderItem {
  id: string;
  color: string;
  anchorJson: string;
}

/** 清空现有 mark 后按锚点重新渲染全部高亮（章节加载 / 高亮集合变化时调用）。 */
export function applyAllHighlights(root: HTMLElement, highlights: HighlightRenderItem[]): void {
  const doc = root.ownerDocument;
  if (!doc) {
    return;
  }
  // 先解开所有 mark，回到干净 DOM
  const existing = Array.from(root.querySelectorAll(`mark.${HIGHLIGHT_MARK_CLASS}`));
  const parents = new Set<Node>();
  for (const mark of existing) {
    const parent = mark.parentNode;
    if (!parent) {
      continue;
    }
    while (mark.firstChild) {
      parent.insertBefore(mark.firstChild, mark);
    }
    parent.removeChild(mark);
    parents.add(parent);
  }
  for (const parent of parents) {
    parent.normalize();
  }

  for (const item of highlights) {
    let anchor: HighlightAnchor;
    try {
      anchor = JSON.parse(item.anchorJson) as HighlightAnchor;
    } catch {
      continue;
    }
    const range = resolveAnchor(root, anchor);
    if (range) {
      applyHighlight(root, range, item.id, isHighlightColor(item.color) ? item.color : "yellow");
    }
  }
}

/** 提取选区所在的完整上下文原句（用于收藏生词）。 */
export function extractContextSentence(root: HTMLElement, range: Range): string {
  const full = root.textContent ?? "";
  const startChar = charOffsetOfPoint(root, range.startContainer, range.startOffset);
  const endChar = charOffsetOfPoint(root, range.endContainer, range.endOffset);
  const terminators = "。．！？!?;；\n";
  const isTerminator = (ch: string) => terminators.includes(ch);

  let start = startChar;
  while (start > 0 && !isTerminator(full[start - 1])) {
    start -= 1;
  }
  let end = endChar;
  while (end < full.length && !isTerminator(full[end])) {
    end += 1;
  }
  if (end < full.length) {
    end += 1; // 包含句末标点
  }
  let sentence = full.slice(start, end).replace(/\s+/g, " ").trim();
  if (sentence.length > SENTENCE_MAX_CHARS) {
    // 超长段落：以选区为中心截取窗口
    const center = Math.floor((startChar + endChar) / 2) - start;
    const half = Math.floor(SENTENCE_MAX_CHARS / 2);
    const from = Math.max(0, center - half);
    sentence = sentence.slice(from, from + SENTENCE_MAX_CHARS).trim();
  }
  return sentence;
}

/** 从事件目标向上查找高亮 mark。 */
export function findHighlightMark(target: EventTarget | null): HTMLElement | null {
  // 注意：目标可能来自 iframe（不同 realm），不能用宿主 `instanceof Element` 判断，
  // 否则跨文档恒为 false。改用鸭子类型（closest 是函数）兼容跨 realm 元素。
  if (target && typeof (target as Element).closest === "function") {
    return (target as Element).closest(`mark.${HIGHLIGHT_MARK_CLASS}`) as HTMLElement | null;
  }
  return null;
}

/** 极简 CSS 属性值转义（id 为 uuid，安全字符为主，防御性处理引号与反斜杠）。 */
function cssEscape(value: string): string {
  return value.replace(/["\\]/g, "\\$&");
}
