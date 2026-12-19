import { TitleBar } from "./components/TitleBar";
import { Bookshelf } from "./components/Bookshelf";
import { Reader } from "./components/Reader";
import { VocabularyView } from "./components/Vocabulary";
import { useTheme } from "./hooks/useTheme";
import { useReaderStore } from "./stores/readerStore";
import type { Book } from "./types";
import { invoke } from "@tauri-apps/api/core";

export default function App() {
  const book = useReaderStore((s) => s.book);
  const notebookOpen = useReaderStore((s) => s.notebookOpen);
  const closeNotebook = useReaderStore((s) => s.closeNotebook);
  const openBookAt = useReaderStore((s) => s.openBookAt);
  // 订阅主题并同步到 <html data-theme>；书架与阅读器共用同一套 CSS 变量。
  useTheme();

  /** 从笔记本跳回书籍精确章节：取书籍记录后打开阅读器并定位高亮。 */
  const handleNavigate = async (target: {
    bookId: string;
    chapterIndex: number;
    highlightId?: string;
  }) => {
    try {
      const found = await invoke<Book | null>("get_book", { bookId: target.bookId });
      if (found) {
        openBookAt(found, target.chapterIndex, target.highlightId);
      }
    } catch {
      // 书籍可能已被删除；忽略，停留在笔记本
    }
  };

  return (
    <div className="flex h-full flex-col overflow-hidden bg-bg text-ink">
      <TitleBar />
      {notebookOpen ? (
        <VocabularyView onClose={closeNotebook} onNavigate={handleNavigate} />
      ) : book ? (
        <Reader key={book.id} book={book} />
      ) : (
        <Bookshelf />
      )}
    </div>
  );
}
