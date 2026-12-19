import type { ThemeId } from "../types";

export const THEME_IDS: readonly ThemeId[] = ["paper", "sepia", "sage", "ink"];

export const DEFAULT_THEME: ThemeId = "paper";

export interface ThemeMeta {
  id: ThemeId;
  /** 中文名，用于界面标签 */
  name: string;
  /** 英文名，用于排版眉题 */
  latin: string;
  description: string;
  swatch: { bg: string; ink: string; accent: string };
}

export const THEMES: readonly ThemeMeta[] = [
  {
    id: "paper",
    name: "纸白",
    latin: "Paper",
    description: "日光下最克制的纸面",
    swatch: { bg: "#FAF9F5", ink: "#1F2328", accent: "#A3472B" },
  },
  {
    id: "sepia",
    name: "暖羊皮",
    latin: "Sepia",
    description: "旧书页般的暖调",
    swatch: { bg: "#F4ECD8", ink: "#3B3126", accent: "#9C4A2B" },
  },
  {
    id: "sage",
    name: "灰绿护眼",
    latin: "Sage",
    description: "低刺激的灰绿底色",
    swatch: { bg: "#E9F0EA", ink: "#223026", accent: "#3F5D4B" },
  },
  {
    id: "ink",
    name: "暗夜墨水",
    latin: "Ink",
    description: "深夜长读的墨色",
    swatch: { bg: "#141619", ink: "#D8DCE2", accent: "#C98A5E" },
  },
];

export function isThemeId(value: unknown): value is ThemeId {
  return typeof value === "string" && (THEME_IDS as readonly string[]).includes(value);
}

/** 将主题写入 <html data-theme="…">，所有颜色变量随之切换。 */
export function applyTheme(id: ThemeId): void {
  document.documentElement.dataset.theme = id;
}
