use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("invalid or unsupported image: {0}")]
    InvalidImage(String),

    #[error("image size {actual} bytes exceeds maximum {max} bytes")]
    ImageTooLarge { actual: u64, max: u64 },

    #[error("image dimensions {width}x{height} exceed maximum {max_width}x{max_height}")]
    ImageDimensionsExceeded {
        width: u32,
        height: u32,
        max_width: u32,
        max_height: u32,
    },

    #[error("media attachment not found: {0}")]
    MediaNotFound(String),

    #[error("chat not found: {0}")]
    ChatNotFound(String),

    #[error("message not found: {0}")]
    MessageNotFound(String),

    #[error("sticker pack not found: {0}")]
    StickerPackNotFound(String),

    #[error("sticker not found: {pack_id}/{sticker_id}")]
    StickerNotFound { pack_id: String, sticker_id: String },

    #[error("signal service error: {0}")]
    Service(String),

    #[error("storage error: {0}")]
    Storage(String),
}

pub type CoreResult<T> = Result<T, CoreError>;
