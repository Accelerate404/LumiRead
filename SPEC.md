# Project Specification: LumiRead (轻量级双语 EPUB 精读器)

> 本文件是 LumiRead 项目的 agent.md（项目级规则与规格说明）。
> 所有参与本项目的 AI Agent 与开发者都必须遵守以下约束；后续每一步指示若与本文件冲突，以用户最新指示为准。

## 1. 核心定位与红线约束
- **产品形态**：极速、轻量、高颜值的跨平台桌面端 EPUB 双语精读器。
- **格式范围**：只支持 `.epub`（EPUB 2 / EPUB 3），不扩展 PDF/MOBI/AZW3，保持极致聚焦。
- **技术路线**：Tauri v2（Rust 后端 + React/TypeScript/Tailwind CSS 前端）。禁止引入 Electron。
- **翻译红线**：严禁接入任何大语言模型（LLM）API，不提供 OpenAI/Claude 等 API Key 配置。仅使用免费、无需付费账号的多语言翻译接口与免费词典接口，全部网络请求必须在 Rust 后端发起（绕过浏览器 CORS 限制）。
- **数据安全与离线优先**：所有书架记录、阅读进度、高亮、生词本、翻译缓存全部持久化在本地 SQLite（使用 `rusqlite` 开启 `bundled` 特性，零外部运行库依赖）。

## 2. 技术栈清单
- **Backend (Rust 2021)**:
  - `tauri` v2, `serde`, `serde_json`, `thiserror`, `tokio`
  - `zip` + `quick-xml`（纯 Rust 解析 EPUB，按需流式读取，不把整本书解压到磁盘）
  - `reqwest` (rustls-tls) + `sha2`（免费翻译网络层与缓存键哈希）
  - `rusqlite` (features = ["bundled"])
- **Frontend**:
  - React 18+ + TypeScript (strict) + Vite
  - Tailwind CSS + Lucide Icons + `@floating-ui/dom` (或 `@floating-ui/react`) + Zustand
  - 不使用重型组件库（如 AntD/MUI），保持原生杂志感与极小打包体积。

## 3. 视觉与交互美学原则（严禁廉价 AI 模板风）
- 整体风格为 **Editorial / 独立出版杂志风**：大量克制留白、精细的 1px 半透明边框、微妙投影，禁止高饱和渐变和杂乱装饰。
- 内置 4 套经过对比度校准的阅读主题（全部用 CSS Variables 驱动）：
  1. **Paper (纸白)**：背景 `#FAF9F5`，文字 `#1F2328`，次要 `#656D76`
  2. **Sepia (暖羊皮)**：背景 `#F4ECD8`，文字 `#3B3126`，次要 `#7A6A58`
  3. **Sage (灰绿护眼)**：背景 `#E9F0EA`，文字 `#223026`，次要 `#5B6E60`
  4. **Ink (暗夜墨水)**：背景 `#141619`，文字 `#D8DCE2`，次要 `#828A96`
- 沉浸式体验：自定义无边框顶部标题栏；阅读界面翻页或静止时工具栏自动淡出，鼠标移至顶部/底部边缘时平滑浮现。

## 4. 工程纪律
- 模块职责清晰分离：`src-tauri/src/{epub,translator,db,commands}` 与 `src/{components,hooks,stores,themes,types}`。
- Rust 错误统一通过自定义 `AppError`（实现 `Serialize`）返回给前端，禁止在业务代码中滥用 `.unwrap()`。
- 每个阶段完成后必须通过 `cargo check`、`cargo test` 与 `npm run build` 验证。
