import { Check } from "lucide-react";

import { useSettingsStore } from "../stores/settingsStore";
import { THEMES } from "../themes/themes";

/** 四套阅读主题的色卡切换器。 */
export function ThemeSwitcher() {
  const theme = useSettingsStore((s) => s.theme);
  const setTheme = useSettingsStore((s) => s.setTheme);

  return (
    <div
      role="radiogroup"
      aria-label="阅读主题"
      className="flex items-center gap-1 rounded-full border border-line bg-bg-elevated/70 p-1 shadow-[var(--shadow-sm)] backdrop-blur-sm"
    >
      {THEMES.map((item) => {
        const active = item.id === theme;
        return (
          <button
            key={item.id}
            type="button"
            role="radio"
            aria-checked={active}
            aria-label={`${item.name}（${item.latin}）`}
            title={`${item.name} · ${item.description}`}
            onClick={() => setTheme(item.id)}
            className={`flex h-6 w-6 items-center justify-center rounded-full border transition-all duration-200 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong ${
              active
                ? "scale-105 border-line-strong shadow-[var(--shadow-sm)]"
                : "border-transparent hover:scale-105"
            }`}
            style={{ backgroundColor: item.swatch.bg, color: item.swatch.ink }}
          >
            {active && <Check size={12} strokeWidth={2.2} />}
          </button>
        );
      })}
    </div>
  );
}
