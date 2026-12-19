use serde::{Serialize, Serializer};

/// 统一错误类型：所有 Tauri 命令都以 `AppError` 向前端返回可读的结构化错误。
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("数据库错误：{0}")]
    Database(String),
    #[error("EPUB 解析错误：{0}")]
    Epub(String),
    #[error("网络请求失败：{0}")]
    Network(String),
    #[error("翻译服务错误：{0}")]
    Translate(String),
    #[error("文件读写失败：{0}")]
    Io(String),
    #[error("未找到：{0}")]
    NotFound(String),
    #[error("参数无效：{0}")]
    InvalidInput(String),
}

impl AppError {
    /// 错误类别，便于前端按类型做不同提示。
    pub fn kind(&self) -> &'static str {
        match self {
            AppError::Database(_) => "database",
            AppError::Epub(_) => "epub",
            AppError::Network(_) => "network",
            AppError::Translate(_) => "translate",
            AppError::Io(_) => "io",
            AppError::NotFound(_) => "not_found",
            AppError::InvalidInput(_) => "invalid_input",
        }
    }
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        #[derive(Serialize)]
        struct Payload<'a> {
            kind: &'a str,
            message: String,
        }

        let payload = Payload {
            kind: self.kind(),
            message: self.to_string(),
        };
        payload.serialize(serializer)
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        AppError::Database(err.to_string())
    }
}

impl From<std::io::Error> for AppError {
    fn from(err: std::io::Error) -> Self {
        AppError::Io(err.to_string())
    }
}

impl From<reqwest::Error> for AppError {
    fn from(err: reqwest::Error) -> Self {
        AppError::Network(err.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_kind_and_message() {
        let err = AppError::NotFound("《示例书》".into());
        let value = serde_json::to_value(&err).expect("AppError 应可序列化");
        assert_eq!(value["kind"], "not_found");
        assert_eq!(value["message"], "未找到：《示例书》");
    }

    #[test]
    fn kind_matches_variant() {
        assert_eq!(AppError::Epub("x".into()).kind(), "epub");
        assert_eq!(AppError::Network("x".into()).kind(), "network");
        assert_eq!(AppError::Translate("x".into()).kind(), "translate");
        assert_eq!(AppError::Database("x".into()).kind(), "database");
        assert_eq!(AppError::Io("x".into()).kind(), "io");
        assert_eq!(AppError::InvalidInput("x".into()).kind(), "invalid_input");
    }
}
