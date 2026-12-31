use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    pub id: String,
    pub name: String,
    pub phone_number: Option<String>,
    pub avatar_hex: String,
    pub is_self: bool,
    #[serde(default)]
    pub blocked: bool,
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
    pub archived: bool,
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
    #[serde(default)]
    pub view_once: bool,
    #[serde(default)]
    pub viewed_at_ms: Option<i64>,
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
pub struct PollOption {
    pub text: String,
    #[serde(default)]
    pub voter_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Poll {
    pub question: String,
    #[serde(default)]
    pub options: Vec<PollOption>,
    #[serde(default)]
    pub allow_multiple: bool,
    #[serde(default)]
    pub closed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkPreview {
    pub url: String,
    pub domain: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageBody {
    Text(String),
    Picture(PictureAttachment),
    Sticker(StickerRef),
    File(FileAttachment),
    VoiceNote(VoiceNoteAttachment),
    Poll(Poll),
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
            Self::Poll(poll) => {
                if poll.closed {
                    format!("📊 Poll (closed): {}", poll.question)
                } else {
                    format!("📊 Poll: {}", poll.question)
                }
            }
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
            Self::Poll(poll) => {
                let mut parts = vec!["poll".to_string(), poll.question.clone()];
                parts.extend(poll.options.iter().map(|opt| opt.text.clone()));
                parts.join(" ")
            }
        }
    }

    pub fn kind_str(&self) -> &'static str {
        match self {
            Self::Text(_) => "text",
            Self::Picture(_) => "picture",
            Self::Sticker(_) => "sticker",
            Self::File(_) => "file",
            Self::VoiceNote(_) => "voice_note",
            Self::Poll(_) => "poll",
        }
    }
}

fn trim_url_trailing_punctuation(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim_end_matches(['.', ',', '!', '?', ';', ':', ']', '}']);
        if trimmed.len() != s.len() {
            s = trimmed;
            continue;
        }
        if let Some(without_paren) = s.strip_suffix(')') {
            let open = s.matches('(').count();
            let close = s.matches(')').count();
            if close > open {
                s = without_paren;
                continue;
            }
        }
        break;
    }
    s
}

/// Extracts all `http://` and `https://` URLs from text, stripping trailing
/// punctuation (`.,!?;:)`) while preserving balanced parentheses.
pub fn extract_urls(text: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let mut cursor = 0;

    while cursor < text.len() {
        let slice = &text[cursor..];
        let https = slice.find("https://").map(|i| (i, "https://".len()));
        let http = slice.find("http://").map(|i| (i, "http://".len()));
        let Some((rel_start, scheme_len)) = (match (https, http) {
            (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }) else {
            break;
        };

        let start = cursor + rel_start;
        if let Some(prev) = text[..start].chars().next_back()
            && prev.is_ascii_alphanumeric()
        {
            cursor = start + scheme_len;
            continue;
        }

        let rest = &text[start..];
        let end = rest
            .char_indices()
            .find(|(_, ch)| ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\''))
            .map(|(idx, _)| idx)
            .unwrap_or(rest.len());
        let raw = trim_url_trailing_punctuation(&rest[..end]);
        cursor = start + end.max(scheme_len);

        let Some(after_scheme) = raw
            .strip_prefix("https://")
            .or_else(|| raw.strip_prefix("http://"))
        else {
            continue;
        };
        let host_end = after_scheme
            .find(['/', '?', '#'])
            .unwrap_or(after_scheme.len());
        if !after_scheme[..host_end].is_empty() {
            urls.push(raw.to_string());
        }
    }

    urls
}

/// Deterministically extracts a link preview from the first URL in a text message.
pub fn extract_link_preview(body: &MessageBody) -> Option<LinkPreview> {
    let MessageBody::Text(text) = body else {
        return None;
    };
    link_preview_from_text(text)
}

pub fn link_preview_from_text(text: &str) -> Option<LinkPreview> {
    let https = text.find("https://");
    let http = text.find("http://");
    let start = match (https, http) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return None,
    };
    let rest = &text[start..];
    let end = rest
        .char_indices()
        .find(|(_, ch)| ch.is_whitespace() || matches!(ch, '<' | '>' | '"' | '\''))
        .map(|(idx, _)| idx)
        .unwrap_or(rest.len());
    let raw = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}']);
    let after_scheme = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))?;
    let host_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let host = &after_scheme[..host_end];
    if host.is_empty() {
        return None;
    }
    let domain = host.to_ascii_lowercase();
    let path_and_rest = &after_scheme[host_end..];
    let path = path_and_rest.split(['?', '#']).next().unwrap_or("");
    let title = path
        .split('/')
        .rev()
        .find(|segment| !segment.is_empty())
        .map(|segment| {
            let spaced = segment.replace(['-', '_'], " ");
            spaced
                .split_whitespace()
                .map(|word| {
                    let mut chars = word.chars();
                    match chars.next() {
                        Some(first) => {
                            format!("{}{}", first.to_uppercase(), chars.as_str())
                        }
                        None => String::new(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| domain.clone());
    Some(LinkPreview {
        url: raw.to_string(),
        domain,
        title,
    })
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
    #[serde(default)]
    pub forwarded: bool,
    #[serde(default)]
    pub link_preview: Option<LinkPreview>,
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
