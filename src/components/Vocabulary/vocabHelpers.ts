/** 精读笔记本 / 生词本的纯函数工具：运行时探测、色条映射、搜索匹配、语言名与导出文件名。 */

import type { Highlight, VocabItem } from "../../types";

/** 与 libraryStore 相同的 Tauri 运行时探测（纯浏览器预览时为 false）。 */
export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** 4 种低饱和荧光高亮色 → 卡片左侧 3px 色条。 */
const HIGHLIGHT_BAR_COLORS: Readonly<Record<string, string>> = {
  yellow: "#F2D479",
  mint: "#A8D5BA",
  blue: "#A9C7E8",
  pink: "#F2B8C6",
};

/** 未知颜色回退到主题描边色，避免出现刺眼默认色。 */
export function highlightBarColor(color: string): string {
  return HIGHLIGHT_BAR_COLORS[color] ?? "var(--line-strong)";
}

/** 大小写不敏感的关键词匹配：任一字段命中即返回 true；空关键词恒真。 */
export function matchesQuery(
  query: string,
  fields: ReadonlyArray<string | null | undefined>,
): boolean {
  if (!query) {
    return true;
  }
  const needle = query.toLowerCase();
  return fields.some((field) => (field ?? "").toLowerCase().includes(needle));
}

/** 高亮按 原文 / 译文 / 笔记 过滤。 */
export function highlightMatchesQuery(highlight: Highlight, query: string): boolean {
  return matchesQuery(query, [highlight.text, highlight.translation, highlight.note]);
}

/** 生词按 词 / 释义 / 语境原句 过滤。 */
export function vocabMatchesQuery(item: VocabItem, query: string): boolean {
  return matchesQuery(query, [item.wordOrPhrase, item.translation, item.contextSentence]);
}

/** 常用语言代码 → 中文名（简单映射，未知代码原样展示）。 */
const LANGUAGE_NAMES: Readonly<Record<string, string>> = {
  auto: "自动检测",
  en: "英语",
  ja: "日语",
  ko: "韩语",
  fr: "法语",
  de: "德语",
  es: "西班牙语",
  ru: "俄语",
  it: "意大利语",
  pt: "葡萄牙语",
  "zh-cn": "简体中文",
  "zh-tw": "繁体中文",
};

/** 语言代码归一化后查表；带地区子标签的代码回退到主语言（中文变体除外）。 */
export function languageName(code: string): string {
  const raw = code.trim();
  if (!raw) {
    return "未知语言";
  }
  const lowered = raw.toLowerCase().replace(/_/g, "-");
  if (lowered === "zh" || lowered === "zh-hans" || lowered === "zh-sg") {
    return LANGUAGE_NAMES["zh-cn"] ?? raw;
  }
  if (lowered === "zh-hant" || lowered === "zh-hk" || lowered === "zh-mo") {
    return LANGUAGE_NAMES["zh-tw"] ?? raw;
  }
  const direct = LANGUAGE_NAMES[lowered];
  if (direct) {
    return direct;
  }
  const primary = lowered.split("-")[0] ?? "";
  return LANGUAGE_NAMES[primary] ?? raw;
}

/** 生词卡片底部：来源语言 → 目标语言。 */
export function languagePairLabel(sourceLang: string, targetLang: string): string {
  return `${languageName(sourceLang)} → ${languageName(targetLang)}`;
}

/** 音标展示：缺省斜杠时补成 /.../ 形式（与划词弹窗一致）。 */
export function formatPhonetic(phonetic: string | null): string {
  const raw = (phonetic ?? "").trim();
  if (!raw) {
    return "";
  }
  return raw.startsWith("/") || raw.startsWith("[") ? raw : `/${raw}/`;
}

export interface SentencePart {
  text: string;
  /** 是否为命中的生词本身（渲染时加粗）。 */
  matched: boolean;
}

/** 把语境原句按生词切分（大小写不敏感、全部出现位置），用于加粗展示。 */
export function splitSentenceByWord(sentence: string, word: string): SentencePart[] {
  const trimmedWord = word.trim();
  if (!sentence) {
    return [];
  }
  if (!trimmedWord) {
    return [{ text: sentence, matched: false }];
  }
  const escaped = trimmedWord.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const lowered = trimmedWord.toLowerCase();
  return sentence
    .split(new RegExp(`(${escaped})`, "gi"))
    .filter((part) => part.length > 0)
    .map((part) => ({ text: part, matched: part.toLowerCase() === lowered }));
}

/** 本地日期戳 YYYYMMDD（导出文件名用）。 */
function dateStamp(now: Date): string {
  const year = now.getFullYear();
  const month = String(now.getMonth() + 1).padStart(2, "0");
  const day = String(now.getDate()).padStart(2, "0");
  return `${year}${month}${day}`;
}

/** 去掉文件名非法字符（Windows / macOS），避免保存对话框报错。 */
function sanitizeFileNamePart(raw: string): string {
  return raw.replace(/[\\/:*?"<>|]/g, "").replace(/\s+/g, " ").trim();
}

/**
 * 默认导出文件名（不含扩展名）：
 * LumiRead-笔记-YYYYMMDD / LumiRead-生词-YYYYMMDD；单书筛选时带净化后的书名。
 */
export function exportBaseName(
  kind: "notes" | "vocab",
  bookTitle: string | null,
  now = new Date(),
): string {
  const prefix = kind === "notes" ? "LumiRead-笔记" : "LumiRead-生词";
  const safeTitle = bookTitle ? sanitizeFileNamePart(bookTitle) : "";
  const stamp = dateStamp(now);
  return safeTitle ? `${prefix}-${safeTitle}-${stamp}` : `${prefix}-${stamp}`;
}
