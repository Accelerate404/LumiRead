import { useCallback, useEffect, useRef, useState } from "react";

/** 鼠标进入距窗口顶部 / 底部该像素范围内时，沉浸 chrome 浮现。 */
const EDGE_PX = 68;

export interface ImmersiveChrome {
  /** 自动淡出逻辑给出的可见性（面板 / 气泡打开时的常驻由调用方另行 OR 计算）。 */
  visible: boolean;
  /** 任意鼠标移动（窗口坐标 clientY）；靠近顶部或底部边缘时浮现，并重置 idle 计时。 */
  poke: (clientY: number) => void;
  /** 立即淡出（翻页时调用）。 */
  hide: () => void;
  /** 立即浮现并重置 idle 计时。 */
  show: () => void;
  /** T 键切换显隐：浮现时重置 idle 计时，隐藏时清除计时。 */
  toggle: () => void;
}

/**
 * 阅读界面沉浸 chrome（顶部工具栏 + 底部进度条）的统一淡入淡出：
 * - 鼠标靠近窗口顶部或底部边缘时浮现；
 * - 静止 `idleMs` 毫秒后平滑淡出；翻页时由调用方调用 `hide()` 立即淡出；
 * - `toggle()` 供 T 键切换显隐（并重置 idle 计时）；
 * - iframe 内的鼠标移动不会冒泡到宿主窗口，需由阅读器把坐标换算后调用 `poke()`；
 * - `enabled === false`（设置里关闭自动淡出）时 chrome 常驻可见。
 */
export function useImmersiveChrome(enabled = true, idleMs = 2600): ImmersiveChrome {
  const [visible, setVisible] = useState(true);
  const timerRef = useRef<number | null>(null);
  const enabledRef = useRef(enabled);
  enabledRef.current = enabled;
  const visibleRef = useRef(visible);
  visibleRef.current = visible;

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const scheduleHide = useCallback(() => {
    clearTimer();
    if (enabledRef.current) {
      timerRef.current = window.setTimeout(() => setVisible(false), idleMs);
    }
  }, [clearTimer, idleMs]);

  const show = useCallback(() => {
    setVisible(true);
    scheduleHide();
  }, [scheduleHide]);

  const hide = useCallback(() => {
    clearTimer();
    setVisible(false);
  }, [clearTimer]);

  const poke = useCallback(
    (clientY: number) => {
      if (!enabledRef.current) {
        setVisible(true);
        return;
      }
      if (clientY <= EDGE_PX || clientY >= window.innerHeight - EDGE_PX) {
        setVisible(true);
      }
      scheduleHide();
    },
    [scheduleHide],
  );

  const toggle = useCallback(() => {
    if (!enabledRef.current) {
      setVisible(true);
      return;
    }
    if (visibleRef.current) {
      hide();
    } else {
      show();
    }
  }, [hide, show]);

  useEffect(() => {
    if (!enabled) {
      clearTimer();
      setVisible(true);
      return;
    }
    const onMove = (event: MouseEvent) => poke(event.clientY);
    window.addEventListener("mousemove", onMove, { passive: true });
    scheduleHide();
    return () => {
      window.removeEventListener("mousemove", onMove);
      clearTimer();
    };
  }, [enabled, poke, scheduleHide, clearTimer]);

  return { visible, poke, hide, show, toggle };
}

/** 旧导出兼容：沉浸 chrome 的前身（仅顶部工具栏自动淡出）。 */
export const useAutoHideToolbar = useImmersiveChrome;
