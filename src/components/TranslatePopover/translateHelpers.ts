import type { ClientRectObject } from "@floating-ui/dom";
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useRef, useState } from "react";

import type {
  LanguageOption,
  SelectionRect,
  TranslateDefinition,
  TranslateProviderChoice,
  TranslateResult,
} from "../../types";

/** 内置常用语言：后端语言列表加载失败时的兜底，不阻塞翻译请求。 */
export const FALLBACK_LANGUAGES: readonly LanguageOption[] = [
  { code: "zh-CN", name: "简体中文", nativeName: "简体中文" },
  { code: "en", name: "英语", nativeName: "English" },
  { code: "ja", name: "日语", nativeName: "日本語" },
];

let supportedLanguagesPromise: Promise<LanguageOption[]> | null = null;

/** 加载后端支持的语言列表（模块级缓存；失败时回退到内置常用列表）。 */
export function loadSupportedLanguages(): Promise<LanguageOption[]> {
  if (!supportedLanguagesPromise) {
    supportedLanguagesPromise = (async () => {
      try {
        const list = await invoke<LanguageOption[]>("get_supported_languages");
        if (Array.isArray(list) && list.length > 0) {
          return list;
        }
        return [...FALLBACK_LANGUAGES];
      } catch {
        return [...FALLBACK_LANGUAGES];
      }
    })();
  }
  return supportedLanguagesPromise;
}

export interface ProviderOption {
  value: TranslateProviderChoice;
  label: string;
  title: string;
}

/** 引擎分段控件选项（与 settingsStore.translateProvider 对应）。 */
export const PROVIDER_OPTIONS: readonly ProviderOption[] = [
  {
    value: "auto",
    label: "自动",
    title: "自动（国内优先：Bing 中国 → Google → Bing → MyMemory）",
  },
  {
    value: "bingcn",
    label: "Bing 中国",
    title: "Bing 中国翻译（国内可直连，无需翻墙 / API Key）",
  },
  { value: "google", label: "Google", title: "使用 Google 翻译" },
  { value: "bing", label: "Bing", title: "使用 Bing 翻译（Edge 国际接口）" },
  {
    value: "fallback",
    label: "备用",
    title: "备用（优先 Bing 中国 / MyMemory / LibreTranslate，再回退 Google / Bing）",
  },
];

/** 进行中的翻译请求（按 目标语言 + 引擎 + 原文 去重），避免同一请求被重复发往网络。 */
const inflightTranslations = new Map<string, Promise<TranslateResult>>();

/** 调用后端 translate_text；相同参数的在途请求复用同一个 Promise（含 StrictMode 双调用场景）。 */
export function requestTranslation(
  text: string,
  targetLang: string,
  preferredProvider: TranslateProviderChoice,
): Promise<TranslateResult> {
  const key = `${targetLang}|${preferredProvider}|${text}`;
  const existing = inflightTranslations.get(key);
  if (existing) {
    return existing;
  }
  const request = invoke<TranslateResult>("translate_text", {
    text,
    targetLang,
    preferredProvider,
  });
  inflightTranslations.set(key, request);
  const cleanup = () => {
    if (inflightTranslations.get(key) === request) {
      inflightTranslations.delete(key);
    }
  };
  void request.then(cleanup, cleanup);
  return request;
}

/** 后端 provider 字段 → 展示名。 */
export function providerLabel(provider: string): string {
  switch (provider) {
    case "bingcn":
      return "Bing 中国";
    case "google":
      return "Google";
    case "bing":
      return "Bing";
    case "mymemory":
      return "MyMemory";
    case "libre":
      return "LibreTranslate";
    case "dictionary":
      return "词典";
    default:
      return provider.trim() || "未知引擎";
  }
}

/** 语言代码归一化：忽略大小写与下划线，并把中文变体归并到 zh-cn / zh-tw。 */
export function normalizeLangCode(code: string): string {
  const lowered = code.trim().toLowerCase().replace(/_/g, "-");
  if (!lowered) {
    return "";
  }
  if (lowered === "zh" || lowered === "zh-hans" || lowered === "zh-cn" || lowered === "zh-sg") {
    return "zh-cn";
  }
  if (lowered === "zh-hant" || lowered === "zh-tw" || lowered === "zh-hk" || lowered === "zh-mo") {
    return "zh-tw";
  }
  return lowered;
}

/** 语言代码 → 中文名；"auto" / 空值显示「自动检测」，未知代码回退原代码。 */
export function languageLabel(code: string, languages: readonly LanguageOption[]): string {
  const raw = code.trim();
  if (!raw || raw.toLowerCase() === "auto") {
    return "自动检测";
  }
  const target = normalizeLangCode(raw);
  const exact = languages.find((item) => normalizeLangCode(item.code) === target);
  if (exact) {
    return exact.name;
  }
  // 带地区子标签的代码（如 en-US、ja-JP）回退到主语言；中文变体不做该回退，避免简繁混淆。
  const primary = target.split("-")[0] ?? "";
  if (primary && primary !== "zh") {
    const loose = languages.find((item) => normalizeLangCode(item.code).split("-")[0] === primary);
    if (loose) {
      return loose.name;
    }
  }
  return raw;
}

/**
 * 单词模式判定：优先后端显式 `wordMode`（查词分流命中时为 true，画笔模式 / 整句为 false）；
 * 旧后端或旧缓存缺少该字段时，回退旧启发式：有词典释义 / 音标，或来源为词典。
 */
export function isWordMode(result: TranslateResult): boolean {
  if (typeof result.wordMode === "boolean") {
    return result.wordMode;
  }
  return (
    (result.definitions?.length ?? 0) > 0 ||
    Boolean(result.phonetic) ||
    result.provider === "dictionary"
  );
}

/** 单词卡片是否有可展示内容（译文词 / 释义 / 例句 / 音标）；用于 wordMode 但字段全空时的兜底分流。 */
export function hasWordContent(result: TranslateResult): boolean {
  return (
    result.translated.trim().length > 0 ||
    (result.definitions?.length ?? 0) > 0 ||
    (result.examples?.length ?? 0) > 0 ||
    Boolean(result.phonetic?.trim())
  );
}

export interface DefinitionGroup {
  partOfSpeech: string;
  items: TranslateDefinition[];
}

/** 按词性分组（保持首次出现的顺序）；空词性归入「释义」。 */
export function groupDefinitions(definitions: readonly TranslateDefinition[]): DefinitionGroup[] {
  const groups: DefinitionGroup[] = [];
  const byKey = new Map<string, DefinitionGroup>();
  for (const definition of definitions) {
    const label = definition.partOfSpeech.trim() || "释义";
    const key = label.toLowerCase();
    let group = byKey.get(key);
    if (!group) {
      group = { partOfSpeech: label, items: [] };
      byKey.set(key, group);
      groups.push(group);
    }
    group.items.push(definition);
  }
  return groups;
}

/** 音标展示：缺省斜杠时补成 /.../ 形式。 */
export function formatPhonetic(phonetic: string | undefined): string {
  const raw = (phonetic ?? "").trim();
  if (!raw) {
    return "";
  }
  return raw.startsWith("/") || raw.startsWith("[") ? raw : `/${raw}/`;
}

/** 选区矩形 → floating-ui 虚拟元素所需的 ClientRect。 */
export function toClientRect(rect: SelectionRect): ClientRectObject {
  return {
    x: rect.left,
    y: rect.top,
    width: rect.width,
    height: rect.height,
    top: rect.top,
    left: rect.left,
    right: rect.right,
    bottom: rect.bottom,
  };
}

const TTS_LANG_MAP: Record<string, string> = {
  en: "en-US",
  ja: "ja-JP",
  "zh-cn": "zh-CN",
  "zh-tw": "zh-TW",
  ko: "ko-KR",
  fr: "fr-FR",
  de: "de-DE",
  es: "es-ES",
  ru: "ru-RU",
};

/** 检测到的语言代码 → Web Speech 朗读语言；未知时回退 en-US。 */
export function ttsLangFor(code: string): string {
  const normalized = normalizeLangCode(code);
  if (!normalized) {
    return "en-US";
  }
  const direct = TTS_LANG_MAP[normalized];
  if (direct) {
    return direct;
  }
  const primary = normalized.split("-")[0] ?? "";
  return TTS_LANG_MAP[primary] ?? "en-US";
}

/** 当前环境是否支持 Web Speech TTS。 */
export function hasSpeechSynthesis(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.speechSynthesis !== "undefined" &&
    typeof SpeechSynthesisUtterance !== "undefined"
  );
}

/**
 * 校验词典音频地址：按当前页面地址解析后仅接受 http / https（javascript: / data: / file: 等一律
 * 视为无音频并回退 TTS）；空值或解析失败返回 null。
 */
export function sanitizeAudioUrl(audioUrl?: string): string | null {
  const raw = audioUrl?.trim();
  if (!raw) {
    return null;
  }
  try {
    const base = typeof window !== "undefined" ? window.location.href : undefined;
    const parsed = new URL(raw, base);
    if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
      return null;
    }
    return parsed.href;
  } catch {
    return null;
  }
}

/** 是否有可用的朗读方式：有合法 http(s) audioUrl 时可用 Audio，否则只能依赖 TTS。 */
export function canSpeakText(audioUrl?: string): boolean {
  const hasTts = hasSpeechSynthesis();
  if (sanitizeAudioUrl(audioUrl)) {
    return hasTts || typeof Audio !== "undefined";
  }
  return hasTts;
}

/** 复制文本：优先 Clipboard API，失败时回退到隐藏 textarea + execCommand。 */
export async function copyText(text: string): Promise<boolean> {
  if (!text) {
    return false;
  }
  if (typeof navigator !== "undefined" && navigator.clipboard?.writeText) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // 权限受限或非安全上下文：继续尝试 execCommand 回退
    }
  }
  if (typeof document === "undefined") {
    return false;
  }
  try {
    const textarea = document.createElement("textarea");
    textarea.value = text;
    textarea.setAttribute("readonly", "");
    textarea.style.position = "fixed";
    textarea.style.top = "-9999px";
    textarea.style.left = "-9999px";
    textarea.style.opacity = "0";
    document.body.appendChild(textarea);
    textarea.focus();
    textarea.select();
    textarea.setSelectionRange(0, text.length);
    const copied = document.execCommand("copy");
    document.body.removeChild(textarea);
    return copied;
  } catch {
    return false;
  }
}

/** 「已高亮 / 已收藏 / 已保存」等即时操作反馈的持续时间（毫秒）。 */
export const ACTION_FEEDBACK_MS = 1200;

/**
 * 短暂反馈标志：trigger() 置 true 并在 durationMs 后自动复位；reset() 立即复位。
 * 重复 trigger 会重新计时；组件卸载时清理计时器，避免卸载后 setState。
 * 供操作条（已高亮 / 已收藏）与高亮卡片（已保存 / 确认删除）共用。
 */
export function useTimedFlag(durationMs: number): {
  active: boolean;
  trigger: () => void;
  reset: () => void;
} {
  const [active, setActive] = useState(false);
  const timerRef = useRef<number | null>(null);

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const reset = useCallback(() => {
    clearTimer();
    setActive(false);
  }, [clearTimer]);

  const trigger = useCallback(() => {
    clearTimer();
    setActive(true);
    timerRef.current = window.setTimeout(() => {
      timerRef.current = null;
      setActive(false);
    }, durationMs);
  }, [clearTimer, durationMs]);

  useEffect(() => clearTimer, [clearTimer]);

  return { active, trigger, reset };
}
