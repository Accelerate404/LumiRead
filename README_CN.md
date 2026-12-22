<div align="center">

# LumiRead

**轻量级跨平台 EPUB 双语精读器。**

[![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-red.svg)](LICENSE)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2-24C8DB?logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![React 19](https://img.shields.io/badge/React-19-61DAFB?logo=react&logoColor=black)](https://react.dev/)
[![Rust](https://img.shields.io/badge/Rust-stable-000000?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20macOS%20%7C%20Linux-555)](#本地开发)
[![状态: 原型](https://img.shields.io/badge/状态-原型%20%C2%B7%20已完结-orange)](#项目状态与维护)
[![维护: 极少](https://img.shields.io/badge/维护-极少-lightgrey)](#项目状态与维护)
[![CI](https://github.com/Accelerate404/LumiRead/actions/workflows/ci.yml/badge.svg)](https://github.com/Accelerate404/LumiRead/actions/workflows/ci.yml)

[English](README.md) | [简体中文](README_CN.md)

</div>

<p align="center">
  <img src="docs/assets/demo.gif" alt="演示：划词秒出中文译文、切换主题与单双栏" width="90%" />
</p>
<p align="center">
  <img src="docs/assets/shelf.png" alt="书架" width="48%" />
  <img src="docs/assets/reader.png" alt="阅读器" width="48%" />
</p>
<p align="center">
  <img src="docs/assets/translate.png" alt="划词翻译" width="48%" />
  <img src="docs/assets/notebook.png" alt="精读笔记本" width="48%" />
</p>

---

LumiRead 是一款为「精读」而生的桌面 EPUB 阅读器：手边有词典、有荧光笔、有笔记本。
它把克制的杂志式阅读界面与即时的划词翻译、稳定的高亮批注、可导出到 Anki 的生词本
结合在一起。

技术路线为 **Tauri v2**：Rust 后端负责解析、翻译与存储，React 前端负责渲染。
不用 Electron、不捆绑浏览器内核、不需要账号——并且**从设计上严禁接入任何 LLM API**。
翻译只走免费公共接口；你读过的书、做过的批注，全部留在本地 SQLite 里。

**v0.1.0 是一个完整、自洽的原型。** 五个规划阶段（EPUB 引擎、阅读器、翻译层、
高亮与生词本、打磨与发布）全部完成。它作为一份「完成的参考实现」发布，而非持续
迭代的产品。

> **📌 项目状态。** 本仓库是一个**已达到预期范围的原型**：**不会有新的大功能**，
> 维护**极少**（仅偶发修复），**不再接受 Issue 与 Pull Request**。欢迎你 **fork 后
> 借助 AI 自行修改扩展**，按需改造；代码体量小、模块清晰、文档齐全
> （[SPEC.md](SPEC.md) 与下方实现说明），正为此而写。详见
> [项目状态与维护](#项目状态与维护)。

## 核心特性

- **只读 EPUB** —— EPUB 2 / EPUB 3 由纯 Rust（`zip` + `quick-xml`）按需流式解析，
  整本书不解压到磁盘；不扩展 PDF/MOBI，保持极致聚焦。
- **划词翻译** —— 拖选单词或整句即译。免费接口（**Bing 中国**优先，保障中国大陆
  直连；其后 Google、Bing/Edge、MyMemory、可选自托管 LibreTranslate）多源自动降级
  并给出明确提示；查词并行接入 Free Dictionary API，补充音标、发音、词性释义与例句。
- **30 种目标语言**，源语言自动识别（法/德/西/意等拉丁语族不再误判为英语）。
- **四色高亮 + 笔记** —— 锚定在*文本*而非像素上：跨字号、主题、单双栏、窗口尺寸
  变化依然精准贴合，重启后从数据库精确还原。
- **生词本** —— 收藏单词时自动抓取完整上下文原句；支持「遮住译文」轻复习，
  一键跳回书中精确章节。
- **一键导出** —— Markdown 精读笔记（按书/章分组）与 Anki 卡片 TSV/CSV
  （UTF-8 BOM、`#html:true`、按书名打标签）。
- **杂志式阅读体验** —— 4 套对比度校准主题（Paper 纸白 / Sepia 暖羊皮 /
  Sage 灰绿护眼 / Ink 暗夜墨水），衬线/无衬线/自定义字体，仿纸书分页或沉浸滚动，
  工具栏自动淡出，无边框窗口 + 自定义标题栏。
- **离线优先** —— 书籍、进度、高亮、生词、设置与翻译缓存全部存本地 SQLite；
  缓存命中零网络请求，阅读本身完全不需要联网。
- **轻量跨平台** —— 使用系统 WebView 而非捆绑 Chromium；提供 Windows、
  macOS（Universal）与 Linux（AppImage）原生安装包。

## 特性对比

| 维度 | LumiRead | 典型重型阅读器套件 |
| --- | --- | --- |
| 运行时 | Tauri v2，系统 WebView | 常见 Electron / 捆绑运行时 |
| 格式范围 | 仅 `.epub`（EPUB 2/3） | PDF、MOBI、AZW3…… |
| 阅读数据 | 本地 SQLite，离线优先 | 常依赖云账号 / 同步 |
| 翻译 | 免费公共接口，无账号、无 API Key | 常见付费 AI 功能 |
| LLM API | **设计上完全不用** | 常为产品核心 |
| 高亮与笔记 | 4 色 + 笔记，文本级稳定锚点 | 视产品而定 |
| 生词本 | 内置，带语境原句与复习 | 少见 |
| Anki 导出 | TSV/CSV + Markdown 笔记，一键 | 少见或付费 |
| 阅读主题 | 4 套对比度校准主题 | 视产品而定 |
| 平台 | Windows · macOS · Linux | 视产品而定 |

*右列描述的是重型全格式阅读器套件的普遍模式，不针对任何具体产品。*

## 截图

<p align="center">
  <img src="docs/assets/highlights.png" alt="四色高亮" width="48%" />
  <img src="docs/assets/highlight-card.png" alt="高亮卡片" width="48%" />
</p>
<p align="center">
  <img src="docs/assets/vocabulary.png" alt="生词本" width="48%" />
  <img src="docs/assets/settings.png" alt="排版设置" width="48%" />
</p>
<p align="center">
  <img src="docs/assets/dark-mode.png" alt="暗夜墨水主题" width="48%" />
  <img src="docs/assets/shortcuts.png" alt="快捷键帮助" width="48%" />
</p>

<sub>四色文本高亮 · 含笔记的高亮卡片 · 带语境的生词本 · 排版面板 ·
暗夜墨水主题 · 快捷键帮助（按 `?`）。演示书为公版《傲慢与偏见》节选。</sub>

## 系统架构

全部网络请求都在 Rust 后端发起；前端只与 Tauri Commands 和自定义 `epub://` 协议通信。

```mermaid
flowchart TB
    subgraph Frontend["前端 · React 19 + TypeScript + Tailwind v4"]
        Bookshelf["Bookshelf 书架<br/>导入 / 搜索 / 进度"]
        Reader["Reader 阅读器<br/>ChapterCanvas / 目录 / 排版"]
        Popover["TranslatePopover<br/>单词 / 整句面板"]
        Notebook["Vocabulary<br/>高亮笔记 / 生词本 / 导出"]
    end

    subgraph Bridge["Tauri v2 桥接层"]
        Commands["commands.rs<br/>invoke 命令"]
        Protocol["epub:// 自定义协议<br/>（Windows 为 http://epub.localhost）"]
    end

    subgraph Backend["Rust 后端"]
        Epub["epub/<br/>container / OPF / spine / 目录 / 路径防护"]
        Translator["translator/<br/>分流 / 降级 / 冷却 / 缓存"]
        Db["db/<br/>rusqlite（bundled SQLite）"]
        Export["export.rs<br/>Markdown / Anki 渲染（纯函数）"]
    end

    subgraph Net["免费公共接口 · 无 LLM、无 API Key"]
        Providers["Bing 中国 / Google / Bing / MyMemory / LibreTranslate"]
        Dictionary["Free Dictionary API"]
    end

    subgraph Disk["本地存储 · 离线优先"]
        SQLite[("lumiread.db<br/>books / progress / highlights / vocabulary / cache / settings")]
        Books[("导入的 .epub 副本")]
    end

    Bookshelf --> Commands
    Reader --> Commands
    Popover --> Commands
    Notebook --> Commands
    Reader -->|"章节 XHTML 与资源"| Protocol
    Commands --> Epub
    Commands --> Translator
    Commands --> Db
    Commands --> Export
    Protocol --> Epub
    Epub --> Books
    Translator -->|"HTTPS（reqwest + rustls）"| Providers
    Translator --> Dictionary
    Translator -->|"缓存读写"| Db
    Db --> SQLite
```

## 技术栈

| 层 | 选型 | 说明 |
| --- | --- | --- |
| 桌面外壳 | Tauri v2 | Rust 后端，系统 WebView |
| 界面 | React 19 + TypeScript 7（strict） | Vite 8 |
| 样式 | Tailwind CSS v4 | CSS Variables 主题，Lucide 图标 |
| 状态 | Zustand 5 | `persist` 中间件持久化设置 |
| 悬浮定位 | `@floating-ui/dom` | VirtualElement 锚定，flip/shift/size |
| EPUB 引擎 | `zip` + `quick-xml` | 纯 Rust，按需流式读取 |
| 网络 | `reqwest`（rustls-tls） | 全部网络 I/O 在 Rust |
| 存储 | `rusqlite`（bundled SQLite） | 零外部运行库依赖 |
| 缓存键 | `sha2` | 文本 + 语言 + 请求桶的 SHA-256 |

## 下载

**v0.1.0** 预编译安装包见
[Releases 页](https://github.com/Accelerate404/LumiRead/releases/tag/v0.1.0)：

| 平台 | 资产 |
| --- | --- |
| Windows | `LumiRead_0.1.0_x64-setup.exe`（NSIS）或 `…_x64_en-US.msi` |
| macOS | `LumiRead_0.1.0_universal.dmg`（Apple Silicon + Intel） |
| Linux | `LumiRead_0.1.0_amd64.AppImage` |

安装包未签名，Windows SmartScreen / macOS Gatekeeper 首次运行可能提示。
也可[从源码构建](#构建与运行)。

## 本地开发

### 前置要求

- **Node.js 24+**（已验证 24.14）
- **Rust stable**（[rustup](https://rustup.rs/) 安装；开发基于 1.100）
- **Tauri v2 系统依赖** —— 按官方[前置条件指南](https://v2.tauri.app/start/prerequisites/)：
  - **Windows**：MSVC Build Tools + Windows SDK；WebView2 Runtime（Win10/11 通常自带）。
  - **macOS**：Xcode Command Line Tools。
  - **Linux**：WebKitGTK 4.1 等 —— 完整 `apt` 清单见
    [`.github/workflows/ci.yml`](.github/workflows/ci.yml)。

### 构建与运行

```bash
git clone https://github.com/Accelerate404/LumiRead.git
cd LumiRead
npm install

npm run tauri dev     # 开发运行桌面应用
npm run tauri build   # 生产打包（src-tauri/target/release/bundle）
```

| 命令 | 用途 |
| --- | --- |
| `npm run dev` | 仅 Vite 前端（浏览器中 Tauri API 不可用） |
| `npm run build` | `tsc --noEmit` + `vite build` |
| `npm run tauri dev` | 完整桌面应用，热重载 |
| `npm run tauri build` | 当前平台原生安装包 |
| `cd src-tauri && cargo test` | Rust 单元测试（200+ 项） |
| `cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings` | Rust lint，与 CI 一致 |

### Windows 受限沙箱工作区说明

`npm run tauri …` 统一走 [`scripts/tauri-run.mjs`](scripts/tauri-run.mjs)：
Windows 下默认把 Cargo 产物目录放到 `%LOCALAPPDATA%\LumiRead\cargo-target`
（可用 `CARGO_TARGET_DIR` 覆盖）。原因：若工作区目录带「低完整性」标签
（受限沙箱工作区），在其中构建的 exe 会继承该标签、以低权限运行，WebView2
无法创建（`Access Denied` / `0x8000FFFF` / `0x800700AA`）；把产物放到普通目录
即可正常运行。Linux / macOS 仍使用默认的 `src-tauri/target`。

另外，`Cargo.toml` 在 dev/test profile 中关闭了*依赖包*的调试信息：这是
Windows 下 MSVC `D8050` 的规避项——cc-rs 编译 `ring`、`libsqlite3-sys` 等含 C
代码的依赖时，正斜杠路径叠加 `/Z7` `/Brepro` 会触发该错误。LumiRead 自身代码
的调试符号不受影响。

## 翻译与隐私

- **无 LLM API、无 API Key、无账号。** 翻译仅使用免费公共接口：**Bing 中国**
  （默认首选，中国大陆可直连）、Google、Bing/Edge、MyMemory，以及可在设置面板自行填写的
  [LibreTranslate](https://libretranslate.com/) 实例；查词使用
  [Free Dictionary API](https://dictionaryapi.dev/)。
- **全部网络请求由 Rust 后端发起**（`reqwest` + rustls），同时绕过浏览器 CORS
  限制；前端 WebView 从不直接访问翻译服务。
- **会离开本机的数据：** 只有你主动划选送译的文本（以及任何 HTTP 请求都携带的
  常规元数据）。无遥测、无统计、不上传书籍。
- **其余一切留在本地：** 导入的 EPUB 副本、阅读进度、高亮、生词、设置与翻译
  缓存，全部存于操作系统应用数据目录下的 SQLite（标识符 `com.lumiread.desktop`）。
- **离线优先：** 缓存命中即时返回、零网络；完整阅读体验离线可用。
- **优雅降级：** 5 秒超时、失败源 45 秒冷却、自动降级并附明确提示
  （如「Google、Bing 暂不可用，已切换至 Bing 中国 / MyMemory」）；查词在翻译全挂时仍有
  词典兜底。

## 快捷键

输入框聚焦时快捷键不触发。

| 按键 | 作用 |
| --- | --- |
| `→` / `Space` / `PageDown` / `↓` | 下一页 |
| `←` / `Shift+Space` / `PageUp` / `↑` | 上一页 |
| `Home` / `End` | 跳到本章开头 / 结尾 |
| `T` | 显示 / 隐藏工具栏 |
| `?` | 快捷键帮助 |
| `Esc` | 关闭悬浮窗 / 面板 |
| 拖选文本 | 划词翻译 |
| 滚轮 | 翻页 |
| 点击左 / 右边缘（18%） | 翻页 |
| `Shift` + 方向键 | 扩展选区（浏览器原生） |

## 项目结构

```
LumiRead/
├── SPEC.md                     # 项目规格与红线约束
├── src/                        # React 前端
│   ├── components/
│   │   ├── Bookshelf/          # 导入 / 搜索 / 排序 / 封面 / 进度
│   │   ├── Reader/             # ChapterCanvas / 工具栏 / 目录 / 排版 / 进度条
│   │   ├── TranslatePopover/   # 单词/整句面板、高亮操作条
│   │   ├── HighlightCard/      # 高亮卡片：改色 / 笔记 / 删除
│   │   ├── Vocabulary/         # 笔记本 / 复习模式 / 导出菜单
│   │   └── TitleBar.tsx / ThemeSwitcher.tsx
│   ├── hooks/                  # useTheme / useAutoHideToolbar
│   ├── stores/                 # zustand：settings / library / reader
│   ├── themes/                 # 4 套主题元数据（CSS Variables）
│   ├── types/                  # 与 Rust serde 输出对应的类型
│   └── utils/                  # epubUrl / epubChapter / readerCss / highlightAnchor
├── src-tauri/                  # Rust 后端
│   ├── src/
│   │   ├── epub/               # container / OPF / spine / 目录 / 路径防护 / 协议
│   │   ├── translator/         # 翻译源 / 词典 / 编排 / 缓存键
│   │   ├── db/                 # SQLite 表结构与数据访问
│   │   ├── commands/           # Tauri invoke 命令
│   │   ├── export.rs           # Markdown / Anki 渲染（纯函数）
│   │   ├── error.rs            # AppError（实现 Serialize）
│   │   └── lib.rs              # 启动 / 状态 / 命令注册
│   ├── capabilities/           # 窗口权限
│   └── tauri.conf.json
└── scripts/tauri-run.mjs       # Tauri CLI 包装（Windows 产物目录迁移）
```

## 局限

作为聚焦的原型，LumiRead 刻意**不做**以下事情：

- **仅 EPUB** —— 不支持 PDF / MOBI / AZW3，也不支持带 DRM 的书。
- **无云同步 / 账号** —— 数据只在本机；如需换机，请自行迁移 SQLite 文件。
- **译文质量依赖免费公共接口** —— 无付费/LLM 引擎；部分语言对会回退到中转语言。
  可自行部署 LibreTranslate 获得更可控的质量。
- **无段落级双语对照** —— 翻译按划选（气泡）给出，而非整页平行对照。
- **无插件 / 四套内置主题之外的换肤。**

## 项目状态与维护

- **状态：** 完整原型（v0.1.0）。五个规划阶段全部完成，范围已冻结。
- **维护：** 极少——仅偶发缺陷修复，**不做新的大功能**。
- **贡献：** **不再接受 Issue 与 Pull Request。** 仓库作为参考实现分享；
  欢迎 **fork 后自行改造**（可借助 AI），MITNC-1.0 许可证允许复用（Anthropic, PBC
  及其关联方除外，详见 [LICENSE](LICENSE)）。
- **构建健康：** 每次 push 跑 CI（类型检查、构建、`cargo fmt`/`clippy`/`test`）；
  `v*` Tag 触发三平台 Release 构建。

已完成的阶段：

- [x] **阶段一** —— 工程脚手架、纯 Rust EPUB 2/3 解析引擎、SQLite 数据层、`epub://` 协议
- [x] **阶段二** —— 极简书架 + 沉浸式阅读器（分页/滚动、排版、目录、进度）
- [x] **阶段三** —— 多语言免费划词翻译层 + 划词悬浮气泡
- [x] **阶段四** —— 四色高亮批注、生词本复习、Markdown/Anki 导出
- [x] **阶段五** —— UI 精修、沉浸式阅读 Chrome、Release 体积优化、CI/CD 与中英双语文档

## 许可证

[MITNC-1.0](LICENSE)（MIT + NO CLAUDE License）© 2026 LumiRead contributors

---

## 附录：实现说明（开发日志精要）

> 本附录沉淀阶段一~四的关键实现细节，供贡献者快速理解代码；原始开发日志已并入此处。

### A. EPUB 自定义协议

- URL 形如 `<bookId>/<zip 内路径>`：
  - Windows（WebView2）：`http://epub.localhost/<bookId>/OEBPS/text/ch1.xhtml`
  - macOS / Linux：`epub://localhost/<bookId>/OEBPS/text/ch1.xhtml`
- 生成入口：Rust `epub::protocol::asset_url`（`get_book_spine` 返回的 `url` 字段）
  与前端 `src/utils/epubUrl.ts` 的 `epubAssetUrl`，两者规则一致。
- 路径保留 `/` 分层、仅逐段编码，章节内相对 CSS/图片/字体链接可直接解析；
  服务端解码后做路径穿越校验（拒绝 `..`、`%2e%2e`、盘符、控制字符等），
  并按扩展名返回 MIME Type。
- 响应带 `Access-Control-Allow-Origin: *`，前端可用 `fetch()` 读取章节 XHTML。
- 解析链路：`META-INF/container.xml` → OPF → 元数据 / 封面 / 线性 spine /
  目录（EPUB3 `nav.xhtml` + EPUB2 `toc.ncx`），全部为纯 Rust 单元测试覆盖。

### B. 阅读器渲染

- **章节加载**：`fetch(spine.url)` 经 `epub://` 取回 XHTML →
  `prepareChapterHtml`（`src/utils/epubChapter.ts`）净化（移除脚本/表单/事件属性，
  资源地址重写为 `epub://` 绝对 URL，内部链接转 `data-lr-href`，注入 `<base>`）
  → 写入受控 `<iframe sandbox="allow-same-origin" srcdoc>`，与宿主 UI 样式完全
  隔离且无法执行脚本。
- **主题与排版注入**：`buildReaderStyle`（`src/utils/readerCss.ts`）从宿主 `<html>`
  读取当前主题 CSS 变量，连同字体（衬线/无衬线/自定义字体名）、字号 14–28px、
  行高 1.4–2.2、页边距、段间距注入 iframe；关键规则带 `!important`，强制覆盖
  书籍自带的深色背景/绝对字号（暗夜主题下不会黑底黑字）。
- **分页模式**：`#lr-clip` 裁剪层 + `#lr-pages` 多栏容器（`column-width` /
  `column-gap` / `column-fill: auto`），按 `translateX(-page * step)` 翻页；
  内容区 ≥ 860px 自动双栏，也可手动单/双栏；单栏限宽居中。
- **滚动模式**：单栏居中纵向滚动；到顶/到底继续滚动或翻页时跨章。
- **进度**：位置变化 650ms 防抖写入 `reading_progress`（`scroll_ratio` 为章内
  位置比例，`cfi_or_offset` 记录 mode/page/pages）；切章前、返回书架、窗口关闭
  （`onCloseRequested` 先落库再 `destroy`）都会立即落库；重开同一本书按
  章节 + 比例恢复；书架卡片进度条来自 `list_progress`。
- **偏好持久化**：主题、字号、行高、页边距、段间距、字体、阅读模式、分栏、
  自动隐藏工具栏等经 zustand `persist` 存 `localStorage`（`lumiread.settings`）。

### C. 翻译层（严禁 LLM API）

- **架构**（`src-tauri/src/translator/`）：`TranslateProvider` / `DictionaryLookup`
  两个 `async_trait` 接口；`Translator` 编排「查词 / 查句」分流与多源降级。
  - **查词分流**：选区去空白后为 1–2 个英文词（允许连字符/撇号，剥离首尾标点，
    如 `Hello!`、`“serendipity”`）时，并行请求 Free Dictionary API 与翻译链路，
    合并为同一 `TranslateResult` 并置 `wordMode = true`（词典 404/超时、仅翻译
    成功也保持单词模式）；翻译源全挂但词典命中时返回词典兜底
    （`provider = "dictionary"`）与友好提示。
  - **翻译源**：
    - Bing 中国：`www.bing.com/translator` 页面提取 `IG`/`IID`/abuse 参数，
      `ttranslatev3` 表单 `token=<字符串>&key=<数字>`（非 `ts`）；令牌内存缓存 50 分钟，
      205/401/403 刷新重试；单次上限 1000 UTF-16 码元，超长按空白/标点无损分块拼接；
      默认/auto/备用链首位，中国大陆开箱即用；
    - Google：`translate.googleapis.com/translate_a/single`，多段拼接；
    - Bing/Edge：`edge.microsoft.com/translate/auth` 临时令牌内存缓存 8 分钟 +
      `api-edge.cognitive.microsofttranslator.com`，401/403 刷新重试一次；
    - MyMemory：脚本启发式 + 拉丁语族词表/变音符号识别源语言，避免把法/德/西/意
      等误判为英语（`langpair=auto` 不受支持）；
    - LibreTranslate：设置面板「备用翻译源」填写实例地址（设置键
      `libre_translate_url`），URL 规范化去 query/fragment；配置后「备用」引擎
      优先使用。
  - **健壮性**：统一浏览器 UA 与 5 秒超时；HTTP 429/超时/非 JSON（如 Google 的
    Sorry 页）转为友好错误；失败源冷却 45 秒（`auto`/`fallback` 桶跳过冷却源，
    显式指定某源时仍重试；整链全冷却视为用户重试，清冷却后再试）；降级经
    `notice` 提示；全部失败分别列出已尝试 / 冷却跳过的源。词典 `audioUrl` 仅接受
    http(s)，`//` 补全为 `https:`，非法 scheme 忽略。
  - **缓存**：`SHA256(normalized_text + "|" + target_lang + "|" + provider_bucket)`
    查 SQLite `translation_cache`，命中直接反序列化返回（`cached = true`，0 网络，
    不带旧 `notice`）；未命中写入完整 `result_json`（`provider` 列记录请求桶，
    `result.provider` 记录实际源；写入前清空 `notice`）。**词典兜底或空译文不写
    缓存**，避免瞬时故障被永久缓存；缓存读写失败仅记日志、不阻断翻译。
    `translate_with_cache` 为纯函数式入口，便于 mock provider + 内存 SQLite 单测
    （含 golden SHA256 向量）。
  - **命令**：`translate_text(text, target_lang, preferred_provider)`、
    `get_supported_languages()`（30 种语言，默认目标语 `zh-CN`）。

### D. 前端划词管线

- `ChapterCanvas` 在 iframe 文档上监听 `mouseup` 与 `selectionchange`，150ms
  防抖后读取选区：过滤空白；按 Unicode 码点截断 1500 字并带 `truncated` 提示；
  `rect` 取最后一行可见行、`bounds` 取所有可见行矩形并集，换算为宿主客户区坐标；
  去重后经 `onSelection` 上抛；Shift+方向键不被翻页拦截；relayout 后重读选区
  刷新锚点。
- 悬浮窗用 `@floating-ui/dom` 的 `VirtualElement`（以 `bounds` 并集为参考）定位：
  `offset(10)` + `flip` + `shift(8)` + `size(8)` + `autoUpdate`；靠边自动翻转/平移，
  **多行选区翻到上方时位于整个选区之上、不遮挡任何选中行**。毛玻璃、1px 边框、
  入场动画（`prefers-reduced-motion` 关闭）。
- **单词模式**：原词、音标、朗读（优先词典 `audioUrl`，缺失/非法/播放失败回退
  `speechSynthesis` TTS）、译文词、按词性分组的释义与例句；无词典字段时仍渲染
  原词 + 译文 + TTS。**整句模式**：衬线译文、原文摘录、源语言→目标语言下拉、
  引擎一键切换、复制译文（Clipboard API 失败回退 `execCommand`）。共同：骨架屏、
  错误重试、降级 `notice`、`via {source}` 与「已缓存」徽标、截断提示、
  `X`/点击空白/`Esc` 关闭。
- 翻译偏好（`translateTargetLang` 默认 `zh-CN`、`translateProvider` 默认
  `google`）随 `lumiread.settings` 持久化；`resetTypography` 不重置翻译偏好。

### E. 高亮锚点与笔记导出

- **稳定文本锚点**（`src/utils/highlightAnchor.ts`）：关键不变性——用 `<mark>`
  包裹文本节点**不改变** `#lr-pages.textContent`，因此绝对字符偏移锚点跨字号/
  窗口/单双栏/主题/已有高亮都稳定。`HighlightAnchor` 三层冗余：
  1. 结构路径（相对 `#lr-pages`、**忽略 mark** 的逻辑子索引）+ 文本节点内偏移；
  2. 绝对字符偏移（相对 `textContent`）；
  3. 选中文本 + 前后各 20 字符上下文指纹（兜底搜索）。
  还原按「结构路径 → 字符偏移 → 指纹」逐层尝试，每层用选中文本（忽略空白差异）
  校验。`applyHighlight` 逐文本节点裁剪包裹（支持跨元素/跨行选区）；
  `applyAllHighlights` 先解开所有 mark 再按锚点重渲染；`extractContextSentence`
  按句末标点提取完整原句供收藏生词。
- **渲染时机**：relayout 只改 CSS 不重建 DOM，mark 自然存活；章节重载后
  `handleLoad` 调 `applyAllHighlights` 从 DB 还原。点击 mark 经 `findHighlightMark`
  （**鸭子类型判断，兼容 iframe 跨 realm 元素**——`instanceof Element` 跨 realm
  恒 false，此为 E2E 中发现并修复的问题）弹高亮卡片。
- **存储**：SQLite `highlights`（`anchor_json` / `color` / `note` / `translation`）
  与 `vocabulary`（`phonetic` / `context_sentence` / 语言对）；删书级联清高亮、
  生词 `book_id` 置 NULL。高亮四色：淡黄 / 薄荷绿 / 浅雾蓝 / 樱花粉。
- **导出**（`src-tauri/src/export.rs`，全纯函数）：Markdown 按书→章分组（章节
  标题取 EPUB spine，失败回退「第 N 章」），Blockquote 原文 + 译文 + 笔记 +
  生词表；Anki TSV/CSV 带 UTF-8 BOM 与 `#separator`/`#html:true`/`#columns` 头，
  生词卡（词 + 加粗语境 / 音标 + 译文）与高亮卡（原文 / 译文 + 笔记），标签
  `LumiRead::<书名净化>`。文件写入由命令层经原生保存对话框
  （`dialog:allow-save`）取得路径后 `std::fs::write`。

### F. 阶段验收记录

- **阶段一**：Tauri v2 + React + TS(strict) + Vite + Tailwind v4 脚手架；无边框
  窗口与自定义标题栏；4 主题；SQLite 六表（`books` / `reading_progress` /
  `highlights` / `vocabulary` / `translation_cache` / `settings`）自动建库；
  纯 Rust EPUB 解析与路径穿越防护；`epub://` 协议；基础命令与单元测试。
- **阶段二**：书架（对话框/原生拖放导入、实时搜索、排序、封面书脊折痕、进度条、
  删除确认）；阅读器渲染核心（受控 iframe、排版注入、分页/滚动、键盘/滚轮/
  边缘翻页、跨章衔接）；目录抽屉、排版面板、进度防抖落库与重启恢复。
- **阶段三**：翻译层四源 + 词典增强 + 分流降级冷却缓存；划词悬浮窗全量交互；
  `cargo test` 154 项通过；真实应用 E2E（英文单词/长句、日文长句、引擎切换、
  靠底翻转不遮挡、缓存命中落库）；独立 QA 后加固 4 项 Major + 多项 Minor
  （词典兜底不入缓存、拉丁语族识别、`wordMode` 显式标记、多行选区并集定位、
  首尾标点、audioUrl 白名单、LibreTranslate 入口、全冷却重试、缓存容错）。
- **阶段四**：锚点引擎 + 四色高亮操作条 + 高亮卡片 + 笔记本/生词本视图
  （筛选/搜索/遮住译文自测/跳回原文）+ CRUD 命令 + Markdown/Anki 导出；
  `cargo test` 增至 **202 项**通过；E2E 验收：字号 18→26px + 切换暗夜主题后
  高亮仍精准贴合、完整重启后高亮从 DB 精准还原、导出 `.md` 与带 BOM 的 `.csv`
  均验证通过；修复跨 realm `instanceof` 与导出缺 `dialog:allow-save` 权限两问题。
- **后续**：段落级双语对照（未开始）。
