import type { LanguageOption } from "../../types";
import { normalizeLangCode } from "./translateHelpers";

export interface LanguageSelectProps {
  languages: readonly LanguageOption[];
  value: string;
  onChange: (value: string) => void;
}

/**
 * 目标语言下拉。列表里没有当前值时补一个占位选项，
 * 并把归一化后等价的代码（如 zh-Hans / zh-CN）对齐到列表里的真实 code。
 */
export function LanguageSelect({ languages, value, onChange }: LanguageSelectProps) {
  const normalized = normalizeLangCode(value);
  const matched = languages.find((item) => normalizeLangCode(item.code) === normalized);
  const selectValue = matched ? matched.code : value;

  return (
    <select
      aria-label="目标语言"
      title="选择目标语言"
      value={selectValue}
      onChange={(event) => onChange(event.target.value)}
      className="h-7 max-w-[150px] shrink-0 rounded-md border border-line bg-bg px-2 text-xs text-ink transition-colors hover:border-line-strong focus:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
    >
      {matched ? null : <option value={value}>{value}</option>}
      {languages.map((item) => (
        <option key={item.code} value={item.code}>
          {item.name}
        </option>
      ))}
    </select>
  );
}
