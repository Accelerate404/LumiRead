import { create } from "zustand";

import type { Book } from "../types";

interface ReaderState {
  /** 当前打开阅读的书；null 表示停留在书架。 */
  book: Book | null;
  /** 打开章节的初始章节序号（来自书架进度；缺省从 0 开始）。 */
  initialChapterIndex: number;
  /** 精读笔记本视图是否打开（独立视图，覆盖书架/阅读器）。 */
  notebookOpen: boolean;
  /** 从笔记本跳回时要定位的高亮 id（阅读器加载后滚动到该 mark，随后清空）。 */
  pendingHighlightId: string | null;
  openBook: (book: Book, chapterIndex?: number) => void;
  /** 从笔记本跳回书籍精确章节（可选定位到某条高亮）。 */
  openBookAt: (book: Book, chapterIndex: number, highlightId?: string) => void;
  closeBook: () => void;
  openNotebook: () => void;
  closeNotebook: () => void;
  clearPendingHighlight: () => void;
}

export const useReaderStore = create<ReaderState>((set) => ({
  book: null,
  initialChapterIndex: 0,
  notebookOpen: false,
  pendingHighlightId: null,
  openBook: (book, chapterIndex = 0) =>
    set({
      book,
      initialChapterIndex: Math.max(0, Math.floor(chapterIndex)),
      notebookOpen: false,
      pendingHighlightId: null,
    }),
  openBookAt: (book, chapterIndex, highlightId) =>
    set({
      book,
      initialChapterIndex: Math.max(0, Math.floor(chapterIndex)),
      notebookOpen: false,
      pendingHighlightId: highlightId ?? null,
    }),
  closeBook: () => set({ book: null, initialChapterIndex: 0, pendingHighlightId: null }),
  openNotebook: () => set({ notebookOpen: true }),
  closeNotebook: () => set({ notebookOpen: false }),
  clearPendingHighlight: () => set({ pendingHighlightId: null }),
}));
