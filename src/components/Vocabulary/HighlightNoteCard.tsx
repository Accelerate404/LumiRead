import { useEffect, useRef, useState } from "react";
import { ArrowUpRight, EyeOff, Trash2 } from "lucide-react";

import type { Highlight } from "../../types";
import { formatRelativeTime } from "../../utils/format";
import { highlightBarColor } from "./vocabHelpers";

export interface HighlightNoteCardProps {
  highlight: Highlight;
  /** 所属书名（书架中找不到时为 null，显示「未知书籍」）。 */
  bookTitle: string | null;
  reviewMode: boolean;
  onNavigate: () => void;
  /** 返回 false 表示删除失败（错误由父级错误条展示），卡片收起确认态。 */
  onDelete: () => Promise<boolean> | void;
}

const FOCUS_RING =
  "focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong";

/** 高亮笔记卡片：左侧 3px 色条 + 衬线原文 + 译文 / 笔记 + 出处与操作；复习模式遮住译文与笔记。 */
export function HighlightNoteCard({
  highlight,
  bookTitle,
  reviewMode,
  onNavigate,
  onDelete,
}: HighlightNoteCardProps) {
  const [expanded, setExpanded] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);

  const hasTranslation = Boolean(highlight.translation?.trim());
  const hasNote = Boolean(highlight.note?.trim());
  const maskable = hasTranslation || hasNote;
  const masked = reviewMode && maskable && !expanded;

  // 进入复习模式时重新遮住，保证自测语义。
  useEffect(() => {
    if (reviewMode) {
      setExpanded(false);
    }
  }, [reviewMode]);

  // 进入删除确认时把焦点交给「取消」，键盘用户不会丢失焦点。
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
      // 成功时卡片随列表更新卸载；只有失败才收起确认态，错误由父级错误条展示。
      if (removed === false) {
        setConfirming(false);
      }
    } catch (err) {
      console.error("删除高亮失败", err);
      setConfirming(false);
    } finally {
      setDeleting(false);
    }
  };

  const maskLabel =
    hasTranslation && hasNote
      ? "点击展开译文与笔记"
      : hasTranslation
        ? "点击展开译文"
        : "点击展开笔记";
  const metaText = `${bookTitle ?? "未知书籍"} · 第 ${highlight.chapterIndex + 1} 章 · ${formatRelativeTime(highlight.createdAt)}`;

  return (
    <article
      onClick={() => {
        if (reviewMode && maskable) {
          setExpanded((value) => !value);
        }
      }}
      className={`relative overflow-hidden rounded-lg border border-line bg-bg-elevated shadow-[var(--shadow-sm)] transition-colors duration-200 hover:border-line-strong ${
        reviewMode && maskable ? "cursor-pointer" : ""
      }`}
    >
      <span
        aria-hidden="true"
        className="absolute inset-y-0 left-0 w-[3px]"
        style={{ backgroundColor: highlightBarColor(highlight.color) }}
      />
      <div className="py-4 pl-5 pr-4">
        {/* 70ch 控制行长：卡片虽宽，原文 / 译文 / 笔记保持杂志栏宽的可读 measure。 */}
        <blockquote className="max-w-[70ch] break-words font-serif text-[15px] leading-relaxed text-ink line-clamp-4">
          {highlight.text}
        </blockquote>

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
            {maskLabel}
          </button>
        ) : (
          <>
            {hasTranslation ? (
              <p className="mt-2.5 max-w-[70ch] break-words text-[13px] leading-relaxed text-muted">
                {highlight.translation}
              </p>
            ) : null}
            {hasNote ? (
              <div className="mt-2.5 flex items-start gap-2">
                <span className="mt-px shrink-0 rounded bg-surface-strong px-1.5 py-0.5 text-[10px] leading-none text-muted">
                  笔记
                </span>
                <p className="min-w-0 max-w-[70ch] flex-1 break-words text-[13px] italic leading-relaxed text-muted">
                  {highlight.note}
                </p>
              </div>
            ) : null}
            {reviewMode && expanded ? (
              <button
                type="button"
                onClick={(event) => {
                  event.stopPropagation();
                  setExpanded(false);
                }}
                className={`mt-2 rounded text-[11px] text-faint transition-colors duration-150 hover:text-ink ${FOCUS_RING}`}
              >
                收起
              </button>
            ) : null}
          </>
        )}

        <div className="mt-3.5 border-t border-line pt-2.5">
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
              <p className="text-[12px] text-muted">删除这条高亮笔记？</p>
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
                <button
                  type="button"
                  aria-label="删除这条高亮笔记"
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
