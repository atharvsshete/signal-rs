pub mod controller;
pub mod desktop_import;
pub mod emoji;
pub mod error;
pub mod media;
pub mod models;
pub mod service;
pub mod stickers;
pub mod storage;
pub mod sync;
pub mod theme;

pub use controller::{ActivePicker, AppController, NotificationEvent};
pub use desktop_import::{
    DesktopImportReport, decrypt_electron_safe_storage, import_signal_desktop_db,
    read_signal_desktop_plaintext_key, resolve_signal_desktop_key,
};
pub use emoji::{EmojiCatalog, EmojiCategory, EmojiEntry, QUICK_REACTIONS};
pub use error::{CoreError, CoreResult};
pub use media::{MediaLimits, MediaStore, generate_sample_png, validate_image_bytes};
pub use models::{
    Chat, ChatKind, Contact, DeliveryStatus, FileAttachment, ImageFormat, LinkPreview, Message,
    MessageBody, PictureAttachment, Poll, PollOption, Reaction, ReplyQuote, SafetyNumber,
    SearchHit, StickerRef, VoiceNoteAttachment, extract_link_preview, extract_urls,
    link_preview_from_text,
};
pub use service::{
    AttachmentCdnMetadata, IncomingEvent, LocalSignalService, PresageConfig, PresageServiceHook,
    SignalService,
};
pub use stickers::{Sticker, StickerPack, StickerRegistry, parse_signal_sticker_pack_url};
pub use storage::{AppPaths, LocalStore, load_or_create_db_key};
pub use sync::{
    LinkState, SyncDelta, SyncReport, SyncStatus, provisioning_uri, render_qr_ascii,
    start_link_state,
};
pub use theme::{AmoledPalette, ChatColorPreset, ContrastReport, Rgb};
