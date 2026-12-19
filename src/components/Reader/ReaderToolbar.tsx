import { ArrowLeft, BookOpen, Keyboard, List, NotebookPen, ScrollText, Settings2 } from "lucide-react";

import type { ReadingMode } from "../../types";

const BUTTON =
  "flex h-8 shrink-0 items-center gap-1.5 rounded-md px-2.5 text-xs text-muted transition-colors hover:bg-surface-strong hover:text-ink focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong";
const ICON_BUTTON =
  "flex h-8 w-8 shrink-0 items-center justify-center rounded-md text-muted transition-colors hover:bg-surface-strong hover:text-ink focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong";

export interface ReaderToolbarProps {
  visible: boolean;
  bookTitle: string;
  chapterTitle: string;
  readingMode: ReadingMode;
  onBack: () => void;
  onOpenNotebook: () => void;
  onToggleToc: () => void;
  onToggleSettings: () => void;
  onToggleMode: () => void;
  /** 打开快捷键帮助（可选；未提供时不渲染入口按钮）。 */
  onShowShortcuts?: () => void;
}

/** 阅读界面顶部工具栏：沉浸模式下自动淡出，鼠标靠近窗口顶部 / 底部边缘或按 T 时浮现。 */
export function ReaderToolbar({
  visible,
  bookTitle,
  chapterTitle,
  readingMode,
  onBack,
  onOpenNotebook,
  onToggleToc,
  onToggleSettings,
  onToggleMode,
  onShowShortcuts,
}: ReaderToolbarProps) {
  const nextModeLabel = readingMode === "paged" ? "滚动" : "分页";
  const nextModeTitle = readingMode === "paged" ? "切换到沉浸滚动模式" : "切换到仿纸书分页模式";

  return (
    <header
      className={`lr-chrome absolute inset-x-0 top-0 z-30 flex h-12 items-center gap-1.5 border-b border-line bg-bg/85 px-3 backdrop-blur-md ${
        visible ? "pointer-events-auto translate-y-0 opacity-100" : "pointer-events-none -translate-y-1 opacity-0"
      }`}
      aria-hidden={!visible}
    >
      <button
        type="button"
        className={ICON_BUTTON}
        onClick={onBack}
        title="返回书架"
        aria-label="返回书架"
      >
        <ArrowLeft size={16} strokeWidth={1.7} />
      </button>
      <span className="mx-0.5 h-4 w-px shrink-0 bg-line" aria-hidden="true" />

      <div className="min-w-0 flex-1 pr-2">
        <p className="truncate font-serif text-[13.5px] font-medium leading-tight text-ink">{bookTitle}</p>
        <p className="truncate text-[11px] leading-tight text-muted">{chapterTitle}</p>
      </div>

      <button type="button" className={BUTTON} onClick={onOpenNotebook} title="精读笔记本" aria-label="打开精读笔记本">
        <NotebookPen size={15} strokeWidth={1.7} />
        <span className="hidden sm:inline">笔记本</span>
      </button>
      <button type="button" className={BUTTON} onClick={onToggleToc} title="目录" aria-label="打开目录">
        <List size={15} strokeWidth={1.7} />
        <span className="hidden sm:inline">目录</span>
      </button>
      <button type="button" className={BUTTON} onClick={onToggleSettings} title="排版设置" aria-label="打开排版设置">
        <Settings2 size={15} strokeWidth={1.7} />
        <span className="hidden sm:inline">排版</span>
      </button>
      <button type="button" className={BUTTON} onClick={onToggleMode} title={nextModeTitle} aria-label={nextModeTitle}>
        {readingMode === "paged" ? (
          <ScrollText size={15} strokeWidth={1.7} />
        ) : (
          <BookOpen size={15} strokeWidth={1.7} />
        )}
        <span className="hidden sm:inline">{nextModeLabel}</span>
      </button>
      {onShowShortcuts ? (
        <button
          type="button"
          className={ICON_BUTTON}
          onClick={onShowShortcuts}
          title="键盘快捷键 (?)"
          aria-label="查看键盘快捷键"
        >
          <Keyboard size={15} strokeWidth={1.7} />
        </button>
      ) : null}
    </header>
  );
}
