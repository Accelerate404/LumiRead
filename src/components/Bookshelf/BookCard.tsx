import { useEffect, useRef, useState } from "react";
import { Clock, Trash2 } from "lucide-react";

import type { Book, ReadingProgress } from "../../types";
import { epubCoverUrl } from "../../utils/epubUrl";
import { clamp, formatRelativeTime, toPercent } from "../../utils/format";

export interface BookCardProps {
  book: Book;
  progress: ReadingProgress | undefined;
  onOpen: () => void;
  onDelete: () => Promise<boolean> | void;
}

/** 悬停遮罩上跨主题统一的深色底与浅色文字，不随主题变量变化。 */
const OVERLAY_FOCUS_RING =
  "focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[#f5f3ee]/70";

/** 书籍卡片：封面（或排版占位封面）+ 悬停遮罩（删除确认 / 上次阅读）+ 书名作者。 */
export function BookCard({ book, progress, onOpen, onDelete }: BookCardProps) {
  const [imgFailed, setImgFailed] = useState(false);
  const [confirming, setConfirming] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const cancelRef = useRef<HTMLButtonElement>(null);

  const coverUrl = epubCoverUrl(book.id, book.coverPath);
  const title = book.title.trim() || "未命名";
  const author = book.author.trim() || "佚名";

  // 总进度 = (已完成章节 + 当前章节内进度) / 总章节数；无进度时按 0 处理。
  const percent = toPercent(
    progress
      ? clamp(
          (progress.chapterIndex + clamp(progress.scrollRatio, 0, 1)) / Math.max(1, book.totalChapters),
          0,
          1,
        )
      : 0,
  );
  const lastReadLabel = book.lastOpenedAt
    ? `上次阅读 · ${formatRelativeTime(book.lastOpenedAt)}`
    : "尚未阅读";

  // 进入删除确认时把焦点交给「取消」，键盘用户不会丢失焦点；不触发页面滚动。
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
      // 成功时卡片随 store 更新卸载；只有失败才收起确认遮罩，错误由书架错误条展示。
      if (removed === false) {
        setConfirming(false);
      }
    } catch (err) {
      console.error("删除书籍失败", err);
      setConfirming(false);
    } finally {
      setDeleting(false);
    }
  };

  return (
    <article className="group flex min-w-0 flex-col gap-2.5">
      {/*
        封面与悬停遮罩共用的抬升容器：把上浮放在这一层，
        遮罩与封面同步移动，不会出现遮罩错位。
      */}
      <div className="relative transition-transform duration-300 ease-out group-hover:-translate-y-1">
        <button
          type="button"
          onClick={onOpen}
          aria-label={`打开 ${title}`}
          className="relative block w-full overflow-hidden rounded-[3px] bg-bg-elevated shadow-[var(--shadow-md)] transition-shadow duration-300 group-hover:shadow-[var(--shadow-lg)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent/60 focus-visible:ring-offset-2 focus-visible:ring-offset-bg"
          style={{ aspectRatio: "2 / 3" }}
        >
          {coverUrl && !imgFailed ? (
            <>
              <img
                src={coverUrl}
                alt={title}
                loading="lazy"
                draggable={false}
                onError={() => setImgFailed(true)}
                className="absolute inset-0 h-full w-full object-cover"
              />
              {/* 精装书书脊折痕：低透明度高光，跨主题保持一致。 */}
              <span
                aria-hidden="true"
                className="pointer-events-none absolute inset-y-0 left-0 w-[16px]"
                style={{
                  background:
                    "linear-gradient(to right, rgba(0,0,0,0.26), rgba(0,0,0,0.05) 38%, rgba(255,255,255,0.20) 48%, rgba(255,255,255,0.04) 58%, rgba(0,0,0,0.12) 78%, rgba(0,0,0,0) 100%)",
                }}
              />
              <span
                aria-hidden="true"
                className="pointer-events-none absolute inset-y-0 left-[16px] w-px bg-white/10"
              />
            </>
          ) : (
            // 无封面 / 图片加载失败：排版占位封面（不使用渐变）。
            <span className="absolute inset-0 flex flex-col items-start border border-line bg-bg-elevated p-4 text-left">
              <span className="flex w-full items-center gap-2">
                <span className="h-[2px] w-[22px] bg-accent" />
                <span className="h-px flex-1 bg-line" />
              </span>
              <span className="mt-3 font-serif text-[10px] italic tracking-[0.2em] text-muted">
                LumiRead
              </span>
              <span className="mt-3.5 font-serif text-[15px] font-medium leading-snug text-ink line-clamp-4">
                {title}
              </span>
              <span className="mt-auto flex w-full flex-col items-start pt-4">
                <span className="h-px w-6 bg-line-strong" />
                <span className="mt-2.5 text-[11px] leading-relaxed text-muted line-clamp-2">
                  {author}
                </span>
              </span>
            </span>
          )}
        </button>

        {/*
          悬停 / 删除确认遮罩（封面的兄弟节点，避免按钮嵌套）。
          默认 pointer-events-none，只有删除按钮与确认态可交互。
        */}
        <div
          className={`absolute inset-0 rounded-[3px] bg-[rgba(16,17,19,0.45)] backdrop-blur-[2px] transition-opacity duration-200 ${
            confirming
              ? "pointer-events-auto opacity-100"
              : "pointer-events-none opacity-0 group-hover:opacity-100 group-focus-within:opacity-100"
          }`}
          onKeyDown={(event) => {
            if (event.key === "Escape" && confirming && !deleting) {
              event.stopPropagation();
              setConfirming(false);
            }
          }}
        >
          {confirming ? (
            <div className="flex h-full flex-col items-center justify-center gap-2.5 px-2.5 text-center">
              <p className="font-serif text-[13px] leading-snug text-[#f5f3ee]">删除这本书？</p>
              <div className="flex items-center gap-1.5">
                <button
                  ref={cancelRef}
                  type="button"
                  disabled={deleting}
                  onClick={(event) => {
                    event.stopPropagation();
                    setConfirming(false);
                  }}
                  className={`pointer-events-auto inline-flex h-7 items-center justify-center rounded-md border border-[rgba(255,255,255,0.28)] px-2.5 text-[11px] text-[#f5f3ee] transition-colors duration-150 hover:bg-[rgba(255,255,255,0.14)] disabled:opacity-55 ${OVERLAY_FOCUS_RING}`}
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
                  className={`pointer-events-auto inline-flex h-7 min-w-[48px] items-center justify-center rounded-md bg-accent px-2.5 text-[11px] font-medium text-bg-elevated transition-opacity duration-150 hover:opacity-90 disabled:opacity-60 ${OVERLAY_FOCUS_RING}`}
                >
                  {deleting ? "删除中…" : "删除"}
                </button>
              </div>
              <p className="text-[10px] leading-relaxed text-[#f5f3ee]/65">
                仅移除副本，不删除原文件
              </p>
            </div>
          ) : (
            <>
              <div className="flex justify-end p-2">
                <button
                  type="button"
                  aria-label={`删除《${title}》`}
                  title="删除"
                  onClick={(event) => {
                    event.stopPropagation();
                    setConfirming(true);
                  }}
                  className={`pointer-events-auto flex h-7 w-7 items-center justify-center rounded-full bg-[rgba(16,17,19,0.35)] text-[#f5f3ee]/90 backdrop-blur-sm transition-colors duration-150 hover:bg-[rgba(255,255,255,0.14)] hover:text-[#f5f3ee] ${OVERLAY_FOCUS_RING}`}
                >
                  <Trash2 size={13} strokeWidth={1.7} aria-hidden="true" />
                </button>
              </div>
              <div className="absolute inset-x-0 bottom-0 flex items-center gap-1.5 px-2.5 pb-2.5 text-[11px] leading-none text-[#f5f3ee]/90">
                <Clock
                  size={11}
                  strokeWidth={1.6}
                  className="shrink-0 opacity-80"
                  aria-hidden="true"
                />
                <span className="truncate">{lastReadLabel}</span>
              </div>
            </>
          )}
        </div>

        {/* 阅读进度条放在遮罩之上，悬停时依旧可见；无进度时不显示底轨。 */}
        {progress ? (
          <div
            aria-hidden="true"
            className="pointer-events-none absolute inset-x-0 bottom-0 z-10 h-[2px] overflow-hidden bg-black/25"
          >
            <div
              className="h-full bg-accent transition-[width] duration-300 ease-out"
              style={{ width: `${percent}%` }}
            />
          </div>
        ) : null}
      </div>

      {/* 文字区：不加边框，保持杂志留白。 */}
      <div className="min-w-0 px-0.5">
        <h3
          title={title}
          className="font-serif text-[15px] leading-snug text-ink line-clamp-2 transition-colors duration-200 group-hover:text-accent"
        >
          {title}
        </h3>
        <p className="mt-1 text-xs text-muted line-clamp-1">{author}</p>
      </div>
    </article>
  );
}
