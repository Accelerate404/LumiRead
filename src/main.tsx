import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import App from "./App";
import "./index.css";
import { applyTheme } from "./themes/themes";
import { useSettingsStore } from "./stores/settingsStore";

// 在首帧渲染前同步主题，避免闪屏。
applyTheme(useSettingsStore.getState().theme);

const container = document.getElementById("root");
if (!container) {
  throw new Error("找不到 #root 挂载节点");
}

createRoot(container).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
