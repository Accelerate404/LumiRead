import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { ChevronDown, Download, FileText, LoaderCircle, Table } from "lucide-react";

import { formatInvokeError } from "../../stores/libraryStore";
import type { ExportResult } from "../../types";
import { exportBaseName, isTauriRuntime } from "./vocabHelpers";

export interface ExportMenuProps {
  /** 当前书籍筛选；null = 全部书籍。 */
  bookId: string | null;
  /** 当前筛选书名（全部书籍时为 null），用于默认文件名与菜单内的范围说明。 */
  bookTitle: string | null;
  disabled?: boolean;
  /** 成功提示（父级 toast，2-3 秒自动消失）。 */
  onNotice: (message: string) => void;
  /** 失败 / 环境不支持提示（父级错误条）。 */
  onError: (message: string) => void;
}

interface ExportSpec {
  id: string;
  label: string;
  command: "export_markdown" | "export_anki";
  format?: "tsv" | "csv";
  extension: string;
  filterName: string;
  kind: "notes" | "vocab";
}

const EXPORT_SPECS: readonly ExportSpec[] = [
  {
    id: "markdown",
    label: "Markdown (.md)",
    command: "export_markdown",
    extension: "md",
    filterName: "Markdown",
    kind: "notes",
  },
  {
    id: "anki-tsv",
    label: "Anki 卡片 (.tsv)",
    command: "export_anki",
    format: "tsv",
    extension: "tsv",
    filterName: "Anki TSV",
    kind: "vocab",
  },
  {
    id: "anki-csv",
    label: "Anki 卡片 (.csv)",
    command: "export_anki",
    format: "csv",
    extension: "csv",
    filterName: "Anki CSV",
    kind: "vocab",
  },
];

const FOCUS_RING =
  "focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong";

/** 导出下拉菜单：Markdown / Anki TSV / Anki CSV；保存对话框 + 后端导出，范围跟随书籍筛选。 */
export function ExportMenu({
  bookId,
  bookTitle,
  disabled = false,
  onNotice,
  onError,
}: ExportMenuProps) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const wrapperRef = useRef<HTMLDivElement>(null);
  const busyRef = useRef(false);

  // 打开时监听外部点击与 Escape 关闭。
  useEffect(() => {
    if (!open) {
      return;
    }
    const handlePointer = (event: MouseEvent) => {
      if (wrapperRef.current && !wrapperRef.current.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    const handleKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setOpen(false);
      }
    };
    document.addEventListener("mousedown", handlePointer);
    document.addEventListener("keydown", handleKey);
    return () => {
      document.removeEventListener("mousedown", handlePointer);
      document.removeEventListener("keydown", handleKey);
    };
  }, [open]);

  const handlePick = async (spec: ExportSpec) => {
    if (busyRef.current) {
      return;
    }
    setOpen(false);
    if (!isTauriRuntime()) {
      onError("导出仅在桌面应用中可用");
      return;
    }
    busyRef.current = true;
    setBusy(true);
    try {
      const path = await save({
        defaultPath: `${exportBaseName(spec.kind, bookTitle)}.${spec.extension}`,
        filters: [{ name: spec.filterName, extensions: [spec.extension] }],
      });
      if (!path) {
        // 用户取消保存：不做任何事。
        return;
      }
      const result =
        spec.command === "export_anki"
          ? await invoke<ExportResult>(spec.command, {
              bookId,
              path,
              format: spec.format ?? "tsv",
            })
          : await invoke<ExportResult>(spec.command, { bookId, path });
      onNotice(
        spec.command === "export_markdown"
          ? `已导出 ${result.highlightCount} 条高亮 / ${result.vocabCount} 条生词 → ${result.path}`
          : `已导出 ${result.vocabCount} 条生词 → ${result.path}`,
      );
    } catch (err) {
      onError(formatInvokeError(err));
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  return (
    <div ref={wrapperRef} className="relative">
      <button
        type="button"
        disabled={disabled || busy}
        aria-busy={busy}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
        className={`inline-flex h-9 items-center gap-1.5 rounded-lg border border-line bg-bg-elevated/70 px-3.5 text-[13px] text-ink shadow-[var(--shadow-sm)] transition-colors duration-200 hover:border-line-strong hover:bg-surface disabled:opacity-55 ${FOCUS_RING}`}
      >
        {busy ? (
          <LoaderCircle
            size={14}
            strokeWidth={1.9}
            className="animate-spin motion-reduce:animate-none"
            aria-hidden="true"
          />
        ) : (
          <Download size={14} strokeWidth={1.8} aria-hidden="true" />
        )}
        <span>{busy ? "导出中…" : "导出"}</span>
        <ChevronDown
          size={12}
          strokeWidth={1.8}
          aria-hidden="true"
          className={`transition-transform duration-200 ${open ? "rotate-180" : ""}`}
        />
      </button>

      {open ? (
        <div
          role="menu"
          aria-label="导出格式"
          className="absolute right-0 top-[calc(100%+6px)] z-30 w-56 rounded-xl border border-line bg-bg-elevated p-1.5 shadow-[var(--shadow-lg)]"
        >
          <p
            className="truncate px-2.5 pb-1.5 pt-1 text-[10px] tracking-wide text-faint"
            title={bookTitle ? `导出范围：《${bookTitle}》` : "导出范围：全部书籍"}
          >
            导出范围：{bookTitle ? `《${bookTitle}》` : "全部书籍"}
          </p>
          {EXPORT_SPECS.map((spec) => (
            <button
              key={spec.id}
              type="button"
              role="menuitem"
              onClick={() => {
                void handlePick(spec);
              }}
              className={`flex w-full items-center gap-2.5 rounded-md px-2.5 py-2 text-left text-[12.5px] text-ink transition-colors duration-150 hover:bg-surface-strong ${FOCUS_RING}`}
            >
              {spec.command === "export_markdown" ? (
                <FileText size={14} strokeWidth={1.7} className="shrink-0 text-muted" aria-hidden="true" />
              ) : (
                <Table size={14} strokeWidth={1.7} className="shrink-0 text-muted" aria-hidden="true" />
              )}
              {spec.label}
            </button>
          ))}
        </div>
      ) : null}
    </div>
  );
}
