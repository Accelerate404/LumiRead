import { invoke } from "@tauri-apps/api/core";
import { create } from "zustand";

import type { Book, ReadingProgress } from "../types";

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export function formatInvokeError(err: unknown): string {
  if (typeof err === "string") {
    return err;
  }
  if (err && typeof err === "object" && "message" in err) {
    return String((err as { message: unknown }).message);
  }
  return "未知错误";
}

interface LibraryState {
  books: Book[];
  /** book_id → 最近一次保存的阅读进度 */
  progressMap: Record<string, ReadingProgress>;
  loading: boolean;
  error: string | null;
  /** 拉取书架与全部进度（进入书架、返回书架、导入/删除后调用）。 */
  loadBooks: () => Promise<void>;
  /** 逐个导入 .epub 路径（点击对话框与拖拽导入共用），返回成功导入的数量。 */
  importEpubPaths: (paths: string[]) => Promise<number>;
  deleteBook: (bookId: string) => Promise<boolean>;
  clearError: () => void;
}

function indexProgress(list: ReadingProgress[]): Record<string, ReadingProgress> {
  const map: Record<string, ReadingProgress> = {};
  for (const item of list) {
    map[item.bookId] = item;
  }
  return map;
}

export const useLibraryStore = create<LibraryState>((set, get) => ({
  books: [],
  progressMap: {},
  loading: false,
  error: null,

  loadBooks: async () => {
    // 纯浏览器环境下（无 Tauri 后端）直接展示空书架，避免控制台报错。
    if (!isTauriRuntime()) {
      set({ books: [], progressMap: {}, loading: false, error: null });
      return;
    }
    set({ loading: true, error: null });
    try {
      const [books, progress] = await Promise.all([
        invoke<Book[]>("list_books"),
        invoke<ReadingProgress[]>("list_progress"),
      ]);
      set({ books, progressMap: indexProgress(progress), loading: false });
    } catch (err) {
      set({ loading: false, error: formatInvokeError(err) });
    }
  },

  importEpubPaths: async (paths) => {
    if (!isTauriRuntime()) {
      set({ error: "导入 EPUB 仅在桌面应用中可用" });
      return 0;
    }
    const candidates = paths.filter((path) => path.toLowerCase().endsWith(".epub"));
    if (candidates.length === 0) {
      set({ error: "仅支持导入 .epub 文件" });
      return 0;
    }
    set({ error: null });
    const failed: string[] = [];
    let imported = 0;
    for (const path of candidates) {
      try {
        await invoke<Book>("import_epub", { path });
        imported += 1;
      } catch (err) {
        failed.push(formatInvokeError(err));
      }
    }
    await get().loadBooks();
    if (failed.length > 0) {
      const first = failed[0] ?? "未知错误";
      set({
        error:
          imported > 0
            ? `已导入 ${imported} 本，${failed.length} 本失败：${first}`
            : `导入失败：${first}`,
      });
    }
    return imported;
  },

  deleteBook: async (bookId) => {
    if (!isTauriRuntime()) {
      return false;
    }
    set({ error: null });
    try {
      await invoke("delete_book", { bookId });
      set((state) => {
        const nextProgress = { ...state.progressMap };
        delete nextProgress[bookId];
        return {
          books: state.books.filter((book) => book.id !== bookId),
          progressMap: nextProgress,
        };
      });
      return true;
    } catch (err) {
      set({ error: formatInvokeError(err) });
      return false;
    }
  },

  clearError: () => set({ error: null }),
}));
