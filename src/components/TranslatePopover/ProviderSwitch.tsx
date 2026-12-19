import type { TranslateProviderChoice } from "../../types";
import { PROVIDER_OPTIONS } from "./translateHelpers";

export interface ProviderSwitchProps {
  value: TranslateProviderChoice;
  onChange: (value: TranslateProviderChoice) => void;
}

/** 翻译引擎单选（自动 / Bing 中国 / Google / Bing / 备用），小号分段胶囊。 */
export function ProviderSwitch({ value, onChange }: ProviderSwitchProps) {
  return (
    <div
      role="radiogroup"
      aria-label="翻译引擎"
      className="inline-flex shrink-0 items-center gap-0.5 rounded-full border border-line bg-surface p-0.5"
    >
      {PROVIDER_OPTIONS.map((option) => {
        const active = option.value === value;
        return (
          <button
            key={option.value}
            type="button"
            role="radio"
            aria-checked={active}
            title={option.title}
            onClick={() => onChange(option.value)}
            className={`h-6 rounded-full px-2.5 text-[11px] leading-none transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong ${
              active
                ? "bg-bg-elevated text-ink shadow-[var(--shadow-sm)]"
                : "text-muted hover:bg-surface-strong hover:text-ink"
            }`}
          >
            {option.label}
          </button>
        );
      })}
    </div>
  );
}
