import type { ReaderPosition } from "../../types";
import { clamp, toPercent } from "../../utils/format";

export interface ProgressBarProps {
  chapterTitle: string;
  chapterIndex: number;
  totalChapters: number;
  /** 本章完成度 0..1 */
  completion: number;
  /** 全书估算进度 0..1 */
  bookProgress: number;
  position: ReaderPosition | null;
  /** 沉浸 chrome 可见性：false 时淡出并禁用指针（默认常驻，兼容旧用法）。 */
  visible?: boolean;
}

/** 底部极简进度条：顶部 2px 进度线 + 本章 / 全书进度文字；与顶部工具栏同步淡入淡出。 */
export function ProgressBar({
  chapterTitle,
  chapterIndex,
  totalChapters,
  completion,
  bookProgress,
  position,
  visible = true,
}: ProgressBarProps) {
  const progressPercent = toPercent(bookProgress);
  const chapterPercent = toPercent(completion);

  return (
    <footer
      className={`lr-chrome absolute inset-x-0 bottom-0 z-20 h-10 select-none border-t border-line bg-bg/90 backdrop-blur-md ${
        visible ? "pointer-events-auto translate-y-0 opacity-100" : "pointer-events-none translate-y-1 opacity-0"
      }`}
      aria-label="阅读进度"
      aria-hidden={!visible}
    >
      <div
        className="absolute left-0 top-0 h-[2px] bg-accent transition-[width] duration-300 ease-out"
        style={{ width: `${progressPercent}%` }}
      />
      <div className="flex h-full items-center justify-between gap-4 px-4 text-[11px] text-muted">
        <p className="min-w-0 truncate">
          <span className="tabular-nums text-ink">
            {chapterIndex + 1} / {totalChapters}
          </span>
          <span className="mx-2 text-faint">·</span>
          <span className="font-serif">{chapterTitle}</span>
        </p>
        <p className="shrink-0 whitespace-nowrap tabular-nums">
          {position && position.mode === "paged" ? (
            <>
              第 {position.page + 1} / {position.pages} 页
              <span className="mx-1.5 text-faint">·</span>
            </>
          ) : null}
          本章 {chapterPercent}%
          <span className="mx-1.5 text-faint">·</span>
          全书 {clamp(progressPercent, 0, 100)}%
        </p>
      </div>
    </footer>
  );
}
