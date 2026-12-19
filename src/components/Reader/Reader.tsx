import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

import type {
  Book,
  CreateHighlightInput,
  CreateVocabInput,
  Highlight,
  HighlightColor,
  ReaderPosition,
  ReadingProgress,
  SelectionRect,
  SpineChapter,
  TextSelection,
  TocEntry,
} from "../../types";
import { useImmersiveChrome } from "../../hooks/useAutoHideToolbar";
import { formatInvokeError } from "../../stores/libraryStore";
import { useReaderStore } from "../../stores/readerStore";
import { useSettingsStore } from "../../stores/settingsStore";
import { clamp } from "../../utils/format";
import { HighlightCard } from "../HighlightCard";
import { TranslatePopover } from "../TranslatePopover";
import {
  ChapterCanvas,
  type ChapterCanvasHandle,
  type InitialPosition,
} from "./ChapterCanvas";
import { ProgressBar } from "./ProgressBar";
import { ReaderToolbar } from "./ReaderToolbar";
import { SettingsPanel } from "./SettingsPanel";
import { ShortcutsModal } from "./ShortcutsModal";
import { TocDrawer } from "./TocDrawer";

/** 进度落库防抖间隔（毫秒）。 */
const SAVE_DEBOUNCE_MS = 650;

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export interface ReaderProps {
  book: Book;
}

/**
 * 沉浸式阅读器：加载 spine / 目录 / 上次进度，组合章节画布、统一淡入淡出的
 * 沉浸 chrome（顶部工具栏 + 底部进度条）、目录抽屉、排版设置面板、快捷键帮助，
 * 并负责进度的防抖保存与恢复。
 */
export function Reader({ book }: ReaderProps) {
  const settings = useSettingsStore();
  const closeBook = useReaderStore((s) => s.closeBook);
  const initialChapterIndex = useReaderStore((s) => s.initialChapterIndex);
  const openNotebook = useReaderStore((s) => s.openNotebook);
  const pendingHighlightId = useReaderStore((s) => s.pendingHighlightId);
  const clearPendingHighlight = useReaderStore((s) => s.clearPendingHighlight);

  const [spine, setSpine] = useState<SpineChapter[] | null>(null);
  const [toc, setToc] = useState<TocEntry[]>([]);
  const [chapterIndex, setChapterIndex] = useState(0);
  const [initialPosition, setInitialPosition] = useState<InitialPosition>({ kind: "start" });
  const [initialFragment, setInitialFragment] = useState<string | null>(null);
  const [position, setPosition] = useState<{ chapter: number; position: ReaderPosition } | null>(
    null,
  );
  const [loadError, setLoadError] = useState<string | null>(null);
  const [tocOpen, setTocOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  /** 快捷键帮助模态（? 呼出）。 */
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  /** 当前划词选区（null 表示没有选区 / 气泡已关闭）；传给 TranslatePopover 作为锚点。 */
  const [selection, setSelection] = useState<TextSelection | null>(null);
  /** 当前章节的高亮集合（渲染到 iframe，并供高亮卡片查找）。 */
  const [highlights, setHighlights] = useState<Highlight[]>([]);
  /** 点击已高亮文本弹出的卡片（含 mark 的宿主坐标）。 */
  const [activeHighlight, setActiveHighlight] = useState<{
    highlight: Highlight;
    rect: SelectionRect;
  } | null>(null);
  /** 收藏生词后的轻量提示（自动淡出）。 */
  const [vocabToast, setVocabToast] = useState<string | null>(null);
  const vocabToastTimer = useRef<number | null>(null);
  /** 供稳定回调读取的最新高亮集合。 */
  const highlightsRef = useRef<Highlight[]>([]);
  highlightsRef.current = highlights;
  /** 高亮卡片延迟开启计时器：让双击产生的选区（翻译气泡）优先，避免两卡重叠。 */
  const highlightOpenTimer = useRef<number | null>(null);

  const canvasRef = useRef<ChapterCanvasHandle>(null);
  const { visible: chromeVisible, poke, hide: hideChrome, toggle: toggleChrome } = useImmersiveChrome(
    settings.autoHideToolbar,
  );

  const closeShortcuts = useCallback(() => setShortcutsOpen(false), []);

  /** 接收 iframe 内划词选区变化（仅更新状态，不做其他副作用）。 */
  const handleSelection = useCallback((next: TextSelection | null) => {
    setSelection(next);
    // 翻译气泡与高亮卡片互斥：出现选区时取消待开的高亮卡片并关闭已开的卡片。
    if (next) {
      if (highlightOpenTimer.current !== null) {
        window.clearTimeout(highlightOpenTimer.current);
        highlightOpenTimer.current = null;
      }
      setActiveHighlight(null);
    }
  }, []);

  /** 关闭划词气泡并清空 iframe 内选区，避免旧选区再次触发通知。 */
  const closeSelection = useCallback(() => {
    setSelection(null);
    canvasRef.current?.clearSelection();
  }, []);

  /** 翻页 / 滚动时收起沉浸 chrome 并关闭划词气泡（选区位置随翻页失效）。 */
  const handlePageTurn = useCallback(() => {
    hideChrome();
    closeSelection();
    setActiveHighlight(null);
  }, [hideChrome, closeSelection]);

  // T 切换沉浸 chrome、? 呼出快捷键帮助（宿主 window keydown）。
  // 输入框 / textarea / select / contentEditable 聚焦时不触发；
  // T / ? 不在 ChapterCanvas 的翻页 switch 内，二者互不冲突。
  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing) {
        return;
      }
      if (event.altKey || event.ctrlKey || event.metaKey) {
        return;
      }
      const target = event.target as HTMLElement | null;
      const tag = target?.tagName?.toUpperCase?.() ?? "";
      if (
        tag === "INPUT" ||
        tag === "TEXTAREA" ||
        tag === "SELECT" ||
        target?.isContentEditable
      ) {
        return;
      }
      if (event.key === "t" || event.key === "T") {
        if (shortcutsOpen) {
          return;
        }
        event.preventDefault();
        toggleChrome();
      } else if (event.key === "?") {
        event.preventDefault();
        setShortcutsOpen((open) => !open);
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [toggleChrome, shortcutsOpen]);

  /** 轻量提示（收藏生词等），自动淡出。 */
  const showToast = useCallback((message: string) => {
    setVocabToast(message);
    if (vocabToastTimer.current !== null) {
      window.clearTimeout(vocabToastTimer.current);
    }
    vocabToastTimer.current = window.setTimeout(() => {
      vocabToastTimer.current = null;
      setVocabToast(null);
    }, 2200);
  }, []);

  /** 划词悬浮窗「一键高亮」：落库后加入本章高亮集合并关闭气泡。 */
  const handleCreateHighlight = useCallback(
    async (input: CreateHighlightInput) => {
      try {
        const created = await invoke<Highlight>("create_highlight", { input });
        setHighlights((prev) => [created, ...prev.filter((h) => h.id !== created.id)]);
        closeSelection();
      } catch (err) {
        showToast(formatInvokeError(err));
      }
    },
    [closeSelection, showToast],
  );

  /** 划词悬浮窗「收藏至生词本」。 */
  const handleAddVocabulary = useCallback(
    async (input: CreateVocabInput) => {
      try {
        await invoke("add_vocabulary", { input });
        showToast("已收藏至生词本");
      } catch (err) {
        showToast(formatInvokeError(err));
      }
    },
    [showToast],
  );

  /** 点击正文已高亮文本：弹出高亮卡片。 */
  const handleHighlightClick = useCallback(
    (id: string, rect: SelectionRect) => {
      const found = highlightsRef.current.find((h) => h.id === id);
      if (!found) {
        return;
      }
      // 与划词气泡互斥：先收起气泡；延迟开卡片，使双击高亮内单词时选区（翻译）优先。
      setSelection(null);
      if (highlightOpenTimer.current !== null) {
        window.clearTimeout(highlightOpenTimer.current);
      }
      highlightOpenTimer.current = window.setTimeout(() => {
        highlightOpenTimer.current = null;
        setActiveHighlight({ highlight: found, rect });
      }, 220);
    },
    [],
  );

  // 卸载时清理高亮卡片延迟计时器。
  useEffect(
    () => () => {
      if (highlightOpenTimer.current !== null) {
        window.clearTimeout(highlightOpenTimer.current);
      }
    },
    [],
  );

  /** 高亮卡片：改色。 */
  const handleUpdateHighlightColor = useCallback(
    async (color: HighlightColor) => {
      const current = activeHighlight;
      if (!current) {
        return;
      }
      try {
        const updated = await invoke<Highlight>("update_highlight", {
          id: current.highlight.id,
          color,
        });
        setHighlights((prev) => prev.map((h) => (h.id === updated.id ? updated : h)));
        setActiveHighlight((prev) => (prev ? { ...prev, highlight: updated } : prev));
      } catch (err) {
        showToast(formatInvokeError(err));
      }
    },
    [activeHighlight, showToast],
  );

  /** 高亮卡片：保存笔记。 */
  const handleUpdateHighlightNote = useCallback(
    async (note: string) => {
      const current = activeHighlight;
      if (!current) {
        return;
      }
      try {
        const updated = await invoke<Highlight>("update_highlight", {
          id: current.highlight.id,
          note,
        });
        setHighlights((prev) => prev.map((h) => (h.id === updated.id ? updated : h)));
        setActiveHighlight((prev) => (prev ? { ...prev, highlight: updated } : prev));
        showToast("笔记已保存");
      } catch (err) {
        showToast(formatInvokeError(err));
      }
    },
    [activeHighlight, showToast],
  );

  /** 高亮卡片：删除高亮。 */
  const handleDeleteHighlight = useCallback(async () => {
    const current = activeHighlight;
    if (!current) {
      return;
    }
    try {
      await invoke("delete_highlight", { id: current.highlight.id });
      setHighlights((prev) => prev.filter((h) => h.id !== current.highlight.id));
      setActiveHighlight(null);
    } catch (err) {
      showToast(formatInvokeError(err));
    }
  }, [activeHighlight, showToast]);

  // 供稳定回调读取的最新值
  const spineRef = useRef<SpineChapter[] | null>(null);
  spineRef.current = spine;
  const tocRef = useRef<TocEntry[]>([]);
  tocRef.current = toc;
  const chapterIndexRef = useRef(chapterIndex);
  chapterIndexRef.current = chapterIndex;
  const positionRef = useRef<{ chapter: number; position: ReaderPosition } | null>(null);
  positionRef.current = position;
  const saveTimerRef = useRef<number | null>(null);
  const persistedRef = useRef<string>("");
  const loadedRef = useRef(false);

  /** 清除待执行的防抖保存定时器。 */
  const clearSaveTimer = useCallback(() => {
    if (saveTimerRef.current !== null) {
      window.clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
  }, []);

  /** 把当前章节位置立即写入 SQLite（同一位置不重复写）。 */
  const persistProgress = useCallback(async () => {
    const snapshot = positionRef.current;
    if (!snapshot || !isTauriRuntime()) {
      return;
    }
    const ratio = clamp(snapshot.position.ratio, 0, 1);
    const key = `${snapshot.chapter}|${ratio.toFixed(4)}`;
    if (key === persistedRef.current) {
      return;
    }
    persistedRef.current = key;
    try {
      await invoke("save_progress", {
        bookId: book.id,
        chapterIndex: snapshot.chapter,
        scrollRatio: ratio,
        cfiOrOffset: JSON.stringify({
          mode: snapshot.position.mode,
          page: snapshot.position.page,
          pages: snapshot.position.pages,
        }),
      });
    } catch (err) {
      persistedRef.current = "";
      console.error("[LumiRead] 保存阅读进度失败", err);
    }
  }, [book.id]);

  // 初次加载：spine、目录、上次进度 → 决定恢复的章节与位置比例
  useEffect(() => {
    let cancelled = false;
    loadedRef.current = false;
    void (async () => {
      try {
        if (!isTauriRuntime()) {
          throw new Error("阅读器仅在桌面应用中可用");
        }
        const [spineData, tocData, progress] = await Promise.all([
          invoke<SpineChapter[]>("get_book_spine", { bookId: book.id }),
          invoke<TocEntry[]>("get_book_toc", { bookId: book.id }),
          invoke<ReadingProgress | null>("get_progress", { bookId: book.id }),
        ]);
        if (cancelled) {
          return;
        }
        if (!spineData || spineData.length === 0) {
          throw new Error("这本书没有可阅读的线性章节");
        }
        const startChapter = clamp(
          progress?.chapterIndex ?? initialChapterIndex,
          0,
          spineData.length - 1,
        );
        const startRatio = progress ? clamp(progress.scrollRatio, 0, 1) : 0;
        setSpine(spineData);
        setToc(Array.isArray(tocData) ? tocData : []);
        setChapterIndex(startChapter);
        setInitialPosition({ kind: "ratio", ratio: startRatio });
        setInitialFragment(null);
        setPosition(null);
        loadedRef.current = true;
      } catch (err) {
        if (!cancelled) {
          setLoadError(formatInvokeError(err));
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [book.id, initialChapterIndex]);

  // 章节变化 → 加载本章高亮（先清空避免渲染上一章的 mark）
  useEffect(() => {
    let cancelled = false;
    setHighlights([]);
    setActiveHighlight(null);
    if (!isTauriRuntime()) {
      return;
    }
    void (async () => {
      try {
        const list = await invoke<Highlight[]>("list_highlights", {
          bookId: book.id,
          chapterIndex,
        });
        if (!cancelled) {
          setHighlights(Array.isArray(list) ? list : []);
        }
      } catch (err) {
        console.error("[LumiRead] 加载高亮失败", err);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [book.id, chapterIndex]);

  // 从笔记本跳回：高亮渲染后滚动到对应 mark，随后清空待定位 id
  useEffect(() => {
    if (!pendingHighlightId) {
      return;
    }
    const timer = window.setTimeout(() => {
      canvasRef.current?.scrollToHighlight(pendingHighlightId);
      clearPendingHighlight();
    }, 320);
    return () => window.clearTimeout(timer);
  }, [pendingHighlightId, highlights, clearPendingHighlight]);

  // 位置变化 → 防抖保存
  useEffect(() => {
    if (!position || position.chapter !== chapterIndex || !loadedRef.current) {
      return;
    }
    clearSaveTimer();
    saveTimerRef.current = window.setTimeout(() => {
      saveTimerRef.current = null;
      void persistProgress();
    }, SAVE_DEBOUNCE_MS);
    return clearSaveTimer;
  }, [position, chapterIndex, persistProgress, clearSaveTimer]);

  // 返回书架 / 卸载时兜底保存
  const handleBack = useCallback(async () => {
    clearSaveTimer();
    await persistProgress();
    closeBook();
  }, [clearSaveTimer, persistProgress, closeBook]);

  useEffect(() => {
    return () => {
      clearSaveTimer();
      void persistProgress();
    };
  }, [clearSaveTimer, persistProgress]);

  // 窗口关闭前先落进度，再真正销毁窗口（窗口自定义关闭按钮走同一路径）
  useEffect(() => {
    if (!isTauriRuntime()) {
      return;
    }
    let disposed = false;
    let unlisten: (() => void) | undefined;
    const win = getCurrentWindow();
    void (async () => {
      try {
        unlisten = await win.onCloseRequested(async (event) => {
          event.preventDefault();
          clearSaveTimer();
          await persistProgress();
          await win.destroy();
        });
        if (disposed) {
          unlisten();
        }
      } catch {
        // 无权限或非桌面环境时忽略
      }
    })();
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [clearSaveTimer, persistProgress]);

  const handleProgress = useCallback((nextPosition: ReaderPosition) => {
    const snapshot = { chapter: chapterIndexRef.current, position: nextPosition };
    positionRef.current = snapshot;
    setPosition(snapshot);
  }, []);

  /** 切换章节或同章跳转：
   *  - forward：从新章开头读起；backward：从新章末尾读起；jump：按指定 ratio/fragment 跳转。
   */
  const goToChapter = useCallback(
    (
      index: number,
      mode: "forward" | "backward" | "jump",
      ratio?: number,
      fragment?: string | null,
    ) => {
      const list = spineRef.current;
      if (!list || list.length === 0) {
        return;
      }
      const target = clamp(index, 0, list.length - 1);
      // 目录 / 边界跳转都会移动位置或重建文档：先收起气泡并清空 iframe 选区
      closeSelection();
      if (target === chapterIndexRef.current) {
        if (fragment) {
          canvasRef.current?.goToFragment(fragment);
        } else if (mode === "jump") {
          canvasRef.current?.goToRatio(ratio ?? 0);
        }
        return;
      }
      clearSaveTimer();
      void persistProgress();
      const next: InitialPosition =
        mode === "forward"
          ? { kind: "start" }
          : mode === "backward"
            ? { kind: "end" }
            : { kind: "ratio", ratio: ratio ?? 0 };
      setInitialPosition(next);
      setInitialFragment(fragment ?? null);
      setPosition(null);
      setTocOpen(false);
      setChapterIndex(target);
    },
    [clearSaveTimer, persistProgress, closeSelection],
  );

  const handleBoundary = useCallback(
    (direction: -1 | 1) => {
      goToChapter(
        chapterIndexRef.current + direction,
        direction === 1 ? "forward" : "backward",
      );
    },
    [goToChapter],
  );

  const handleInternalLink = useCallback(
    (href: string, fragment: string | null) => {
      const list = spineRef.current;
      if (!list) {
        return;
      }
      const index = list.findIndex((item) => item.href === href);
      if (index >= 0) {
        goToChapter(index, "jump", 0, fragment);
        return;
      }
      const entry = tocRef.current.find(
        (item) => item.href === href && item.chapterIndex != null,
      );
      if (entry && entry.chapterIndex != null) {
        goToChapter(entry.chapterIndex, "jump", 0, fragment ?? entry.fragment);
      }
    },
    [goToChapter],
  );

  const handleTocSelect = useCallback(
    (entry: TocEntry) => {
      if (entry.chapterIndex == null) {
        return;
      }
      setTocOpen(false);
      goToChapter(entry.chapterIndex, "jump", 0, entry.fragment);
    },
    [goToChapter],
  );

  const handleEscape = useCallback(() => {
    // 优先关闭快捷键帮助 / 高亮卡片 / 划词气泡；都没有时再关目录 / 设置面板
    if (shortcutsOpen) {
      setShortcutsOpen(false);
      return;
    }
    if (activeHighlight) {
      setActiveHighlight(null);
      return;
    }
    if (selection) {
      closeSelection();
      return;
    }
    setTocOpen(false);
    setSettingsOpen(false);
  }, [shortcutsOpen, activeHighlight, selection, closeSelection]);

  const chapter =
    spine && chapterIndex >= 0 && chapterIndex < spine.length ? spine[chapterIndex] : null;
  const activePosition = position && position.chapter === chapterIndex ? position.position : null;
  const chapterCompletion = activePosition ? clamp(activePosition.completion, 0, 1) : 0;
  const bookProgress =
    spine && spine.length > 0
      ? clamp((chapterIndex + chapterCompletion) / spine.length, 0, 1)
      : 0;

  // 目录 / 设置 / 快捷键帮助 / 划词气泡 / 高亮卡片打开时 chrome 常驻可见
  const chromeShown =
    chromeVisible ||
    tocOpen ||
    settingsOpen ||
    shortcutsOpen ||
    selection !== null ||
    activeHighlight !== null ||
    !chapter;

  return (
    <main className="relative min-h-0 flex-1 overflow-hidden bg-bg">
      {chapter ? (
        <ChapterCanvas
          ref={canvasRef}
          bookId={book.id}
          chapterHref={chapter.href}
          chapterUrl={chapter.url}
          initialPosition={initialPosition}
          initialFragment={initialFragment}
          settings={settings}
          onProgress={handleProgress}
          onBoundary={handleBoundary}
          onInternalLink={handleInternalLink}
          onActivity={poke}
          onPageTurn={handlePageTurn}
          onSelection={handleSelection}
          highlights={highlights}
          onHighlightClick={handleHighlightClick}
          onEscape={handleEscape}
        />
      ) : (
        <div className="flex h-full flex-col items-center justify-center gap-4 px-8 text-center">
          {loadError ? (
            <>
              <p className="max-w-sm text-sm leading-relaxed text-muted">无法打开这本书：{loadError}</p>
              <button
                type="button"
                onClick={() => {
                  void handleBack();
                }}
                className="h-8 rounded-full border border-line px-4 text-xs text-ink transition-colors hover:bg-surface-strong focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
              >
                返回书架
              </button>
            </>
          ) : (
            <span className="font-serif text-sm italic text-muted">正在打开…</span>
          )}
        </div>
      )}

      <ReaderToolbar
        visible={chromeShown}
        bookTitle={book.title}
        chapterTitle={chapter?.title ?? ""}
        readingMode={settings.readingMode}
        onBack={() => {
          void handleBack();
        }}
        onOpenNotebook={openNotebook}
        onToggleToc={() => {
          setSettingsOpen(false);
          setTocOpen((open) => !open);
        }}
        onToggleSettings={() => {
          setTocOpen(false);
          setSettingsOpen((open) => !open);
        }}
        onToggleMode={() =>
          settings.setReadingMode(settings.readingMode === "paged" ? "scroll" : "paged")
        }
        onShowShortcuts={() => setShortcutsOpen(true)}
      />

      <TocDrawer
        open={tocOpen}
        bookTitle={book.title}
        entries={toc}
        currentChapter={chapterIndex}
        onClose={() => setTocOpen(false)}
        onSelect={handleTocSelect}
      />

      <SettingsPanel open={settingsOpen} onClose={() => setSettingsOpen(false)} />

      {chapter ? (
        <ProgressBar
          visible={chromeShown}
          chapterTitle={chapter.title}
          chapterIndex={chapterIndex}
          totalChapters={spine?.length ?? 0}
          completion={chapterCompletion}
          bookProgress={bookProgress}
          position={activePosition}
        />
      ) : null}

      <TranslatePopover
        anchor={selection}
        onClose={closeSelection}
        bookId={book.id}
        chapterIndex={chapterIndex}
        onCreateHighlight={handleCreateHighlight}
        onAddVocabulary={handleAddVocabulary}
      />

      {activeHighlight ? (
        <HighlightCard
          highlight={activeHighlight.highlight}
          rect={activeHighlight.rect}
          onUpdateColor={handleUpdateHighlightColor}
          onUpdateNote={handleUpdateHighlightNote}
          onDelete={handleDeleteHighlight}
          onClose={() => setActiveHighlight(null)}
        />
      ) : null}

      <ShortcutsModal open={shortcutsOpen} onClose={closeShortcuts} />

      {vocabToast ? (
        <div
          role="status"
          aria-live="polite"
          className="lr-popover-enter pointer-events-none fixed bottom-16 left-1/2 z-[80] -translate-x-1/2 rounded-full border border-line bg-bg-elevated/95 px-4 py-2 text-xs text-ink shadow-[var(--shadow-md)] backdrop-blur-md"
        >
          {vocabToast}
        </div>
      ) : null}
    </main>
  );
}
