import { useEffect, useState, type ReactNode } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Minus, Square, X } from "lucide-react";

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

type Platform = "macos" | "windows" | "linux";

/**
 * 平台判断：Tauri v2 已把 os 模块从 @tauri-apps/api 移除（迁往 @tauri-apps/plugin-os，
 * 本项目未安装且禁止新增依赖），故改用 WebView 的 userAgentData / UA 判断；
 * 异步执行，任何失败回退 windows（controls 在右侧）。
 */
async function detectPlatform(): Promise<Platform> {
  try {
    const uaData = (
      navigator as Navigator & { userAgentData?: { platform?: string } }
    ).userAgentData;
    const reported = uaData?.platform?.toLowerCase() ?? "";
    if (reported.includes("mac")) {
      return "macos";
    }
    if (reported.includes("linux")) {
      return "linux";
    }
    if (reported) {
      return "windows";
    }
    const ua = navigator.userAgent;
    if (/Macintosh|Mac OS X/i.test(ua)) {
      return "macos";
    }
    if (/Linux|X11/i.test(ua) && !/Android/i.test(ua)) {
      return "linux";
    }
    return "windows";
  } catch {
    return "windows";
  }
}

const CONTROL_BASE =
  "flex h-7 w-9 items-center justify-center rounded-md text-muted transition-colors duration-150 focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong";
const CONTROL_BUTTON = `${CONTROL_BASE} hover:bg-surface-strong hover:text-ink`;
/** 关闭按钮 hover：低饱和警示红（跨主题一致，不与主题 accent 混用）。 */
const CLOSE_BUTTON = `${CONTROL_BASE} hover:bg-[#c0564f] hover:text-[#faf7f2]`;

/** 最大化 / 还原图标平滑切换：两枚图标叠放，透明度 + 缩放交叉淡入淡出。 */
function MaximizeIcon({ maximized }: { maximized: boolean }) {
  return (
    <span className="relative flex h-[14px] w-[14px] items-center justify-center" aria-hidden="true">
      <Square
        size={12}
        strokeWidth={1.6}
        className={`absolute transition-all duration-150 ${
          maximized ? "scale-50 opacity-0" : "scale-100 opacity-100"
        }`}
      />
      <Copy
        size={13}
        strokeWidth={1.6}
        className={`absolute transition-all duration-150 ${
          maximized ? "scale-100 opacity-100" : "scale-50 opacity-0"
        }`}
      />
    </span>
  );
}

/** macOS 交通灯：低饱和圆点，hover 微放大并显现图标（克制、不刺眼）。 */
function TrafficLight({
  label,
  dotClass,
  iconClass,
  onClick,
  children,
}: {
  label: string;
  dotClass: string;
  iconClass: string;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={onClick}
      className="group flex h-6 w-6 items-center justify-center rounded-full focus-visible:outline-none focus-visible:ring-1 focus-visible:ring-line-strong focus-visible:ring-offset-1 focus-visible:ring-offset-bg"
    >
      <span
        className={`flex h-3 w-3 items-center justify-center rounded-full opacity-75 transition-all duration-150 group-hover:scale-110 group-hover:opacity-100 ${dotClass}`}
      >
        <span
          className={`flex items-center justify-center opacity-0 transition-opacity duration-150 group-hover:opacity-100 ${iconClass}`}
        >
          {children}
        </span>
      </span>
    </button>
  );
}

/**
 * 自定义无边框标题栏（平台感知）：
 * - macOS：交通灯在左（关闭 / 最小化 / 最大化），品牌字标居中；
 * - Windows / Linux：品牌字标在左，窗口控制在右。
 * 按钮区不拖拽；其余区域 data-tauri-drag-region 可拖拽，双击最大化。
 */
export function TitleBar() {
  const [maximized, setMaximized] = useState(false);
  const [platform, setPlatform] = useState<Platform>("windows");
  const inTauri = isTauriRuntime();
  const win = inTauri ? getCurrentWindow() : null;
  const isMac = platform === "macos";

  useEffect(() => {
    let cancelled = false;
    void detectPlatform().then((value) => {
      if (!cancelled) {
        setPlatform(value);
      }
    });
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    if (!win) {
      return;
    }
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        const isMax = await win.isMaximized();
        if (!disposed) {
          setMaximized(isMax);
        }
        unlisten = await win.onResized(() => {
          void win.isMaximized().then((value) => {
            if (!disposed) {
              setMaximized(value);
            }
          });
        });
      } catch {
        // 纯浏览器预览或权限受限时忽略窗口事件。
      }
    })();
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [win]);

  const run = (action: () => Promise<void>) => {
    void action().catch(() => {
      // 窗口控制失败不影响界面其它功能。
    });
  };

  const handleDoubleClick = () => {
    if (win) {
      run(() => win.toggleMaximize());
    }
  };

  const minimize = () => {
    if (win) run(() => win.minimize());
  };
  const toggleMaximize = () => {
    if (win) run(() => win.toggleMaximize());
  };
  const close = () => {
    if (win) run(() => win.close());
  };

  /** 品牌字标：pointer-events-none 让拖拽落到下层 drag region 上。 */
  const brand = (
    <span className="pointer-events-none flex min-w-0 items-center gap-2.5">
      <span className="whitespace-nowrap font-serif text-[15px] font-semibold tracking-wide text-ink">
        LumiRead
      </span>
      <span className="h-1 w-1 shrink-0 rounded-full bg-accent" />
      <span className="ml-1 hidden truncate font-serif text-[11px] italic tracking-wide text-faint sm:inline">
        A quiet place to read slowly.
      </span>
    </span>
  );

  return (
    <header className="relative z-20 flex h-10 shrink-0 select-none items-center border-b border-line bg-bg">
      {isMac ? (
        <>
          {/* 交通灯顺序：关闭 / 最小化 / 最大化 */}
          <div className="flex shrink-0 items-center gap-1 pl-3">
            <TrafficLight
              label="关闭"
              dotClass="bg-[#c0564f]"
              iconClass="text-[#faf7f2]"
              onClick={close}
            >
              <X size={8} strokeWidth={3} />
            </TrafficLight>
            <TrafficLight
              label="最小化"
              dotClass="bg-[#d1a53f]"
              iconClass="text-[rgba(20,22,25,0.6)]"
              onClick={minimize}
            >
              <Minus size={8} strokeWidth={3} />
            </TrafficLight>
            <TrafficLight
              label={maximized ? "还原" : "最大化"}
              dotClass="bg-[#6f9c5a]"
              iconClass="text-[rgba(20,22,25,0.6)]"
              onClick={toggleMaximize}
            >
              {maximized ? <Copy size={7} strokeWidth={3} /> : <Square size={7} strokeWidth={3} />}
            </TrafficLight>
          </div>
          <div
            data-tauri-drag-region
            className="flex h-full min-w-0 flex-1 items-center justify-center overflow-hidden"
            onDoubleClick={handleDoubleClick}
          >
            {brand}
          </div>
          {/* 与左侧灯区等宽的拖拽配重，保证字标真正居中 */}
          <div
            data-tauri-drag-region
            className="h-full w-[92px] shrink-0"
            onDoubleClick={handleDoubleClick}
          />
        </>
      ) : (
        <>
          <div
            data-tauri-drag-region
            className="flex h-full min-w-0 flex-1 items-center overflow-hidden pl-4"
            onDoubleClick={handleDoubleClick}
          >
            {brand}
          </div>
          <div className="flex shrink-0 items-center gap-0.5 pr-2.5">
            <button
              type="button"
              aria-label="最小化"
              title="最小化"
              className={CONTROL_BUTTON}
              onClick={minimize}
            >
              <Minus size={14} strokeWidth={1.6} />
            </button>
            <button
              type="button"
              aria-label={maximized ? "还原" : "最大化"}
              title={maximized ? "还原" : "最大化"}
              className={CONTROL_BUTTON}
              onClick={toggleMaximize}
            >
              <MaximizeIcon maximized={maximized} />
            </button>
            <button
              type="button"
              aria-label="关闭"
              title="关闭"
              className={CLOSE_BUTTON}
              onClick={close}
            >
              <X size={15} strokeWidth={1.6} />
            </button>
          </div>
        </>
      )}
    </header>
  );
}
