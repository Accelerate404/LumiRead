import { useCallback, useEffect, useState, type ReactElement } from "react";
import { BookmarkPlus, Check } from "lucide-react";

import { useSettingsStore } from "../../stores/settingsStore";
import type {
  CreateHighlightInput,
  CreateVocabInput,
  HighlightColor,
  TextSelection,
  TranslateResult,
} from "../../types";
import { HIGHLIGHT_COLORS } from "../../utils/highlightAnchor";
import { ACTION_FEEDBACK_MS, useTimedFlag } from "./translateHelpers";

export interface HighlightActionBarProps {
  /** 当前选区（仅在存在选区时由 TranslatePopover 渲染） */
  selection: TextSelection;
  bookId: string;
  chapterIndex: number;
  /** 当前翻译结果；加载中 / 失败时为 null（此时仍可高亮 / 收藏，译文留空） */
  activeResult: TranslateResult | null;
  /** 未提供时为纯预览：点击无副作用，不崩溃 */
  onCreateHighlight?: (input: CreateHighlightInput) => void;
  onAddVocabulary?: (input: CreateVocabInput) => void;
}

/**
 * 划词悬浮窗底部操作条：4 个低饱和高亮色点 + 紧凑笔记输入 + 收藏生词。
 * 高亮 / 收藏均为即时反馈（~1.2s 的 Check），不关闭悬浮窗（选区清理由父组件负责）。
 * 笔记随高亮一起保存；切换选区文本时重置笔记与反馈状态。
 */
export function HighlightActionBar({
  selection,
  bookId,
  chapterIndex,
  activeResult,
  onCreateHighlight,
  onAddVocabulary,
}: HighlightActionBarProps): ReactElement {
  const [noteInput, setNoteInput] = useState("");
  /** 最近一次高亮使用的颜色（仅用于在该色点上显示 Check 反馈） */
  const [feedbackColor, setFeedbackColor] = useState<HighlightColor | null>(null);
  const {
    active: highlightDone,
    trigger: flashHighlight,
    reset: resetHighlight,
  } = useTimedFlag(ACTION_FEEDBACK_MS);
  const {
    active: vocabDone,
    trigger: flashVocab,
    reset: resetVocab,
  } = useTimedFlag(ACTION_FEEDBACK_MS);

  // 选区文本变化：清空笔记与反馈，避免跨选区串状态
  useEffect(() => {
    setNoteInput("");
    setFeedbackColor(null);
    resetHighlight();
    resetVocab();
  }, [selection.text, resetHighlight, resetVocab]);

  const handleHighlight = useCallback(
    (color: HighlightColor) => {
      if (!onCreateHighlight) {
        return;
      }
      onCreateHighlight({
        bookId,
        chapterIndex,
        text: selection.text,
        translation: activeResult?.translated?.trim() || null,
        note: noteInput.trim() || null,
        color,
        anchor: selection.anchor,
      });
      setFeedbackColor(color);
      flashHighlight();
    },
    [
      onCreateHighlight,
      bookId,
      chapterIndex,
      selection.text,
      selection.anchor,
      activeResult,
      noteInput,
      flashHighlight,
    ],
  );

  const handleVocab = useCallback(() => {
    if (!onAddVocabulary) {
      return;
    }
    onAddVocabulary({
      wordOrPhrase: selection.text,
      phonetic: activeResult?.phonetic ?? null,
      translation: activeResult?.translated?.trim() ?? "",
      contextSentence: selection.contextSentence || null,
      bookId,
      chapterIndex,
      sourceLang: activeResult?.detectedLang ?? "",
      targetLang: activeResult?.targetLang ?? useSettingsStore.getState().translateTargetLang,
    });
    flashVocab();
  }, [
    onAddVocabulary,
    selection.text,
    selection.contextSentence,
    activeResult,
    bookId,
    chapterIndex,
    flashVocab,
  ]);

  return (
    <div className="mt-3 border-t border-line pt-2.5">
      <div className="flex items-center gap-2">
        <div className="flex shrink-0 items-center gap-1.5" role="group" aria-label="高亮颜色">
          {HIGHLIGHT_COLORS.map((meta) => {
            const done = highlightDone && feedbackColor === meta.id;
            return (
              <button
                key={meta.id}
                type="button"
                onClick={() => handleHighlight(meta.id)}
                title={done ? `已用${meta.label}高亮` : meta.label}
                aria-label={done ? `已用${meta.label}高亮` : `用${meta.label}高亮`}
                className="flex h-[18px] w-[18px] items-center justify-center rounded-full border border-line transition duration-150 hover:scale-110 hover:border-line-strong focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-line-strong focus-visible:ring-offset-1 focus-visible:ring-offset-bg-elevated motion-reduce:hover:transform-none"
                style={{ backgroundColor: meta.swatch }}
              >
                {done ? (
                  <Check
                    size={11}
                    strokeWidth={2.4}
                    className="text-[rgba(31,35,40,0.72)]"
                    aria-hidden="true"
                  />
                ) : null}
              </button>
            );
          })}
        </div>
        <input
          type="text"
          value={noteInput}
          onChange={(event) => setNoteInput(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              // 输入笔记时 Esc 仅退出输入框（不丢失已输入内容），再次 Esc 仍关闭悬浮窗
              event.stopPropagation();
              event.currentTarget.blur();
            }
          }}
          placeholder="笔记…"
          aria-label="高亮笔记"
          title="笔记随高亮一起保存"
          className="h-7 min-w-0 flex-1 rounded-md border border-line bg-bg px-2 text-xs text-ink placeholder:text-faint transition-colors hover:border-line-strong focus:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
        />
        <button
          type="button"
          onClick={handleVocab}
          title={vocabDone ? "已收藏至生词本" : "收藏至生词本"}
          aria-label={vocabDone ? "已收藏至生词本" : "收藏至生词本"}
          className="inline-flex h-7 shrink-0 items-center gap-1.5 rounded-full border border-line px-2.5 text-[11.5px] text-muted transition-colors hover:bg-surface-strong hover:text-ink focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
        >
          {vocabDone ? (
            <Check size={12} strokeWidth={1.9} className="text-accent" aria-hidden="true" />
          ) : (
            <BookmarkPlus size={12} strokeWidth={1.7} aria-hidden="true" />
          )}
          <span aria-live="polite">{vocabDone ? "已收藏" : "收藏"}</span>
        </button>
      </div>
      <span className="sr-only" aria-live="polite">
        {highlightDone ? "已高亮" : ""}
      </span>
    </div>
  );
}
