import { useEffect } from "react";

import { useSettingsStore } from "../stores/settingsStore";
import { applyTheme } from "../themes/themes";

/** 订阅设置中的主题并同步到 <html data-theme>。 */
export function useTheme() {
  const theme = useSettingsStore((s) => s.theme);
  const setTheme = useSettingsStore((s) => s.setTheme);

  useEffect(() => {
    applyTheme(theme);
  }, [theme]);

  return { theme, setTheme };
}
