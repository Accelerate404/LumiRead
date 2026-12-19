import { BookOpen, Volume1, Volume2 } from "lucide-react";

import type { TranslateResult } from "../../types";
import { canSpeakText, formatPhonetic, groupDefinitions } from "./translateHelpers";
import { useSpeech } from "./useSpeech";

export interface WordPanelProps {
  result: TranslateResult;
  /** 选区原文（朗读与词头回退展示使用） */
  speakText: string;
}

/**
 * 单词模式：词典式排版 —— 词头 / 音标 / 朗读、译文词、按词性分组的释义与例句。
 * 词典字段缺失（词典失败但翻译成功，或词典只返回部分字段）时仍正常渲染：
 * 有译文就展示译文词，没有释义就不渲染空释义区，朗读按钮自动回退 TTS。
 */
export function WordPanel({ result, speakText }: WordPanelProps) {
  const { speaking, toggleSpeak } = useSpeech();
  const word = result.original.trim() || speakText.trim();
  const phonetic = formatPhonetic(result.phonetic);
  const translated = result.translated.trim();
  const groups = groupDefinitions(result.definitions ?? []);
  const examples = (result.examples ?? [])
    .map((item) => item.trim())
    .filter((item) => item.length > 0);
  const speakable = canSpeakText(result.audioUrl);
  const hasContent = groups.length > 0 || examples.length > 0 || translated.length > 0;

  const handleSpeak = () => {
    toggleSpeak({
      text: speakText.trim() || word,
      lang: result.detectedLang,
      audioUrl: result.audioUrl,
    });
  };

  return (
    <div className="mt-3">
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <h3 className="break-words font-serif text-[19px] font-medium leading-snug text-ink">
            {word}
          </h3>
          {phonetic ? (
            <p className="mt-0.5 break-words text-[12px] leading-relaxed text-muted">{phonetic}</p>
          ) : null}
        </div>
        <button
          type="button"
          onClick={handleSpeak}
          disabled={!speakable}
          title={speakable ? (speaking ? "停止朗读" : "朗读单词") : "当前环境不支持朗读"}
          aria-label={speaking ? "停止朗读" : `朗读 ${word}`}
          aria-pressed={speaking}
          className={`flex h-8 w-8 shrink-0 items-center justify-center rounded-full border transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong disabled:pointer-events-none disabled:opacity-40 ${
            speaking
              ? "border-line-strong bg-surface-strong text-accent"
              : "border-line text-muted hover:bg-surface-strong hover:text-ink"
          }`}
        >
          {speaking ? (
            <Volume1 size={15} strokeWidth={1.7} className="animate-pulse" aria-hidden="true" />
          ) : (
            <Volume2 size={15} strokeWidth={1.7} aria-hidden="true" />
          )}
        </button>
      </div>

      {translated ? (
        <p className="mt-2.5 break-words text-[15px] font-medium leading-relaxed text-ink">
          {translated}
        </p>
      ) : null}

      {groups.length > 0 ? (
        <div className="mt-3.5 space-y-3">
          {groups.map((group) => (
            <section key={group.partOfSpeech} aria-label={group.partOfSpeech}>
              <div className="mb-1.5 flex items-center gap-2">
                <span className="rounded-full bg-accent-soft px-1.5 py-0.5 text-[10px] font-medium uppercase leading-none tracking-[0.14em] text-accent">
                  {group.partOfSpeech}
                </span>
                <span className="h-px flex-1 bg-line" aria-hidden="true" />
              </div>
              <ol className="space-y-1.5">
                {group.items.map((item, index) => (
                  <li key={`${group.partOfSpeech}-${index}`} className="flex gap-2">
                    <span
                      className="mt-[3px] w-4 shrink-0 text-right text-[11px] tabular-nums leading-relaxed text-faint"
                      aria-hidden="true"
                    >
                      {index + 1}.
                    </span>
                    <div className="min-w-0 flex-1">
                      <p className="break-words text-[13px] leading-relaxed text-ink">{item.meaning}</p>
                      {item.example ? (
                        <p className="mt-0.5 break-words text-[12px] italic leading-relaxed text-muted">
                          {item.example}
                        </p>
                      ) : null}
                    </div>
                  </li>
                ))}
              </ol>
            </section>
          ))}
        </div>
      ) : null}

      {groups.length === 0 && examples.length > 0 ? (
        <section className="mt-3.5" aria-label="例句">
          <div className="mb-1.5 flex items-center gap-2">
            <span className="flex items-center gap-1 text-[10px] font-medium uppercase tracking-[0.18em] text-muted">
              <BookOpen size={11} strokeWidth={1.7} aria-hidden="true" />
              例句
            </span>
            <span className="h-px flex-1 bg-line" aria-hidden="true" />
          </div>
          <ul className="space-y-1.5">
            {examples.map((example, index) => (
              <li key={index} className="flex gap-2">
                <span
                  className="mt-[7px] h-1 w-1 shrink-0 rounded-full bg-faint"
                  aria-hidden="true"
                />
                <span className="min-w-0 break-words text-[12.5px] leading-relaxed text-muted">
                  {example}
                </span>
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      {!hasContent ? (
        <p className="mt-3 text-[12px] leading-relaxed text-muted">
          暂无译文与词典释义，可切换引擎后重试。
        </p>
      ) : null}
    </div>
  );
}
