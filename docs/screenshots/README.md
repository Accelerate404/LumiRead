# Screenshots & demo assets

This directory holds the visual assets referenced by [README.md](../../README.md)
and [README_CN.md](../../README_CN.md). **They are not committed yet** — the
READMEs show a "screenshots coming soon" note and keep the `<img>` blocks
commented out so nothing renders as a broken image.

## Expected files

| File | What to capture |
| --- | --- |
| `shelf.png` | Bookshelf with several imported books: covers, spine crease, progress bars, search/sort bar. |
| `reader.png` | Reader mid-chapter in paged mode: serif typography, visible toolbar, bottom progress line. |
| `translate.png` | Select-to-translate popover over a multi-line selection — word mode with phonetics, audio button and definitions is ideal. |
| `notebook.png` | Notebook & vocabulary view: highlight notes tab or vocabulary cards, with the review (mask-translation) mode visible. |
| `../demo.gif` | Short end-to-end flow: import an EPUB → open → select a sentence → translate → highlight → collect a word. |

## Capture guidelines

- Use the default 1200×800 window and the **Paper** theme for a consistent set
  (one Ink-theme shot is welcome as an extra, e.g. `reader-ink.png`).
- Use a public-domain book (e.g. a Project Gutenberg title); no personal
  documents, names, or account data in frame.
- PNG for stills; keep `demo.gif` under ~5 MB and ~15 s (consider 10–12 fps).
- Crop to the app window; avoid desktop wallpaper and taskbars.

## When the assets are ready

1. Drop the files into this directory (`demo.gif` goes one level up, in `docs/`).
2. In both READMEs, uncomment the `<img>` blocks in the screenshots section and
   remove the "coming soon" note.
