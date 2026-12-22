<div align="center">

# LumiRead

**A lightweight, cross-platform bilingual EPUB reader for deep reading.**

[![License: MITNC-1.0](https://img.shields.io/badge/License-MITNC--1.0-red.svg)](LICENSE)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2-24C8DB?logo=tauri&logoColor=white)](https://v2.tauri.app/)
[![React 19](https://img.shields.io/badge/React-19-61DAFB?logo=react&logoColor=black)](https://react.dev/)
[![Rust](https://img.shields.io/badge/Rust-stable-000000?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20macOS%20%7C%20Linux-555)](#getting-started)
[![Status: prototype](https://img.shields.io/badge/status-prototype%20%C2%B7%20complete-orange)](#project-status--maintenance)
[![Maintenance: minimal](https://img.shields.io/badge/maintenance-minimal-lightgrey)](#project-status--maintenance)
[![CI](https://github.com/Accelerate404/LumiRead/actions/workflows/ci.yml/badge.svg)](https://github.com/Accelerate404/LumiRead/actions/workflows/ci.yml)

[English](README.md) | [简体中文](README_CN.md)

</div>

<p align="center">
  <img src="docs/assets/demo.gif" alt="Demo: select-to-translate with instant Chinese, theme and column switching" width="90%" />
</p>
<p align="center">
  <img src="docs/assets/shelf.png" alt="Bookshelf" width="48%" />
  <img src="docs/assets/reader.png" alt="Reader" width="48%" />
</p>
<p align="center">
  <img src="docs/assets/translate.png" alt="Select-to-translate" width="48%" />
  <img src="docs/assets/notebook.png" alt="Notebook" width="48%" />
</p>

---

LumiRead is a desktop reader for people who read EPUBs closely — with a dictionary
at hand, a highlighter in reach, and a notebook nearby. It pairs a quiet,
editorial-style reading surface with instant select-to-translate, durable
highlights, and a vocabulary notebook that exports straight to Anki.

It is built on **Tauri v2**: a Rust backend does the parsing, translating and
storage, while a React frontend renders the page. No Electron, no bundled browser
engine, no accounts — and **no LLM APIs, by design**. Translation uses only free
public endpoints; everything you read and annotate stays in a local SQLite
database.

**v0.1.0 is a complete, self-contained prototype.** All five planned milestones
(EPUB engine, reader, translation layer, highlights & notebook, polish & release)
are done. It is published as a finished reference implementation, not a product
under active development.

> **📌 Project status.** This repository is a **prototype that has reached its
> intended scope**. There will be **no new major features**, and maintenance will
> be **minimal** (occasional fixes only). **Issues and pull requests are not
> being accepted.** You are welcome to **fork it and extend it yourself — ideally
> with the help of AI** — to fit your own needs; the codebase is small, modular
> and documented ([SPEC.md](SPEC.md), engineering notes below) precisely so it can
> be adapted. See [Project status & maintenance](#project-status--maintenance).

## Features

- **EPUB-only focus** — EPUB 2 / EPUB 3 parsed in pure Rust (`zip` + `quick-xml`),
  streamed on demand. Books are never unpacked to disk; no PDF/MOBI scope creep.
- **Select-to-translate** — drag over a word or a sentence. Free public endpoints
  (**Bing China** first for mainland-China connectivity, then Google, Bing/Edge,
  MyMemory, optional self-hosted LibreTranslate) with automatic fallback and clear
  notices. Word lookups add phonetics, pronunciation audio, part-of-speech
  definitions and examples from the Free Dictionary API.
- **30 target languages** with source-language auto-detection (including Latin-script
  languages such as French, German, Spanish and Italian).
- **Four-color highlights & notes** — anchored to *text*, not pixels: they survive
  font-size, theme, column and window changes, and restore exactly after a restart.
- **Vocabulary notebook** — collect words with their full context sentence, review
  with translation masking, and jump back to the exact chapter.
- **One-click export** — Markdown reading notes grouped by book and chapter, and
  Anki-ready TSV/CSV (UTF-8 BOM, `#html:true`, per-book tags).
- **Editorial reading experience** — four contrast-calibrated themes
  (Paper / Sepia / Sage / Ink), serif/sans/custom fonts, book-like pagination or
  immersive scroll, auto-hiding toolbars, frameless window with a custom title bar.
- **Offline-first** — books, progress, highlights, vocabulary, settings and a
  translation cache live in local SQLite. Cached translations return with zero
  network; reading itself never needs a connection.
- **Lightweight & cross-platform** — system WebView instead of a bundled Chromium;
  native installers for Windows, macOS (universal) and Linux (AppImage).

## How it compares

| Dimension | LumiRead | Typical heavyweight reader suite |
| --- | --- | --- |
| Runtime | Tauri v2, system WebView | Often Electron / bundled runtime |
| Format scope | `.epub` only (EPUB 2/3) | PDF, MOBI, AZW3, … |
| Reading data | Local SQLite, offline-first | Cloud account / sync often expected |
| Translation | Free public endpoints, no account, no API key | Frequently paid AI features |
| LLM APIs | **None, by design** | Often central to the product |
| Highlights & notes | 4 colors + notes, text-stable anchors | Varies |
| Vocabulary notebook | Built-in, with context sentences & review | Rare |
| Anki export | TSV/CSV + Markdown notes, one click | Rare or paid |
| Reading themes | 4 contrast-calibrated themes | Varies |
| Platforms | Windows · macOS · Linux | Varies |

*The right column describes general patterns of heavyweight, all-format reader
suites, not any specific product.*

## Screenshots

<p align="center">
  <img src="docs/assets/highlights.png" alt="Four-color highlights" width="48%" />
  <img src="docs/assets/highlight-card.png" alt="Highlight card" width="48%" />
</p>
<p align="center">
  <img src="docs/assets/vocabulary.png" alt="Vocabulary notebook" width="48%" />
  <img src="docs/assets/settings.png" alt="Typography settings" width="48%" />
</p>
<p align="center">
  <img src="docs/assets/dark-mode.png" alt="Ink dark theme" width="48%" />
  <img src="docs/assets/shortcuts.png" alt="Keyboard shortcuts" width="48%" />
</p>

<sub>Four-color text highlights · highlight card with notes · vocabulary with context ·
typography panel · Ink dark theme · keyboard-shortcut help (`?`). Demo book: a
public-domain excerpt of *Pride and Prejudice*.</sub>

## Architecture

All network I/O happens in the Rust backend; the frontend only talks to Tauri
commands and the custom `epub://` protocol.

```mermaid
flowchart TB
    subgraph Frontend["Frontend · React 19 + TypeScript + Tailwind v4"]
        Bookshelf["Bookshelf<br/>import / search / progress"]
        Reader["Reader<br/>ChapterCanvas / TOC / typography"]
        Popover["TranslatePopover<br/>word & sentence panels"]
        Notebook["Vocabulary<br/>highlights / notebook / export"]
    end

    subgraph Bridge["Tauri v2 bridge"]
        Commands["commands.rs<br/>invoke handlers"]
        Protocol["epub:// custom protocol<br/>(http://epub.localhost on Windows)"]
    end

    subgraph Backend["Rust backend"]
        Epub["epub/<br/>container / OPF / spine / TOC / path safety"]
        Translator["translator/<br/>routing / fallback / cooldown / cache"]
        Db["db/<br/>rusqlite, bundled SQLite"]
        Export["export.rs<br/>Markdown / Anki rendering (pure)"]
    end

    subgraph Net["Free public endpoints · no LLM, no API keys"]
        Providers["Bing China / Google / Bing / MyMemory / LibreTranslate"]
        Dictionary["Free Dictionary API"]
    end

    subgraph Disk["Local storage · offline-first"]
        SQLite[("lumiread.db<br/>books / progress / highlights / vocabulary / cache / settings")]
        Books[("imported .epub copies")]
    end

    Bookshelf --> Commands
    Reader --> Commands
    Popover --> Commands
    Notebook --> Commands
    Reader -->|"chapter XHTML & assets"| Protocol
    Commands --> Epub
    Commands --> Translator
    Commands --> Db
    Commands --> Export
    Protocol --> Epub
    Epub --> Books
    Translator -->|"HTTPS via reqwest + rustls"| Providers
    Translator --> Dictionary
    Translator -->|"cache read / write"| Db
    Db --> SQLite
```

### Engineering notes

- **Sandboxed rendering** — chapters are fetched over `epub://`, sanitized
  (scripts, forms and event attributes stripped; asset URLs rewritten), then
  rendered into `<iframe sandbox="allow-same-origin" srcdoc>`. Book styles cannot
  leak into the UI and book scripts cannot run.
- **Pagination** — CSS multi-column layout inside a clip layer; page turns are
  `translateX` steps. Wide windows get two columns automatically; single-column
  is width-limited and centered. Scroll mode is a single centered column with
  cross-chapter boundaries.
- **Stable highlight anchors** — three redundant layers: a mark-ignoring structural
  path + text-node offsets, absolute `textContent` character offsets, and the
  selected text plus a 20-character context fingerprint. Wrapping text in `<mark>`
  never changes `textContent`, so anchors survive any reflow; restoration tries
  each layer and verifies against the selected text.
- **Translation orchestration** — word/sentence routing (1–2 word selections query
  the dictionary and translation chain in parallel), per-source 45 s cooldown after
  failures, 5 s timeouts, and a SHA-256 cache keyed by `text + target language +
  request bucket`. Dictionary-fallback and empty results are never cached, so a
  transient outage cannot be persisted.
- **Progress durability** — position saves are debounced (650 ms) and flushed
  immediately on chapter change, back-to-shelf and window close; books reopen at
  the same chapter and ratio.

## Tech stack

| Layer | Choice | Notes |
| --- | --- | --- |
| Desktop shell | Tauri v2 | Rust backend, system WebView |
| UI | React 19 + TypeScript 7 (strict) | Vite 8 |
| Styling | Tailwind CSS v4 | CSS-variable themes, Lucide icons |
| State | Zustand 5 | `persist` middleware for settings |
| Popover positioning | `@floating-ui/dom` | virtual-element anchoring, flip/shift/size |
| EPUB engine | `zip` + `quick-xml` | pure Rust, on-demand streaming |
| HTTP | `reqwest` (rustls-tls) | all network I/O in Rust |
| Storage | `rusqlite` (bundled SQLite) | zero external runtime dependencies |
| Cache keys | `sha2` | SHA-256 of text + language + provider bucket |

## Download

Prebuilt installers for **v0.1.0** are on the
[Releases page](https://github.com/Accelerate404/LumiRead/releases/tag/v0.1.0):

| Platform | Asset |
| --- | --- |
| Windows | `LumiRead_0.1.0_x64-setup.exe` (NSIS) or `…_x64_en-US.msi` |
| macOS | `LumiRead_0.1.0_universal.dmg` (Apple Silicon + Intel) |
| Linux | `LumiRead_0.1.0_amd64.AppImage` |

Builds are unsigned; Windows SmartScreen / macOS Gatekeeper may warn on first
launch. Or [build from source](#build--run).

## Getting started

### Prerequisites

- **Node.js 24+** (verified on 24.14)
- **Rust stable** via [rustup](https://rustup.rs/) (developed against 1.100)
- **Tauri v2 system dependencies** — follow the official
  [prerequisites guide](https://v2.tauri.app/start/prerequisites/):
  - **Windows**: MSVC Build Tools + Windows SDK; WebView2 Runtime (preinstalled on
    Windows 10/11).
  - **macOS**: Xcode Command Line Tools.
  - **Linux**: WebKitGTK 4.1 and friends — the exact `apt` list is in
    [`.github/workflows/ci.yml`](.github/workflows/ci.yml).

### Build & run

```bash
git clone https://github.com/Accelerate404/LumiRead.git
cd LumiRead
npm install

npm run tauri dev     # develop the desktop app
npm run tauri build   # production bundles (src-tauri/target/release/bundle)
```

| Command | Purpose |
| --- | --- |
| `npm run dev` | Vite frontend only (browser; Tauri APIs unavailable) |
| `npm run build` | `tsc --noEmit` + `vite build` |
| `npm run tauri dev` | Full desktop app with hot reload |
| `npm run tauri build` | Native installers for the current platform |
| `cd src-tauri && cargo test` | Rust unit tests (200+) |
| `cd src-tauri && cargo fmt && cargo clippy --all-targets -- -D warnings` | Rust lint, as enforced by CI |

### A note for Windows sandbox workspaces

`npm run tauri …` goes through [`scripts/tauri-run.mjs`](scripts/tauri-run.mjs).
On Windows it relocates the Cargo target directory to
`%LOCALAPPDATA%\LumiRead\cargo-target` (override with `CARGO_TARGET_DIR`).
Reason: if the workspace carries a *low-integrity* label (restricted sandbox
workspaces), executables built inside it inherit the label and run with reduced
privileges — WebView2 then fails to create (`Access Denied` / `0x8000FFFF` /
`0x800700AA`). Building into a normal directory avoids this. Linux/macOS keep the
default `src-tauri/target`.

Separately, `Cargo.toml` disables debug info for *dependency* packages in dev/test
profiles: it works around MSVC `D8050` when cc-rs compiles C dependencies (`ring`,
`libsqlite3-sys`) with forward-slash paths plus `/Z7` `/Brepro`. LumiRead's own
debug symbols are unaffected.

## Translation & privacy

- **No LLM APIs. No API keys. No accounts.** Translation uses only free public
  endpoints: **Bing China** (default first hop, reachable in mainland China),
  Google, Bing/Edge, MyMemory, and an optional
  [LibreTranslate](https://libretranslate.com/) instance you configure yourself in
  the settings panel. Word lookups use the [Free Dictionary API](https://dictionaryapi.dev/).
- **All network requests originate in the Rust backend** (`reqwest` + rustls),
  which also sidesteps browser CORS limits. The webview never calls translation
  services directly.
- **What leaves your machine:** only the text you select for translation (and the
  metadata any HTTP request carries). No telemetry, no analytics, no book uploads.
- **Everything else stays local:** imported EPUB copies, reading progress,
  highlights, vocabulary, settings and the translation cache live in SQLite under
  the OS app-data directory (identifier `com.lumiread.desktop`).
- **Offline-first:** cached translations return instantly with zero network; the
  full reading experience works offline.
- **Graceful degradation:** 5 s timeouts, 45 s cooldown per failing source,
  automatic fallback with an explicit notice (e.g. "Google/Bing unavailable,
  switched to Bing China / MyMemory"), and a dictionary-only fallback for word lookups.

## Keyboard shortcuts

Shortcuts are ignored while typing in inputs.

| Input | Action |
| --- | --- |
| `→` / `Space` / `PageDown` / `↓` | Next page |
| `←` / `Shift+Space` / `PageUp` / `↑` | Previous page |
| `Home` / `End` | Jump to chapter start / end |
| `T` | Show / hide toolbars |
| `?` | Keyboard shortcut help |
| `Esc` | Close popover / panel |
| Drag to select | Translate the selection |
| Mouse wheel | Turn pages |
| Click the left / right edge (18%) | Turn pages |
| `Shift` + arrows | Extend the text selection (native) |

## Project structure

```
LumiRead/
├── SPEC.md                     # product spec & hard constraints
├── src/                        # React frontend
│   ├── components/
│   │   ├── Bookshelf/          # import, search, sort, covers, progress
│   │   ├── Reader/             # ChapterCanvas, toolbar, TOC, settings, progress
│   │   ├── TranslatePopover/   # word/sentence panels, highlight action bar
│   │   ├── HighlightCard/      # edit color/note, delete
│   │   ├── Vocabulary/         # notebook, review mode, export menu
│   │   └── TitleBar.tsx / ThemeSwitcher.tsx
│   ├── hooks/                  # useTheme, useAutoHideToolbar
│   ├── stores/                 # zustand: settings / library / reader
│   ├── themes/                 # 4 theme definitions (CSS variables)
│   ├── types/                  # types mirroring Rust serde output
│   └── utils/                  # epubUrl, epubChapter, readerCss, highlightAnchor
├── src-tauri/                  # Rust backend
│   ├── src/
│   │   ├── epub/               # container / OPF / spine / TOC / path safety / protocol
│   │   ├── translator/         # providers, dictionary, orchestration, cache keys
│   │   ├── db/                 # SQLite schema + data access
│   │   ├── commands/           # Tauri invoke handlers
│   │   ├── export.rs           # Markdown / Anki rendering (pure functions)
│   │   ├── error.rs            # AppError (implements Serialize)
│   │   └── lib.rs              # app setup, state, command registration
│   ├── capabilities/           # window permissions
│   └── tauri.conf.json
└── scripts/tauri-run.mjs       # Tauri CLI wrapper (Windows target-dir relocation)
```

## Limitations

Being a focused prototype, LumiRead deliberately does **not** do the following:

- **EPUB only** — no PDF / MOBI / AZW3, and no DRM-protected books.
- **No cloud sync / accounts** — data is local-only; move the SQLite file yourself
  if you want it on another machine.
- **Translation quality depends on free public endpoints** — no paid/LLM engine;
  some language pairs fall back to a pivot language. Self-host LibreTranslate for
  more control.
- **No paragraph-level side-by-side bilingual view** — translation is per
  selection (popover), not a full parallel-text mode.
- **No plugins / theming beyond the four built-in themes.**

## Project status & maintenance

- **Status:** complete prototype (v0.1.0). All five planned phases are done; the
  scope is frozen.
- **Maintenance:** minimal — occasional bug fixes only; **no new major features**.
- **Contributions:** **issues and pull requests are not accepted.** The repository
  is shared as a reference implementation. **Fork freely** and adapt it (with AI
  assistance if you like); the MITNC-1.0 license permits reuse by everyone except
  Anthropic, PBC and its affiliates (see [LICENSE](LICENSE)).
- **Build health:** CI (type-check, build, `cargo fmt`/`clippy`/`test`) runs on
  every push; the release workflow builds all three platforms on a `v*` tag.

Completed milestones:

- [x] **Phase 1** — scaffolding, pure-Rust EPUB 2/3 engine, SQLite layer, `epub://` protocol
- [x] **Phase 2** — bookshelf + immersive reader (paged/scroll, typography, TOC, progress)
- [x] **Phase 3** — free multilingual translation layer + select-to-translate popover
- [x] **Phase 4** — four-color highlights, vocabulary notebook, Markdown/Anki export
- [x] **Phase 5** — UI polish, immersive reader chrome, release size optimization, CI/CD and bilingual docs

## License

[MITNC-1.0](LICENSE) (MIT + NO CLAUDE License) © 2026 LumiRead contributors
