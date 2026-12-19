import { create } from "zustand";
import { persist } from "zustand/middleware";

import { DEFAULT_THEME, applyTheme } from "../themes/themes";
import type {
  ColumnMode,
  FontChoice,
  ReadingMode,
  ThemeId,
  TranslateProviderChoice,
} from "../types";
import { clamp } from "../utils/format";

/** 阅读与界面偏好集合（全部持久化到 localStorage，经 zustand persist 自动同步）。 */
export interface ReaderSettings {
  theme: ThemeId;
  /** 正文字号（px），14–28 */
  fontSize: number;
  /** 行高倍数，1.4–2.2 */
  lineHeight: number;
  /** 滚动模式阅读栏最大宽度（px） */
  contentWidth: number;
  /** 阅读界面工具栏是否自动淡出 */
  autoHideToolbar: boolean;
  /** 是否显示译文（后续阶段使用） */
  showTranslation: boolean;
  /** 阅读模式：分页 / 滚动 */
  readingMode: ReadingMode;
  /** 分页模式分栏：自动 / 单栏 / 双栏 */
  columns: ColumnMode;
  /** 字体选择 */
  fontFamily: FontChoice;
  /** 自定义字体名（fontFamily === "custom" 时生效） */
  customFontName: string;
  /** 页边距（px），16–96 */
  pageMargin: number;
  /** 段间距（em），0–2 */
  paragraphSpacing: number;
  /** 划词翻译目标语言（BCP-47 风格代码，如 zh-CN / en / ja） */
  translateTargetLang: string;
  /** 划词翻译引擎偏好：自动 / Bing 中国 / Google / Bing / 备用 */
  translateProvider: TranslateProviderChoice;
}

export const READER_DEFAULTS: Omit<ReaderSettings, "theme"> = {
  fontSize: 18,
  lineHeight: 1.8,
  contentWidth: 760,
  autoHideToolbar: true,
  showTranslation: true,
  readingMode: "paged",
  columns: "auto",
  fontFamily: "serif",
  customFontName: "",
  pageMargin: 48,
  paragraphSpacing: 0.7,
  translateTargetLang: "zh-CN",
  // 默认「自动」：后端 auto 链国内优先（Bing 中国排最前），中国大陆开箱即用。
  translateProvider: "auto",
};

export const FONT_SIZE_RANGE = { min: 14, max: 28 } as const;
export const LINE_HEIGHT_RANGE = { min: 1.4, max: 2.2 } as const;
export const PAGE_MARGIN_RANGE = { min: 16, max: 96 } as const;
export const PARAGRAPH_SPACING_RANGE = { min: 0, max: 2 } as const;

/** 翻译引擎偏好的合法取值（用于合并旧版 localStorage 数据时校验）。 */
const TRANSLATE_PROVIDERS: readonly TranslateProviderChoice[] = [
  "auto",
  "bingcn",
  "google",
  "bing",
  "fallback",
];

function isTranslateProviderChoice(value: unknown): value is TranslateProviderChoice {
  return typeof value === "string" && (TRANSLATE_PROVIDERS as readonly string[]).includes(value);
}

interface SettingsState extends ReaderSettings {
  setTheme: (theme: ThemeId) => void;
  setFontSize: (fontSize: number) => void;
  setLineHeight: (lineHeight: number) => void;
  setContentWidth: (contentWidth: number) => void;
  setAutoHideToolbar: (autoHideToolbar: boolean) => void;
  setShowTranslation: (showTranslation: boolean) => void;
  setReadingMode: (readingMode: ReadingMode) => void;
  setColumns: (columns: ColumnMode) => void;
  setFontFamily: (fontFamily: FontChoice) => void;
  setCustomFontName: (customFontName: string) => void;
  setPageMargin: (pageMargin: number) => void;
  setParagraphSpacing: (paragraphSpacing: number) => void;
  setTranslateTargetLang: (translateTargetLang: string) => void;
  setTranslateProvider: (translateProvider: TranslateProviderChoice) => void;
  /** 恢复默认排版（保留当前主题）。 */
  resetTypography: () => void;
}

export const useSettingsStore = create<SettingsState>()(
  persist(
    (set) => ({
      theme: DEFAULT_THEME,
      ...READER_DEFAULTS,
      setTheme: (theme) => {
        applyTheme(theme);
        set({ theme });
      },
      setFontSize: (fontSize) =>
        set({ fontSize: Math.round(clamp(fontSize, FONT_SIZE_RANGE.min, FONT_SIZE_RANGE.max)) }),
      setLineHeight: (lineHeight) =>
        set({
          lineHeight: Math.round(clamp(lineHeight, LINE_HEIGHT_RANGE.min, LINE_HEIGHT_RANGE.max) * 100) / 100,
        }),
      setContentWidth: (contentWidth) =>
        set({ contentWidth: Math.round(clamp(contentWidth, 480, 1100)) }),
      setAutoHideToolbar: (autoHideToolbar) => set({ autoHideToolbar }),
      setShowTranslation: (showTranslation) => set({ showTranslation }),
      setReadingMode: (readingMode) => set({ readingMode }),
      setColumns: (columns) => set({ columns }),
      setFontFamily: (fontFamily) => set({ fontFamily }),
      setCustomFontName: (customFontName) => set({ customFontName }),
      setPageMargin: (pageMargin) =>
        set({ pageMargin: Math.round(clamp(pageMargin, PAGE_MARGIN_RANGE.min, PAGE_MARGIN_RANGE.max)) }),
      setParagraphSpacing: (paragraphSpacing) =>
        set({
          paragraphSpacing:
            Math.round(clamp(paragraphSpacing, PARAGRAPH_SPACING_RANGE.min, PARAGRAPH_SPACING_RANGE.max) * 10) / 10,
        }),
      setTranslateTargetLang: (translateTargetLang) => set({ translateTargetLang }),
      setTranslateProvider: (translateProvider) => set({ translateProvider }),
      resetTypography: () =>
        set({
          fontSize: READER_DEFAULTS.fontSize,
          lineHeight: READER_DEFAULTS.lineHeight,
          readingMode: READER_DEFAULTS.readingMode,
          columns: READER_DEFAULTS.columns,
          fontFamily: READER_DEFAULTS.fontFamily,
          customFontName: READER_DEFAULTS.customFontName,
          pageMargin: READER_DEFAULTS.pageMargin,
          paragraphSpacing: READER_DEFAULTS.paragraphSpacing,
        }),
    }),
    {
      name: "lumiread.settings",
      partialize: (state) => ({
        theme: state.theme,
        fontSize: state.fontSize,
        lineHeight: state.lineHeight,
        contentWidth: state.contentWidth,
        autoHideToolbar: state.autoHideToolbar,
        showTranslation: state.showTranslation,
        readingMode: state.readingMode,
        columns: state.columns,
        fontFamily: state.fontFamily,
        customFontName: state.customFontName,
        pageMargin: state.pageMargin,
        paragraphSpacing: state.paragraphSpacing,
        translateTargetLang: state.translateTargetLang,
        translateProvider: state.translateProvider,
      }),
      merge: (persistedState, currentState) => {
        // 旧版 localStorage 缺少新增字段：浅合并后由默认值兜底，并校验翻译偏好的取值。
        const stored =
          persistedState && typeof persistedState === "object"
            ? (persistedState as Partial<ReaderSettings>)
            : {};
        const merged: SettingsState = { ...currentState, ...stored };
        if (!isTranslateProviderChoice(merged.translateProvider)) {
          merged.translateProvider = READER_DEFAULTS.translateProvider;
        }
        if (
          typeof merged.translateTargetLang !== "string" ||
          merged.translateTargetLang.trim() === ""
        ) {
          merged.translateTargetLang = READER_DEFAULTS.translateTargetLang;
        }
        return merged;
      },
      onRehydrateStorage: () => (state) => {
        if (state) {
          applyTheme(state.theme);
        }
      },
    },
  ),
);
