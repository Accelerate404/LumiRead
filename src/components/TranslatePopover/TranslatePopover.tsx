import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactElement,
} from "react";
import {
  autoUpdate,
  computePosition,
  flip,
  offset,
  shift,
  size,
  type VirtualElement,
} from "@floating-ui/dom";
import { ArrowRight, Check, Copy, Info, Languages, RefreshCw, X } from "lucide-react";

import { formatInvokeError } from "../../stores/libraryStore";
import { useSettingsStore } from "../../stores/settingsStore";
import type {
  CreateHighlightInput,
  CreateVocabInput,
  LanguageOption,
  TextSelection,
  TranslateResult,
} from "../../types";
import { HighlightActionBar } from "./HighlightActionBar";
import { LanguageSelect } from "./LanguageSelect";
import { ProviderSwitch } from "./ProviderSwitch";
import { SentencePanel } from "./SentencePanel";
import { WordPanel } from "./WordPanel";
import {
  FALLBACK_LANGUAGES,
  copyText,
  hasWordContent,
  isWordMode,
  languageLabel,
  loadSupportedLanguages,
  providerLabel,
  requestTranslation,
  toClientRect,
} from "./translateHelpers";

export interface TranslatePopoverProps {
  /** 当前选区；null 时不渲染任何内容 */
  anchor: TextSelection | null;
  /** 点击空白处 / Esc / 关闭按钮时调用（父组件负责清空 anchor 与清除 iframe 选区） */
  onClose: () => void;
  /** 当前书籍 id（构造高亮 / 生词输入用，父组件保证） */
  bookId: string;
  /** 当前章节序号（0 起，父组件保证） */
  chapterIndex: number;
  /** 一键高亮回调；未提供时操作条为纯预览（点击无副作用） */
  onCreateHighlight?: (input: CreateHighlightInput) => void;
  /** 收藏生词回调；未提供时操作条为纯预览（点击无副作用） */
  onAddVocabulary?: (input: CreateVocabInput) => void;
}

/** 「已复制」反馈持续时间（毫秒）。 */
const COPY_FEEDBACK_MS = 1600;
/** 悬浮窗与选区之间的间距（px），保证任何 placement 下都不遮挡选区。 */
const POPOVER_GAP = 10;
/** 悬浮窗与视口边缘的安全留白（px）。 */
const VIEWPORT_PADDING = 8;
/** 悬浮窗最大宽度（px）。 */
const POPOVER_MAX_WIDTH = 360;

/** 加载中的骨架屏：2–3 行译文条块 + 一个字段块，避免只显示文字。 */
function LoadingSkeleton() {
  return (
    <div className="mt-3" role="status" aria-live="polite" aria-busy="true">
      <span className="sr-only">正在翻译…</span>
      <div className="flex items-center gap-2">
        <div className="h-4 w-24 animate-pulse rounded bg-surface-strong" />
        <div className="h-4 w-12 animate-pulse rounded-full bg-surface-strong" />
      </div>
      <div className="mt-3 space-y-1.5">
        <div className="h-3 w-full animate-pulse rounded bg-surface-strong" />
        <div className="h-3 w-[88%] animate-pulse rounded bg-surface-strong" />
        <div className="h-3 w-[62%] animate-pulse rounded bg-surface-strong" />
      </div>
      <div className="mt-3.5 space-y-2 rounded-xl border border-line bg-surface px-3 py-2.5">
        <div className="h-2.5 w-16 animate-pulse rounded bg-surface-strong" />
        <div className="h-2.5 w-full animate-pulse rounded bg-surface-strong" />
        <div className="h-2.5 w-[74%] animate-pulse rounded bg-surface-strong" />
      </div>
    </div>
  );
}

/** 错误状态：温和的提示块 —— 说明现状、给出出路（重试 / 换引擎），保留原始错误细节。 */
function ErrorBlock({ message, onRetry }: { message: string; onRetry: () => void }) {
  return (
    <div role="alert" className="mt-3 rounded-xl border border-line bg-surface px-3 py-3">
      <div className="flex items-start gap-2.5">
        <Info size={14} strokeWidth={1.6} className="mt-[2px] shrink-0 text-faint" aria-hidden="true" />
        <div className="min-w-0 flex-1">
          <p className="text-[12.5px] font-medium leading-snug text-ink">翻译暂时不可用</p>
          <p
            className="mt-1 line-clamp-2 break-words text-[11.5px] leading-relaxed text-muted"
            title={message}
          >
            {message}
          </p>
        </div>
      </div>
      <div className="mt-2.5 flex items-center justify-between gap-2">
        <p className="text-[10.5px] leading-tight text-faint">稍后再试，或换个引擎</p>
        <button
          type="button"
          onClick={onRetry}
          title="重新请求翻译"
          aria-label="重试翻译"
          className="inline-flex h-7 shrink-0 items-center gap-1.5 rounded-full border border-line bg-bg-elevated px-3 text-[11.5px] text-ink shadow-[var(--shadow-sm)] transition-colors duration-150 hover:border-line-strong hover:bg-surface-strong focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
        >
          <RefreshCw size={12} strokeWidth={1.8} aria-hidden="true" />
          重试
        </button>
      </div>
    </div>
  );
}

/**
 * 划词翻译悬浮窗：读取选区 → 调用后端 translate_text → 按词典 / 整句两种模式渲染。
 * 自行负责语言列表加载、请求竞态丢弃、floating-ui 定位、朗读、复制与关闭。
 * 只使用免费翻译 / 词典接口（由 Rust 后端发起），不接入任何 LLM API。
 */
export function TranslatePopover({
  anchor,
  onClose,
  bookId,
  chapterIndex,
  onCreateHighlight,
  onAddVocabulary,
}: TranslatePopoverProps): ReactElement | null {
  const targetLang = useSettingsStore((s) => s.translateTargetLang);
  const provider = useSettingsStore((s) => s.translateProvider);
  const setTranslateTargetLang = useSettingsStore((s) => s.setTranslateTargetLang);
  const setTranslateProvider = useSettingsStore((s) => s.setTranslateProvider);

  const [languages, setLanguages] = useState<LanguageOption[]>(() => [...FALLBACK_LANGUAGES]);
  const [loading, setLoading] = useState(false);
  /** 结果连同它对应的请求键一起保存，避免切换语言/引擎的过渡帧里闪现旧结果。 */
  const [resultState, setResultState] = useState<{
    key: string;
    result: TranslateResult;
  } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [retryNonce, setRetryNonce] = useState(0);
  const [positioned, setPositioned] = useState(false);
  const [copied, setCopied] = useState(false);

  const popoverRef = useRef<HTMLDivElement>(null);
  const reqIdRef = useRef(0);
  const anchorRef = useRef<TextSelection | null>(anchor);
  anchorRef.current = anchor;
  const lastTextRef = useRef<string | null>(null);
  const copyTimerRef = useRef<number | null>(null);

  const open = anchor !== null;
  const requestKey = anchor ? `${targetLang}|${provider}|${anchor.text}` : "";
  const activeResult = resultState && resultState.key === requestKey ? resultState.result : null;

  // 语言列表：模块级缓存；失败时用内置常用列表兜底，不阻塞翻译请求。
  useEffect(() => {
    if (!open) {
      return;
    }
    let cancelled = false;
    void loadSupportedLanguages().then((list) => {
      if (!cancelled) {
        setLanguages(list);
      }
    });
    return () => {
      cancelled = true;
    };
  }, [open]);

  // 翻译请求：仅选区文本 / 截断标记 / 目标语言 / 引擎 / 重试变化时重新请求。
  // 同一段文字重新选中（anchor 对象与 rect 变化）不会触发重复请求。
  useEffect(() => {
    if (!anchor) {
      reqIdRef.current += 1;
      setLoading(false);
      setResultState(null);
      setError(null);
      return;
    }
    const reqId = ++reqIdRef.current;
    const key = `${targetLang}|${provider}|${anchor.text}`;
    setLoading(true);
    setResultState(null);
    setError(null);
    void (async () => {
      try {
        const response = await requestTranslation(anchor.text, targetLang, provider);
        if (reqId !== reqIdRef.current) {
          // 过期响应：期间已切换选区 / 语言 / 引擎，直接丢弃
          return;
        }
        setResultState({ key, result: response });
        setLoading(false);
      } catch (err) {
        if (reqId !== reqIdRef.current) {
          return;
        }
        setError(formatInvokeError(err));
        setLoading(false);
      }
    })();
    // 依赖刻意只取 anchor?.text / anchor?.truncated：rect 变化只重新定位，不重复请求。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [anchor?.text, anchor?.truncated, targetLang, provider, retryNonce]);

  // 定位：以选区矩形为虚拟参照，floating-ui 负责翻转 / 平移 / 限高，永不遮挡选区。
  useLayoutEffect(() => {
    const floating = popoverRef.current;
    if (!anchor || !floating) {
      lastTextRef.current = null;
      setPositioned(false);
      return;
    }
    // 选区文本变化：先隐藏，等首次定位完成后再淡入，避免在旧位置闪一下
    if (lastTextRef.current !== anchor.text) {
      lastTextRef.current = anchor.text;
      setPositioned(false);
    }

    const reference: VirtualElement = {
      getBoundingClientRect: () => {
        // 多行选区以所有可见行的并集（bounds）为定位锚点：靠底部翻转到 top-* 时气泡位于整个选区之上，
        // 不会遮挡前面的选中行；单行选区 bounds === rect。旧数据缺失 bounds 时运行时回退 rect。
        const current = anchorRef.current ?? anchor;
        const box = current.bounds ?? current.rect;
        return toClientRect(box);
      },
    };
    let cancelled = false;

    const update = async () => {
      try {
        const { x, y } = await computePosition(reference, floating, {
          strategy: "fixed",
          placement: "bottom-start",
          middleware: [
            offset(POPOVER_GAP),
            flip({
              padding: VIEWPORT_PADDING,
              fallbackPlacements: ["top-start", "top", "bottom", "bottom-end", "top-end"],
            }),
            shift({ padding: VIEWPORT_PADDING }),
            size({
              padding: VIEWPORT_PADDING,
              apply({ availableWidth, availableHeight }) {
                floating.style.maxWidth = `${Math.max(
                  0,
                  Math.min(POPOVER_MAX_WIDTH, availableWidth),
                )}px`;
                floating.style.maxHeight = `${Math.max(0, Math.floor(availableHeight))}px`;
                floating.style.overflowX = "hidden";
                floating.style.overflowY = "auto";
              },
            }),
          ],
        });
        if (cancelled) {
          return;
        }
        Object.assign(floating.style, {
          position: "fixed",
          left: `${Math.round(x)}px`,
          top: `${Math.round(y)}px`,
        });
        setPositioned(true);
      } catch {
        // 元素被卸载或不可测量时忽略；下次 anchor 变化会重新定位
      }
    };

    void update();
    const stopAutoUpdate = autoUpdate(
      reference,
      floating,
      () => {
        void update();
      },
      { animationFrame: false },
    );
    return () => {
      cancelled = true;
      stopAutoUpdate();
    };
  }, [anchor]);

  // 关闭：宿主文档捕获阶段 pointerdown（点击弹窗外部） + Esc。
  useEffect(() => {
    if (!open) {
      return;
    }
    const handlePointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (target instanceof Node && popoverRef.current?.contains(target)) {
        return;
      }
      onClose();
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        onClose();
      }
    };
    document.addEventListener("pointerdown", handlePointerDown, true);
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("pointerdown", handlePointerDown, true);
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, [open, onClose]);

  // 结果变化时重置「已复制」状态与计时器
  useEffect(() => {
    setCopied(false);
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current);
      copyTimerRef.current = null;
    }
  }, [activeResult, anchor?.text]);

  useEffect(() => {
    return () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
        copyTimerRef.current = null;
      }
    };
  }, []);

  const handleRetry = useCallback(() => {
    setRetryNonce((value) => value + 1);
  }, []);

  // 只复制译文（单词模式为译文词）：译文为空（词典兜底 / 仅释义）时不显示复制按钮，避免把原文当译文复制。
  const copyValue = activeResult ? activeResult.translated.trim() : "";

  const handleCopy = useCallback(async () => {
    if (!copyValue) {
      return;
    }
    const ok = await copyText(copyValue);
    if (!ok) {
      return;
    }
    setCopied(true);
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current);
    }
    copyTimerRef.current = window.setTimeout(() => {
      copyTimerRef.current = null;
      setCopied(false);
    }, COPY_FEEDBACK_MS);
  }, [copyValue]);

  // 所有 Hook 调用完毕后再做条件渲染
  if (!anchor) {
    return null;
  }

  const sourceLabel = activeResult
    ? languageLabel(activeResult.detectedLang, languages)
    : error
      ? "自动检测"
      : "检测中…";
  const wordMode = activeResult ? isWordMode(activeResult) : false;
  // wordMode 但毫无可展示内容（理论不会发生）：回退整句面板展示原文，避免出现空白单词卡片。
  const showWordPanel = activeResult !== null && wordMode && hasWordContent(activeResult);
  const showCopy = copyValue.length > 0;

  return (
    <div
      ref={popoverRef}
      role="dialog"
      aria-label="划词翻译"
      aria-busy={loading}
      className={`fixed left-0 top-0 z-[70] w-[min(360px,calc(100vw-24px))] select-text overscroll-contain rounded-2xl border border-line bg-bg-elevated/90 p-4 text-left text-ink shadow-[var(--shadow-lg)] backdrop-blur-md ${
        positioned ? "lr-popover-enter" : ""
      }`}
      style={{ visibility: positioned ? "visible" : "hidden" }}
    >
      <header className="flex items-center justify-between gap-2">
        <span className="flex items-center gap-1.5 text-[10px] font-medium uppercase tracking-[0.2em] text-muted">
          <Languages size={12} strokeWidth={1.7} className="text-accent" aria-hidden="true" />
          翻译
        </span>
        <button
          type="button"
          onClick={onClose}
          title="关闭"
          aria-label="关闭翻译"
          className="-mr-1 -mt-1 flex h-7 w-7 items-center justify-center rounded-full text-muted transition-colors hover:bg-surface-strong hover:text-ink focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
        >
          <X size={14} strokeWidth={1.7} aria-hidden="true" />
        </button>
      </header>

      {/* 源语言 → 目标语言：加载 / 错误时也保持可用，方便随时切换语言 */}
      <div className="mt-2.5 flex items-center gap-2 text-[11.5px] leading-none text-muted">
        <span className="min-w-0 truncate" title={sourceLabel}>
          {sourceLabel}
        </span>
        <ArrowRight size={12} strokeWidth={1.7} className="shrink-0 text-faint" aria-hidden="true" />
        <LanguageSelect
          languages={languages}
          value={targetLang}
          onChange={setTranslateTargetLang}
        />
      </div>

      {error ? (
        <ErrorBlock message={error} onRetry={handleRetry} />
      ) : activeResult ? (
        showWordPanel ? (
          <WordPanel result={activeResult} speakText={anchor.text} />
        ) : (
          <SentencePanel result={activeResult} />
        )
      ) : (
        <LoadingSkeleton />
      )}

      {anchor.truncated || activeResult?.notice ? (
        <div className="mt-3 space-y-1.5">
          {anchor.truncated ? (
            <p className="flex items-start gap-1.5 rounded-lg bg-surface px-2.5 py-1.5 text-[11px] leading-relaxed text-muted">
              <Info
                size={12}
                strokeWidth={1.7}
                className="mt-[2px] shrink-0 text-faint"
                aria-hidden="true"
              />
              <span className="min-w-0">选区较长，仅翻译前 1500 字</span>
            </p>
          ) : null}
          {activeResult?.notice ? (
            <p className="flex items-start gap-1.5 text-[11px] leading-relaxed text-muted">
              <Info
                size={12}
                strokeWidth={1.7}
                className="mt-[2px] shrink-0 text-faint"
                aria-hidden="true"
              />
              <span className="min-w-0 break-words">{activeResult.notice}</span>
            </p>
          ) : null}
        </div>
      ) : null}

      <footer className="mt-3.5 border-t border-line pt-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <ProviderSwitch value={provider} onChange={setTranslateProvider} />
          {showCopy ? (
            <button
              type="button"
              onClick={() => {
                void handleCopy();
              }}
              title={copied ? "已复制译文" : "复制译文"}
              aria-label={copied ? "已复制译文" : "复制译文"}
              className="inline-flex h-7 shrink-0 items-center gap-1.5 rounded-full border border-line px-2.5 text-[11.5px] text-muted transition-colors hover:bg-surface-strong hover:text-ink focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
            >
              {copied ? (
                <Check size={12} strokeWidth={1.9} className="text-accent" aria-hidden="true" />
              ) : (
                <Copy size={12} strokeWidth={1.7} aria-hidden="true" />
              )}
              <span aria-live="polite">{copied ? "已复制" : "复制"}</span>
            </button>
          ) : null}
        </div>
        {activeResult ? (
          <div className="mt-2 flex items-center justify-between gap-2 text-[10.5px] leading-none text-faint">
            <span className="min-w-0 truncate">via {providerLabel(activeResult.provider)}</span>
            {activeResult.cached ? (
              <span
                className="inline-flex shrink-0 items-center gap-1 rounded-full border border-line bg-surface px-1.5 py-0.5 text-[10px] leading-none text-muted"
                title="来自本地翻译缓存"
              >
                <span className="h-1 w-1 rounded-full bg-accent" aria-hidden="true" />
                已缓存
              </span>
            ) : null}
          </div>
        ) : null}
      </footer>

      {/* 底部操作条：高亮色点 / 笔记 / 收藏生词（加载中 / 失败时也可用） */}
      <HighlightActionBar
        selection={anchor}
        bookId={bookId}
        chapterIndex={chapterIndex}
        activeResult={activeResult}
        onCreateHighlight={onCreateHighlight}
        onAddVocabulary={onAddVocabulary}
      />
    </div>
  );
}
