#!/usr/bin/env node
/**
 * `npm run tauri <args>` 的统一入口（等价于直接调用 Tauri CLI）。
 *
 * Windows 上把 Cargo 产物目录放到 `%LOCALAPPDATA%\LumiRead\cargo-target`：
 * 若工作区目录带有“低完整性”标签（如受限沙箱工作区），放在工作区内的 exe 会继承该标签、
 * 以低权限运行，WebView2 将无法创建（Access Denied / E_UNEXPECTED / ERROR_BUSY）。
 * 可用 `CARGO_TARGET_DIR` 环境变量覆盖此目录。
 */
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";
import { dirname, join, resolve } from "node:path";
import os from "node:os";

const projectRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const tauriCli = join(projectRoot, "node_modules", "@tauri-apps", "cli", "tauri.js");

const env = { ...process.env };
if (process.platform === "win32" && !env.CARGO_TARGET_DIR) {
  const localAppData = env.LOCALAPPDATA || join(os.homedir(), "AppData", "Local");
  env.CARGO_TARGET_DIR = join(localAppData, "LumiRead", "cargo-target");
}

const child = spawn(process.execPath, [tauriCli, ...process.argv.slice(2)], {
  cwd: projectRoot,
  env,
  stdio: "inherit",
});

child.on("error", (err) => {
  console.error(`[tauri-run] 无法启动 Tauri CLI：${err.message}`);
  process.exit(1);
});

child.on("exit", (code, signal) => {
  if (signal) {
    process.kill(process.pid, signal);
  } else {
    process.exit(code ?? 1);
  }
});
