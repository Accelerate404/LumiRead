import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import {
  ArrowRight,
  BookOpen,
  Highlighter,
  Languages,
  LoaderCircle,
  NotebookPen,
  Plus,
  Search,
  Upload,
  X,
} from "lucide-react";

import { useLibraryStore } from "../../stores/libraryStore";
import { useReaderStore } from "../../stores/readerStore";
import type { Book } from "../../types";
import { ThemeSwitcher } from "../ThemeSwitcher";
import { BookCard } from "./BookCard";

type SortKey = "recent" | "title";
type ImportPhase = "idle" | "picking" | "importing";

const SORT_OPTIONS: ReadonlyArray<{ id: SortKey; label: string }> = [
  { id: "recent", label: "最近阅读" },
  { id: "title", label: "书名" },
];

/** 工具栏控件的统一键盘焦点样式（不使用浏览器默认 outline）。 */
const TOOL_FOCUS =
  "focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong";

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** 把对话框返回值（单路径 / 多路径 / 取消）归一化为路径数组。 */
function normalizeSelectedPaths(selected: string | string[] | null): string[] {
  if (!selected) {
    return [];
  }
  return Array.isArray(selected) ? selected : [selected];
}

function sortBooks(books: Book[], sort: SortKey): Book[] {
  const sorted = [...books];
  if (sort === "title") {
    sorted.sort((a, b) => a.title.localeCompare(b.title, "zh-Hans-CN", { numeric: true }));
  } else {
    // 最近阅读：优先 lastOpenedAt，其次加入时间，降序。
    sorted.sort((a, b) => (b.lastOpenedAt ?? b.addedAt) - (a.lastOpenedAt ?? a.addedAt));
  }
  return sorted;
}

/** 书架：搜索、排序、导入（点击 / 原生拖放）、删除确认与空状态。 */
export function Bookshelf() {
  const books = useLibraryStore((s) => s.books);
  const progressMap = useLibraryStore((s) => s.progressMap);
  const loading = useLibraryStore((s) => s.loading);
  const error = useLibraryStore((s) => s.error);
  const loadBooks = useLibraryStore((s) => s.loadBooks);
  const importEpubPaths = useLibraryStore((s) => s.importEpubPaths);
  const deleteBook = useLibraryStore((s) => s.deleteBook);
  const clearError = useLibraryStore((s) => s.clearError);
  const openBook = useReaderStore((s) => s.openBook);
  const openNotebook = useReaderStore((s) => s.openNotebook);

  const [searchQuery, setSearchQuery] = useState("");
  const [sort, setSort] = useState<SortKey>("recent");
  const [phase, setPhase] = useState<ImportPhase>("idle");
  const [dragActive, setDragActive] = useState(false);
  // 对话框打开 / 导入进行中 / 拖放导入共用一把锁，避免并发重复导入。
  const busyRef = useRef(false);
  const didLoadRef = useRef(false);

  const busy = phase !== "idle";
  const importing = phase === "importing";

  // 挂载（包括从阅读器返回后的重新挂载）时刷新书架与全部阅读进度。
  useEffect(() => {
    // 开发模式 StrictMode 会重复执行 effect，书架数据只需拉取一次。
    if (didLoadRef.current) {
      return;
    }
    didLoadRef.current = true;
    void loadBooks().catch((err: unknown) => {
      console.error("加载书架失败", err);
    });
  }, [loadBooks]);

  const runImport = useCallback(
    async (paths: string[]) => {
      if (busyRef.current || paths.length === 0) {
        return;
      }
      busyRef.current = true;
      setPhase("importing");
      try {
        await importEpubPaths(paths);
      } catch (err) {
        // store 会逐本捕获失败并写入 error，这里只兜底意外异常。
        console.error("导入 EPUB 失败", err);
      } finally {
        busyRef.current = false;
        setPhase("idle");
      }
    },
    [importEpubPaths],
  );

  const handleImportClick = useCallback(async () => {
    if (busyRef.current) {
      return;
    }
    if (!isTauriRuntime()) {
      // 纯浏览器预览没有原生对话框：复用 store 的错误提示，不调用 Tauri API。
      await importEpubPaths([]);
      return;
    }
    busyRef.current = true;
    setPhase("picking");
    try {
      const selected = await open({
        multiple: true,
        title: "选择 EPUB 电子书",
        filters: [{ name: "EPUB 电子书", extensions: ["epub"] }],
      });
      const paths = normalizeSelectedPaths(selected);
      if (paths.length > 0) {
        setPhase("importing");
        await importEpubPaths(paths);
      }
    } catch (err) {
      console.error("选择 EPUB 文件失败", err);
      // 对话框自身异常（如权限缺失）也展示到页面错误条。
      useLibraryStore.setState({ error: "无法打开文件选择器，请稍后重试" });
    } finally {
      busyRef.current = false;
      setPhase("idle");
    }
  }, [importEpubPaths]);

  // Tauri 原生拖放导入：仅在桌面环境注册，卸载时清理监听。
  useEffect(() => {
    if (!isTauriRuntime()) {
      return;
    }
    let cancelled = false;
    let unlisten: (() => void) | undefined;

    void (async () => {
      try {
        const stop = await getCurrentWebview().onDragDropEvent((event) => {
          if (cancelled) {
            return;
          }
          switch (event.payload.type) {
            case "enter":
            case "over":
              setDragActive(true);
              break;
            case "leave":
              setDragActive(false);
              break;
            case "drop":
              setDragActive(false);
              void runImport(event.payload.paths);
              break;
          }
        });
        if (cancelled) {
          // 注册完成前组件已卸载：立即注销，避免监听泄漏。
          stop();
        } else {
          unlisten = stop;
        }
      } catch (err) {
        console.error("注册拖放导入监听失败", err);
      }
    })();

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [runImport]);

  const trimmedQuery = searchQuery.trim();
  const normalizedQuery = trimmedQuery.toLowerCase();

  const visibleBooks = useMemo(() => {
    const matched = normalizedQuery
      ? books.filter(
          (book) =>
            book.title.toLowerCase().includes(normalizedQuery) ||
            book.author.toLowerCase().includes(normalizedQuery),
        )
      : books;
    return sortBooks(matched, sort);
  }, [books, normalizedQuery, sort]);

  const showLoading = loading && books.length === 0;
  const showEmptyShelf = !loading && books.length === 0;
  const showNoResults = books.length > 0 && visibleBooks.length === 0;
  const showGrid = books.length > 0 && visibleBooks.length > 0;

  const handleOpen = (book: Book) => {
    const progress = progressMap[book.id];
    openBook(book, progress?.chapterIndex ?? 0);
  };

  return (
    <main className="relative flex-1 overflow-y-auto">
      <div className="mx-auto flex min-h-full w-full max-w-5xl flex-col px-10 pb-20 pt-12">
        <header className="flex items-end justify-between gap-6">
          <div className="min-w-0">
            <p className="mb-2.5 text-[11px] font-medium uppercase tracking-[0.24em] text-muted">
              YOUR LIBRARY
            </p>
            <h1 className="font-serif text-[34px] font-medium leading-none tracking-tight text-ink">
              书架
            </h1>
            <p className="mt-3 text-sm text-muted">
              {books.length > 0
                ? `共 ${books.length} 本 · 全部离线保存`
                : "把 .epub 放进这里，开始一场双语精读。"}
            </p>
          </div>
          <ThemeSwitcher />
        </header>

        <div className="mt-9 h-px w-full bg-line" />

        {/* 工具栏：左侧搜索，右侧排序与导入。 */}
        <div className="mt-6 flex flex-wrap items-center gap-3">
          <div className="relative min-w-[180px] max-w-[280px] flex-1">
            <Search
              size={15}
              strokeWidth={1.7}
              aria-hidden="true"
              className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-faint"
            />
            <input
              type="search"
              value={searchQuery}
              onChange={(event) => setSearchQuery(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Escape" && searchQuery) {
                  event.preventDefault();
                  setSearchQuery("");
                }
              }}
              placeholder="搜索书名或作者"
              aria-label="搜索书名或作者"
              className={`h-9 w-full rounded-lg border border-line bg-bg-elevated/70 pl-9 pr-9 text-[13px] text-ink placeholder:text-faint transition-colors duration-150 focus:border-line-strong focus:bg-bg-elevated [&::-webkit-search-cancel-button]:appearance-none [&::-webkit-search-decoration]:appearance-none ${TOOL_FOCUS}`}
            />
            {searchQuery ? (
              <button
                type="button"
                aria-label="清除搜索"
                title="清除搜索"
                onClick={() => setSearchQuery("")}
                className={`absolute right-2 top-1/2 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded-md text-muted transition-colors duration-150 hover:bg-surface-strong hover:text-ink ${TOOL_FOCUS}`}
              >
                <X size={13} strokeWidth={1.8} aria-hidden="true" />
              </button>
            ) : null}
          </div>

          <div className="ml-auto flex flex-wrap items-center gap-2.5">
            <div
              role="radiogroup"
              aria-label="排序方式"
              className="flex h-9 items-center gap-0.5 rounded-lg border border-line bg-bg-elevated/60 p-1"
            >
              {SORT_OPTIONS.map((option) => {
                const active = option.id === sort;
                return (
                  <button
                    key={option.id}
                    type="button"
                    role="radio"
                    aria-checked={active}
                    onClick={() => setSort(option.id)}
                    className={`h-7 whitespace-nowrap rounded-md px-3 text-[12px] transition-colors duration-150 ${TOOL_FOCUS} ${
                      active ? "bg-surface-strong text-ink" : "text-muted hover:text-ink"
                    }`}
                  >
                    {option.label}
                  </button>
                );
              })}
            </div>

            <button
              type="button"
              onClick={openNotebook}
              title="精读笔记本"
              aria-label="打开精读笔记本"
              className="inline-flex h-9 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-lg border border-line bg-bg-elevated/60 px-3.5 text-[13px] text-ink transition-colors duration-200 hover:bg-surface-strong focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
            >
              <NotebookPen size={15} strokeWidth={1.7} aria-hidden="true" />
              <span>笔记本</span>
            </button>

            <button
              type="button"
              onClick={() => {
                void handleImportClick();
              }}
              disabled={busy}
              aria-busy={importing}
              className="inline-flex h-9 shrink-0 items-center gap-1.5 whitespace-nowrap rounded-lg bg-accent px-3.5 text-[13px] font-medium text-bg-elevated shadow-[var(--shadow-sm)] transition-colors duration-200 hover:bg-accent/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus-visible:ring-offset-2 focus-visible:ring-offset-bg disabled:opacity-55"
            >
              <ImportButtonContent phase={phase} />
            </button>
          </div>
        </div>

        {error ? (
          <div
            role="alert"
            className="mt-4 flex items-center justify-between gap-3 rounded-lg border border-line bg-surface px-4 py-2.5 text-sm text-accent"
          >
            <p className="min-w-0 flex-1 break-words leading-relaxed">{error}</p>
            <button
              type="button"
              aria-label="关闭错误提示"
              title="关闭"
              onClick={clearError}
              className="-mr-1 flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-accent/80 transition-colors duration-150 hover:bg-accent-soft hover:text-accent focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
            >
              <X size={14} strokeWidth={1.8} aria-hidden="true" />
            </button>
          </div>
        ) : null}

        {showLoading ? (
          <p className="mt-14 text-center text-xs tracking-[0.22em] text-faint" role="status">
            加载中…
          </p>
        ) : null}

        {showEmptyShelf ? (
          <EmptyShelf
            phase={phase}
            busy={busy}
            onImport={() => {
              void handleImportClick();
            }}
          />
        ) : null}

        {showNoResults ? (
          <NoResults query={trimmedQuery} onClear={() => setSearchQuery("")} />
        ) : null}

        {showGrid ? (
          <section
            aria-label="书籍列表"
            className="mt-8 grid grid-cols-[repeat(auto-fill,minmax(148px,1fr))] gap-x-6 gap-y-8"
          >
            {visibleBooks.map((book) => (
              <BookCard
                key={book.id}
                book={book}
                progress={progressMap[book.id]}
                onOpen={() => handleOpen(book)}
                onDelete={() => deleteBook(book.id)}
              />
            ))}
          </section>
        ) : null}
      </div>

      <DragOverlay active={dragActive} />
    </main>
  );
}

/** 导入按钮的文字与图标（主按钮与空状态按钮共用）。 */
function ImportButtonContent({ phase }: { phase: ImportPhase }) {
  if (phase === "importing") {
    return (
      <>
        <LoaderCircle size={14} strokeWidth={1.9} className="animate-spin" aria-hidden="true" />
        <span>导入中…</span>
      </>
    );
  }
  return (
    <>
      <Plus size={15} strokeWidth={2} aria-hidden="true" />
      <span>导入 EPUB</span>
    </>
  );
}

/** 空书架三步引导：导入 → 划词翻译 → 高亮笔记（真实顺序，图标克制）。 */
const EMPTY_STEPS = [
  { icon: Upload, label: "导入书籍" },
  { icon: Languages, label: "划词翻译" },
  { icon: Highlighter, label: "高亮笔记" },
] as const;

/** 无书时的居中空状态：衬线标题 + 主导入按钮 + 拖放提示 + 三步引导。 */
function EmptyShelf({
  phase,
  busy,
  onImport,
}: {
  phase: ImportPhase;
  busy: boolean;
  onImport: () => void;
}) {
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-6 py-20 text-center">
      <div className="flex h-14 w-14 items-center justify-center rounded-full border border-line bg-bg-elevated shadow-[var(--shadow-sm)]">
        <BookOpen size={22} strokeWidth={1.4} className="text-muted" aria-hidden="true" />
      </div>
      <div className="space-y-2">
        <h2 className="font-serif text-[22px] leading-snug text-ink">书架还是空的</h2>
        <p className="mx-auto max-w-md text-sm leading-relaxed text-muted">
          把 .epub 放进这里，开始一场双语精读。书籍、进度与笔记只保存在本机。
        </p>
      </div>
      <div className="flex flex-col items-center gap-2.5">
        <button
          type="button"
          onClick={onImport}
          disabled={busy}
          aria-busy={phase === "importing"}
          className="inline-flex h-10 items-center gap-1.5 whitespace-nowrap rounded-full bg-accent px-5 text-[13px] font-medium text-bg-elevated shadow-[var(--shadow-sm)] transition-colors duration-200 hover:bg-accent/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/50 focus-visible:ring-offset-2 focus-visible:ring-offset-bg disabled:opacity-55"
        >
          <ImportButtonContent phase={phase} />
        </button>
        <p className="text-[11px] tracking-wide text-faint">或将 .epub 文件拖入窗口</p>
      </div>
      <ol
        aria-label="开始精读的三步"
        className="mt-2 flex flex-wrap items-center justify-center gap-2 text-[11.5px] text-muted"
      >
        {EMPTY_STEPS.map((step, index) => {
          const Icon = step.icon;
          return (
            <li key={step.label} className="flex items-center gap-2">
              {index > 0 ? (
                <ArrowRight size={12} strokeWidth={1.5} className="text-faint" aria-hidden="true" />
              ) : null}
              <Icon size={13} strokeWidth={1.7} className="text-faint" aria-hidden="true" />
              <span>{step.label}</span>
            </li>
          );
        })}
      </ol>
    </div>
  );
}

/** 有书但搜索无结果时的居中空状态。 */
function NoResults({ query, onClear }: { query: string; onClear: () => void }) {
  return (
    <div className="flex flex-1 flex-col items-center justify-center gap-5 py-20 text-center">
      <div className="flex h-12 w-12 items-center justify-center rounded-full border border-line bg-bg-elevated shadow-[var(--shadow-sm)]">
        <Search size={18} strokeWidth={1.4} className="text-muted" aria-hidden="true" />
      </div>
      <div className="space-y-1.5">
        <h2 className="font-serif text-xl text-ink">没有找到匹配的书籍</h2>
        <p className="mx-auto max-w-sm break-words text-sm leading-relaxed text-muted">
          没有与「{query}」匹配的书名或作者，换个关键词试试。
        </p>
      </div>
      <button
        type="button"
        onClick={onClear}
        className="inline-flex h-8 items-center gap-1.5 whitespace-nowrap rounded-full border border-line bg-bg-elevated px-3.5 text-[12px] text-ink transition-colors duration-200 hover:border-line-strong hover:bg-surface focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
      >
        <X size={12} strokeWidth={1.8} aria-hidden="true" />
        清除搜索
      </button>
    </div>
  );
}

/** 拖放遮罩：覆盖整个窗口（含标题栏），仅提示，不拦截任何指针事件。 */
function DragOverlay({ active }: { active: boolean }) {
  return (
    <div
      role="status"
      aria-hidden={!active}
      className={`pointer-events-none fixed inset-0 z-50 flex items-center justify-center bg-bg/80 px-8 transition-opacity duration-200 ease-out ${
        active ? "opacity-100 backdrop-blur-md" : "opacity-0"
      }`}
    >
      <div
        className={`flex w-full max-w-md flex-col items-center gap-3 rounded-2xl border border-dashed border-line-strong bg-bg-elevated/70 px-8 py-12 text-center shadow-[var(--shadow-lg)] transition-transform duration-200 ease-out ${
          active ? "scale-100" : "scale-[0.98]"
        }`}
      >
        <div className="flex h-12 w-12 items-center justify-center rounded-full border border-line bg-bg">
          <Upload size={20} strokeWidth={1.4} className="text-accent" aria-hidden="true" />
        </div>
        <p className="font-serif text-lg text-ink">松开以导入 EPUB</p>
        <p className="text-[11px] tracking-[0.2em] text-muted">仅支持 .epub 文件</p>
      </div>
    </div>
  );
}
