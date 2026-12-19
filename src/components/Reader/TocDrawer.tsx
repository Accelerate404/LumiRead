import { useEffect, useRef } from "react";
import { X } from "lucide-react";

import type { TocEntry } from "../../types";

export interface TocDrawerProps {
  open: boolean;
  bookTitle: string;
  entries: TocEntry[];
  currentChapter: number;
  onClose: () => void;
  onSelect: (entry: TocEntry) => void;
}

/** 左侧滑出式多级目录抽屉：按 depth 缩进，高亮当前所在章节。 */
export function TocDrawer({ open, bookTitle, entries, currentChapter, onClose, onSelect }: TocDrawerProps) {
  const activeRef = useRef<HTMLButtonElement | null>(null);
  const activeIndex = entries.findIndex((entry) => entry.chapterIndex === currentChapter);

  useEffect(() => {
    if (!open) {
      return;
    }
    // 抽屉滑入后再把当前章节滚动到可视区域中间
    const timer = window.setTimeout(() => {
      activeRef.current?.scrollIntoView({ block: "center", behavior: "smooth" });
    }, 120);
    return () => window.clearTimeout(timer);
  }, [open, currentChapter]);

  return (
    <>
      <div
        className={`absolute inset-0 z-40 bg-[rgba(15,16,18,0.28)] transition-opacity duration-300 ease-out ${
          open ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
        onClick={onClose}
        aria-hidden="true"
      />
      <aside
        className={`absolute inset-y-0 left-0 z-50 flex w-[320px] max-w-[86%] flex-col border-r border-line bg-bg shadow-[var(--shadow-lg)] transition-transform duration-300 ease-out ${
          open ? "translate-x-0" : "-translate-x-full"
        }`}
        aria-label="目录"
        aria-hidden={!open}
      >
        <div className="flex items-start justify-between gap-4 px-6 pb-4 pt-5">
          <div className="min-w-0">
            <p className="text-[10px] font-medium uppercase tracking-[0.24em] text-muted">Contents</p>
            <h2 className="mt-1.5 font-serif text-xl text-ink">目录</h2>
            <p className="mt-1 truncate text-xs text-muted">{bookTitle}</p>
          </div>
          <button
            type="button"
            onClick={onClose}
            title="关闭目录"
            aria-label="关闭目录"
            className="flex h-8 w-8 shrink-0 items-center justify-center rounded-md text-muted transition-colors hover:bg-surface-strong hover:text-ink focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
          >
            <X size={16} strokeWidth={1.7} />
          </button>
        </div>
        <div className="mx-6 h-px bg-line" />

        <nav className="min-h-0 flex-1 overflow-y-auto px-3 py-3">
          {entries.length === 0 ? (
            <p className="px-3 py-6 text-sm text-muted">这本书没有可用的目录。</p>
          ) : (
            <ul>
              {entries.map((entry, index) => {
                const active = index === activeIndex;
                const disabled = entry.chapterIndex == null;
                return (
                  <li key={entry.id}>
                    <button
                      ref={active ? activeRef : undefined}
                      type="button"
                      disabled={disabled}
                      onClick={() => onSelect(entry)}
                      style={{ paddingLeft: `${12 + Math.min(entry.depth, 5) * 14}px` }}
                      className={`flex w-full items-start justify-between gap-2 rounded-md py-2 pr-3 text-left text-[13px] leading-snug transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong ${
                        disabled
                          ? "cursor-default text-faint"
                          : active
                            ? "bg-accent-soft font-medium text-ink"
                            : "text-muted hover:bg-surface hover:text-ink"
                      }`}
                      aria-current={active ? "location" : undefined}
                    >
                      <span className="line-clamp-3">{entry.title}</span>
                      {active ? (
                        <span className="mt-1.5 h-1 w-1 shrink-0 rounded-full bg-accent" aria-hidden="true" />
                      ) : null}
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </nav>
      </aside>
    </>
  );
}
