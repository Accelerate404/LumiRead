import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { RotateCcw, X } from "lucide-react";

import { formatInvokeError } from "../../stores/libraryStore";
import {
  FONT_SIZE_RANGE,
  LINE_HEIGHT_RANGE,
  PAGE_MARGIN_RANGE,
  PARAGRAPH_SPACING_RANGE,
  useSettingsStore,
} from "../../stores/settingsStore";
import { THEMES } from "../../themes/themes";
import type { ColumnMode, FontChoice, ReadingMode } from "../../types";

export interface SettingsPanelProps {
  open: boolean;
  onClose: () => void;
}

function SectionLabel({ children }: { children: string }) {
  return (
    <p className="mb-2 text-[10px] font-medium uppercase tracking-[0.2em] text-muted">{children}</p>
  );
}

function Segmented<T extends string>({
  value,
  options,
  onChange,
  disabled = false,
  label,
}: {
  value: T;
  options: ReadonlyArray<{ value: T; label: string }>;
  onChange: (value: T) => void;
  disabled?: boolean;
  label: string;
}) {
  return (
    <div
      role="group"
      aria-label={label}
      className={`flex gap-0.5 rounded-lg border border-line bg-surface p-0.5 ${
        disabled ? "pointer-events-none opacity-45" : ""
      }`}
    >
      {options.map((option) => {
        const active = option.value === value;
        return (
          <button
            key={option.value}
            type="button"
            onClick={() => onChange(option.value)}
            aria-pressed={active}
            className={`h-7 flex-1 rounded-md px-2 text-xs transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong ${
              active ? "bg-bg-elevated text-ink shadow-[var(--shadow-sm)]" : "text-muted hover:text-ink"
            }`}
          >
            {option.label}
          </button>
        );
      })}
    </div>
  );
}

function SliderRow({
  label,
  value,
  display,
  min,
  max,
  step,
  onChange,
}: {
  label: string;
  value: number;
  display: string;
  min: number;
  max: number;
  step: number;
  onChange: (value: number) => void;
}) {
  return (
    <label className="block">
      <span className="mb-1 flex items-center justify-between text-xs">
        <span className="text-muted">{label}</span>
        <span className="tabular-nums text-ink">{display}</span>
      </span>
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={value}
        onChange={(event) => onChange(Number(event.target.value))}
        className="block w-full cursor-pointer"
        style={{ accentColor: "var(--accent)" }}
      />
    </label>
  );
}

const MODE_OPTIONS: ReadonlyArray<{ value: ReadingMode; label: string }> = [
  { value: "paged", label: "分页" },
  { value: "scroll", label: "滚动" },
];

const COLUMN_OPTIONS: ReadonlyArray<{ value: ColumnMode; label: string }> = [
  { value: "auto", label: "自动" },
  { value: "single", label: "单栏" },
  { value: "double", label: "双栏" },
];

const FONT_OPTIONS: ReadonlyArray<{ value: FontChoice; label: string }> = [
  { value: "serif", label: "衬线" },
  { value: "sans", label: "无衬线" },
  { value: "custom", label: "自定义" },
];

/** 备用翻译源设置的 SQLite key（与 Rust 侧 translate_text 读取的 key 一致）。 */
const LIBRE_URL_SETTING_KEY = "libre_translate_url";
/** 「已保存」提示显示时长（毫秒），到时淡出。 */
const SAVED_HINT_MS = 2000;
/** 实例地址校验失败时的内联错误文案。 */
const LIBRE_URL_INVALID_MESSAGE = "请输入以 http(s):// 开头的实例地址";

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

type LibreUrlCheck = { ok: true; value: string } | { ok: false };

/**
 * 校验并规范化 LibreTranslate 实例地址：
 * - trim 后为空 → 合法（保存空字符串即清除配置）；
 * - 其余必须以 http:// 或 https:// 开头且能被 URL 解析；
 * - 保存时去掉 query / fragment 与末尾斜杠（后端会拼接 `{base}/translate`）。
 */
function checkLibreUrl(raw: string): LibreUrlCheck {
  const trimmed = raw.trim();
  if (!trimmed) {
    return { ok: true, value: "" };
  }
  if (!/^https?:\/\//i.test(trimmed)) {
    return { ok: false };
  }
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
      return { ok: false };
    }
    const path = parsed.pathname.replace(/\/+$/, "");
    return { ok: true, value: `${parsed.origin}${path}` };
  } catch {
    return { ok: false };
  }
}

/** 弹出式排版设置面板：主题、字体、字号、行高、页边距、段距、阅读模式、分栏与备用翻译源。 */
export function SettingsPanel({ open, onClose }: SettingsPanelProps) {
  const settings = useSettingsStore();

  // —— 备用翻译源（LibreTranslate 实例地址）：只在本面板内管理，直接读写 SQLite settings 表 ——
  const [libreUrl, setLibreUrl] = useState("");
  const [libreLoaded, setLibreLoaded] = useState(false);
  const [libreLoading, setLibreLoading] = useState(false);
  const [libreSaving, setLibreSaving] = useState(false);
  const [libreError, setLibreError] = useState<string | null>(null);
  const [libreSaved, setLibreSaved] = useState(false);
  const libreSavedValueRef = useRef("");
  const libreSavingRef = useRef(false);
  const libreSavedTimerRef = useRef<number | null>(null);

  // 面板首次打开时读取已保存的实例地址（加载失败仅内联提示，不弹窗）
  useEffect(() => {
    if (!open || libreLoaded) {
      return;
    }
    if (!isTauriRuntime()) {
      setLibreLoaded(true);
      return;
    }
    let cancelled = false;
    setLibreLoading(true);
    void invoke<string | null>("get_setting", { key: LIBRE_URL_SETTING_KEY })
      .then((value) => {
        if (cancelled) {
          return;
        }
        const stored = typeof value === "string" ? value.trim() : "";
        // 已保存的值若合法则按同一规则规范化（去末尾斜杠 / query / fragment），避免失焦时误判为「有变化」。
        const checkedStored = checkLibreUrl(stored);
        const normalizedStored = checkedStored.ok ? checkedStored.value : stored;
        libreSavedValueRef.current = normalizedStored;
        setLibreUrl(normalizedStored);
        setLibreLoading(false);
        setLibreLoaded(true);
      })
      .catch((err: unknown) => {
        if (cancelled) {
          return;
        }
        setLibreError(formatInvokeError(err));
        setLibreLoading(false);
        setLibreLoaded(true);
      });
    return () => {
      cancelled = true;
    };
  }, [open, libreLoaded]);

  // 卸载时清理「已保存」提示的定时器
  useEffect(() => {
    return () => {
      if (libreSavedTimerRef.current !== null) {
        window.clearTimeout(libreSavedTimerRef.current);
        libreSavedTimerRef.current = null;
      }
    };
  }, []);

  const clearSavedHint = () => {
    if (libreSavedTimerRef.current !== null) {
      window.clearTimeout(libreSavedTimerRef.current);
      libreSavedTimerRef.current = null;
    }
    setLibreSaved(false);
  };

  const handleLibreUrlChange = (value: string) => {
    setLibreUrl(value);
    if (libreError !== null) {
      setLibreError(null);
    }
    if (libreSaved || libreSavedTimerRef.current !== null) {
      clearSavedHint();
    }
  };

  /** 失焦 / 回车时保存（避免每次按键都走 IPC）；值未变化、校验失败或正在保存时不调用。 */
  const saveLibreUrl = async () => {
    if (libreSavingRef.current || libreLoading) {
      return;
    }
    const checked = checkLibreUrl(libreUrl);
    if (!checked.ok) {
      setLibreError(LIBRE_URL_INVALID_MESSAGE);
      return;
    }
    if (checked.value === libreSavedValueRef.current) {
      setLibreError(null);
      return;
    }
    if (!isTauriRuntime()) {
      setLibreError("当前环境无法保存设置（仅桌面应用可用）");
      return;
    }
    libreSavingRef.current = true;
    setLibreSaving(true);
    setLibreError(null);
    try {
      await invoke("set_setting", { key: LIBRE_URL_SETTING_KEY, value: checked.value });
      libreSavedValueRef.current = checked.value;
      setLibreSaved(true);
      if (libreSavedTimerRef.current !== null) {
        window.clearTimeout(libreSavedTimerRef.current);
      }
      libreSavedTimerRef.current = window.setTimeout(() => {
        libreSavedTimerRef.current = null;
        setLibreSaved(false);
      }, SAVED_HINT_MS);
    } catch (err) {
      setLibreError(formatInvokeError(err));
    } finally {
      libreSavingRef.current = false;
      setLibreSaving(false);
    }
  };

  return (
    <>
      {open ? (
        <div className="absolute inset-0 z-40" onClick={onClose} aria-hidden="true" />
      ) : null}
      <aside
        role="dialog"
        aria-label="排版设置"
        aria-hidden={!open}
        className={`absolute right-3 top-14 z-50 max-h-[calc(100%-4.5rem)] w-[312px] origin-top-right overflow-y-auto rounded-2xl border border-line bg-bg-elevated/95 p-5 shadow-[var(--shadow-lg)] backdrop-blur-xl transition-all duration-200 ease-out ${
          open ? "pointer-events-auto scale-100 opacity-100" : "pointer-events-none scale-95 opacity-0"
        }`}
      >
        <div className="mb-4 flex items-center justify-between">
          <h2 className="font-serif text-[15px] text-ink">排版</h2>
          <button
            type="button"
            onClick={onClose}
            title="关闭"
            aria-label="关闭排版设置"
            className="flex h-7 w-7 items-center justify-center rounded-md text-muted transition-colors hover:bg-surface-strong hover:text-ink focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
          >
            <X size={15} strokeWidth={1.7} />
          </button>
        </div>

        <div className="space-y-5">
          <div>
            <SectionLabel>主题</SectionLabel>
            <div className="grid grid-cols-4 gap-1.5">
              {THEMES.map((item) => {
                const active = settings.theme === item.id;
                return (
                  <button
                    key={item.id}
                    type="button"
                    onClick={() => settings.setTheme(item.id)}
                    aria-pressed={active}
                    title={`${item.name} · ${item.description}`}
                    className={`flex flex-col items-center gap-1.5 rounded-lg border px-1 py-2 transition-colors focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong ${
                      active
                        ? "border-line-strong bg-surface-strong"
                        : "border-transparent hover:bg-surface"
                    }`}
                  >
                    <span
                      className="flex h-5 w-5 items-center justify-center rounded-full ring-1 ring-black/10"
                      style={{ backgroundColor: item.swatch.bg, color: item.swatch.ink }}
                    >
                      <span
                        className="h-1.5 w-1.5 rounded-full"
                        style={{ backgroundColor: item.swatch.accent }}
                      />
                    </span>
                    <span className={`text-[10px] leading-none ${active ? "text-ink" : "text-muted"}`}>
                      {item.name}
                    </span>
                  </button>
                );
              })}
            </div>
          </div>

          <div>
            <SectionLabel>字体</SectionLabel>
            <Segmented
              label="字体"
              value={settings.fontFamily}
              options={FONT_OPTIONS}
              onChange={settings.setFontFamily}
            />
            {settings.fontFamily === "custom" ? (
              <input
                type="text"
                value={settings.customFontName}
                onChange={(event) => settings.setCustomFontName(event.target.value)}
                placeholder="输入本机已安装的字体名，如：霞鹜文楷"
                spellCheck={false}
                className="mt-2 h-8 w-full rounded-md border border-line bg-bg px-2.5 text-xs text-ink placeholder:text-faint focus:border-line-strong focus:outline-none"
              />
            ) : null}
          </div>

          <SliderRow
            label="字号"
            value={settings.fontSize}
            display={`${settings.fontSize}px`}
            min={FONT_SIZE_RANGE.min}
            max={FONT_SIZE_RANGE.max}
            step={1}
            onChange={settings.setFontSize}
          />
          <SliderRow
            label="行高"
            value={settings.lineHeight}
            display={settings.lineHeight.toFixed(2)}
            min={LINE_HEIGHT_RANGE.min}
            max={LINE_HEIGHT_RANGE.max}
            step={0.05}
            onChange={settings.setLineHeight}
          />
          <SliderRow
            label="页边距"
            value={settings.pageMargin}
            display={`${settings.pageMargin}px`}
            min={PAGE_MARGIN_RANGE.min}
            max={PAGE_MARGIN_RANGE.max}
            step={4}
            onChange={settings.setPageMargin}
          />
          <SliderRow
            label="段间距"
            value={settings.paragraphSpacing}
            display={`${settings.paragraphSpacing.toFixed(1)}em`}
            min={PARAGRAPH_SPACING_RANGE.min}
            max={PARAGRAPH_SPACING_RANGE.max}
            step={0.1}
            onChange={settings.setParagraphSpacing}
          />

          <div>
            <SectionLabel>阅读模式</SectionLabel>
            <Segmented
              label="阅读模式"
              value={settings.readingMode}
              options={MODE_OPTIONS}
              onChange={settings.setReadingMode}
            />
          </div>

          <div>
            <SectionLabel>分栏</SectionLabel>
            <Segmented
              label="分栏"
              value={settings.columns}
              options={COLUMN_OPTIONS}
              onChange={settings.setColumns}
              disabled={settings.readingMode === "scroll"}
            />
            <p className="mt-1.5 text-[11px] leading-relaxed text-faint">
              {settings.readingMode === "scroll"
                ? "分栏仅分页模式生效。"
                : "自动：宽屏双栏，窄屏单栏。"}
            </p>
          </div>

          <div>
            <SectionLabel>备用翻译源</SectionLabel>
            <input
              type="url"
              inputMode="url"
              value={libreUrl}
              onChange={(event) => handleLibreUrlChange(event.target.value)}
              onBlur={() => {
                void saveLibreUrl();
              }}
              onKeyDown={(event) => {
                if (event.key === "Enter") {
                  event.preventDefault();
                  void saveLibreUrl();
                }
              }}
              placeholder="https://libretranslate.example.com"
              spellCheck={false}
              autoComplete="off"
              aria-label="LibreTranslate 实例地址"
              aria-invalid={libreError === LIBRE_URL_INVALID_MESSAGE}
              aria-busy={libreSaving}
              disabled={libreLoading || libreSaving}
              className="h-8 w-full rounded-md border border-line bg-bg px-2.5 text-xs text-ink placeholder:text-faint focus:border-line-strong focus:outline-none disabled:opacity-60"
            />
            <div className="mt-1.5 flex items-start justify-between gap-2">
              <p className="min-w-0 flex-1 text-[11px] leading-relaxed text-faint">
                可选。填写后，引擎选择「备用」时将优先使用该 LibreTranslate 实例（留空则备用源为
                MyMemory）。
              </p>
              <span
                aria-live="polite"
                aria-hidden={!(libreSaving || libreSaved)}
                className={`shrink-0 text-[11px] leading-relaxed text-accent transition-opacity duration-300 ${
                  libreSaving || libreSaved ? "opacity-100" : "opacity-0"
                }`}
              >
                {libreSaving ? "保存中…" : "已保存"}
              </span>
            </div>
            {libreError ? (
              <p role="alert" className="mt-1 break-words text-[11px] leading-relaxed text-accent">
                {libreError}
              </p>
            ) : null}
          </div>

          <div className="flex items-center justify-between border-t border-line pt-4">
            <button
              type="button"
              onClick={settings.resetTypography}
              className="flex items-center gap-1.5 rounded-md px-2 py-1.5 text-xs text-muted transition-colors hover:bg-surface-strong hover:text-ink focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
            >
              <RotateCcw size={13} strokeWidth={1.7} />
              恢复默认排版
            </button>
            <span className="text-[10px] text-faint">自动保存</span>
          </div>
        </div>
      </aside>
    </>
  );
}
