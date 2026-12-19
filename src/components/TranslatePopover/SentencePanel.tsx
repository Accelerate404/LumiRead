import type { TranslateResult } from "../../types";

export interface SentencePanelProps {
  result: TranslateResult;
}

/** 整句模式：衬线译文块 + 次要原文摘录（最多 3 行，title 展示全文）。 */
export function SentencePanel({ result }: SentencePanelProps) {
  const translated = result.translated.trim();
  const original = result.original.trim();

  return (
    <div className="mt-3">
      {translated ? (
        <p className="whitespace-pre-wrap break-words font-serif text-[15.5px] leading-[1.75] text-ink">
          {translated}
        </p>
      ) : (
        <p className="font-serif text-[13px] italic leading-relaxed text-muted">暂无译文</p>
      )}
      {original ? (
        <p
          className="mt-3 line-clamp-3 break-words border-l border-line pl-2.5 text-[11.5px] leading-relaxed text-muted"
          title={original}
        >
          {original}
        </p>
      ) : null}
    </div>
  );
}
