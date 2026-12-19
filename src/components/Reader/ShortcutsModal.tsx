import { useEffect, useRef } from "react";
import { X } from "lucide-react";

export interface ShortcutsModalProps {
  open: boolean;
  onClose: () => void;
}

interface ShortcutRow {
  action: string;
  /** 多组等价按键：组内以「+」连接，组间以「/」分隔；缺省时展示 text。 */
  combos?: string[][];
  text?: string;
}

interface ShortcutGroup {
  title: string;
  rows: ShortcutRow[];
  note?: string;
}

const GROUPS: readonly ShortcutGroup[] = [
  {
    title: "翻页",
    rows: [
      { action: "下一页", combos: [["→"], ["Space"], ["↓"]] },
      { action: "上一页", combos: [["←"], ["Shift", "Space"], ["↑"]] },
      { action: "下一页 / 上一页", combos: [["PageDown"], ["PageUp"]] },
    ],
  },
  {
    title: "章节",
    rows: [{ action: "章首 / 章末", combos: [["Home"], ["End"]] }],
    note: "翻到章节边界时，自动进入下一章 / 上一章。",
  },
  {
    title: "沉浸",
    rows: [{ action: "显隐工具栏与进度条", combos: [["T"]] }],
    note: "鼠标靠近窗口顶部或底部边缘也会浮现；静止约 2.6 秒后自动淡出。",
  },
  {
    title: "划词",
    rows: [
      { action: "翻译选中文字", text: "拖选文字" },
      { action: "关闭气泡 / 卡片", combos: [["Esc"]] },
    ],
  },
  {
    title: "其他",
    rows: [{ action: "快捷键帮助", combos: [["?"]] }],
  },
];

/** 模态打开期间需要拦截的章节翻页键，避免在帮助弹窗背后翻书。 */
const PAGE_KEYS = new Set([
  "ArrowLeft",
  "ArrowRight",
  "ArrowUp",
  "ArrowDown",
  "PageUp",
  "PageDown",
  "Home",
  "End",
]);

/** Editorial 键帽：mono 字体 + 细边框 + 微阴影。 */
function Kbd({ children }: { children: string }) {
  return (
    <kbd className="inline-flex h-6 min-w-6 items-center justify-center rounded-md border border-line bg-bg px-1.5 font-mono text-[11px] leading-none text-ink shadow-[var(--shadow-sm)]">
      {children}
    </kbd>
  );
}

function Combos({ combos }: { combos: string[][] }) {
  return (
    <span className="flex flex-wrap items-center justify-end gap-x-1 gap-y-1">
      {combos.map((combo, index) => (
        <span key={combo.join("+")} className="flex items-center gap-1">
          {index > 0 ? (
            <span className="px-0.5 text-[10px] text-faint" aria-hidden="true">
              /
            </span>
          ) : null}
          {combo.map((key, keyIndex) => (
            <span key={key} className="flex items-center gap-1">
              {keyIndex > 0 ? (
                <span className="text-[10px] text-faint" aria-hidden="true">
                  +
                </span>
              ) : null}
              <Kbd>{key}</Kbd>
            </span>
          ))}
        </span>
      ))}
    </span>
  );
}

/**
 * 快捷键帮助模态（Reader 内按 ? 呼出）：毛玻璃遮罩 + 居中卡片，
 * 打开聚焦关闭按钮、Tab 焦点圈定在卡片内、关闭后回焦原元素；
 * Esc / 点击遮罩 / 关闭按钮均可关闭。
 */
export function ShortcutsModal({ open, onClose }: ShortcutsModalProps) {
  const closeRef = useRef<HTMLButtonElement>(null);
  const restoreRef = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!open) {
      return;
    }
    restoreRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    closeRef.current?.focus();

    // 捕获阶段先于 ChapterCanvas / TranslatePopover 的宿主监听：
    // Esc 只关本模态；翻页键被拦截，不会翻动背后的书。
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        onClose();
        return;
      }
      if (event.key === "Tab") {
        // 卡片内唯一可聚焦元素是关闭按钮：焦点圈定在模态内
        event.preventDefault();
        closeRef.current?.focus();
        return;
      }
      if (PAGE_KEYS.has(event.key)) {
        event.preventDefault();
        event.stopPropagation();
      }
    };
    window.addEventListener("keydown", handleKeyDown, true);
    return () => {
      window.removeEventListener("keydown", handleKeyDown, true);
      restoreRef.current?.focus();
    };
  }, [open, onClose]);

  if (!open) {
    return null;
  }

  return (
    <div className="fixed inset-0 z-[90] flex items-center justify-center p-6">
      <div
        className="lr-fade-enter absolute inset-0 bg-[rgba(15,16,18,0.32)] backdrop-blur-[3px]"
        onClick={onClose}
        aria-hidden="true"
      />
      <div
        role="dialog"
        aria-modal="true"
        aria-label="键盘快捷键"
        className="lr-modal-enter relative flex max-h-[min(600px,calc(100vh-80px))] w-full max-w-[460px] flex-col overflow-hidden rounded-2xl border border-line bg-bg-elevated/95 shadow-[var(--shadow-lg)] backdrop-blur-xl"
      >
        <header className="flex items-start justify-between gap-4 px-6 pt-5">
          <div>
            <h2 className="font-serif text-[17px] font-medium leading-snug text-ink">
              键盘快捷键
            </h2>
            <p className="mt-1 text-[11.5px] text-muted">阅读中的全部按键。</p>
          </div>
          <button
            ref={closeRef}
            type="button"
            onClick={onClose}
            title="关闭"
            aria-label="关闭快捷键帮助"
            className="-mr-1 -mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-muted transition-colors hover:bg-surface-strong hover:text-ink focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong"
          >
            <X size={15} strokeWidth={1.7} aria-hidden="true" />
          </button>
        </header>

        <div className="min-h-0 flex-1 overflow-y-auto px-6">
          <div className="divide-y divide-line">
            {GROUPS.map((group) => (
              <section key={group.title} className="py-4 first:pt-3.5">
                <h3 className="text-[11px] font-medium tracking-[0.14em] text-faint">
                  {group.title}
                </h3>
                <ul className="mt-2.5 space-y-2">
                  {group.rows.map((row) => (
                    <li key={row.action} className="flex items-center justify-between gap-4">
                      <span className="shrink-0 text-[12.5px] text-ink">{row.action}</span>
                      {row.combos ? (
                        <Combos combos={row.combos} />
                      ) : (
                        <span className="text-[11.5px] text-muted">{row.text}</span>
                      )}
                    </li>
                  ))}
                </ul>
                {group.note ? (
                  <p className="mt-2.5 text-[11px] leading-relaxed text-faint">{group.note}</p>
                ) : null}
              </section>
            ))}
          </div>
        </div>

        <footer className="border-t border-line px-6 py-3">
          <p className="text-[11px] text-faint">按 Esc 或点击空白处关闭。</p>
        </footer>
      </div>
    </div>
  );
}
