import { useEffect, useRef, useState } from "react";
import { ArrowUpRight, EyeOff, Trash2 } from "lucide-react";

import type { VocabItem } from "../../types";
import { formatRelativeTime } from "../../utils/format";
import { formatPhonetic, languagePairLabel, splitSentenceByWord } from "./vocabHelpers";

export interface VocabCardProps {
  item: VocabItem;
  /** 所属书名（无 bookId 或书架中找不到时为 null）。 */
  bookTitle: string | null;
  reviewMode: boolean;
  onNavigate: () => void;
  /** 返回 false 表示删除失败（错误由父级错误条展示），卡片收起确认态。 */
  onDelete: () => Promise<boolean> | void;
}

const FOCUS_RING =
  "focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong";

/** 生词卡片：衬线词头 + 音标 + 释义 + 语境原句（生词加粗）；复习模式遮住释义与语境。 */
export function VocabCard({ item, bookTitle, reviewMode, onNavigate, onDelete }: VocabCardProps) {
  const [expanded, setExpanded] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);

  const phonetic = formatPhonetic(item.phonetic);
  const masked = reviewMode && !expanded;
  const canNavigate = item.bookId !== null && item.chapterIndex !== null;
  const contextParts = item.contextSentence
    ? splitSentenceByWord(item.contextSentence, item.wordOrPhrase)
    : [];

  // 进入复习模式时重新遮住，保证自测语义。
  useEffect(() => {
    if (reviewMode) {
      setExpanded(false);
    }
  }, [reviewMode]);

  useEffect(() => {
    if (confirming) {
      cancelRef.current?.focus({ preventScroll: true });
    }
  }, [confirming]);

  const handleConfirmDelete = async () => {
    if (deleting) {
      return;
    }
    setDeleting(true);
    try {
      const removed = await onDelete();
      if (removed === false) {
        setConfirming(false);
      }
    } catch (err) {
      console.error("删除生词失败", err);
      setConfirming(false);
    } finally {
      setDeleting(false);
    }
  };

  const metaParts: string[] = [];
  if (item.bookId) {
    metaParts.push(bookTitle ?? "未知书籍");
  }
  if (item.chapterIndex != null) {
    metaParts.push(`第 ${item.chapterIndex + 1} 章`);
  }
  metaParts.push(languagePairLabel(item.sourceLang, item.targetLang));
  metaParts.push(formatRelativeTime(item.createdAt));
  const metaText = metaParts.join(" · ");

  return (
    <article
      onClick={() => {
        if (reviewMode) {
          setExpanded((value) => !value);
        }
      }}
      className={`flex flex-col rounded-lg border border-line bg-bg-elevated p-4 shadow-[var(--shadow-sm)] transition-colors duration-200 hover:border-line-strong ${
        reviewMode ? "cursor-pointer" : ""
      }`}
    >
      <div className="flex flex-wrap items-baseline gap-x-2.5 gap-y-1">
        <h3 className="break-words font-serif text-[19px] font-medium leading-snug text-ink">
          {item.wordOrPhrase}
        </h3>
        {phonetic ? <span className="text-[12px] text-muted">{phonetic}</span> : null}
      </div>

      {masked ? (
        <button
          type="button"
          onClick={(event) => {
            event.stopPropagation();
            setExpanded(true);
          }}
          className={`mt-3 flex w-full items-center gap-2 rounded-md border border-dashed border-line-strong bg-surface px-3 py-2.5 text-left text-[12px] text-muted transition-colors duration-150 hover:bg-surface-strong hover:text-ink ${FOCUS_RING}`}
        >
          <EyeOff size={13} strokeWidth={1.7} aria-hidden="true" />
          点击展开
        </button>
      ) : (
        <>
          <p className="mt-2 break-words text-[13px] leading-relaxed text-ink">
            {item.translation}
          </p>
          {contextParts.length > 0 ? (
            <p className="mt-2 break-words text-[12.5px] italic leading-relaxed text-muted line-clamp-3">
              {contextParts.map((part, index) =>
                part.matched ? (
                  <strong key={index} className="font-semibold text-ink">
                    {part.text}
                  </strong>
                ) : (
                  <span key={index}>{part.text}</span>
                ),
              )}
            </p>
          ) : null}
          {reviewMode ? (
            <button
              type="button"
              onClick={(event) => {
                event.stopPropagation();
                setExpanded(false);
              }}
              className={`mt-2 self-start rounded text-[11px] text-faint transition-colors duration-150 hover:text-ink ${FOCUS_RING}`}
            >
              收起
            </button>
          ) : null}
        </>
      )}

      {/* mt-auto 让卡片在网格中等高时底部对齐；pt-3.5 保证与正文的最小间距。 */}
      <div className="mt-auto pt-3.5">
        <div className="border-t border-line pt-2.5">
          {confirming ? (
            <div
              className="flex items-center justify-between gap-3"
              onKeyDown={(event) => {
                if (event.key === "Escape" && !deleting) {
                  event.stopPropagation();
                  setConfirming(false);
                }
              }}
            >
              <p className="text-[12px] text-muted">删除这个生词？</p>
              <div className="flex shrink-0 items-center gap-1.5">
                <button
                  ref={cancelRef}
                  type="button"
                  disabled={deleting}
                  onClick={(event) => {
                    event.stopPropagation();
                    setConfirming(false);
                  }}
                  className={`h-7 rounded-md border border-line px-2.5 text-[11px] text-muted transition-colors duration-150 hover:bg-surface-strong hover:text-ink disabled:opacity-55 ${FOCUS_RING}`}
                >
                  取消
                </button>
                <button
                  type="button"
                  disabled={deleting}
                  onClick={(event) => {
                    event.stopPropagation();
                    void handleConfirmDelete();
                  }}
                  className={`h-7 min-w-[48px] rounded-md bg-accent px-2.5 text-[11px] font-medium text-bg-elevated transition-opacity duration-150 hover:opacity-90 disabled:opacity-60 ${FOCUS_RING}`}
                >
                  {deleting ? "删除中…" : "删除"}
                </button>
              </div>
            </div>
          ) : (
            <div className="flex items-center justify-between gap-3">
              <p className="min-w-0 flex-1 truncate text-[11px] text-faint" title={metaText}>
                {metaText}
              </p>
              <div className="flex shrink-0 items-center gap-1">
                {canNavigate ? (
                  <button
                    type="button"
                    onClick={(event) => {
                      event.stopPropagation();
                      onNavigate();
                    }}
                    className={`inline-flex h-7 items-center gap-1 rounded-md px-2 text-[12px] text-muted transition-colors duration-150 hover:bg-surface-strong hover:text-ink ${FOCUS_RING}`}
                  >
                    <ArrowUpRight size={12} strokeWidth={1.8} aria-hidden="true" />
                    跳回原文
                  </button>
                ) : null}
                <button
                  type="button"
                  aria-label={`删除生词 ${item.wordOrPhrase}`}
                  title="删除"
                  onClick={(event) => {
                    event.stopPropagation();
                    setConfirming(true);
                  }}
                  className={`flex h-7 w-7 items-center justify-center rounded-md text-faint transition-colors duration-150 hover:bg-accent-soft hover:text-accent ${FOCUS_RING}`}
                >
                  <Trash2 size={13} strokeWidth={1.7} aria-hidden="true" />
                </button>
              </div>
            </div>
          )}
        </div>
      </div>
    </article>
  );
}
