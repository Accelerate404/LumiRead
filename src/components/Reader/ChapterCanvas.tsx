import {
  forwardRef,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";

import type { Highlight, ReaderPosition, ReadingMode, SelectionRect, TextSelection } from "../../types";
import type { ReaderSettings } from "../../stores/settingsStore";
import { prepareChapterHtml } from "../../utils/epubChapter";
import { clamp } from "../../utils/format";
import {
  applyAllHighlights,
  extractContextSentence,
  findHighlightMark,
  serializeRange,
} from "../../utils/highlightAnchor";
import {
  buildReaderStyle,
  computeReaderLayout,
  readThemeTokens,
  type ReaderLayout,
} from "../../utils/readerCss";

export type InitialPosition =
  | { kind: "ratio"; ratio: number }
  | { kind: "start" }
  | { kind: "end" };

export interface ChapterCanvasHandle {
  /** 跳到当前章节内的锚点（CFI 片段 / id / name）。 */
  goToFragment: (fragment: string) => void;
  /** 按 0..1 的章节内位置比例跳转。 */
  goToRatio: (ratio: number) => void;
  /** 清空 iframe 内当前选区（不回调 onSelection，由父组件同步自身状态）。 */
  clearSelection: () => void;
  /** 滚动到某个高亮 mark（用于从笔记本跳回精确位置）。 */
  scrollToHighlight: (id: string) => void;
}

export interface ChapterCanvasProps {
  bookId: string;
  chapterHref: string;
  chapterUrl: string;
  /** 章节加载完成后要恢复到的位置（跨章切换时 start / end，首次打开为 ratio）。 */
  initialPosition: InitialPosition;
  initialFragment?: string | null;
  settings: ReaderSettings;
  onProgress: (position: ReaderPosition) => void;
  /** 请求翻出本章边界（-1 上一章，+1 下一章）。 */
  onBoundary: (direction: -1 | 1) => void;
  /** 点击了书内指向其他章节/文件的链接。 */
  onInternalLink: (href: string, fragment: string | null) => void;
  /** 鼠标在 iframe 内容区移动（换算成窗口坐标的 clientY）。 */
  onActivity: (clientY: number) => void;
  /** 完成一次带过渡的翻页（用于自动淡出工具栏）。 */
  onPageTurn: () => void;
  /** 划词选区变化（null 表示选区被清空）；未提供时不监听选区。 */
  onSelection?: (selection: TextSelection | null) => void;
  /** 当前章节的高亮集合（加载/变化时渲染到 iframe DOM）。 */
  highlights?: Highlight[];
  /** 点击了已高亮文本（无选区时）；rect 为 mark 的宿主窗口坐标。 */
  onHighlightClick?: (id: string, rect: SelectionRect) => void;
  onEscape?: () => void;
}

interface Runtime {
  doc: Document | null;
  win: Window | null;
  styleEl: HTMLStyleElement | null;
  viewportEl: HTMLElement | null;
  clipEl: HTMLElement | null;
  pagesEl: HTMLElement | null;
  layout: ReaderLayout | null;
  page: number;
  pages: number;
  /** 章节内位置比例（0..1，1 表示章末），用于恢复与保存。 */
  ratio: number;
  /** 章节阅读完成度（0..1）。 */
  completion: number;
  mode: ReadingMode;
  ready: boolean;
  pending: InitialPosition | null;
  pendingFragment: string | null;
  detach: (() => void) | null;
  scrollTrail: number | null;
  lastScrollEmit: number;
  lastWheelTurn: number;
  wheelAccum: number;
  /** 划词读取防抖计时器。 */
  selectionTimer: number | null;
  /** 上一次通知给父组件的选区（文本 + rect / bounds 坐标去重）；null 表示上次通知的是空选区。 */
  lastSelection: SelectionSnapshot | null;
  /** relayout 自身设置的 scrollTop，用于区分程序性恢复滚动与用户滚动。 */
  layoutScrollTop: number | null;
}

/** 选区去重快照：与 TextSelection 的文本 / rect / bounds 对应，存副本避免后续变动。 */
interface SelectionSnapshot {
  text: string;
  rect: SelectionRect;
  bounds: SelectionRect;
}

/** 两个矩形的四条边差值都小于 1px 才视为同一个矩形（过滤亚像素抖动导致的重复通知）。 */
function sameRect(a: SelectionRect, b: SelectionRect): boolean {
  return (
    Math.abs(a.left - b.left) < 1 &&
    Math.abs(a.top - b.top) < 1 &&
    Math.abs(a.right - b.right) < 1 &&
    Math.abs(a.bottom - b.bottom) < 1
  );
}

function createRuntime(): Runtime {
  return {
    doc: null,
    win: null,
    styleEl: null,
    viewportEl: null,
    clipEl: null,
    pagesEl: null,
    layout: null,
    page: 0,
    pages: 1,
    ratio: 0,
    completion: 0,
    mode: "paged",
    ready: false,
    pending: null,
    pendingFragment: null,
    detach: null,
    scrollTrail: null,
    lastScrollEmit: 0,
    lastWheelTurn: 0,
    wheelAccum: 0,
    selectionTimer: null,
    lastSelection: null,
    layoutScrollTop: null,
  };
}

const WHEEL_PAGE_THRESHOLD = 36;
const WHEEL_TURN_COOLDOWN_MS = 260;
const SCROLL_BOUNDARY_THRESHOLD = 160;
/** 选区读取防抖（毫秒）：避免拖选过程中频繁通知父组件。 */
const SELECTION_DEBOUNCE_MS = 150;
/** 选区文本上限（按 Unicode 码点计，避免截断代理对）。 */
const SELECTION_MAX_CHARS = 1500;

/**
 * EPUB 章节画布：通过 `epub://` 协议 fetch 章节 XHTML，净化后写入受控 iframe（srcdoc，同源但
 * 禁用脚本），在 iframe 文档内注入主题/排版样式，并实现两种阅读模式：
 * - paged：CSS `column-width` 多栏横向分页，按页位移 `translateX`；
 * - scroll：纵向连续滚动。
 * 所有键盘、滚轮、点击边缘翻页与跨章边界事件都在这里统一处理。
 */
export const ChapterCanvas = forwardRef<ChapterCanvasHandle, ChapterCanvasProps>(
  function ChapterCanvas(props, ref) {
    const { bookId, chapterHref, chapterUrl, settings, initialPosition, initialFragment, highlights } =
      props;
    const iframeRef = useRef<HTMLIFrameElement>(null);
    const rtRef = useRef<Runtime>(createRuntime());
    const propsRef = useRef(props);
    propsRef.current = props;
    const initialRef = useRef({ initialPosition, initialFragment });
    initialRef.current = { initialPosition, initialFragment };

    const [srcdoc, setSrcdoc] = useState<string>("");
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);
    const [reloadToken, setReloadToken] = useState(0);

    const emitProgress = () => {
      const rt = rtRef.current;
      propsRef.current.onProgress({
        ratio: rt.ratio,
        completion: rt.completion,
        page: rt.page,
        pages: rt.pages,
        mode: rt.mode,
      });
    };

    const detachDocListeners = () => {
      const rt = rtRef.current;
      if (rt.scrollTrail !== null) {
        window.clearTimeout(rt.scrollTrail);
        rt.scrollTrail = null;
      }
      if (rt.selectionTimer !== null) {
        window.clearTimeout(rt.selectionTimer);
        rt.selectionTimer = null;
      }
      rt.lastSelection = null;
      rt.layoutScrollTop = null;
      if (rt.detach) {
        rt.detach();
        rt.detach = null;
      }
    };

    const applyTransform = (page: number, animate: boolean) => {
      const rt = rtRef.current;
      const el = rt.pagesEl;
      const layout = rt.layout;
      if (!el || !layout) {
        return;
      }
      const x = -page * layout.step;
      if (animate) {
        el.style.transform = `translateX(${x}px)`;
      } else {
        el.style.transition = "none";
        el.style.transform = `translateX(${x}px)`;
        void el.offsetWidth;
        el.style.transition = "";
      }
    };

    const setPage = (target: number, animate: boolean) => {
      const rt = rtRef.current;
      if (!rt.ready) {
        return;
      }
      const next = clamp(Math.round(target), 0, Math.max(0, rt.pages - 1));
      const changed = next !== rt.page;
      rt.page = next;
      applyTransform(next, animate);
      rt.ratio = rt.pages > 1 ? next / (rt.pages - 1) : 1;
      rt.completion = rt.pages > 0 ? (next + 1) / rt.pages : 1;
      emitProgress();
      if (animate && changed) {
        propsRef.current.onPageTurn();
      }
    };

    const emitScrollPosition = (force: boolean) => {
      const rt = rtRef.current;
      const vp = rt.viewportEl;
      if (!vp || rt.mode !== "scroll" || !rt.ready) {
        return;
      }
      const now = performance.now();
      if (!force && now - rt.lastScrollEmit < 70) {
        return;
      }
      rt.lastScrollEmit = now;
      const max = Math.max(0, vp.scrollHeight - vp.clientHeight);
      const ratio = max > 0 ? clamp(vp.scrollTop / max, 0, 1) : 1;
      rt.ratio = ratio;
      rt.completion = ratio;
      rt.page = 0;
      rt.pages = 1;
      emitProgress();
    };

    const jumpToEdge = (edge: "start" | "end") => {
      const rt = rtRef.current;
      if (!rt.ready) {
        return;
      }
      if (rt.mode === "paged") {
        setPage(edge === "start" ? 0 : rt.pages - 1, true);
      } else if (rt.viewportEl) {
        rt.viewportEl.scrollTo({
          top: edge === "start" ? 0 : rt.viewportEl.scrollHeight,
          behavior: "smooth",
        });
      }
    };

    const goToRatio = (ratio: number) => {
      const rt = rtRef.current;
      if (!rt.ready) {
        return;
      }
      const target = clamp(ratio, 0, 1);
      if (rt.mode === "paged") {
        setPage(Math.round(target * Math.max(0, rt.pages - 1)), true);
      } else if (rt.viewportEl) {
        const vp = rt.viewportEl;
        const max = Math.max(0, vp.scrollHeight - vp.clientHeight);
        vp.scrollTo({ top: Math.round(target * max), behavior: "smooth" });
      }
    };

    const goToFragment = (fragment: string) => {
      const rt = rtRef.current;
      const doc = rt.doc;
      if (!doc || !rt.ready) {
        return;
      }
      let decoded = fragment;
      try {
        decoded = decodeURIComponent(fragment);
      } catch {
        // 保留原始 fragment
      }
      const safe = decoded.replace(/["\\]/g, "\\$&");
      const el =
        doc.getElementById(fragment) ??
        doc.getElementById(decoded) ??
        doc.querySelector(`[name="${safe}"]`);
      if (!el) {
        return;
      }
      if (rt.mode === "paged" && rt.layout && rt.pagesEl) {
        const step = rt.layout.step;
        if (step <= 0) {
          return;
        }
        const pagesRect = rt.pagesEl.getBoundingClientRect();
        const elRect = el.getBoundingClientRect();
        const x = elRect.left - pagesRect.left;
        const page = clamp(Math.floor((x + 2) / step), 0, Math.max(0, rt.pages - 1));
        setPage(page, true);
      } else if (rt.viewportEl) {
        el.scrollIntoView({ block: "start", behavior: "smooth" });
      }
    };

    /** 滚动到某个高亮 mark（从笔记本跳回精确位置）。 */
    const scrollToHighlight = (id: string) => {
      const rt = rtRef.current;
      const doc = rt.doc;
      if (!doc || !rt.ready || !rt.pagesEl) {
        return;
      }
      const safe = id.replace(/["\\]/g, "\\$&");
      const mark = rt.pagesEl.querySelector(
        `mark.lr-highlight[data-highlight-id="${safe}"]`,
      );
      if (!mark) {
        return;
      }
      if (rt.mode === "paged" && rt.layout) {
        const step = rt.layout.step;
        if (step <= 0) {
          return;
        }
        const pagesRect = rt.pagesEl.getBoundingClientRect();
        const markRect = mark.getBoundingClientRect();
        const x = markRect.left - pagesRect.left;
        const page = clamp(Math.floor((x + 2) / step), 0, Math.max(0, rt.pages - 1));
        setPage(page, true);
      } else if (rt.viewportEl) {
        mark.scrollIntoView({ block: "center", behavior: "smooth" });
      }
    };

    const requestNext = () => {
      const rt = rtRef.current;
      if (!rt.ready) {
        return;
      }
      if (rt.mode === "paged") {
        if (rt.page < rt.pages - 1) {
          setPage(rt.page + 1, true);
        } else {
          propsRef.current.onBoundary(1);
        }
      } else {
        const vp = rt.viewportEl;
        if (!vp) {
          return;
        }
        const max = vp.scrollHeight - vp.clientHeight;
        if (max <= 0 || vp.scrollTop >= max - 2) {
          propsRef.current.onBoundary(1);
        } else {
          vp.scrollBy({ top: Math.max(140, vp.clientHeight * 0.82), behavior: "smooth" });
        }
      }
    };

    const requestPrev = () => {
      const rt = rtRef.current;
      if (!rt.ready) {
        return;
      }
      if (rt.mode === "paged") {
        if (rt.page > 0) {
          setPage(rt.page - 1, true);
        } else {
          propsRef.current.onBoundary(-1);
        }
      } else {
        const vp = rt.viewportEl;
        if (!vp) {
          return;
        }
        if (vp.scrollTop <= 2) {
          propsRef.current.onBoundary(-1);
        } else {
          vp.scrollBy({
            top: -Math.max(140, vp.clientHeight * 0.82),
            behavior: "smooth",
          });
        }
      }
    };

    const relayout = (opts: { restore?: InitialPosition | null; keepRatio?: number | null } = {}) => {
      const rt = rtRef.current;
      const iframe = iframeRef.current;
      if (!iframe || !rt.doc || !rt.styleEl || !rt.viewportEl || !rt.clipEl || !rt.pagesEl) {
        return;
      }
      const width = iframe.clientWidth;
      const height = iframe.clientHeight;
      if (width < 40 || height < 60) {
        return;
      }
      const current = propsRef.current.settings;
      const layout = computeReaderLayout({
        width,
        height,
        mode: current.readingMode,
        columns: current.columns,
        fontSize: current.fontSize,
        pageMargin: current.pageMargin,
        contentWidth: current.contentWidth,
      });
      const tokens = readThemeTokens();
      rt.styleEl.textContent = buildReaderStyle({
        layout,
        settings: current,
        tokens,
        theme: current.theme,
      });
      rt.layout = layout;
      rt.mode = layout.mode;

      let ratio: number;
      if (opts.restore) {
        ratio =
          opts.restore.kind === "start"
            ? 0
            : opts.restore.kind === "end"
              ? 1
              : clamp(opts.restore.ratio, 0, 1);
      } else {
        ratio = clamp(opts.keepRatio ?? rt.ratio, 0, 1);
      }

      const pagesEl = rt.pagesEl;
      const viewportEl = rt.viewportEl;
      const clipEl = rt.clipEl;

      if (layout.mode === "paged") {
        viewportEl.scrollTop = 0;
        pagesEl.style.transition = "none";
        pagesEl.style.transform = "translateX(0px)";
        pagesEl.style.width = `${layout.spreadWidth}px`;
        pagesEl.style.height = `${layout.contentHeight}px`;

        // 测量所有栏的总宽度：overflow hidden 的裁剪层 scrollWidth 会包含全部溢出栏
        const totalWidth = Math.max(pagesEl.scrollWidth, clipEl.scrollWidth, layout.spreadWidth);
        const totalColumns = Math.max(
          1,
          Math.round((totalWidth + layout.gap) / (layout.pageWidth + layout.gap)),
        );
        const pages = Math.max(1, Math.ceil(totalColumns / layout.columns));
        rt.pages = pages;
        const targetPage = clamp(Math.round(ratio * (pages - 1)), 0, pages - 1);
        rt.page = targetPage;
        rt.ratio = pages > 1 ? targetPage / (pages - 1) : 1;
        rt.completion = (targetPage + 1) / pages;
        applyTransform(targetPage, false);
        rt.layoutScrollTop = null;
        void pagesEl.offsetWidth;
        pagesEl.style.transition = "";
        rt.ready = true;
        emitProgress();
      } else {
        pagesEl.style.transition = "none";
        pagesEl.style.transform = "none";
        pagesEl.style.width = "";
        pagesEl.style.height = "";
        const max = Math.max(0, viewportEl.scrollHeight - viewportEl.clientHeight);
        const top = Math.round(ratio * max);
        viewportEl.scrollTop = top;
        // 记录布局恢复自身设置的滚动位置：其异步 scroll 事件不视为翻页 / 滚动操作
        rt.layoutScrollTop = top;
        rt.pages = 1;
        rt.page = 0;
        rt.ratio = max > 0 ? clamp(top / max, 0, 1) : 1;
        rt.completion = rt.ratio;
        rt.ready = true;
        emitProgress();
      }

      // 布局变化（窗口尺寸 / 字号 / 主题 / 字体等）会让选区坐标整体位移：若当前存在选区，
      // 重新读取一次并经 onSelection 上抛新坐标（与拖选共用 150ms 防抖），让悬浮窗跟随新锚点。
      if (rt.lastSelection !== null) {
        handleSelectionEvent();
      }
    };

    const handleClick = (event: Event) => {
      const e = event as MouseEvent;
      const rt = rtRef.current;
      if (!rt.ready) {
        return;
      }
      const target = e.target as Element | null;
      const selection = rt.win?.getSelection?.();
      const hasSelection = Boolean(selection && selection.toString().trim().length > 0);
      const anchor =
        target && typeof target.closest === "function" ? target.closest("a") : null;
      if (anchor) {
        e.preventDefault();
        if (hasSelection) {
          return;
        }
        const href = anchor.getAttribute("data-lr-href");
        const fragment = anchor.getAttribute("data-lr-fragment");
        if (href) {
          propsRef.current.onInternalLink(href, fragment);
          return;
        }
        if (fragment) {
          goToFragment(fragment);
          return;
        }
        return;
      }
      if (hasSelection) {
        // 拖选文字后触发的 click 不翻页
        return;
      }
      // 点击已高亮文本（无选区）：弹出高亮卡片，不翻页
      const mark = findHighlightMark(target);
      if (mark) {
        const id = mark.getAttribute("data-highlight-id");
        const iframe = iframeRef.current;
        if (id && iframe) {
          const mr = mark.getBoundingClientRect();
          const fr = iframe.getBoundingClientRect();
          propsRef.current.onHighlightClick?.(id, {
            left: fr.left + mr.left,
            top: fr.top + mr.top,
            right: fr.left + mr.right,
            bottom: fr.top + mr.bottom,
            width: mr.width,
            height: mr.height,
          });
        }
        return;
      }
      const doc = rt.doc;
      if (!doc) {
        return;
      }
      const width = doc.documentElement.clientWidth || rt.win?.innerWidth || 1;
      const x = e.clientX;
      if (x <= width * 0.18) {
        requestPrev();
      } else if (x >= width * 0.82) {
        requestNext();
      }
    };

    const handleWheel = (event: Event) => {
      const e = event as WheelEvent;
      const rt = rtRef.current;
      if (!rt.ready) {
        return;
      }
      if (rt.mode === "paged") {
        e.preventDefault();
        const delta = Math.abs(e.deltaY) >= Math.abs(e.deltaX) ? e.deltaY : e.deltaX;
        if (delta === 0) {
          return;
        }
        rt.wheelAccum += delta;
        const now = performance.now();
        if (now - rt.lastWheelTurn < WHEEL_TURN_COOLDOWN_MS) {
          return;
        }
        if (rt.wheelAccum >= WHEEL_PAGE_THRESHOLD) {
          rt.wheelAccum = 0;
          rt.lastWheelTurn = now;
          requestNext();
        } else if (rt.wheelAccum <= -WHEEL_PAGE_THRESHOLD) {
          rt.wheelAccum = 0;
          rt.lastWheelTurn = now;
          requestPrev();
        }
        return;
      }
      // 滚动模式：原生滚动；到顶/到底后继续滚动累计到阈值则跨章
      const vp = rt.viewportEl;
      if (!vp) {
        return;
      }
      const max = vp.scrollHeight - vp.clientHeight;
      if (max <= 0) {
        if (e.deltaY > 24) {
          rt.wheelAccum += e.deltaY;
          if (rt.wheelAccum > SCROLL_BOUNDARY_THRESHOLD) {
            rt.wheelAccum = 0;
            propsRef.current.onBoundary(1);
          }
        } else if (e.deltaY < -24) {
          rt.wheelAccum += e.deltaY;
          if (rt.wheelAccum < -SCROLL_BOUNDARY_THRESHOLD) {
            rt.wheelAccum = 0;
            propsRef.current.onBoundary(-1);
          }
        }
        return;
      }
      const atTop = vp.scrollTop <= 0;
      const atBottom = vp.scrollTop + vp.clientHeight >= vp.scrollHeight - 2;
      if (atBottom && e.deltaY > 16) {
        rt.wheelAccum += e.deltaY;
        if (rt.wheelAccum > SCROLL_BOUNDARY_THRESHOLD) {
          rt.wheelAccum = 0;
          propsRef.current.onBoundary(1);
        }
      } else if (atTop && e.deltaY < -16) {
        rt.wheelAccum += e.deltaY;
        if (rt.wheelAccum < -SCROLL_BOUNDARY_THRESHOLD) {
          rt.wheelAccum = 0;
          propsRef.current.onBoundary(-1);
        }
      } else {
        rt.wheelAccum = 0;
      }
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      const e = event;
      if (e.defaultPrevented || e.isComposing) {
        return;
      }
      if (e.altKey || e.ctrlKey || e.metaKey) {
        return;
      }
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName?.toUpperCase?.() ?? "";
      if (
        tag === "INPUT" ||
        tag === "TEXTAREA" ||
        tag === "SELECT" ||
        tag === "BUTTON" ||
        target?.isContentEditable
      ) {
        return;
      }
      // Shift+方向键 / Shift+Home/End 交给浏览器原生扩展选区，不拦截翻页；Shift+Space 仍保留上一页
      if (e.shiftKey && e.key !== " ") {
        return;
      }
      switch (e.key) {
        case "Escape":
          propsRef.current.onEscape?.();
          return;
        case "ArrowRight":
        case "PageDown":
          requestNext();
          e.preventDefault();
          break;
        case " ":
          if (e.shiftKey) {
            requestPrev();
          } else {
            requestNext();
          }
          e.preventDefault();
          break;
        case "ArrowLeft":
        case "PageUp":
          requestPrev();
          e.preventDefault();
          break;
        case "ArrowDown":
          requestNext();
          e.preventDefault();
          break;
        case "ArrowUp":
          requestPrev();
          e.preventDefault();
          break;
        case "Home":
          jumpToEdge("start");
          e.preventDefault();
          break;
        case "End":
          jumpToEdge("end");
          e.preventDefault();
          break;
        default:
          break;
      }
    };

    const handleScroll = () => {
      const rt = rtRef.current;
      if (rt.mode !== "scroll" || !rt.ready) {
        return;
      }
      const vp = rt.viewportEl;
      if (vp) {
        if (rt.layoutScrollTop !== null && Math.abs(vp.scrollTop - rt.layoutScrollTop) < 1) {
          // relayout 恢复位置的程序性滚动：不通知翻页，避免误关划词气泡 / 工具栏。
          // 保留 layoutScrollTop，让同一位置合并触发的多个 scroll 事件都被忽略；
          // 一旦滚动位置偏离（真实用户滚动 / 翻页请求）即清除标记并正常通知。
        } else {
          rt.layoutScrollTop = null;
          propsRef.current.onPageTurn();
        }
      }
      emitScrollPosition(false);
      if (rt.scrollTrail !== null) {
        window.clearTimeout(rt.scrollTrail);
      }
      rt.scrollTrail = window.setTimeout(() => {
        rt.scrollTrail = null;
        emitScrollPosition(true);
      }, 120);
    };

    /**
     * 读取 iframe 内当前选区，换算成宿主窗口客户区坐标后通知父组件。
     * - 无选区 / 折叠 / 仅空白 → 通知 null；
     * - 超过 SELECTION_MAX_CHARS 个字符时按 Unicode 码点截断并标记 truncated；
     * - `rect`（锚点）取最后一个位于 iframe 可视区域内的行矩形（跨行 / 跨栏选区定位到选区末尾），
     *   都不可见时退回最后一个矩形，再退回范围包围盒；
     * - `bounds` 是所有可见行矩形的并集：单行选区时等于 rect，多行选区时悬浮窗以它定位，
     *   靠底部翻转到上方时位于整个选区之上，不遮挡任何选中行；
     * - 与上次通知的选区（文本相同且 rect / bounds 四边差值均 < 1px）相同则不重复通知。
     */
    const readSelection = () => {
      const rt = rtRef.current;
      const iframe = iframeRef.current;
      const win = rt.win;

      const emit = (value: TextSelection | null) => {
        const previous = rt.lastSelection;
        if (value === null) {
          if (previous === null) {
            return;
          }
          rt.lastSelection = null;
          propsRef.current.onSelection?.(null);
          return;
        }
        const { rect, bounds } = value;
        if (
          previous !== null &&
          previous.text === value.text &&
          sameRect(previous.rect, rect) &&
          sameRect(previous.bounds, bounds)
        ) {
          return;
        }
        rt.lastSelection = {
          text: value.text,
          rect: { ...rect },
          bounds: { ...bounds },
        };
        propsRef.current.onSelection?.(value);
      };

      if (!win || !iframe) {
        emit(null);
        return;
      }
      const selection = win.getSelection();
      if (!selection || selection.rangeCount === 0 || selection.isCollapsed) {
        emit(null);
        return;
      }
      const trimmed = selection.toString().trim();
      if (!trimmed) {
        emit(null);
        return;
      }
      const chars = Array.from(trimmed);
      const truncated = chars.length > SELECTION_MAX_CHARS;
      const text = truncated ? chars.slice(0, SELECTION_MAX_CHARS).join("") : trimmed;

      const range = selection.getRangeAt(0);
      const iframeRect = iframe.getBoundingClientRect();
      // 过滤退化矩形（零宽 / 零高，如换行位置产生的空 rect）
      const rects = Array.from(range.getClientRects()).filter(
        (item) => item.width > 1 && item.height > 1,
      );
      // 仍落在 iframe 可视区域内的行矩形：分页时其它页的栏、滚动时滚出视口的行都不参与锚点与 bounds
      const visibleRects = rects.filter(
        (item) =>
          item.bottom > 0 &&
          item.top < iframeRect.height &&
          item.right > 0 &&
          item.left < iframeRect.width,
      );

      // 锚点：最后一个可见行；都不可见时退回最后一个矩形，再退回范围包围盒
      let anchor: DOMRect | null = null;
      if (visibleRects.length > 0) {
        anchor = visibleRects[visibleRects.length - 1];
      } else if (rects.length > 0) {
        anchor = rects[rects.length - 1];
      } else {
        const rangeBounds = range.getBoundingClientRect();
        if (rangeBounds.width > 0 && rangeBounds.height > 0) {
          anchor = rangeBounds;
        }
      }
      if (!anchor) {
        emit(null);
        return;
      }

      // 可见选区行并集（多行 / 跨栏）：left=min(left)、top=min(top)、right=max(right)、bottom=max(bottom)。
      // 没有可见行（回退到末行 / 包围盒）时 bounds 取锚点本身：单行选区因此 bounds 与 rect 相同。
      let unionLeft = anchor.left;
      let unionTop = anchor.top;
      let unionRight = anchor.right;
      let unionBottom = anchor.bottom;
      for (const item of visibleRects) {
        unionLeft = Math.min(unionLeft, item.left);
        unionTop = Math.min(unionTop, item.top);
        unionRight = Math.max(unionRight, item.right);
        unionBottom = Math.max(unionBottom, item.bottom);
      }

      // range 坐标相对 iframe 视口；加上 iframe 在宿主窗口中的偏移得到窗口客户区坐标（fixed 定位系）
      const rect: SelectionRect = {
        left: iframeRect.left + anchor.left,
        top: iframeRect.top + anchor.top,
        right: iframeRect.left + anchor.right,
        bottom: iframeRect.top + anchor.bottom,
        width: anchor.width,
        height: anchor.height,
      };
      const bounds: SelectionRect = {
        left: iframeRect.left + unionLeft,
        top: iframeRect.top + unionTop,
        right: iframeRect.left + unionRight,
        bottom: iframeRect.top + unionBottom,
        width: Math.max(0, unionRight - unionLeft),
        height: Math.max(0, unionBottom - unionTop),
      };
      // 序列化稳定锚点与上下文原句（用于一键高亮 / 收藏生词）
      const pagesEl = rt.pagesEl;
      const highlightAnchor = pagesEl ? serializeRange(pagesEl, range) : null;
      if (!highlightAnchor) {
        emit(null);
        return;
      }
      const contextSentence = pagesEl ? extractContextSentence(pagesEl, range) : "";
      emit({ text, bounds, rect, truncated, anchor: highlightAnchor, contextSentence });
    };

    const handleSelectionEvent = () => {
      const rt = rtRef.current;
      if (!propsRef.current.onSelection) {
        return;
      }
      if (rt.selectionTimer !== null) {
        window.clearTimeout(rt.selectionTimer);
      }
      rt.selectionTimer = window.setTimeout(() => {
        rt.selectionTimer = null;
        readSelection();
      }, SELECTION_DEBOUNCE_MS);
    };

    /** 清空 iframe 内当前选区；不直接回调 onSelection，避免与父组件状态更新形成循环。 */
    const clearSelection = () => {
      const rt = rtRef.current;
      const selection = rt.win?.getSelection();
      if (!selection || selection.rangeCount === 0 || selection.isCollapsed) {
        return;
      }
      selection.removeAllRanges();
      // 选区已被主动清空：同步复位去重缓存，下一次相同文本 / 坐标的选区仍会正常通知
      rt.lastSelection = null;
    };

    const handleMouseMove = (event: Event) => {
      const e = event as MouseEvent;
      const iframe = iframeRef.current;
      if (!iframe) {
        return;
      }
      const rect = iframe.getBoundingClientRect();
      propsRef.current.onActivity(rect.top + e.clientY);
    };

    const attachDocListeners = (doc: Document, viewportEl: HTMLElement) => {
      const cleanups: Array<() => void> = [];
      const on = (
        target: EventTarget,
        type: string,
        handler: (event: Event) => void,
        options?: AddEventListenerOptions,
      ) => {
        target.addEventListener(type, handler, options);
        cleanups.push(() => target.removeEventListener(type, handler, options));
      };
      on(doc, "click", handleClick);
      on(doc, "wheel", handleWheel, { passive: false });
      on(doc, "keydown", (event) => handleKeyDown(event as KeyboardEvent));
      on(doc, "mousemove", handleMouseMove, { passive: true });
      on(doc, "mouseup", handleSelectionEvent);
      on(doc, "selectionchange", handleSelectionEvent);
      on(viewportEl, "scroll", handleScroll, { passive: true });
      rtRef.current.detach = () => {
        for (const cleanup of cleanups) {
          cleanup();
        }
      };
    };

    const handleLoad = () => {
      const iframe = iframeRef.current;
      if (!iframe) {
        return;
      }
      const doc = iframe.contentDocument;
      const win = iframe.contentWindow;
      if (!doc || !win) {
        return;
      }
      const styleEl = doc.getElementById("lr-style") as HTMLStyleElement | null;
      const viewportEl = doc.getElementById("lr-viewport");
      const clipEl = doc.getElementById("lr-clip");
      const pagesEl = doc.getElementById("lr-pages");
      if (!styleEl || !viewportEl || !clipEl || !pagesEl) {
        return;
      }
      detachDocListeners();
      const rt = rtRef.current;
      rt.doc = doc;
      rt.win = win;
      rt.styleEl = styleEl;
      rt.viewportEl = viewportEl;
      rt.clipEl = clipEl;
      rt.pagesEl = pagesEl;
      rt.ready = false;
      rt.wheelAccum = 0;
      rt.lastWheelTurn = 0;
      rt.lastScrollEmit = 0;
      rt.mode = propsRef.current.settings.readingMode;
      attachDocListeners(doc, viewportEl);

      const pending = rt.pending ?? { kind: "start" as const };
      rt.pending = null;
      relayout({ restore: pending });
      setLoading(false);
      // 章节加载后按锚点还原本章高亮（mark 不改变 textContent，跨字号/分栏稳定）
      applyAllHighlights(pagesEl, propsRef.current.highlights ?? []);

      if (rt.pendingFragment) {
        const fragment = rt.pendingFragment;
        rt.pendingFragment = null;
        window.setTimeout(() => {
          if (rtRef.current.doc === doc) {
            goToFragment(fragment);
          }
        }, 120);
      }

      // 书籍内嵌字体加载完成后度量可能变化：保持阅读位置重新分页
      const fonts = doc.fonts;
      if (fonts && typeof fonts.ready?.then === "function") {
        fonts.ready
          .then(() => {
            if (rtRef.current.doc === doc && rtRef.current.ready) {
              relayout({ keepRatio: rtRef.current.ratio });
            }
          })
          .catch(() => {
            // 忽略字体加载失败
          });
      }
    };

    // 章节切换：拉取 XHTML → 净化 → 写入 iframe
    useEffect(() => {
      let cancelled = false;
      const rt = rtRef.current;
      detachDocListeners();
      rt.ready = false;
      rt.doc = null;
      rt.win = null;
      rt.styleEl = null;
      rt.viewportEl = null;
      rt.clipEl = null;
      rt.pagesEl = null;
      rt.layout = null;
      rt.pending = initialRef.current.initialPosition;
      rt.pendingFragment = initialRef.current.initialFragment ?? null;
      rt.wheelAccum = 0;
      rt.lastWheelTurn = 0;
      setLoading(true);
      setError(null);
      setSrcdoc("");

      void (async () => {
        try {
          const response = await fetch(chapterUrl);
          if (!response.ok) {
            throw new Error(`章节加载失败（HTTP ${response.status}）`);
          }
          const raw = await response.text();
          if (cancelled) {
            return;
          }
          setSrcdoc(prepareChapterHtml(raw, { bookId, chapterHref }));
        } catch (err) {
          if (cancelled) {
            return;
          }
          setError(err instanceof Error ? err.message : String(err));
          setLoading(false);
        }
      })();

      return () => {
        cancelled = true;
        detachDocListeners();
      };
      // initialPosition / initialFragment 仅作为本次加载的初始位置读取，不进入依赖。
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [bookId, chapterHref, chapterUrl, reloadToken]);

    // 排版偏好变化：重算样式并保持当前阅读位置比例
    useEffect(() => {
      const rt = rtRef.current;
      if (!rt.ready) {
        return;
      }
      relayout({ keepRatio: rt.ratio });
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [
      settings.theme,
      settings.fontSize,
      settings.lineHeight,
      settings.readingMode,
      settings.columns,
      settings.fontFamily,
      settings.customFontName,
      settings.pageMargin,
      settings.paragraphSpacing,
    ]);

    // 窗口 / iframe 尺寸变化：重新分页并保持位置比例
    useEffect(() => {
      const iframe = iframeRef.current;
      if (!iframe || typeof ResizeObserver === "undefined") {
        return;
      }
      let raf = 0;
      let lastWidth = iframe.clientWidth;
      let lastHeight = iframe.clientHeight;
      const observer = new ResizeObserver(() => {
        const width = iframe.clientWidth;
        const height = iframe.clientHeight;
        if (Math.abs(width - lastWidth) < 2 && Math.abs(height - lastHeight) < 2) {
          return;
        }
        lastWidth = width;
        lastHeight = height;
        cancelAnimationFrame(raf);
        raf = requestAnimationFrame(() => {
          const rt = rtRef.current;
          if (rt.ready) {
            relayout({ keepRatio: rt.ratio });
          }
        });
      });
      observer.observe(iframe);
      return () => {
        observer.disconnect();
        cancelAnimationFrame(raf);
      };
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []);

    // 宿主窗口上的键盘翻页（焦点在设置面板/工具栏等宿主元素上时）
    useEffect(() => {
      const handler = (event: KeyboardEvent) => handleKeyDown(event);
      window.addEventListener("keydown", handler);
      return () => window.removeEventListener("keydown", handler);
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []);

    useEffect(() => {
      return () => {
        detachDocListeners();
      };
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, []);

    // 高亮集合变化（新增/改色/删除）：章节就绪后重新渲染 mark
    useEffect(() => {
      const rt = rtRef.current;
      if (rt.ready && rt.pagesEl) {
        applyAllHighlights(rt.pagesEl, propsRef.current.highlights ?? []);
      }
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [highlights]);

    useImperativeHandle(ref, () => ({ goToFragment, goToRatio, clearSelection, scrollToHighlight }));

    return (
      <div className="absolute inset-0 overflow-hidden bg-bg">
        <iframe
          ref={iframeRef}
          title="EPUB 章节内容"
          className="h-full w-full border-0 bg-bg"
          srcDoc={srcdoc}
          sandbox="allow-same-origin"
          onLoad={handleLoad}
        />

        {loading && !error ? (
          <div className="pointer-events-none absolute inset-0 z-10 flex items-center justify-center bg-bg/70">
            <span className="font-serif text-sm italic text-muted">正在加载章节…</span>
          </div>
        ) : null}

        {error ? (
          <div className="absolute inset-0 z-10 flex flex-col items-center justify-center gap-4 bg-bg px-8 text-center">
            <p className="max-w-sm text-sm leading-relaxed text-muted">
              章节加载失败：{error}
            </p>
            <button
              type="button"
              onClick={() => setReloadToken((value) => value + 1)}
              className="h-8 rounded-full border border-line px-4 text-xs text-ink transition-colors hover:bg-surface-strong focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
            >
              重新加载
            </button>
          </div>
        ) : null}
      </div>
    );
  },
);
