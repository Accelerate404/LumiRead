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
import { Check, Highlighter, Trash2, X } from "lucide-react";

import type { Highlight, HighlightColor, SelectionRect } from "../../types";
import { HIGHLIGHT_COLORS, highlightColorMeta } from "../../utils/highlightAnchor";
import {
  ACTION_FEEDBACK_MS,
  toClientRect,
  useTimedFlag,
} from "../TranslatePopover/translateHelpers";

export interface HighlightCardProps {
  /** 当前高亮（含 text / translation / note / color） */
  highlight: Highlight;
  /** 高亮 mark 的宿主窗口客户区坐标（父组件计算） */
  rect: SelectionRect;
  onUpdateColor: (color: HighlightColor) => void;
  /** 保存笔记（空串 = 清空） */
  onUpdateNote: (note: string) => void;
  onDelete: () => void;
  onClose: () => void;
}

/** 卡片与高亮 mark 之间的间距（px）。 */
const CARD_GAP = 10;
/** 卡片与视口边缘的安全留白（px）。 */
const VIEWPORT_PADDING = 8;
/** 卡片最大宽度（px）。 */
const CARD_MAX_WIDTH = 320;
/** 「确认删除？」的自动撤销时限（ms）：超时回到普通状态，避免确认态残留导致误删。 */
const DELETE_CONFIRM_MS = 3000;

/**
 * 点击已高亮文本弹出的编辑卡片：原文 / 译文 / 笔记编辑 / 颜色切换 / 删除（卡片内二次确认）。
 * 定位复用 TranslatePopover 的 floating-ui 写法（VirtualElement + offset/flip/shift/size + autoUpdate），
 * 靠边自动翻转 / 平移不越界；点击卡片外 / Esc / X 关闭。
 */
export function HighlightCard({
  highlight,
  rect,
  onUpdateColor,
  onUpdateNote,
  onDelete,
  onClose,
}: HighlightCardProps): ReactElement | null {
  const cardRef = useRef<HTMLDivElement>(null);
  const rectRef = useRef(rect);
  rectRef.current = rect;
  const [positioned, setPositioned] = useState(false);

  const [noteDraft, setNoteDraft] = useState(highlight.note ?? "");
  /** 本地保存基线：保存后立即对齐，不依赖父组件回传 highlight.note 的时机。 */
  const [noteBaseline, setNoteBaseline] = useState(highlight.note ?? "");
  const {
    active: noteSaved,
    trigger: flashSaved,
    reset: resetSaved,
  } = useTimedFlag(ACTION_FEEDBACK_MS);
  const {
    active: confirmingDelete,
    trigger: armDelete,
    reset: resetDelete,
  } = useTimedFlag(DELETE_CONFIRM_MS);

  const colorMeta = highlightColorMeta(highlight.color);
  const translation = highlight.translation?.trim() ?? "";
  const noteDirty = noteDraft.trim() !== noteBaseline.trim();

  // 外部高亮数据变化（切换到另一条高亮 / 笔记在别处更新 / 保存后的回传）：同步本地草稿与基线。
  // 刻意不在此重置反馈标志：保存成功后的父组件回传不应打断「已保存」反馈。
  useEffect(() => {
    const value = highlight.note ?? "";
    setNoteDraft(value);
    setNoteBaseline(value);
  }, [highlight.id, highlight.note]);

  // 切换到另一条高亮：重置反馈与删除确认
  useEffect(() => {
    resetSaved();
    resetDelete();
  }, [highlight.id, resetSaved, resetDelete]);

  // 定位：以高亮 mark 矩形为虚拟参照，翻转 / 平移 / 限宽限高，永不越界。
  useLayoutEffect(() => {
    const floating = cardRef.current;
    if (!floating) {
      return;
    }
    const reference: VirtualElement = {
      getBoundingClientRect: () => toClientRect(rectRef.current),
    };
    let cancelled = false;

    const update = async () => {
      try {
        const { x, y } = await computePosition(reference, floating, {
          strategy: "fixed",
          placement: "bottom-start",
          middleware: [
            offset(CARD_GAP),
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
                  Math.min(CARD_MAX_WIDTH, availableWidth),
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
        // 元素被卸载或不可测量时忽略；下次 rect 变化会重新定位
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
  }, [rect]);

  // 关闭：宿主文档捕获阶段 pointerdown（点击卡片外部） + Esc。仅挂载时注册，卸载时清理。
  useEffect(() => {
    const handlePointerDown = (event: PointerEvent) => {
      const target = event.target;
      if (target instanceof Node && cardRef.current?.contains(target)) {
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
  }, [onClose]);

  const handleSaveNote = useCallback(() => {
    if (!noteDirty) {
      return;
    }
    const trimmed = noteDraft.trim();
    onUpdateNote(trimmed);
    setNoteBaseline(trimmed);
    setNoteDraft(trimmed);
    resetDelete();
    flashSaved();
  }, [noteDirty, noteDraft, onUpdateNote, resetDelete, flashSaved]);

  const handleDelete = useCallback(() => {
    if (confirmingDelete) {
      onDelete();
      return;
    }
    armDelete();
  }, [confirmingDelete, onDelete, armDelete]);

  return (
    <div
      ref={cardRef}
      role="dialog"
      aria-label="高亮卡片"
      className={`fixed left-0 top-0 z-[70] w-[min(320px,calc(100vw-24px))] select-text overscroll-contain rounded-2xl border border-line bg-bg-elevated/90 p-4 text-left text-ink shadow-[var(--shadow-lg)] backdrop-blur-md ${
        positioned ? "lr-popover-enter" : ""
      }`}
      style={{ visibility: positioned ? "visible" : "hidden" }}
    >
      <header className="flex items-center justify-between gap-2">
        <span className="flex items-center gap-1.5 text-[10px] font-medium uppercase tracking-[0.2em] text-muted">
          <Highlighter size={12} strokeWidth={1.7} className="text-accent" aria-hidden="true" />
          高亮
        </span>
        <button
          type="button"
          onClick={onClose}
          title="关闭"
          aria-label="关闭高亮卡片"
          className="-mr-1 -mt-1 flex h-7 w-7 items-center justify-center rounded-full text-muted transition-colors hover:bg-surface-strong hover:text-ink focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
        >
          <X size={14} strokeWidth={1.7} aria-hidden="true" />
        </button>
      </header>

      {/* 原文：衬线引用块，左侧细线取当前高亮色，与正文 mark 呼应 */}
      <blockquote
        className="mt-3 line-clamp-5 break-words border-l-2 pl-2.5 font-serif text-[14px] leading-[1.7] text-ink"
        style={{ borderLeftColor: colorMeta.swatch }}
        title={highlight.text}
      >
        {highlight.text}
      </blockquote>

      {translation ? (
        <section className="mt-2.5" aria-label="译文">
          <span className="text-[10px] font-medium tracking-[0.18em] text-faint">译文</span>
          <p className="mt-1 whitespace-pre-wrap break-words text-[12.5px] leading-relaxed text-muted">
            {translation}
          </p>
        </section>
      ) : null}

      <section className="mt-3" aria-label="笔记">
        <div className="flex items-center justify-between gap-2">
          <span className="text-[10px] font-medium tracking-[0.18em] text-faint">笔记</span>
          <button
            type="button"
            onClick={handleSaveNote}
            disabled={!noteDirty && !noteSaved}
            aria-disabled={!noteDirty}
            title={noteSaved ? "笔记已保存" : "保存笔记"}
            aria-label={noteSaved ? "笔记已保存" : "保存笔记"}
            className={`inline-flex h-6 items-center gap-1 rounded-full border px-2 text-[10.5px] leading-none transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong ${
              noteSaved
                ? "border-line bg-accent-soft text-accent"
                : noteDirty
                  ? "border-line text-muted hover:bg-surface-strong hover:text-ink"
                  : "border-line text-faint opacity-50"
            }`}
          >
            {noteSaved ? <Check size={11} strokeWidth={1.9} aria-hidden="true" /> : null}
            <span aria-live="polite">{noteSaved ? "已保存" : "保存笔记"}</span>
          </button>
        </div>
        <textarea
          value={noteDraft}
          onChange={(event) => setNoteDraft(event.target.value)}
          rows={2}
          placeholder="写点想法…"
          aria-label="高亮笔记"
          className="mt-1.5 w-full resize-none rounded-md border border-line bg-bg px-2 py-1.5 text-xs leading-relaxed text-ink placeholder:text-faint transition-colors hover:border-line-strong focus:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
        />
      </section>

      <div className="mt-3 flex items-center gap-1.5" role="group" aria-label="切换高亮颜色">
        {HIGHLIGHT_COLORS.map((meta) => {
          const active = meta.id === highlight.color;
          return (
            <button
              key={meta.id}
              type="button"
              onClick={() => {
                resetDelete();
                onUpdateColor(meta.id);
              }}
              title={active ? `当前颜色：${meta.label}` : meta.label}
              aria-label={`切换为${meta.label}`}
              aria-pressed={active}
              className={`flex h-[18px] w-[18px] items-center justify-center rounded-full border border-line transition duration-150 hover:scale-110 hover:border-line-strong focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-line-strong focus-visible:ring-offset-1 focus-visible:ring-offset-bg-elevated motion-reduce:hover:transform-none ${
                active ? "ring-2 ring-ink/40 ring-offset-1 ring-offset-bg-elevated" : ""
              }`}
              style={{ backgroundColor: meta.swatch }}
            />
          );
        })}
      </div>

      <footer className="mt-3.5 flex justify-end border-t border-line pt-2.5">
        <button
          type="button"
          onClick={handleDelete}
          title={confirmingDelete ? "再次点击确认删除" : "删除高亮"}
          aria-label={confirmingDelete ? "确认删除高亮" : "删除高亮"}
          className={`inline-flex h-7 items-center gap-1.5 rounded-full border px-2.5 text-[11.5px] transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong ${
            confirmingDelete
              ? "border-accent/40 bg-accent-soft text-accent"
              : "border-line text-muted hover:bg-surface-strong hover:text-ink"
          }`}
        >
          <Trash2 size={12} strokeWidth={1.7} aria-hidden="true" />
          <span aria-live="polite">{confirmingDelete ? "确认删除？" : "删除高亮"}</span>
        </button>
      </footer>
    </div>
  );
}
