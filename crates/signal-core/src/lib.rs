pub mod controller;
pub mod emoji;
pub mod error;
pub mod media;
pub mod models;
pub mod service;
pub mod stickers;
pub mod storage;
pub mod sync;
pub mod theme;

pub use controller::{ActivePicker, AppController};
pub use emoji::{EmojiCatalog, EmojiCategory, EmojiEntry, QUICK_REACTIONS};
pub use error::{CoreError, CoreResult};
pub use media::{MediaLimits, MediaStore, generate_sample_png, validate_image_bytes};
pub use models::{
    Chat, ChatKind, Contact, DeliveryStatus, ImageFormat, Message, MessageBody, PictureAttachment,
    Reaction, SearchHit, StickerRef,
};
pub use service::{
    IncomingEvent, LocalSignalService, PresageConfig, PresageServiceHook, SignalService,
};
pub use stickers::{Sticker, StickerPack, StickerRegistry};
pub use storage::{AppPaths, LocalStore};
pub use sync::{
    LinkState, SyncDelta, SyncReport, SyncStatus, provisioning_uri, render_qr_ascii,
    start_link_state,
};
pub use theme::{AmoledPalette, ContrastReport, Rgb};
