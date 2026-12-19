pub mod commands;
pub mod db;
pub mod epub;
pub mod error;
pub mod export;
pub mod translator;

use std::path::PathBuf;
use std::sync::Arc;

use tauri::Manager;

use crate::db::Db;
use crate::epub::protocol::{handle_request, EPUB_SCHEME};

/// 全局应用状态：SQLite 连接、数据库路径、EPUB 导入目录与翻译编排器，由 Tauri 托管。
pub struct AppState {
    pub db: Db,
    pub db_path: PathBuf,
    /// 导入的 EPUB 副本目录（`<app_data_dir>/books`）。
    pub books_dir: PathBuf,
    /// 多语言免费划词翻译编排器（Bing 中国/Google/Bing/MyMemory + 可选 LibreTranslate + 免费词典）。
    pub translator: Arc<translator::Translator>,
}

pub fn run() {
    tauri::Builder::default()
        // 原生文件选择对话框（书架“导入 EPUB”按钮）
        .plugin(tauri_plugin_dialog::init())
        // 自定义协议：epub://（macOS/Linux）或 http://epub.localhost（Windows）
        .register_uri_scheme_protocol(EPUB_SCHEME, |context, request| {
            handle_request(context.app_handle(), request)
        })
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let db_path = data_dir.join("lumiread.db");
            let books_dir = data_dir.join("books");
            std::fs::create_dir_all(&books_dir)?;
            let db = Db::open(&db_path)?;
            // 只构造 HTTP 客户端与 provider 实例，不发起任何网络请求。
            let translator = Arc::new(translator::Translator::production()?);
            app.manage(AppState {
                db,
                db_path,
                books_dir,
                translator,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_info,
            commands::import_epub,
            commands::list_books,
            commands::delete_book,
            commands::get_book_toc,
            commands::get_book_spine,
            commands::save_progress,
            commands::get_progress,
            commands::list_progress,
            commands::get_setting,
            commands::set_setting,
            commands::translate_text,
            commands::get_supported_languages,
            // 阶段四：高亮 / 生词本 / 导出
            commands::create_highlight,
            commands::list_highlights,
            commands::update_highlight,
            commands::delete_highlight,
            commands::add_vocabulary,
            commands::list_vocabulary,
            commands::delete_vocabulary,
            commands::get_book,
            commands::export_markdown,
            commands::export_anki,
        ])
        .run(tauri::generate_context!())
        .expect("启动 LumiRead 失败");
}
