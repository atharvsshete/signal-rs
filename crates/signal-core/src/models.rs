use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    pub id: String,
    pub name: String,
    pub phone_number: Option<String>,
    pub avatar_hex: String,
    pub is_self: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChatKind {
    Direct { peer_id: String },
    Group { member_ids: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub kind: ChatKind,
    pub unread_count: u32,
    pub last_message_preview: Option<String>,
    pub last_message_at: Option<i64>,
    pub avatar_hex: String,
    pub pinned: bool,
    pub muted: bool,
    #[serde(default)]
    pub disappearing_timer_secs: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyQuote {
    pub message_id: String,
    pub sender_name: String,
    pub preview_text: String,
}

impl Chat {
    pub fn is_group(&self) -> bool {
        matches!(self.kind, ChatKind::Group { .. })
    }

    pub fn initials(&self) -> String {
        let mut chars = self
            .title
            .split_whitespace()
            .filter_map(|part| part.chars().next());
        let first = chars.next().unwrap_or('?');
        let second = chars.next();
        match second {
            Some(c) => format!("{}{}", first.to_uppercase(), c.to_uppercase()),
            None => first.to_uppercase().to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Webp,
    Gif,
}

impl ImageFormat {
    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
            Self::Gif => "image/gif",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Gif => "gif",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::Webp => "WebP",
            Self::Gif => "GIF",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PictureAttachment {
    pub hash: String,
    pub filename: String,
    pub format: ImageFormat,
    pub width: u32,
    pub height: u32,
    pub size_bytes: u64,
    pub caption: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileAttachment {
    pub hash: String,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceNoteAttachment {
    pub hash: String,
    pub filename: String,
    pub duration_secs: u32,
    pub size_bytes: u64,
    pub waveform: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StickerRef {
    pub pack_id: String,
    pub sticker_id: String,
    pub emoji: String,
    pub label: String,
    pub accent_hex: String,
    pub image_hash: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageBody {
    Text(String),
    Picture(PictureAttachment),
    Sticker(StickerRef),
    File(FileAttachment),
    VoiceNote(VoiceNoteAttachment),
}

impl MessageBody {
    pub fn preview_text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Picture(pic) => match &pic.caption {
                Some(cap) if !cap.trim().is_empty() => format!("📷 {cap}"),
                _ => format!("📷 Photo ({}×{})", pic.width, pic.height),
            },
            Self::Sticker(sticker) => format!("{} Sticker: {}", sticker.emoji, sticker.label),
            Self::File(file) => format!("📎 {}", file.filename),
            Self::VoiceNote(voice) => format!("🎤 Voice note ({}s)", voice.duration_secs),
        }
    }

    pub fn searchable_text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Picture(pic) => {
                let cap = pic.caption.as_deref().unwrap_or("");
                format!("{} {} {}", pic.filename, pic.format.display_name(), cap)
                    .trim()
                    .to_string()
            }
            Self::Sticker(sticker) => {
                format!("{} {} sticker", sticker.label, sticker.emoji)
            }
            Self::File(file) => format!("{} {} {}", file.filename, file.mime_type, file.size_bytes),
            Self::VoiceNote(voice) => format!(
                "{} voice note {} seconds",
                voice.filename, voice.duration_secs
            ),
        }
    }

    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::Text(_) => "text",
            Self::Picture(_) => "picture",
            Self::Sticker(_) => "sticker",
            Self::File(_) => "file",
            Self::VoiceNote(_) => "voice_note",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reaction {
    pub emoji: String,
    pub sender_id: String,
    pub timestamp_ms: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeliveryStatus {
    Sending,
    Sent,
    Delivered,
    Read,
    Failed,
}

impl DeliveryStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sending => "sending",
            Self::Sent => "sent",
            Self::Delivered => "delivered",
            Self::Read => "read",
            Self::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "sending" => Self::Sending,
            "sent" => Self::Sent,
            "delivered" => Self::Delivered,
            "read" => Self::Read,
            "failed" => Self::Failed,
            _ => Self::Sent,
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Self::Sending => "○",
            Self::Sent => "✓",
            Self::Delivered => "✓✓",
            Self::Read => "✓✓",
            Self::Failed => "!",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub chat_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub timestamp_ms: i64,
    pub body: MessageBody,
    pub reactions: Vec<Reaction>,
    pub status: DeliveryStatus,
    pub is_outgoing: bool,
    #[serde(default)]
    pub reply_to: Option<ReplyQuote>,
    #[serde(default)]
    pub edited_at_ms: Option<i64>,
    #[serde(default)]
    pub deleted: bool,
    #[serde(default)]
    pub expires_at_ms: Option<i64>,
}

/// Signal Desktop-style safety number for verifying a chat peer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetyNumber {
    /// 60 decimal digits.
    pub digits: String,
    /// 12 groups of 5 digits, matching Signal's safety number grid.
    pub groups: Vec<String>,
    /// Whether the user has marked this chat as verified.
    pub verified: bool,
}

impl SafetyNumber {
    pub fn from_digits(digits: String, verified: bool) -> Self {
        let groups = digits
            .as_bytes()
            .chunks(5)
            .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
            .collect();
        Self {
            digits,
            groups,
            verified,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub message_id: String,
    pub chat_id: String,
    pub chat_title: String,
    pub sender_name: String,
    pub snippet: String,
    pub timestamp_ms: i64,
}
