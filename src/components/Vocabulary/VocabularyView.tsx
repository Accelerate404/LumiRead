import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { ReactElement } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ArrowLeft, BookOpen, EyeOff, Highlighter, RefreshCw, Search, X } from "lucide-react";

import { formatInvokeError } from "../../stores/libraryStore";
import type { Book, Highlight, VocabItem } from "../../types";
import { ExportMenu } from "./ExportMenu";
import { HighlightNoteCard } from "./HighlightNoteCard";
import { VocabCard } from "./VocabCard";
import { highlightMatchesQuery, isTauriRuntime, vocabMatchesQuery } from "./vocabHelpers";

/** 跳回阅读器的定位目标（高亮 / 生词二选一携带 id）。 */
export interface NavigateTarget {
  bookId: string;
  chapterIndex: number;
  highlightId?: string;
  vocabId?: string;
}

export interface VocabularyViewProps {
  /** 返回书架。 */
  onClose: () => void;
  /** 跳回书籍精确章节（高亮 / 生词定位由阅读器处理）。 */
  onNavigate: (target: NavigateTarget) => void;
}

type TabId = "highlights" | "vocab";

const ALL_BOOKS = "all";
const TOAST_DURATION_MS = 2800;
const TOOL_FOCUS =
  "focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong";

/**
 * 精读笔记本 + 生词本：杂志风页眉、Tab / 书籍筛选 / 关键词搜索 / 复习自测，
 * 高亮与生词卡片列表，Markdown / Anki 导出。数据一次拉全，前端按书籍与关键词过滤。
 */
export function VocabularyView({ onClose, onNavigate }: VocabularyViewProps): ReactElement {
  const [books, setBooks] = useState<Book[]>([]);
  const [highlights, setHighlights] = useState<Highlight[]>([]);
  const [vocabulary, setVocabulary] = useState<VocabItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [tab, setTab] = useState<TabId>("highlights");
  const [bookFilter, setBookFilter] = useState<string>(ALL_BOOKS);
  const [searchQuery, setSearchQuery] = useState("");
  const [reviewMode, setReviewMode] = useState(false);
  const [toast, setToast] = useState<string | null>(null);

  const didLoadRef = useRef(false);
  const toastTimerRef = useRef<number | null>(null);

  const loadAll = useCallback(async () => {
    // 纯浏览器预览：无后端时展示空态，不调用 Tauri API。
    if (!isTauriRuntime()) {
      setBooks([]);
      setHighlights([]);
      setVocabulary([]);
      setLoading(false);
      return;
    }
    setLoading(true);
    setError(null);
    try {
      const [bookList, highlightList, vocabList] = await Promise.all([
        invoke<Book[]>("list_books"),
        invoke<Highlight[]>("list_highlights"),
        invoke<VocabItem[]>("list_vocabulary"),
      ]);
      setBooks(bookList);
      setHighlights(highlightList);
      setVocabulary(vocabList);
    } catch (err) {
      setError(formatInvokeError(err));
    } finally {
      setLoading(false);
    }
  }, []);

  // 挂载时并行拉取全部数据；StrictMode 双调用只拉一次（与书架一致）。
  useEffect(() => {
    if (didLoadRef.current) {
      return;
    }
    didLoadRef.current = true;
    void loadAll();
  }, [loadAll]);

  // 卸载时清理 toast 定时器。
  useEffect(() => {
    return () => {
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
      }
    };
  }, []);

  const showToast = useCallback((message: string) => {
    setToast(message);
    if (toastTimerRef.current !== null) {
      window.clearTimeout(toastTimerRef.current);
    }
    toastTimerRef.current = window.setTimeout(() => {
      toastTimerRef.current = null;
      setToast(null);
    }, TOAST_DURATION_MS);
  }, []);

  const bookTitleMap = useMemo(() => {
    const map: Record<string, string> = {};
    for (const book of books) {
      map[book.id] = book.title;
    }
    return map;
  }, [books]);

  const needle = searchQuery.trim().toLowerCase();

  const visibleHighlights = useMemo(() => {
    return highlights
      .filter((item) => bookFilter === ALL_BOOKS || item.bookId === bookFilter)
      .filter((item) => highlightMatchesQuery(item, needle))
      .sort((a, b) => b.createdAt - a.createdAt);
  }, [highlights, bookFilter, needle]);

  const visibleVocabulary = useMemo(() => {
    return vocabulary
      .filter((item) => bookFilter === ALL_BOOKS || item.bookId === bookFilter)
      .filter((item) => vocabMatchesQuery(item, needle))
      .sort((a, b) => b.createdAt - a.createdAt);
  }, [vocabulary, bookFilter, needle]);

  const deleteHighlight = useCallback(async (id: string): Promise<boolean> => {
    if (!isTauriRuntime()) {
      setError("删除仅在桌面应用中可用");
      return false;
    }
    try {
      await invoke("delete_highlight", { id });
      setHighlights((prev) => prev.filter((item) => item.id !== id));
      return true;
    } catch (err) {
      setError(formatInvokeError(err));
      return false;
    }
  }, []);

  const deleteVocabulary = useCallback(async (id: string): Promise<boolean> => {
    if (!isTauriRuntime()) {
      setError("删除仅在桌面应用中可用");
      return false;
    }
    try {
      await invoke("delete_vocabulary", { id });
      setVocabulary((prev) => prev.filter((item) => item.id !== id));
      return true;
    } catch (err) {
      setError(formatInvokeError(err));
      return false;
    }
  }, []);

  const filteredBookTitle = bookFilter === ALL_BOOKS ? null : bookTitleMap[bookFilter] ?? null;
  const activeVisible = tab === "highlights" ? visibleHighlights : visibleVocabulary;
  const activeTotal = tab === "highlights" ? highlights.length : vocabulary.length;
  const tabs: ReadonlyArray<{ id: TabId; label: string; count: number }> = [
    { id: "highlights", label: "高亮笔记", count: visibleHighlights.length },
    { id: "vocab", label: "生词本", count: visibleVocabulary.length },
  ];

  return (
    <main className="flex h-full min-h-0 flex-1 flex-col overflow-hidden bg-bg text-ink">
      {/* 页眉 + 工具栏固定，内容区独立滚动。 */}
      <div className="mx-auto w-full max-w-5xl shrink-0 px-10 pb-6 pt-10">
        <header className="flex items-end justify-between gap-6">
          <div className="min-w-0">
            <p className="mb-2.5 text-[11px] font-medium uppercase tracking-[0.24em] text-muted">
              NOTEBOOK
            </p>
            <h1 className="font-serif text-[34px] font-medium leading-none tracking-tight text-ink">
              精读笔记本
            </h1>
            <p className="mt-3 text-sm text-muted">高亮笔记与生词，一处温习。</p>
          </div>
          <div className="flex shrink-0 items-center gap-2.5">
            <button
              type="button"
              onClick={onClose}
              className={`inline-flex h-9 items-center gap-1.5 rounded-lg border border-line bg-bg-elevated/70 px-3.5 text-[13px] text-ink shadow-[var(--shadow-sm)] transition-colors duration-200 hover:border-line-strong hover:bg-surface ${TOOL_FOCUS}`}
            >
              <ArrowLeft size={14} strokeWidth={1.8} aria-hidden="true" />
              返回书架
            </button>
            <ExportMenu
              bookId={bookFilter === ALL_BOOKS ? null : bookFilter}
              bookTitle={filteredBookTitle}
              disabled={loading}
              onNotice={showToast}
              onError={setError}
            />
          </div>
        </header>

        <div className="mt-8 h-px w-full bg-line" />

        {/* 工具栏：Tab / 书籍筛选 / 搜索 / 刷新 / 复习自测。 */}
        <div className="mt-6 flex flex-wrap items-center gap-3">
          <div
            role="tablist"
            aria-label="笔记本视图"
            className="flex h-9 items-center gap-0.5 rounded-lg border border-line bg-bg-elevated/60 p-1"
          >
            {tabs.map((item) => {
              const active = item.id === tab;
              return (
                <button
                  key={item.id}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  onClick={() => setTab(item.id)}
                  className={`inline-flex h-7 items-center gap-1.5 whitespace-nowrap rounded-md px-3 text-[12px] transition-colors duration-150 ${TOOL_FOCUS} ${
                    active ? "bg-surface-strong text-ink" : "text-muted hover:text-ink"
                  }`}
                >
                  {item.label}
                  <span className={`text-[10px] tabular-nums ${active ? "text-accent" : "text-faint"}`}>
                    {item.count}
                  </span>
                </button>
              );
            })}
          </div>

          <select
            value={bookFilter}
            onChange={(event) => setBookFilter(event.target.value)}
            aria-label="按书籍筛选"
            title="按书籍筛选"
            className={`h-9 max-w-[200px] rounded-lg border border-line bg-bg-elevated/70 px-2.5 text-[13px] text-ink transition-colors duration-150 hover:border-line-strong ${TOOL_FOCUS}`}
          >
            <option value={ALL_BOOKS}>全部书籍</option>
            {books.map((book) => (
              <option key={book.id} value={book.id}>
                {book.title}
              </option>
            ))}
          </select>

          <div className="relative min-w-[180px] max-w-[300px] flex-1">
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
              placeholder={tab === "highlights" ? "搜索原文、译文或笔记" : "搜索生词、释义或语境"}
              aria-label={tab === "highlights" ? "搜索高亮笔记" : "搜索生词"}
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

          <div className="ml-auto flex items-center gap-2.5">
            <button
              type="button"
              onClick={() => {
                void loadAll();
              }}
              disabled={loading}
              title="刷新"
              aria-label="刷新笔记与生词"
              className={`flex h-9 w-9 items-center justify-center rounded-lg border border-line bg-bg-elevated/60 text-muted transition-colors duration-150 hover:border-line-strong hover:text-ink disabled:opacity-55 ${TOOL_FOCUS}`}
            >
              <RefreshCw
                size={14}
                strokeWidth={1.8}
                className={loading ? "animate-spin motion-reduce:animate-none" : ""}
                aria-hidden="true"
              />
            </button>
            <button
              type="button"
              role="switch"
              aria-checked={reviewMode}
              onClick={() => setReviewMode((value) => !value)}
              className={`inline-flex h-9 items-center gap-2 rounded-lg border px-3 text-[12px] transition-colors duration-200 ${TOOL_FOCUS} ${
                reviewMode
                  ? "border-accent/35 bg-accent-soft text-accent"
                  : "border-line bg-bg-elevated/60 text-muted hover:text-ink"
              }`}
            >
              <EyeOff size={13} strokeWidth={1.7} aria-hidden="true" />
              <span className="whitespace-nowrap">遮住译文自测</span>
              <span
                aria-hidden="true"
                className={`relative h-4 w-7 shrink-0 rounded-full transition-colors duration-200 ${
                  reviewMode ? "bg-accent/70" : "bg-surface-strong"
                }`}
              >
                <span
                  className={`absolute left-0 top-0.5 h-3 w-3 rounded-full bg-bg-elevated shadow-[var(--shadow-sm)] transition-transform duration-200 ${
                    reviewMode ? "translate-x-[14px]" : "translate-x-0.5"
                  }`}
                />
              </span>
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
              onClick={() => setError(null)}
              className={`-mr-1 flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-accent/80 transition-colors duration-150 hover:bg-accent-soft hover:text-accent ${TOOL_FOCUS}`}
            >
              <X size={14} strokeWidth={1.8} aria-hidden="true" />
            </button>
          </div>
        ) : null}
      </div>

      {/* 内容区：独立滚动。 */}
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div
          role="tabpanel"
          aria-label={tab === "highlights" ? "高亮笔记列表" : "生词列表"}
          className="mx-auto w-full max-w-5xl px-10 pb-16 pt-7"
        >
          {loading ? (
            <div role="status" aria-label="加载中" className="space-y-4">
              <span className="sr-only">加载中…</span>
              <div className="h-28 animate-pulse rounded-lg border border-line bg-surface motion-reduce:animate-none" />
              <div className="h-24 animate-pulse rounded-lg border border-line bg-surface motion-reduce:animate-none" />
              <div className="h-28 animate-pulse rounded-lg border border-line bg-surface motion-reduce:animate-none" />
            </div>
          ) : activeVisible.length > 0 ? (
            tab === "highlights" ? (
              <div className="space-y-4">
                {visibleHighlights.map((item) => (
                  <HighlightNoteCard
                    key={item.id}
                    highlight={item}
                    bookTitle={bookTitleMap[item.bookId] ?? null}
                    reviewMode={reviewMode}
                    onNavigate={() =>
                      onNavigate({
                        bookId: item.bookId,
                        chapterIndex: item.chapterIndex,
                        highlightId: item.id,
                      })
                    }
                    onDelete={() => deleteHighlight(item.id)}
                  />
                ))}
              </div>
            ) : (
              <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
                {visibleVocabulary.map((item) => (
                  <VocabCard
                    key={item.id}
                    item={item}
                    bookTitle={item.bookId ? bookTitleMap[item.bookId] ?? null : null}
                    reviewMode={reviewMode}
                    onNavigate={() => {
                      if (item.bookId !== null && item.chapterIndex !== null) {
                        onNavigate({
                          bookId: item.bookId,
                          chapterIndex: item.chapterIndex,
                          vocabId: item.id,
                        });
                      }
                    }}
                    onDelete={() => deleteVocabulary(item.id)}
                  />
                ))}
              </div>
            )
          ) : activeTotal === 0 ? (
            <EmptyNotebook tab={tab} />
          ) : (
            <NoMatch tab={tab} query={searchQuery.trim()} onClear={() => setSearchQuery("")} />
          )}
        </div>
      </div>

      {toast ? (
        <div
          role="status"
          className="pointer-events-none fixed bottom-6 left-1/2 z-40 w-max max-w-[min(560px,86vw)] -translate-x-1/2 rounded-full border border-line bg-bg-elevated px-4 py-2 text-[12px] text-ink shadow-[var(--shadow-md)]"
        >
          <p className="truncate" title={toast}>
            {toast}
          </p>
        </div>
      ) : null}
    </main>
  );
}

/** 从未有过数据时的空状态：说明如何添加第一条内容。 */
function EmptyNotebook({ tab }: { tab: TabId }) {
  const isHighlights = tab === "highlights";
  return (
    <div className="flex flex-col items-center justify-center gap-5 py-20 text-center">
      <div className="flex h-14 w-14 items-center justify-center rounded-full border border-line bg-bg-elevated shadow-[var(--shadow-sm)]">
        {isHighlights ? (
          <Highlighter size={22} strokeWidth={1.4} className="text-muted" aria-hidden="true" />
        ) : (
          <BookOpen size={22} strokeWidth={1.4} className="text-muted" aria-hidden="true" />
        )}
      </div>
      <div className="space-y-1.5">
        <h2 className="font-serif text-xl text-ink">
          {isHighlights ? "还没有高亮笔记" : "生词本还是空的"}
        </h2>
        <p className="mx-auto max-w-md text-sm leading-relaxed text-muted">
          {isHighlights
            ? "阅读时划选文字即可添加高亮，笔记会汇总到这里。"
            : "划词翻译后点「收藏至生词本」，生词会汇总到这里。"}
        </p>
      </div>
    </div>
  );
}

/** 有数据但筛选 / 搜索无结果时的空状态。 */
function NoMatch({ tab, query, onClear }: { tab: TabId; query: string; onClear: () => void }) {
  return (
    <div className="flex flex-col items-center justify-center gap-5 py-20 text-center">
      <div className="flex h-12 w-12 items-center justify-center rounded-full border border-line bg-bg-elevated shadow-[var(--shadow-sm)]">
        <Search size={18} strokeWidth={1.4} className="text-muted" aria-hidden="true" />
      </div>
      <div className="space-y-1.5">
        <h2 className="font-serif text-xl text-ink">
          没有匹配的{tab === "highlights" ? "高亮笔记" : "生词"}
        </h2>
        <p className="mx-auto max-w-sm break-words text-sm leading-relaxed text-muted">
          {query
            ? `没有与「${query}」匹配的内容，换个关键词或书籍筛选试试。`
            : "当前书籍筛选下没有内容，试试切换到全部书籍。"}
        </p>
      </div>
      {query ? (
        <button
          type="button"
          onClick={onClear}
          className={`inline-flex h-8 items-center gap-1.5 whitespace-nowrap rounded-full border border-line bg-bg-elevated px-3.5 text-[12px] text-ink transition-colors duration-200 hover:border-line-strong hover:bg-surface ${TOOL_FOCUS}`}
        >
          <X size={12} strokeWidth={1.8} aria-hidden="true" />
          清除搜索
        </button>
      ) : null}
    </div>
  );
}
