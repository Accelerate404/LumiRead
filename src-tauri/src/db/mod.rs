use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

/// 本地 SQLite 存储：书架、进度、高亮、生词本、翻译缓存与设置。
pub struct Db {
    conn: Mutex<Connection>,
}

/// 当前数据库结构版本，写入 `PRAGMA user_version`。
const SCHEMA_VERSION: i64 = 1;

/// 书架记录（对应 `books` 表）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Book {
    pub id: String,
    pub title: String,
    pub author: String,
    pub language: String,
    pub file_path: String,
    /// 封面图片在 EPUB 压缩包内的路径（从 ZIP 根算起）；无封面时为 None。
    pub cover_path: Option<String>,
    pub total_chapters: i64,
    pub added_at: i64,
    pub last_opened_at: Option<i64>,
}

/// 阅读进度（对应 `reading_progress` 表）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadingProgress {
    pub book_id: String,
    pub chapter_index: i64,
    /// 当前章节内的滚动/阅读比例，范围 0.0 ~ 1.0。
    pub scroll_ratio: f64,
    /// CFI 或章节内偏移量（十进制/自定义字符串），用于精确恢复位置。
    pub cfi_or_offset: Option<String>,
    pub updated_at: i64,
}

/// 翻译缓存记录（对应 `translation_cache` 表）。
///
/// `provider` 列保存请求桶（`auto`/`google`/`bing`/`mymemory`/`libre`/`fallback`），
/// `result_json` 保存序列化后的 `TranslateResult`（其中 `cached` 固定为 `false`）。
#[derive(Debug, Clone, PartialEq)]
pub struct TranslationCacheEntry {
    pub cache_key: String,
    pub source_text: String,
    pub source_lang: String,
    pub target_lang: String,
    pub provider: String,
    pub result_json: String,
    pub created_at: i64,
}

/// 当前 Unix 时间（毫秒），用于所有时间戳字段。
pub fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS books (
    id              TEXT PRIMARY KEY NOT NULL,
    title           TEXT NOT NULL,
    author          TEXT NOT NULL DEFAULT '',
    language        TEXT NOT NULL DEFAULT '',
    file_path       TEXT NOT NULL UNIQUE,
    cover_path      TEXT,
    total_chapters  INTEGER NOT NULL DEFAULT 0,
    added_at        INTEGER NOT NULL,
    last_opened_at  INTEGER
);

CREATE TABLE IF NOT EXISTS reading_progress (
    book_id       TEXT PRIMARY KEY NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    chapter_index INTEGER NOT NULL DEFAULT 0,
    scroll_ratio  REAL NOT NULL DEFAULT 0,
    cfi_or_offset TEXT,
    updated_at    INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS highlights (
    id            TEXT PRIMARY KEY NOT NULL,
    book_id       TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    chapter_index INTEGER NOT NULL DEFAULT 0,
    text          TEXT NOT NULL,
    translation   TEXT,
    note          TEXT,
    color         TEXT NOT NULL DEFAULT 'amber',
    anchor_json   TEXT NOT NULL DEFAULT '{}',
    created_at    INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS vocabulary (
    id               TEXT PRIMARY KEY NOT NULL,
    word_or_phrase   TEXT NOT NULL,
    phonetic         TEXT,
    translation      TEXT NOT NULL DEFAULT '',
    context_sentence TEXT,
    book_id          TEXT REFERENCES books(id) ON DELETE SET NULL,
    chapter_index    INTEGER,
    source_lang      TEXT NOT NULL DEFAULT '',
    target_lang      TEXT NOT NULL DEFAULT '',
    created_at       INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS translation_cache (
    cache_key   TEXT PRIMARY KEY NOT NULL,
    source_text TEXT NOT NULL,
    source_lang TEXT NOT NULL DEFAULT '',
    target_lang TEXT NOT NULL DEFAULT '',
    provider    TEXT NOT NULL DEFAULT '',
    result_json TEXT NOT NULL,
    created_at  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_highlights_book ON highlights(book_id, chapter_index);
CREATE INDEX IF NOT EXISTS idx_vocabulary_book ON vocabulary(book_id);
CREATE INDEX IF NOT EXISTS idx_vocabulary_created ON vocabulary(created_at);
"#;

const BOOK_COLUMNS: &str =
    "id, title, author, language, file_path, cover_path, total_chapters, added_at, last_opened_at";

fn map_book(row: &Row<'_>) -> rusqlite::Result<Book> {
    Ok(Book {
        id: row.get(0)?,
        title: row.get(1)?,
        author: row.get(2)?,
        language: row.get(3)?,
        file_path: row.get(4)?,
        cover_path: row.get(5)?,
        total_chapters: row.get(6)?,
        added_at: row.get(7)?,
        last_opened_at: row.get(8)?,
    })
}

impl Db {
    /// 打开（或创建）指定路径的数据库文件并执行建表迁移。
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::from_conn(conn)
    }

    /// 内存数据库，主要用于单元测试。
    pub fn open_in_memory() -> AppResult<Self> {
        Self::from_conn(Connection::open_in_memory()?)
    }

    fn from_conn(conn: Connection) -> AppResult<Self> {
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.migrate()?;
        Ok(db)
    }

    fn conn(&self) -> AppResult<MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| AppError::Database("数据库连接锁已失效".into()))
    }

    /// 按 `PRAGMA user_version` 执行增量迁移。
    fn migrate(&self) -> AppResult<()> {
        let conn = self.conn()?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version < SCHEMA_VERSION {
            conn.execute_batch(SCHEMA_SQL)?;
            conn.execute_batch(&format!("PRAGMA user_version = {SCHEMA_VERSION};"))?;
        }
        Ok(())
    }

    /// 返回当前 schema 版本，供自检。
    pub fn schema_version(&self) -> AppResult<i64> {
        let conn = self.conn()?;
        Ok(conn.query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    /// 新增书籍记录。
    pub fn insert_book(&self, book: &Book) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO books (id, title, author, language, file_path, cover_path,
                                total_chapters, added_at, last_opened_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                book.id,
                book.title,
                book.author,
                book.language,
                book.file_path,
                book.cover_path,
                book.total_chapters,
                book.added_at,
                book.last_opened_at,
            ],
        )?;
        Ok(())
    }

    /// 按 id 查询单本书。
    pub fn get_book(&self, book_id: &str) -> AppResult<Option<Book>> {
        let conn = self.conn()?;
        let book = conn
            .query_row(
                &format!("SELECT {BOOK_COLUMNS} FROM books WHERE id = ?1"),
                params![book_id],
                map_book,
            )
            .optional()?;
        Ok(book)
    }

    /// 按源文件路径查询书籍（用于导入去重）。
    pub fn get_book_by_path(&self, file_path: &str) -> AppResult<Option<Book>> {
        let conn = self.conn()?;
        let book = conn
            .query_row(
                &format!("SELECT {BOOK_COLUMNS} FROM books WHERE file_path = ?1"),
                params![file_path],
                map_book,
            )
            .optional()?;
        Ok(book)
    }

    /// 读取全部书籍，最近打开（或加入）的排在前面。
    pub fn list_books(&self) -> AppResult<Vec<Book>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {BOOK_COLUMNS} FROM books
             ORDER BY COALESCE(last_opened_at, added_at) DESC, added_at DESC"
        ))?;
        let rows = stmt.query_map([], map_book)?;

        let mut books = Vec::new();
        for row in rows {
            books.push(row?);
        }
        Ok(books)
    }

    /// 删除书籍记录；外键级联会清理进度与高亮，生词本保留并把 `book_id` 置空。
    /// 返回是否确有记录被删除。
    pub fn delete_book(&self, book_id: &str) -> AppResult<bool> {
        let conn = self.conn()?;
        let affected = conn.execute("DELETE FROM books WHERE id = ?1", params![book_id])?;
        Ok(affected > 0)
    }

    /// 保存（插入或覆盖）阅读进度，同时刷新书籍的最近打开时间。
    pub fn save_progress(&self, progress: &ReadingProgress) -> AppResult<()> {
        let mut conn = self.conn()?;
        let tx = conn.transaction()?;

        // 书籍不存在时直接给出明确错误，而不是让外键失败信息难以理解。
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM books WHERE id = ?1)",
            params![progress.book_id],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(AppError::NotFound(format!("书籍 {}", progress.book_id)));
        }

        tx.execute(
            "INSERT INTO reading_progress (book_id, chapter_index, scroll_ratio, cfi_or_offset, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(book_id) DO UPDATE SET
                 chapter_index = excluded.chapter_index,
                 scroll_ratio  = excluded.scroll_ratio,
                 cfi_or_offset = excluded.cfi_or_offset,
                 updated_at    = excluded.updated_at",
            params![
                progress.book_id,
                progress.chapter_index,
                progress.scroll_ratio,
                progress.cfi_or_offset,
                progress.updated_at,
            ],
        )?;
        tx.execute(
            "UPDATE books SET last_opened_at = ?2 WHERE id = ?1",
            params![progress.book_id, progress.updated_at],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// 读取某本书的阅读进度。
    pub fn get_progress(&self, book_id: &str) -> AppResult<Option<ReadingProgress>> {
        let conn = self.conn()?;
        let progress = conn
            .query_row(
                "SELECT book_id, chapter_index, scroll_ratio, cfi_or_offset, updated_at
                 FROM reading_progress WHERE book_id = ?1",
                params![book_id],
                |row| {
                    Ok(ReadingProgress {
                        book_id: row.get(0)?,
                        chapter_index: row.get(1)?,
                        scroll_ratio: row.get(2)?,
                        cfi_or_offset: row.get(3)?,
                        updated_at: row.get(4)?,
                    })
                },
            )
            .optional()?;
        Ok(progress)
    }

    /// 读取全部阅读进度（书架卡片进度条使用）。
    pub fn list_progress(&self) -> AppResult<Vec<ReadingProgress>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT book_id, chapter_index, scroll_ratio, cfi_or_offset, updated_at
             FROM reading_progress",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ReadingProgress {
                book_id: row.get(0)?,
                chapter_index: row.get(1)?,
                scroll_ratio: row.get(2)?,
                cfi_or_offset: row.get(3)?,
                updated_at: row.get(4)?,
            })
        })?;
        let mut progress = Vec::new();
        for row in rows {
            progress.push(row?);
        }
        Ok(progress)
    }

    pub fn get_setting(&self, key: &str) -> AppResult<Option<String>> {
        let conn = self.conn()?;
        let value = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(value)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// 按缓存键读取翻译缓存；不存在时返回 `None`。
    pub fn get_translation_cache(
        &self,
        cache_key: &str,
    ) -> AppResult<Option<TranslationCacheEntry>> {
        let conn = self.conn()?;
        let entry = conn
            .query_row(
                "SELECT cache_key, source_text, source_lang, target_lang, provider, result_json, created_at
                 FROM translation_cache WHERE cache_key = ?1",
                params![cache_key],
                |row| {
                    Ok(TranslationCacheEntry {
                        cache_key: row.get(0)?,
                        source_text: row.get(1)?,
                        source_lang: row.get(2)?,
                        target_lang: row.get(3)?,
                        provider: row.get(4)?,
                        result_json: row.get(5)?,
                        created_at: row.get(6)?,
                    })
                },
            )
            .optional()?;
        Ok(entry)
    }

    /// 写入（或覆盖）翻译缓存：同一 `cache_key` 冲突时更新全部字段。
    pub fn put_translation_cache(&self, entry: &TranslationCacheEntry) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO translation_cache
                 (cache_key, source_text, source_lang, target_lang, provider, result_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(cache_key) DO UPDATE SET
                 source_text = excluded.source_text,
                 source_lang = excluded.source_lang,
                 target_lang = excluded.target_lang,
                 provider    = excluded.provider,
                 result_json = excluded.result_json,
                 created_at  = excluded.created_at",
            params![
                entry.cache_key,
                entry.source_text,
                entry.source_lang,
                entry.target_lang,
                entry.provider,
                entry.result_json,
                entry.created_at,
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_book(id: &str, added_at: i64) -> Book {
        Book {
            id: id.to_string(),
            title: format!("书 {id}"),
            author: "作者".to_string(),
            language: "en".to_string(),
            file_path: format!("D:/books/{id}.epub"),
            cover_path: Some("OEBPS/images/cover.jpg".to_string()),
            total_chapters: 12,
            added_at,
            last_opened_at: None,
        }
    }

    fn table_columns(db: &Db, table: &str) -> Vec<String> {
        let conn = db.conn().expect("应能获取连接");
        let mut stmt = conn
            .prepare(&format!("PRAGMA table_info({table})"))
            .expect("PRAGMA table_info 失败");
        let names = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .expect("读取列信息失败")
            .filter_map(Result::ok)
            .collect();
        names
    }

    #[test]
    fn creates_all_expected_tables() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let conn = db.conn().expect("应能获取连接");
        let expected = [
            "books",
            "reading_progress",
            "highlights",
            "vocabulary",
            "translation_cache",
            "settings",
        ];
        for table in expected {
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    params![table],
                    |row| row.get(0),
                )
                .expect("查询 sqlite_master 失败");
            assert_eq!(count, 1, "缺少表 {table}");
        }
        drop(conn);
        assert_eq!(db.schema_version().expect("读取版本失败"), SCHEMA_VERSION);
    }

    #[test]
    fn table_columns_match_spec() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let cases: [(&str, &[&str]); 5] = [
            (
                "books",
                &[
                    "id",
                    "title",
                    "author",
                    "language",
                    "file_path",
                    "cover_path",
                    "total_chapters",
                    "added_at",
                    "last_opened_at",
                ],
            ),
            (
                "reading_progress",
                &[
                    "book_id",
                    "chapter_index",
                    "scroll_ratio",
                    "cfi_or_offset",
                    "updated_at",
                ],
            ),
            (
                "highlights",
                &[
                    "id",
                    "book_id",
                    "chapter_index",
                    "text",
                    "translation",
                    "note",
                    "color",
                    "anchor_json",
                    "created_at",
                ],
            ),
            (
                "vocabulary",
                &[
                    "id",
                    "word_or_phrase",
                    "phonetic",
                    "translation",
                    "context_sentence",
                    "book_id",
                    "chapter_index",
                    "source_lang",
                    "target_lang",
                    "created_at",
                ],
            ),
            (
                "translation_cache",
                &[
                    "cache_key",
                    "source_text",
                    "source_lang",
                    "target_lang",
                    "provider",
                    "result_json",
                    "created_at",
                ],
            ),
        ];
        for (table, expected) in cases {
            let columns = table_columns(&db, table);
            assert_eq!(columns, expected, "表 {table} 列不符合规格");
        }
    }

    #[test]
    fn book_crud_round_trip() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let book = sample_book("b1", 100);
        db.insert_book(&book).expect("插入书籍失败");

        assert_eq!(db.get_book("b1").expect("查询失败"), Some(book.clone()));
        assert_eq!(
            db.get_book_by_path("D:/books/b1.epub")
                .expect("按路径查询失败"),
            Some(book.clone())
        );
        assert_eq!(db.list_books().expect("列出书籍失败"), vec![book.clone()]);

        assert!(db.delete_book("b1").expect("删除失败"));
        assert!(!db.delete_book("b1").expect("重复删除不应报错"));
        assert_eq!(db.get_book("b1").expect("查询失败"), None);
        assert!(db.list_books().expect("列出书籍失败").is_empty());
    }

    #[test]
    fn list_books_orders_by_last_opened_then_added() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("old", 100)).expect("插入失败");
        db.insert_book(&sample_book("new", 200)).expect("插入失败");
        let mut opened = sample_book("old", 100);
        opened.last_opened_at = Some(300);
        // 通过进度保存刷新 last_opened_at
        db.save_progress(&ReadingProgress {
            book_id: "old".to_string(),
            chapter_index: 1,
            scroll_ratio: 0.5,
            cfi_or_offset: None,
            updated_at: 300,
        })
        .expect("保存进度失败");

        let books = db.list_books().expect("列出书籍失败");
        let ids: Vec<&str> = books.iter().map(|b| b.id.as_str()).collect();
        assert_eq!(ids, vec!["old", "new"]);
    }

    #[test]
    fn progress_upsert_and_read() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1", 100)).expect("插入失败");

        assert_eq!(db.get_progress("b1").expect("读取进度失败"), None);

        let first = ReadingProgress {
            book_id: "b1".to_string(),
            chapter_index: 2,
            scroll_ratio: 0.25,
            cfi_or_offset: Some("epubcfi(/6/4!/4/2/1:0)".to_string()),
            updated_at: 500,
        };
        db.save_progress(&first).expect("保存进度失败");
        assert_eq!(db.get_progress("b1").expect("读取进度失败"), Some(first));

        let second = ReadingProgress {
            book_id: "b1".to_string(),
            chapter_index: 5,
            scroll_ratio: 0.75,
            cfi_or_offset: None,
            updated_at: 900,
        };
        db.save_progress(&second).expect("覆盖进度失败");
        assert_eq!(db.get_progress("b1").expect("读取进度失败"), Some(second));
        assert_eq!(
            db.get_book("b1")
                .expect("查询失败")
                .and_then(|b| b.last_opened_at),
            Some(900)
        );
    }

    #[test]
    fn saving_progress_for_missing_book_is_not_found() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let err = db
            .save_progress(&ReadingProgress {
                book_id: "ghost".to_string(),
                chapter_index: 0,
                scroll_ratio: 0.0,
                cfi_or_offset: None,
                updated_at: 1,
            })
            .expect_err("不应成功");
        assert_eq!(err.kind(), "not_found");
    }

    #[test]
    fn deleting_book_cascades_progress() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1", 100)).expect("插入失败");
        db.save_progress(&ReadingProgress {
            book_id: "b1".to_string(),
            chapter_index: 3,
            scroll_ratio: 0.4,
            cfi_or_offset: None,
            updated_at: 200,
        })
        .expect("保存进度失败");
        db.delete_book("b1").expect("删除失败");
        assert_eq!(db.get_progress("b1").expect("读取进度失败"), None);
    }

    #[test]
    fn settings_round_trip() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        assert_eq!(db.get_setting("theme").expect("读取设置失败"), None);

        db.set_setting("theme", "sepia").expect("写入设置失败");
        assert_eq!(
            db.get_setting("theme").expect("读取设置失败"),
            Some("sepia".to_string())
        );

        db.set_setting("theme", "ink").expect("覆盖设置失败");
        assert_eq!(
            db.get_setting("theme").expect("读取设置失败"),
            Some("ink".to_string())
        );
    }

    fn sample_cache_entry(
        cache_key: &str,
        provider: &str,
        created_at: i64,
    ) -> TranslationCacheEntry {
        TranslationCacheEntry {
            cache_key: cache_key.to_string(),
            source_text: "hello world".to_string(),
            source_lang: "en".to_string(),
            target_lang: "zh-CN".to_string(),
            provider: provider.to_string(),
            result_json: r#"{"original":"hello world","detectedLang":"en","targetLang":"zh-CN","translated":"你好，世界","provider":"google","cached":false}"#.to_string(),
            created_at,
        }
    }

    #[test]
    fn translation_cache_miss_returns_none() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        assert_eq!(
            db.get_translation_cache("不存在的键")
                .expect("查询缓存失败"),
            None
        );
    }

    #[test]
    fn translation_cache_put_and_get_round_trip() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let entry = sample_cache_entry("key-1", "auto", 1234);
        db.put_translation_cache(&entry).expect("写入缓存失败");

        let loaded = db
            .get_translation_cache("key-1")
            .expect("读取缓存失败")
            .expect("应能读到刚写入的缓存");
        assert_eq!(loaded, entry);
        assert_eq!(
            loaded.result_json, entry.result_json,
            "result_json 含中文，应原样保存"
        );
    }

    #[test]
    fn translation_cache_upsert_overwrites_all_fields() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let first = sample_cache_entry("key-1", "auto", 100);
        db.put_translation_cache(&first).expect("写入缓存失败");

        // 同一个 cache_key 再次写入：全部字段都应被覆盖。
        let second = TranslationCacheEntry {
            cache_key: "key-1".to_string(),
            source_text: "hello there".to_string(),
            source_lang: "ja".to_string(),
            target_lang: "en".to_string(),
            provider: "bing".to_string(),
            result_json: r#"{"original":"hello there","detectedLang":"ja","targetLang":"en","translated":"Hello there","provider":"bing","cached":false}"#.to_string(),
            created_at: 200,
        };
        db.put_translation_cache(&second).expect("覆盖缓存失败");

        let loaded = db
            .get_translation_cache("key-1")
            .expect("读取缓存失败")
            .expect("覆盖后缓存应仍存在");
        assert_eq!(loaded, second, "覆盖后所有字段都应更新");
        assert_ne!(loaded, first);

        // 表里只应有一行（主键冲突走 UPDATE 而不是新增）。
        let conn = db.conn().expect("应能获取连接");
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM translation_cache", [], |row| {
                row.get(0)
            })
            .expect("统计缓存行数失败");
        assert_eq!(count, 1, "同 cache_key 覆盖不应产生多余行");
    }

    #[test]
    fn translation_cache_keeps_multiple_keys_isolated() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        let first = sample_cache_entry("key-a", "auto", 100);
        let second = sample_cache_entry("key-b", "bing", 200);
        db.put_translation_cache(&first).expect("写入缓存失败");
        db.put_translation_cache(&second).expect("写入缓存失败");

        assert_eq!(
            db.get_translation_cache("key-a").expect("读取失败"),
            Some(first)
        );
        assert_eq!(
            db.get_translation_cache("key-b").expect("读取失败"),
            Some(second)
        );
    }
}

// ==================== 阶段四：高亮 / 生词本 ====================

/// 与前端约定的 4 种低饱和高亮色。
/// 注意：`highlights.color` 的数据库默认值 `'amber'` 是历史遗留，新写入只允许这四种。
pub const HIGHLIGHT_COLORS: [&str; 4] = ["yellow", "mint", "blue", "pink"];

/// 判断高亮颜色是否合法（yellow / mint / blue / pink）。
pub fn is_valid_highlight_color(color: &str) -> bool {
    HIGHLIGHT_COLORS.contains(&color)
}

/// 高亮记录（对应 `highlights` 表；serde camelCase 与前端 `Highlight` 一一对应）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Highlight {
    pub id: String,
    pub book_id: String,
    pub chapter_index: i64,
    pub text: String,
    pub translation: Option<String>,
    pub note: Option<String>,
    pub color: String,
    /// 序列化后的 `HighlightAnchor` JSON 字符串（跨字号/窗口稳定还原选区）。
    pub anchor_json: String,
    pub created_at: i64,
}

/// 生词条目（对应 `vocabulary` 表；serde camelCase 与前端 `VocabItem` 一一对应）。
///
/// `book_id` 可为空：删除书籍时外键 `ON DELETE SET NULL` 会保留生词并解绑。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VocabItem {
    pub id: String,
    pub word_or_phrase: String,
    pub phonetic: Option<String>,
    pub translation: String,
    pub context_sentence: Option<String>,
    pub book_id: Option<String>,
    pub chapter_index: Option<i64>,
    pub source_lang: String,
    pub target_lang: String,
    pub created_at: i64,
}

const HIGHLIGHT_COLUMNS: &str =
    "id, book_id, chapter_index, text, translation, note, color, anchor_json, created_at";

const VOCAB_COLUMNS: &str =
    "id, word_or_phrase, phonetic, translation, context_sentence, book_id, chapter_index, source_lang, target_lang, created_at";

fn map_highlight(row: &Row<'_>) -> rusqlite::Result<Highlight> {
    Ok(Highlight {
        id: row.get(0)?,
        book_id: row.get(1)?,
        chapter_index: row.get(2)?,
        text: row.get(3)?,
        translation: row.get(4)?,
        note: row.get(5)?,
        color: row.get(6)?,
        anchor_json: row.get(7)?,
        created_at: row.get(8)?,
    })
}

fn map_vocabulary(row: &Row<'_>) -> rusqlite::Result<VocabItem> {
    Ok(VocabItem {
        id: row.get(0)?,
        word_or_phrase: row.get(1)?,
        phonetic: row.get(2)?,
        translation: row.get(3)?,
        context_sentence: row.get(4)?,
        book_id: row.get(5)?,
        chapter_index: row.get(6)?,
        source_lang: row.get(7)?,
        target_lang: row.get(8)?,
        created_at: row.get(9)?,
    })
}

/// 空字符串归一为 NULL（用于「清空笔记/译文」的更新约定）。
fn non_empty_or_null(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

impl Db {
    /// 插入一条高亮（book_id 必须已存在，否则外键报错）。
    pub fn insert_highlight(&self, highlight: &Highlight) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO highlights (id, book_id, chapter_index, text, translation, note,
                                     color, anchor_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                highlight.id,
                highlight.book_id,
                highlight.chapter_index,
                highlight.text,
                highlight.translation,
                highlight.note,
                highlight.color,
                highlight.anchor_json,
                highlight.created_at,
            ],
        )?;
        Ok(())
    }

    /// 按 id 查询单条高亮；不存在时返回 None。
    pub fn get_highlight(&self, id: &str) -> AppResult<Option<Highlight>> {
        let conn = self.conn()?;
        let highlight = conn
            .query_row(
                &format!("SELECT {HIGHLIGHT_COLUMNS} FROM highlights WHERE id = ?1"),
                params![id],
                map_highlight,
            )
            .optional()?;
        Ok(highlight)
    }

    /// 列出高亮：可按书与章节动态过滤；最新的排在前面（created_at 相同按插入顺序倒序）。
    pub fn list_highlights(
        &self,
        book_id: Option<&str>,
        chapter_index: Option<i64>,
    ) -> AppResult<Vec<Highlight>> {
        let conn = self.conn()?;
        let mut sql = format!("SELECT {HIGHLIGHT_COLUMNS} FROM highlights");
        let mut conditions: Vec<&str> = Vec::new();
        let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
        if let Some(book_id) = book_id {
            conditions.push("book_id = ?");
            values.push(Box::new(book_id.to_string()));
        }
        if let Some(chapter_index) = chapter_index {
            conditions.push("chapter_index = ?");
            values.push(Box::new(chapter_index));
        }
        if !conditions.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&conditions.join(" AND "));
        }
        sql.push_str(" ORDER BY created_at DESC, rowid DESC");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), map_highlight)?;
        let mut highlights = Vec::new();
        for row in rows {
            highlights.push(row?);
        }
        Ok(highlights)
    }

    /// 局部更新高亮：仅更新 Some 字段；None 表示保持不变。
    ///
    /// note / translation 约定：`Some("")`（含纯空白）清空为 NULL，`Some(非空)` 存 trim 后的值。
    /// color 传 Some 时必须合法，否则返回 InvalidInput。记录不存在时返回 None。
    pub fn update_highlight(
        &self,
        id: &str,
        color: Option<&str>,
        note: Option<&str>,
        translation: Option<&str>,
    ) -> AppResult<Option<Highlight>> {
        if let Some(color) = color {
            if !is_valid_highlight_color(color) {
                return Err(AppError::InvalidInput(format!(
                    "不支持的高亮颜色 {color}（可选 yellow/mint/blue/pink）"
                )));
            }
        }
        {
            let conn = self.conn()?;
            let mut sets: Vec<&str> = Vec::new();
            let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
            if let Some(color) = color {
                sets.push("color = ?");
                values.push(Box::new(color.to_string()));
            }
            if let Some(note) = note {
                sets.push("note = ?");
                values.push(Box::new(non_empty_or_null(note)));
            }
            if let Some(translation) = translation {
                sets.push("translation = ?");
                values.push(Box::new(non_empty_or_null(translation)));
            }
            if !sets.is_empty() {
                let sql = format!("UPDATE highlights SET {} WHERE id = ?", sets.join(", "));
                values.push(Box::new(id.to_string()));
                conn.execute(&sql, rusqlite::params_from_iter(values))?;
            }
        }
        // 先释放连接锁再回读（Mutex 不可重入）。
        self.get_highlight(id)
    }

    /// 删除高亮；返回是否确有记录被删除（重复删除返回 false，不报错）。
    pub fn delete_highlight(&self, id: &str) -> AppResult<bool> {
        let conn = self.conn()?;
        let affected = conn.execute("DELETE FROM highlights WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    /// 插入一条生词（book_id 为 Some 时必须已存在，否则外键报错）。
    pub fn insert_vocabulary(&self, item: &VocabItem) -> AppResult<()> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO vocabulary (id, word_or_phrase, phonetic, translation, context_sentence,
                                     book_id, chapter_index, source_lang, target_lang, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                item.id,
                item.word_or_phrase,
                item.phonetic,
                item.translation,
                item.context_sentence,
                item.book_id,
                item.chapter_index,
                item.source_lang,
                item.target_lang,
                item.created_at,
            ],
        )?;
        Ok(())
    }

    /// 按 id 查询单条生词；不存在时返回 None。
    pub fn get_vocabulary(&self, id: &str) -> AppResult<Option<VocabItem>> {
        let conn = self.conn()?;
        let item = conn
            .query_row(
                &format!("SELECT {VOCAB_COLUMNS} FROM vocabulary WHERE id = ?1"),
                params![id],
                map_vocabulary,
            )
            .optional()?;
        Ok(item)
    }

    /// 列出生词：可按书过滤（None 表示全部，含已解绑的）；最新的排在前面。
    pub fn list_vocabulary(&self, book_id: Option<&str>) -> AppResult<Vec<VocabItem>> {
        let conn = self.conn()?;
        let mut sql = format!("SELECT {VOCAB_COLUMNS} FROM vocabulary");
        let mut values: Vec<Box<dyn rusqlite::types::ToSql>> = Vec::new();
        if let Some(book_id) = book_id {
            sql.push_str(" WHERE book_id = ?");
            values.push(Box::new(book_id.to_string()));
        }
        sql.push_str(" ORDER BY created_at DESC, rowid DESC");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(values), map_vocabulary)?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    /// 删除生词；返回是否确有记录被删除（重复删除返回 false，不报错）。
    pub fn delete_vocabulary(&self, id: &str) -> AppResult<bool> {
        let conn = self.conn()?;
        let affected = conn.execute("DELETE FROM vocabulary WHERE id = ?1", params![id])?;
        Ok(affected > 0)
    }

    /// 按「词 + 书」精确查找最近一条生词，用于幂等收藏。
    ///
    /// book_id 为 None 时只匹配未绑定书籍的生词（`IS` 为 NULL 安全比较）；
    /// 同词同书存在多条时取最新的一条。
    pub fn find_vocabulary(
        &self,
        word: &str,
        book_id: Option<&str>,
    ) -> AppResult<Option<VocabItem>> {
        let conn = self.conn()?;
        let item = conn
            .query_row(
                &format!(
                    "SELECT {VOCAB_COLUMNS} FROM vocabulary
                     WHERE word_or_phrase = ?1 AND book_id IS ?2
                     ORDER BY created_at DESC, rowid DESC LIMIT 1"
                ),
                params![word, book_id],
                map_vocabulary,
            )
            .optional()?;
        Ok(item)
    }

    /// 按 id 全字段更新生词内容（保留原 created_at，维持首次收藏时间）。
    /// 返回是否确有记录被更新。
    pub fn update_vocabulary(&self, item: &VocabItem) -> AppResult<bool> {
        let conn = self.conn()?;
        let affected = conn.execute(
            "UPDATE vocabulary SET
                 word_or_phrase   = ?2,
                 phonetic         = ?3,
                 translation      = ?4,
                 context_sentence = ?5,
                 book_id          = ?6,
                 chapter_index    = ?7,
                 source_lang      = ?8,
                 target_lang      = ?9
             WHERE id = ?1",
            params![
                item.id,
                item.word_or_phrase,
                item.phonetic,
                item.translation,
                item.context_sentence,
                item.book_id,
                item.chapter_index,
                item.source_lang,
                item.target_lang,
            ],
        )?;
        Ok(affected > 0)
    }
}

#[cfg(test)]
mod highlight_vocabulary_tests {
    use super::*;

    fn sample_book(id: &str) -> Book {
        Book {
            id: id.to_string(),
            title: format!("书 {id}"),
            author: "作者".to_string(),
            language: "en".to_string(),
            file_path: format!("D:/books/{id}.epub"),
            cover_path: None,
            total_chapters: 3,
            added_at: 100,
            last_opened_at: None,
        }
    }

    fn sample_highlight(id: &str, book_id: &str, chapter_index: i64, created_at: i64) -> Highlight {
        Highlight {
            id: id.to_string(),
            book_id: book_id.to_string(),
            chapter_index,
            text: format!("selected text {id}"),
            translation: Some(format!("译文 {id}")),
            note: None,
            color: "yellow".to_string(),
            anchor_json: r#"{"version":1}"#.to_string(),
            created_at,
        }
    }

    fn sample_vocab(id: &str, word: &str, book_id: Option<&str>, created_at: i64) -> VocabItem {
        VocabItem {
            id: id.to_string(),
            word_or_phrase: word.to_string(),
            phonetic: Some("/ˈwɜːd/".to_string()),
            translation: format!("释义 {id}"),
            context_sentence: Some(format!("This is a {word}.")),
            book_id: book_id.map(str::to_string),
            chapter_index: Some(0),
            source_lang: "en".to_string(),
            target_lang: "zh-CN".to_string(),
            created_at,
        }
    }

    #[test]
    fn highlight_insert_get_round_trip() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入书籍失败");
        let highlight = sample_highlight("h1", "b1", 1, 1000);
        db.insert_highlight(&highlight).expect("插入高亮失败");

        assert_eq!(db.get_highlight("h1").expect("查询失败"), Some(highlight));
        assert_eq!(db.get_highlight("不存在").expect("查询失败"), None);
    }

    #[test]
    fn highlight_list_filters_by_book_and_chapter() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        db.insert_book(&sample_book("b2")).expect("插入失败");
        db.insert_highlight(&sample_highlight("h1", "b1", 0, 100))
            .expect("插入失败");
        db.insert_highlight(&sample_highlight("h2", "b1", 1, 200))
            .expect("插入失败");
        db.insert_highlight(&sample_highlight("h3", "b2", 1, 300))
            .expect("插入失败");

        let ids =
            |items: Vec<Highlight>| -> Vec<String> { items.into_iter().map(|h| h.id).collect() };
        // 无过滤：全部，按 created_at 倒序
        assert_eq!(
            ids(db.list_highlights(None, None).expect("列出失败")),
            vec!["h3", "h2", "h1"]
        );
        // 按书过滤
        assert_eq!(
            ids(db.list_highlights(Some("b1"), None).expect("列出失败")),
            vec!["h2", "h1"]
        );
        // 按章节过滤
        assert_eq!(
            ids(db.list_highlights(None, Some(1)).expect("列出失败")),
            vec!["h3", "h2"]
        );
        // 书 + 章节组合
        assert_eq!(
            ids(db.list_highlights(Some("b1"), Some(1)).expect("列出失败")),
            vec!["h2"]
        );
        assert!(db
            .list_highlights(Some("b1"), Some(9))
            .expect("列出失败")
            .is_empty());
    }

    #[test]
    fn highlight_list_ties_break_by_insertion_order_desc() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        // created_at 相同：后插入的 rowid 更大，应排在前面
        db.insert_highlight(&sample_highlight("先插", "b1", 0, 100))
            .expect("插入失败");
        db.insert_highlight(&sample_highlight("后插", "b1", 0, 100))
            .expect("插入失败");
        let items = db.list_highlights(None, None).expect("列出失败");
        let ids: Vec<&str> = items.iter().map(|h| h.id.as_str()).collect();
        assert_eq!(ids, vec!["后插", "先插"]);
    }

    #[test]
    fn highlight_update_partial_fields_and_clear_convention() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        let mut original = sample_highlight("h1", "b1", 0, 100);
        original.note = Some("旧笔记".to_string());
        db.insert_highlight(&original).expect("插入失败");

        // 只改颜色：其余字段保持不变
        let updated = db
            .update_highlight("h1", Some("mint"), None, None)
            .expect("更新失败")
            .expect("高亮应存在");
        assert_eq!(updated.color, "mint");
        assert_eq!(updated.note, Some("旧笔记".to_string()));
        assert_eq!(updated.translation, original.translation);

        // Some(非空) 存值；Some("") 清空为 NULL
        let updated = db
            .update_highlight("h1", None, Some("新笔记"), Some(""))
            .expect("更新失败")
            .expect("高亮应存在");
        assert_eq!(updated.color, "mint", "None 字段不应变化");
        assert_eq!(updated.note, Some("新笔记".to_string()));
        assert_eq!(updated.translation, None, "Some(\"\") 应清空为 NULL");

        // Some(纯空白) 同样视为清空
        let updated = db
            .update_highlight("h1", None, Some("   "), None)
            .expect("更新失败")
            .expect("高亮应存在");
        assert_eq!(updated.note, None);

        // 全 None：原样返回
        let unchanged = db
            .update_highlight("h1", None, None, None)
            .expect("更新失败")
            .expect("高亮应存在");
        assert_eq!(unchanged, updated);
    }

    #[test]
    fn highlight_update_rejects_invalid_color() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        db.insert_highlight(&sample_highlight("h1", "b1", 0, 100))
            .expect("插入失败");

        // 历史遗留的 amber 也不允许写入
        for bad in ["amber", "red", ""] {
            let err = db
                .update_highlight("h1", Some(bad), None, None)
                .expect_err("非法颜色应报错");
            assert_eq!(err.kind(), "invalid_input");
        }
        assert_eq!(
            db.get_highlight("h1")
                .expect("查询失败")
                .expect("应存在")
                .color,
            "yellow",
            "非法更新不应改动数据"
        );
    }

    #[test]
    fn highlight_update_missing_returns_none() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        assert_eq!(
            db.update_highlight("ghost", Some("blue"), None, None)
                .expect("不应报数据库错误"),
            None
        );
    }

    #[test]
    fn highlight_delete_is_idempotent() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        db.insert_highlight(&sample_highlight("h1", "b1", 0, 100))
            .expect("插入失败");

        assert!(db.delete_highlight("h1").expect("删除失败"));
        assert!(!db.delete_highlight("h1").expect("重复删除不应报错"));
        assert_eq!(db.get_highlight("h1").expect("查询失败"), None);
    }

    #[test]
    fn deleting_book_cascades_highlights() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        db.insert_book(&sample_book("b2")).expect("插入失败");
        db.insert_highlight(&sample_highlight("h1", "b1", 0, 100))
            .expect("插入失败");
        db.insert_highlight(&sample_highlight("h2", "b2", 0, 200))
            .expect("插入失败");

        db.delete_book("b1").expect("删除书籍失败");
        assert_eq!(db.get_highlight("h1").expect("查询失败"), None);
        let remaining = db.list_highlights(None, None).expect("列出失败");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "h2", "其他书的高亮不受影响");
    }

    #[test]
    fn vocabulary_insert_get_list_round_trip() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        db.insert_book(&sample_book("b2")).expect("插入失败");
        let v1 = sample_vocab("v1", "apple", Some("b1"), 100);
        let v2 = sample_vocab("v2", "banana", Some("b2"), 200);
        let v3 = sample_vocab("v3", "cherry", None, 300);
        db.insert_vocabulary(&v1).expect("插入失败");
        db.insert_vocabulary(&v2).expect("插入失败");
        db.insert_vocabulary(&v3).expect("插入失败");

        assert_eq!(db.get_vocabulary("v1").expect("查询失败"), Some(v1.clone()));
        assert_eq!(db.get_vocabulary("不存在").expect("查询失败"), None);

        // 全部：created_at 倒序，含未绑定书籍的条目
        let all = db.list_vocabulary(None).expect("列出失败");
        let ids: Vec<&str> = all.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, vec!["v3", "v2", "v1"]);
        // 按书过滤
        let b1 = db.list_vocabulary(Some("b1")).expect("列出失败");
        assert_eq!(b1, vec![v1]);
    }

    #[test]
    fn vocabulary_find_is_scoped_by_book_for_idempotent_save() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        db.insert_book(&sample_book("b2")).expect("插入失败");
        db.insert_vocabulary(&sample_vocab("v1", "apple", Some("b1"), 100))
            .expect("插入失败");
        db.insert_vocabulary(&sample_vocab("v2", "apple", Some("b2"), 200))
            .expect("插入失败");
        db.insert_vocabulary(&sample_vocab("v3", "apple", None, 300))
            .expect("插入失败");

        // 同词不同书互不干扰
        assert_eq!(
            db.find_vocabulary("apple", Some("b1"))
                .expect("查找失败")
                .expect("应命中")
                .id,
            "v1"
        );
        assert_eq!(
            db.find_vocabulary("apple", Some("b2"))
                .expect("查找失败")
                .expect("应命中")
                .id,
            "v2"
        );
        // book_id 为 None 只匹配未绑定的
        assert_eq!(
            db.find_vocabulary("apple", None)
                .expect("查找失败")
                .expect("应命中")
                .id,
            "v3"
        );
        assert_eq!(
            db.find_vocabulary("不存在的词", Some("b1"))
                .expect("查找失败"),
            None
        );
    }

    #[test]
    fn vocabulary_find_returns_latest_when_duplicated() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        db.insert_vocabulary(&sample_vocab("旧", "apple", Some("b1"), 100))
            .expect("插入失败");
        db.insert_vocabulary(&sample_vocab("新", "apple", Some("b1"), 200))
            .expect("插入失败");
        assert_eq!(
            db.find_vocabulary("apple", Some("b1"))
                .expect("查找失败")
                .expect("应命中")
                .id,
            "新"
        );
    }

    #[test]
    fn vocabulary_update_rewrites_all_content_fields() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        db.insert_book(&sample_book("b2")).expect("插入失败");
        db.insert_vocabulary(&sample_vocab("v1", "apple", Some("b1"), 100))
            .expect("插入失败");

        let updated = VocabItem {
            id: "v1".to_string(),
            word_or_phrase: "apple pie".to_string(),
            phonetic: None,
            translation: "苹果派".to_string(),
            context_sentence: None,
            book_id: Some("b2".to_string()),
            chapter_index: Some(5),
            source_lang: "en".to_string(),
            target_lang: "ja".to_string(),
            created_at: 999, // 更新不应改动 created_at
        };
        assert!(db.update_vocabulary(&updated).expect("更新失败"));

        let loaded = db.get_vocabulary("v1").expect("查询失败").expect("应存在");
        assert_eq!(loaded.word_or_phrase, "apple pie");
        assert_eq!(loaded.phonetic, None);
        assert_eq!(loaded.translation, "苹果派");
        assert_eq!(loaded.context_sentence, None);
        assert_eq!(loaded.book_id, Some("b2".to_string()));
        assert_eq!(loaded.chapter_index, Some(5));
        assert_eq!(loaded.target_lang, "ja");
        assert_eq!(loaded.created_at, 100, "created_at 应保留首次收藏时间");

        assert!(!db
            .update_vocabulary(&sample_vocab("ghost", "x", None, 1))
            .expect("更新不存在记录不应报错"));
    }

    #[test]
    fn vocabulary_delete_is_idempotent() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_vocabulary(&sample_vocab("v1", "apple", None, 100))
            .expect("插入失败");
        assert!(db.delete_vocabulary("v1").expect("删除失败"));
        assert!(!db.delete_vocabulary("v1").expect("重复删除不应报错"));
        assert_eq!(db.get_vocabulary("v1").expect("查询失败"), None);
    }

    #[test]
    fn deleting_book_sets_vocabulary_book_id_null() {
        let db = Db::open_in_memory().expect("应能打开内存数据库");
        db.insert_book(&sample_book("b1")).expect("插入失败");
        db.insert_vocabulary(&sample_vocab("v1", "apple", Some("b1"), 100))
            .expect("插入失败");

        db.delete_book("b1").expect("删除书籍失败");
        let loaded = db
            .get_vocabulary("v1")
            .expect("查询失败")
            .expect("生词应保留");
        assert_eq!(loaded.book_id, None, "ON DELETE SET NULL 应解绑");
        assert_eq!(loaded.word_or_phrase, "apple");
        assert_eq!(loaded.translation, "释义 v1");
        // 解绑后仍可按 None 作用域找到（幂等收藏语义一致）
        assert_eq!(
            db.find_vocabulary("apple", None)
                .expect("查找失败")
                .expect("应命中")
                .id,
            "v1"
        );
    }

    #[test]
    fn highlight_and_vocab_serialize_camel_case() {
        let highlight = sample_highlight("h1", "b1", 2, 1234);
        let value = serde_json::to_value(&highlight).expect("序列化失败");
        for key in [
            "id",
            "bookId",
            "chapterIndex",
            "text",
            "translation",
            "note",
            "color",
            "anchorJson",
            "createdAt",
        ] {
            assert!(value.get(key).is_some(), "缺少 camelCase 字段 {key}");
        }
        assert_eq!(value["bookId"], "b1");
        assert_eq!(value["chapterIndex"], 2);
        // 反序列化往返一致
        let back: Highlight = serde_json::from_value(value).expect("反序列化失败");
        assert_eq!(back, highlight);

        let vocab = sample_vocab("v1", "apple", Some("b1"), 5678);
        let value = serde_json::to_value(&vocab).expect("序列化失败");
        for key in [
            "id",
            "wordOrPhrase",
            "phonetic",
            "translation",
            "contextSentence",
            "bookId",
            "chapterIndex",
            "sourceLang",
            "targetLang",
            "createdAt",
        ] {
            assert!(value.get(key).is_some(), "缺少 camelCase 字段 {key}");
        }
        let back: VocabItem = serde_json::from_value(value).expect("反序列化失败");
        assert_eq!(back, vocab);
    }
}
