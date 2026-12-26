//! 分层错误定义：库层使用结构化错误，入口层用 `anyhow` 补充上下文。

use thiserror::Error;

/// Picasa 核心与平台层统一错误类型。
#[derive(Debug, Error)]
pub enum PicasaError {
    #[error("图像解码失败：{0}")]
    ImageDecode(String),

    #[error("权限不足：{0}")]
    Permission(String),

    #[error("文件系统操作失败：{0}")]
    Io(#[from] std::io::Error),

    #[error("配置错误：{0}")]
    Config(String),

    #[error("不支持的格式：{0}")]
    UnsupportedFormat(String),

    #[error("图像编辑失败：{0}")]
    Edit(String),

    #[error("AI 识别失败：{0}")]
    Vision(String),

    #[error("剪贴板操作失败：{0}")]
    Clipboard(String),

    #[error("内部状态错误：{0}")]
    State(String),
}

pub type Result<T> = std::result::Result<T, PicasaError>;
