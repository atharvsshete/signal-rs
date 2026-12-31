use std::collections::HashMap;
use std::fs;
use std::path::Path;

use chrono::Utc;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::emoji::{EmojiCatalog, EmojiCategory};
use crate::error::{CoreError, CoreResult};
use crate::media::{MediaStore, generate_sample_png};
use crate::models::{
    Chat, ChatKind, Contact, DeliveryStatus, Message, MessageBody, PictureAttachment, Poll,
    PollOption, Reaction, ReplyQuote, SafetyNumber, SearchHit, VoiceNoteAttachment,
    extract_link_preview,
};
use crate::service::{IncomingEvent, LocalSignalService, SignalService};
use crate::stickers::{StickerPack, StickerRegistry};
use crate::storage::LocalStore;
use crate::sync::{LinkState, SyncDelta, SyncReport, SyncStatus, start_link_state};
use crate::theme::{AmoledPalette, ChatColorPreset, Rgb};

const META_LINK_STATE: &str = "link_state";
const META_SYNC_STATUS: &str = "sync_status";
const META_SYNC_CURSOR: &str = "sync_cursor";
const META_LAST_SYNC_MS: &str = "last_sync_ms";
const META_READ_RECEIPTS_ENABLED: &str = "read_receipts_enabled";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivePicker {
    None,
    Emoji,
    Sticker,
    Reaction { message_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationEvent {
    pub chat_id: String,
    pub chat_title: String,
    pub sender_name: String,
    pub preview: String,
}

/// UI-agnostic application controller shared by both Iced and GPUI frontends.
pub struct AppController {
    pub store: LocalStore,
    pub media: MediaStore,
    pub service: Box<dyn SignalService>,
    pub stickers: StickerRegistry,
    pub emojis: EmojiCatalog,
    pub palette: AmoledPalette,

    pub self_contact: Contact,
    pub active_chat_id: Option<String>,
    pub composer_text: String,
    pub pending_picture: Option<PictureAttachment>,
    pub active_picker: ActivePicker,
    pub emoji_category: EmojiCategory,
    pub emoji_query: String,
    pub selected_sticker_pack_id: String,
    pub search_query: String,
    pub search_results: Vec<SearchHit>,
    pub status_banner: Option<String>,
    pub link_state: LinkState,
    pub sync_status: SyncStatus,
    clock_offset_ms: i64,
    pub reply_target: Option<ReplyQuote>,
    pub typing_peers: HashMap<String, Vec<String>>,
    pub read_receipts_enabled: bool,
    pending_notifications: Vec<NotificationEvent>,
}

impl AppController {
    pub fn new(
        store: LocalStore,
        media: MediaStore,
        service: Box<dyn SignalService>,
        self_contact: Contact,
    ) -> CoreResult<Self> {
        store.upsert_contact(&self_contact)?;
        let stickers = StickerRegistry::with_builtins();
        let selected_sticker_pack_id = stickers
            .packs()
            .first()
            .map(|p| p.id.clone())
            .unwrap_or_default();

        Ok(Self {
            store,
            media,
            service,
            stickers,
            emojis: EmojiCatalog::new(),
            palette: AmoledPalette::amoled(),
            self_contact,
            active_chat_id: None,
            composer_text: String::new(),
            pending_picture: None,
            active_picker: ActivePicker::None,
            emoji_category: EmojiCategory::Smileys,
            emoji_query: String::new(),
            selected_sticker_pack_id,
            search_query: String::new(),
            search_results: Vec::new(),
            status_banner: None,
            link_state: LinkState::Unlinked,
            sync_status: SyncStatus::Idle,
            clock_offset_ms: 0,
            reply_target: None,
            typing_peers: HashMap::new(),
            read_receipts_enabled: true,
            pending_notifications: Vec::new(),
        })
    }

    fn default_self_contact() -> Contact {
        Contact {
            id: "self".into(),
            name: "You".into(),
            phone_number: Some("+1-555-0100".into()),
            avatar_hex: "#2C6BED".into(),
            is_self: true,
            blocked: false,
        }
    }

    pub fn new_in_memory(media_root: impl AsRef<Path>) -> CoreResult<Self> {
        let store = LocalStore::open_in_memory()?;
        let media = MediaStore::new(media_root)?;
        let service = Box::new(LocalSignalService::new());
        Self::new(store, media, service, Self::default_self_contact())
    }

    /// Opens (or creates) the persistent SQLite database and media directory at
    /// `data_dir`. Demo chats are seeded only when the database has zero chats.
    pub fn open_persistent(data_dir: impl AsRef<Path>) -> CoreResult<Self> {
        let data_dir = data_dir.as_ref();
        fs::create_dir_all(data_dir)?;
        let store = LocalStore::open(data_dir.join("signal.db"))?;
        let media = MediaStore::new(data_dir.join("media"))?;
        let service = Box::new(LocalSignalService::new());
        let mut ctrl = Self::new(store, media, service, Self::default_self_contact())?;
        let existing_chats = ctrl.store.list_chats()?;
        if existing_chats.is_empty() {
            ctrl.seed_demo_data()?;
        } else {
            ctrl.active_chat_id = existing_chats.first().map(|c| c.id.clone());
        }
        ctrl.restore_sync_state()?;
        ctrl.restore_active_draft();
        Ok(ctrl)
    }

    pub fn open_encrypted_persistent(data_dir: impl AsRef<Path>, key: &str) -> CoreResult<Self> {
        let data_dir = data_dir.as_ref();
        fs::create_dir_all(data_dir)?;
        let store = LocalStore::open_encrypted(data_dir.join("signal.db"), key)?;
        let media = MediaStore::new(data_dir.join("media"))?;
        let service = Box::new(LocalSignalService::new());
        let mut ctrl = Self::new(store, media, service, Self::default_self_contact())?;
        let existing_chats = ctrl.store.list_chats()?;
        if existing_chats.is_empty() {
            ctrl.seed_demo_data()?;
        } else {
            ctrl.active_chat_id = existing_chats.first().map(|c| c.id.clone());
        }
        ctrl.restore_sync_state()?;
        ctrl.restore_active_draft();
        Ok(ctrl)
    }

    fn restore_active_draft(&mut self) {
        if let Some(active_id) = self.active_chat_id.clone()
            && let Some(draft) = self.draft_for_chat(&active_id)
        {
            self.composer_text = draft;
        }
    }

    fn restore_sync_state(&mut self) -> CoreResult<()> {
        if let Some(raw) = self.store.get_sync_meta(META_READ_RECEIPTS_ENABLED)? {
            self.read_receipts_enabled = raw != "false";
        }
        if let Some(raw) = self.store.get_sync_meta(META_LINK_STATE)? {
            self.link_state = serde_json::from_str::<LinkState>(&raw)?;
        }
        if let Some(raw) = self.store.get_sync_meta(META_SYNC_STATUS)? {
            self.sync_status = serde_json::from_str::<SyncStatus>(&raw)?;
        } else if let (Some(last_sync_ms), Some(cursor)) = (
            self.store
                .get_sync_meta(META_LAST_SYNC_MS)?
                .and_then(|raw| raw.parse::<i64>().ok()),
            self.store
                .get_sync_meta(META_SYNC_CURSOR)?
                .and_then(|raw| raw.parse::<u64>().ok()),
        ) {
            self.sync_status = SyncStatus::Synced {
                last_sync_ms,
                cursor,
            };
        }
        Ok(())
    }

    /// Creates a pre-populated in-memory controller with 1:1 chats, a group chat,
    /// sample picture attachment, stickers, reactions, and unread count for instant UI preview.
    pub fn with_demo_data(media_root: impl AsRef<Path>) -> CoreResult<Self> {
        let mut ctrl = Self::new_in_memory(media_root)?;
        ctrl.seed_demo_data()?;
        Ok(ctrl)
    }

    fn seed_demo_data(&mut self) -> CoreResult<()> {
        let base_ts = Utc::now().timestamp_millis() - 3_600_000;

        let alice = Contact {
            id: "contact-alice".into(),
            name: "Alice Chen".into(),
            phone_number: Some("+1-555-0142".into()),
            avatar_hex: "#2C6BED".into(),
            is_self: false,
            blocked: false,
        };
        let bob = Contact {
            id: "contact-bob".into(),
            name: "Bob Rivera".into(),
            phone_number: Some("+1-555-0199".into()),
            avatar_hex: "#7C3AED".into(),
            is_self: false,
            blocked: false,
        };
        let maya = Contact {
            id: "contact-maya".into(),
            name: "Maya Patel".into(),
            phone_number: Some("+1-555-0177".into()),
            avatar_hex: "#0891B2".into(),
            is_self: false,
            blocked: false,
        };
        for c in [&alice, &bob, &maya] {
            self.store.upsert_contact(c)?;
        }

        let chat_alice = Chat {
            id: "chat-alice".into(),
            title: "Alice Chen".into(),
            kind: ChatKind::Direct {
                peer_id: alice.id.clone(),
            },
            unread_count: 0,
            last_message_preview: None,
            last_message_at: None,
            avatar_hex: "#2C6BED".into(),
            pinned: true,
            muted: false,
            archived: false,

            disappearing_timer_secs: None,
        };
        let chat_rust_group = Chat {
            id: "chat-rust-devs".into(),
            title: "Rust Signal Devs".into(),
            kind: ChatKind::Group {
                member_ids: vec![
                    self.self_contact.id.clone(),
                    alice.id.clone(),
                    bob.id.clone(),
                    maya.id.clone(),
                ],
            },
            unread_count: 0,
            last_message_preview: None,
            last_message_at: None,
            avatar_hex: "#EA580C".into(),
            pinned: false,
            muted: false,
            archived: false,

            disappearing_timer_secs: None,
        };
        let chat_bob = Chat {
            id: "chat-bob".into(),
            title: "Bob Rivera".into(),
            kind: ChatKind::Direct {
                peer_id: bob.id.clone(),
            },
            unread_count: 0,
            last_message_preview: None,
            last_message_at: None,
            avatar_hex: "#7C3AED".into(),
            pinned: false,
            muted: false,
            archived: false,

            disappearing_timer_secs: None,
        };

        for chat in [&chat_alice, &chat_rust_group, &chat_bob] {
            self.store.upsert_chat(chat)?;
        }

        // Seed Alice 1:1 messages including a picture and a sticker
        let png_bytes = generate_sample_png(320, 180, (44, 107, 237))?;
        let demo_pic = self.media.store_picture(
            &png_bytes,
            "amoled-preview.png",
            Some("True #000000 AMOLED canvas looks razor sharp!".into()),
        )?;

        let m1 = Message {
            id: "demo-1".into(),
            chat_id: chat_alice.id.clone(),
            sender_id: alice.id.clone(),
            sender_name: alice.name.clone(),
            timestamp_ms: base_ts + 10_000,
            body: MessageBody::Text(
                "Hey! Testing the new native signal-rs client on OLED 🖤".into(),
            ),
            reactions: vec![Reaction {
                emoji: "💙".into(),
                sender_id: self.self_contact.id.clone(),
                timestamp_ms: base_ts + 15_000,
            }],
            status: DeliveryStatus::Read,
            is_outgoing: false,
            reply_to: None,
            edited_at_ms: None,
            deleted: false,
            expires_at_ms: None,
            forwarded: false,
            link_preview: None,
        };
        let m2 = Message {
            id: "demo-2".into(),
            chat_id: chat_alice.id.clone(),
            sender_id: self.self_contact.id.clone(),
            sender_name: self.self_contact.name.clone(),
            timestamp_ms: base_ts + 25_000,
            body: MessageBody::Picture(demo_pic),
            reactions: vec![Reaction {
                emoji: "🔥".into(),
                sender_id: alice.id.clone(),
                timestamp_ms: base_ts + 30_000,
            }],
            status: DeliveryStatus::Read,
            is_outgoing: true,
            reply_to: None,
            edited_at_ms: None,
            deleted: false,
            expires_at_ms: None,
            forwarded: false,
            link_preview: None,
        };
        let sticker = self
            .stickers
            .find_sticker("signal-privacy-vibes", "priv-lock")?
            .to_ref();
        let m3 = Message {
            id: "demo-3".into(),
            chat_id: chat_alice.id.clone(),
            sender_id: alice.id.clone(),
            sender_name: alice.name.clone(),
            timestamp_ms: base_ts + 45_000,
            body: MessageBody::Sticker(sticker),
            reactions: Vec::new(),
            status: DeliveryStatus::Read,
            is_outgoing: false,
            reply_to: None,
            edited_at_ms: None,
            deleted: false,
            expires_at_ms: None,
            forwarded: false,
            link_preview: None,
        };

        // Group chat messages (with unread count)
        let g1 = Message {
            id: "demo-g1".into(),
            chat_id: chat_rust_group.id.clone(),
            sender_id: maya.id.clone(),
            sender_name: maya.name.clone(),
            timestamp_ms: base_ts + 60_000,
            body: MessageBody::Text(
                "Both Iced 0.14 and GPUI 0.3 share signal-core with SQLite FTS5!".into(),
            ),
            reactions: vec![Reaction {
                emoji: "🦀".into(),
                sender_id: bob.id.clone(),
                timestamp_ms: base_ts + 62_000,
            }],
            status: DeliveryStatus::Delivered,
            is_outgoing: false,
            reply_to: None,
            edited_at_ms: None,
            deleted: false,
            expires_at_ms: None,
            forwarded: false,
            link_preview: None,
        };
        let g2 = Message {
            id: "demo-g2".into(),
            chat_id: chat_rust_group.id.clone(),
            sender_id: bob.id.clone(),
            sender_name: bob.name.clone(),
            timestamp_ms: base_ts + 75_000,
            body: MessageBody::Text("Zero Electron overhead, pure native GPU rendering ⚡".into()),
            reactions: Vec::new(),
            status: DeliveryStatus::Delivered,
            is_outgoing: false,
            reply_to: None,
            edited_at_ms: None,
            deleted: false,
            expires_at_ms: None,
            forwarded: false,
            link_preview: None,
        };

        // Bob direct message
        let b1 = Message {
            id: "demo-b1".into(),
            chat_id: chat_bob.id.clone(),
            sender_id: bob.id.clone(),
            sender_name: bob.name.clone(),
            timestamp_ms: base_ts + 40_000,
            body: MessageBody::Text("Ready for the presage transport hook review?".into()),
            reactions: Vec::new(),
            status: DeliveryStatus::Delivered,
            is_outgoing: false,
            reply_to: None,
            edited_at_ms: None,
            deleted: false,
            expires_at_ms: None,
            forwarded: false,
            link_preview: None,
        };

        self.store.insert_message(&m1, false)?;
        self.store.insert_message(&m2, false)?;
        self.store.insert_message(&m3, false)?;
        self.store.insert_message(&g1, true)?;
        self.store.insert_message(&g2, true)?;
        self.store.insert_message(&b1, true)?;

        self.active_chat_id = Some(chat_alice.id);
        Ok(())
    }

    fn now_ms(&mut self) -> i64 {
        self.clock_offset_ms += 1;
        Utc::now().timestamp_millis() + self.clock_offset_ms
    }

    pub fn chats(&self) -> CoreResult<Vec<Chat>> {
        self.store.list_chats()
    }

    pub fn active_chats(&self) -> CoreResult<Vec<Chat>> {
        Ok(self
            .chats()?
            .into_iter()
            .filter(|chat| !chat.archived)
            .collect())
    }

    pub fn archived_chats(&self) -> CoreResult<Vec<Chat>> {
        Ok(self
            .chats()?
            .into_iter()
            .filter(|chat| chat.archived)
            .collect())
    }

    pub fn active_chat(&self) -> CoreResult<Option<Chat>> {
        match &self.active_chat_id {
            Some(id) => self.store.get_chat(id),
            None => Ok(None),
        }
    }

    pub fn active_messages(&self) -> CoreResult<Vec<Message>> {
        match &self.active_chat_id {
            Some(id) => self.store.list_messages(id),
            None => Ok(Vec::new()),
        }
    }

    pub fn create_chat(&mut self, chat: Chat) -> CoreResult<()> {
        self.store.upsert_chat(&chat)?;
        if self.active_chat_id.is_none() {
            self.active_chat_id = Some(chat.id);
        }
        Ok(())
    }

    /// Ensures the pinned Note to Self chat exists, selects it, and returns it.
    pub fn open_or_create_note_to_self(&mut self) -> CoreResult<Chat> {
        const NOTE_ID: &str = "chat-note-to-self";
        if self.store.get_chat(NOTE_ID)?.is_none() {
            let chat = Chat {
                id: NOTE_ID.to_string(),
                title: "Note to Self".into(),
                kind: ChatKind::Direct {
                    peer_id: self.self_contact.id.clone(),
                },
                unread_count: 0,
                last_message_preview: None,
                last_message_at: None,
                avatar_hex: "#2C6BED".into(),
                pinned: true,
                muted: false,
                archived: false,
                disappearing_timer_secs: None,
            };
            self.store.upsert_chat(&chat)?;
        }
        self.select_chat(NOTE_ID)?;
        self.store
            .get_chat(NOTE_ID)?
            .ok_or_else(|| CoreError::ChatNotFound(NOTE_ID.to_string()))
    }

    /// Creates a persisted 1:1 chat (plus its peer contact) and selects it.
    pub fn create_direct_chat(
        &mut self,
        contact_name: impl Into<String>,
        phone: Option<String>,
    ) -> CoreResult<Chat> {
        let name = contact_name.into();
        let contact = Contact {
            id: format!("contact-{}", Uuid::new_v4().simple()),
            name: name.clone(),
            phone_number: phone,
            avatar_hex: ChatColorPreset::SignalBlue.hex().to_string(),
            is_self: false,
            blocked: false,
        };
        self.store.upsert_contact(&contact)?;
        let chat = Chat {
            id: format!("chat-{}", Uuid::new_v4().simple()),
            title: name,
            kind: ChatKind::Direct {
                peer_id: contact.id.clone(),
            },
            unread_count: 0,
            last_message_preview: None,
            last_message_at: None,
            avatar_hex: contact.avatar_hex.clone(),
            pinned: false,
            muted: false,
            archived: false,

            disappearing_timer_secs: None,
        };
        self.store.upsert_chat(&chat)?;
        self.active_chat_id = Some(chat.id.clone());
        self.active_picker = ActivePicker::None;
        Ok(chat)
    }

    /// Creates a persisted group chat with fresh contacts for each member name
    /// (plus self) and selects it.
    pub fn create_group_chat(
        &mut self,
        title: impl Into<String>,
        member_names: Vec<String>,
    ) -> CoreResult<Chat> {
        let mut member_ids = vec![self.self_contact.id.clone()];
        for name in member_names {
            let contact = Contact {
                id: format!("contact-{}", Uuid::new_v4().simple()),
                name,
                phone_number: None,
                avatar_hex: ChatColorPreset::Plum.hex().to_string(),
                is_self: false,
                blocked: false,
            };
            self.store.upsert_contact(&contact)?;
            member_ids.push(contact.id);
        }
        let chat = Chat {
            id: format!("group-{}", Uuid::new_v4().simple()),
            title: title.into(),
            kind: ChatKind::Group { member_ids },
            unread_count: 0,
            last_message_preview: None,
            last_message_at: None,
            avatar_hex: "#EA580C".into(),
            pinned: false,
            muted: false,
            archived: false,

            disappearing_timer_secs: None,
        };
        self.store.upsert_chat(&chat)?;
        self.active_chat_id = Some(chat.id.clone());
        self.active_picker = ActivePicker::None;
        Ok(chat)
    }

    /// Toggles a chat's pinned flag, returning the new state.
    pub fn toggle_pin_chat(&mut self, chat_id: &str) -> CoreResult<bool> {
        let chat = self
            .store
            .get_chat(chat_id)?
            .ok_or_else(|| CoreError::ChatNotFound(chat_id.to_string()))?;
        let pinned = !chat.pinned;
        self.store.set_chat_pinned(chat_id, pinned)?;
        Ok(pinned)
    }

    /// Toggles a chat's muted flag, returning the new state.
    pub fn toggle_mute_chat(&mut self, chat_id: &str) -> CoreResult<bool> {
        let chat = self
            .store
            .get_chat(chat_id)?
            .ok_or_else(|| CoreError::ChatNotFound(chat_id.to_string()))?;
        let muted = !chat.muted;
        self.store.set_chat_muted(chat_id, muted)?;
        Ok(muted)
    }

    /// Toggles a chat's archived flag, returning the new state.
    pub fn toggle_archive_chat(&mut self, chat_id: &str) -> CoreResult<bool> {
        let chat = self
            .store
            .get_chat(chat_id)?
            .ok_or_else(|| CoreError::ChatNotFound(chat_id.to_string()))?;
        let archived = !chat.archived;
        self.store.set_chat_archived(chat_id, archived)?;
        Ok(archived)
    }

    /// Marks a chat as unread, ensuring its unread count is at least 1.
    pub fn mark_chat_unread(&mut self, chat_id: &str) -> CoreResult<()> {
        self.store.mark_chat_unread(chat_id)
    }

    /// Returns whether a chat is currently marked as a message request.
    pub fn set_chat_avatar_path(&mut self, chat_id: &str, path: &str) -> CoreResult<()> {
        let key = format!("avatar:{chat_id}");
        self.store.set_sync_meta(&key, path)
    }

    pub fn chat_avatar_path(&self, chat_id: &str) -> CoreResult<Option<String>> {
        let key = format!("avatar:{chat_id}");
        self.store.get_sync_meta(&key)
    }

    pub fn archive_demo_chats_when_linked(&mut self) -> CoreResult<()> {
        for demo_id in ["chat-alice", "chat-bob", "chat-rust-devs"] {
            if self.store.get_chat(demo_id)?.is_some() {
                self.store.set_chat_archived(demo_id, true)?;
                self.store.set_chat_pinned(demo_id, false)?;
            }
        }
        Ok(())
    }

    pub fn is_message_request(&self, chat_id: &str) -> CoreResult<bool> {
        if self.store.get_chat(chat_id)?.is_none() {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        Ok(self
            .store
            .get_sync_meta(&format!("msg_request:{chat_id}"))?
            .as_deref()
            == Some("true"))
    }

    /// Marks a chat as a message request in persisted `sync_state` metadata.
    pub fn mark_message_request(&mut self, chat_id: &str) -> CoreResult<()> {
        if self.store.get_chat(chat_id)?.is_none() {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        self.store
            .set_sync_meta(&format!("msg_request:{chat_id}"), "true")
    }

    /// Accepts a message request by clearing its persisted request flag.
    pub fn accept_message_request(&mut self, chat_id: &str) -> CoreResult<()> {
        if self.store.get_chat(chat_id)?.is_none() {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        self.store
            .delete_sync_meta(&format!("msg_request:{chat_id}"))
    }

    /// Declines a message request by clearing its flag, archiving the chat,
    /// and blocking the peer if it is a direct chat.
    pub fn decline_message_request(&mut self, chat_id: &str) -> CoreResult<()> {
        let chat = self
            .store
            .get_chat(chat_id)?
            .ok_or_else(|| CoreError::ChatNotFound(chat_id.to_string()))?;
        self.store
            .delete_sync_meta(&format!("msg_request:{chat_id}"))?;
        self.store.set_chat_archived(chat_id, true)?;
        if let ChatKind::Direct { peer_id } = &chat.kind
            && peer_id != &self.self_contact.id
            && let Some(mut contact) = self.store.get_contact(peer_id)?
        {
            contact.blocked = true;
            self.store.upsert_contact(&contact)?;
        }
        Ok(())
    }

    /// Returns whether a contact is blocked.
    pub fn is_contact_blocked(&self, contact_id: &str) -> bool {
        self.store
            .get_contact(contact_id)
            .ok()
            .flatten()
            .map(|contact| contact.blocked)
            .unwrap_or(false)
    }

    /// Toggles a contact's blocked flag, returning the new state.
    pub fn toggle_block_contact(&mut self, contact_id: &str) -> CoreResult<bool> {
        let mut contact = self
            .store
            .get_contact(contact_id)?
            .ok_or_else(|| CoreError::Service(format!("contact not found: {contact_id}")))?;
        contact.blocked = !contact.blocked;
        self.store.upsert_contact(&contact)?;
        Ok(contact.blocked)
    }

    fn ensure_send_allowed(&self, chat_id: &str) -> CoreResult<()> {
        let chat = self
            .store
            .get_chat(chat_id)?
            .ok_or_else(|| CoreError::ChatNotFound(chat_id.to_string()))?;
        if let ChatKind::Direct { peer_id } = &chat.kind
            && self.is_contact_blocked(peer_id)
        {
            return Err(CoreError::Service("contact is blocked".into()));
        }
        Ok(())
    }

    /// Returns the deterministic 60-digit safety number for a chat, including
    /// its persisted verified state.
    pub fn safety_number_for_chat(&self, chat_id: &str) -> CoreResult<SafetyNumber> {
        if self.store.get_chat(chat_id)?.is_none() {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        let self_id = self.self_contact.id.as_str();
        let (first, second) = if self_id <= chat_id {
            (self_id, chat_id)
        } else {
            (chat_id, self_id)
        };

        let mut hasher = Sha256::new();
        hasher.update(first.as_bytes());
        hasher.update(b":");
        hasher.update(second.as_bytes());
        let mut block = hasher.finalize().to_vec();

        let mut digits = String::with_capacity(60);
        while digits.len() < 60 {
            for byte in &block {
                if digits.len() == 60 {
                    break;
                }
                digits.push(char::from(b'0' + (byte % 10)));
            }
            block = Sha256::digest(&block).to_vec();
        }

        let verified = self
            .store
            .get_sync_meta(&format!("verified:{chat_id}"))?
            .as_deref()
            == Some("true");
        Ok(SafetyNumber::from_digits(digits, verified))
    }

    /// Persists a chat's safety-number verification state and returns the
    /// updated safety number.
    pub fn set_chat_verified(&mut self, chat_id: &str, verified: bool) -> CoreResult<SafetyNumber> {
        if self.store.get_chat(chat_id)?.is_none() {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        self.store.set_sync_meta(
            &format!("verified:{chat_id}"),
            if verified { "true" } else { "false" },
        )?;
        self.safety_number_for_chat(chat_id)
    }

    /// Returns the bubble accent color for a chat, defaulting to Signal Blue.
    pub fn chat_bubble_color(&self, chat_id: &str) -> Rgb {
        self.store
            .get_sync_meta(&format!("chat_color:{chat_id}"))
            .ok()
            .flatten()
            .and_then(|hex| Rgb::from_hex(&hex))
            .unwrap_or_else(|| ChatColorPreset::SignalBlue.rgb())
    }

    /// Persists a chat's bubble accent color preset.
    pub fn set_chat_bubble_color(
        &mut self,
        chat_id: &str,
        preset: ChatColorPreset,
    ) -> CoreResult<()> {
        if self.store.get_chat(chat_id)?.is_none() {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        self.store
            .set_sync_meta(&format!("chat_color:{chat_id}"), preset.hex())
    }

    pub fn select_chat(&mut self, chat_id: &str) -> CoreResult<()> {
        if self.store.get_chat(chat_id)?.is_none() {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        if let Some(previous_id) = self.active_chat_id.clone() {
            if previous_id != chat_id {
                let previous_key = format!("draft:{previous_id}");
                if self.composer_text.trim().is_empty() {
                    self.store.delete_sync_meta(&previous_key)?;
                } else {
                    self.store
                        .set_sync_meta(&previous_key, &self.composer_text)?;
                }
                self.composer_text = self.draft_for_chat(chat_id).unwrap_or_default();
            }
        } else {
            self.composer_text = self.draft_for_chat(chat_id).unwrap_or_default();
        }
        self.active_chat_id = Some(chat_id.to_string());
        self.store.mark_chat_read(chat_id)?;
        self.active_picker = ActivePicker::None;
        Ok(())
    }

    /// Returns the saved draft text for a chat, if any.
    pub fn draft_for_chat(&self, chat_id: &str) -> Option<String> {
        self.store
            .get_sync_meta(&format!("draft:{chat_id}"))
            .ok()
            .flatten()
            .filter(|draft| !draft.is_empty())
    }

    pub fn set_composer_text(&mut self, text: impl Into<String>) {
        self.composer_text = text.into();
    }

    pub fn append_emoji_to_composer(&mut self, glyph: &str) {
        self.composer_text.push_str(glyph);
    }

    pub fn set_active_picker(&mut self, picker: ActivePicker) {
        if self.active_picker == picker {
            self.active_picker = ActivePicker::None;
        } else {
            self.active_picker = picker;
        }
    }

    pub fn attach_picture_bytes(
        &mut self,
        bytes: &[u8],
        filename: impl Into<String>,
        caption: Option<String>,
    ) -> CoreResult<PictureAttachment> {
        let pic = self.media.store_picture(bytes, filename, caption)?;
        self.pending_picture = Some(pic.clone());
        self.status_banner = Some(format!(
            "Attached {} ({}×{}, {} bytes)",
            pic.filename, pic.width, pic.height, pic.size_bytes
        ));
        Ok(pic)
    }

    /// Reads an image file from disk, validates/stores it, and attaches it as
    /// the pending picture.
    pub fn attach_picture_file(
        &mut self,
        path: impl AsRef<Path>,
        caption: Option<String>,
    ) -> CoreResult<PictureAttachment> {
        let path = path.as_ref();
        let bytes = fs::read(path)?;
        let filename = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("attachment")
            .to_string();
        self.attach_picture_bytes(&bytes, filename, caption)
    }

    /// Validates, stores, and attaches a view-once picture.
    pub fn attach_view_once_picture_bytes(
        &mut self,
        bytes: &[u8],
        filename: impl Into<String>,
    ) -> CoreResult<PictureAttachment> {
        let mut pic = self.media.store_picture(bytes, filename, None)?;
        pic.view_once = true;
        pic.viewed_at_ms = None;
        self.pending_picture = Some(pic.clone());
        self.status_banner = Some(format!(
            "Attached view-once photo {} ({}×{}, {} bytes)",
            pic.filename, pic.width, pic.height, pic.size_bytes
        ));
        Ok(pic)
    }

    pub fn clear_pending_picture(&mut self) {
        self.pending_picture = None;
        self.status_banner = None;
    }

    /// Opens a view-once attachment exactly once; subsequent calls return `None`.
    pub fn open_view_once_media(&mut self, message_id: &str) -> CoreResult<Option<Vec<u8>>> {
        let mut msg = self
            .store
            .get_message(message_id)?
            .ok_or_else(|| CoreError::MessageNotFound(message_id.to_string()))?;
        let MessageBody::Picture(pic) = msg.body.clone() else {
            return Ok(None);
        };
        if pic.view_once && pic.viewed_at_ms.is_some() {
            return Ok(None);
        }
        let bytes = self.media.read_bytes(&pic.hash, pic.format)?;
        if pic.view_once {
            let now = self.now_ms();
            if let MessageBody::Picture(pic_mut) = &mut msg.body {
                pic_mut.viewed_at_ms = Some(now);
            }
            self.store.insert_message(&msg, false)?;
        }
        Ok(Some(bytes))
    }

    pub fn set_reply_target(&mut self, message_id: &str) -> CoreResult<()> {
        let message = self
            .store
            .get_message(message_id)?
            .ok_or_else(|| CoreError::MessageNotFound(message_id.to_string()))?;
        self.reply_target = Some(ReplyQuote {
            message_id: message.id,
            sender_name: message.sender_name,
            preview_text: message.body.preview_text(),
        });
        Ok(())
    }

    pub fn clear_reply_target(&mut self) {
        self.reply_target = None;
    }

    pub fn edit_message(&mut self, message_id: &str, new_text: &str) -> CoreResult<()> {
        self.store
            .edit_message(message_id, new_text, Utc::now().timestamp_millis())
    }

    pub fn delete_message(&mut self, message_id: &str) -> CoreResult<()> {
        self.store.delete_message(message_id)
    }

    pub fn set_disappearing_timer(&mut self, chat_id: &str, secs: u64) -> CoreResult<()> {
        let mut chat = self
            .store
            .get_chat(chat_id)?
            .ok_or_else(|| CoreError::ChatNotFound(chat_id.to_string()))?;
        chat.disappearing_timer_secs = if secs == 0 { None } else { Some(secs) };
        self.store.upsert_chat(&chat)
    }

    pub fn purge_expired_messages(&mut self, now_ms: i64) -> CoreResult<usize> {
        self.store.purge_expired_messages(now_ms)
    }

    pub fn set_read_receipts_enabled(&mut self, enabled: bool) -> CoreResult<()> {
        self.read_receipts_enabled = enabled;
        self.store.set_sync_meta(
            META_READ_RECEIPTS_ENABLED,
            if enabled { "true" } else { "false" },
        )
    }

    pub fn import_sticker_pack_json(&mut self, json: &str) -> CoreResult<StickerPack> {
        self.stickers.import_pack_from_json(json)
    }

    pub fn send_file_attachment(&mut self, path: impl AsRef<Path>) -> CoreResult<Message> {
        let path = path.as_ref();
        let bytes = fs::read(path)?;
        let filename = path
            .file_name()
            .and_then(|v| v.to_str())
            .unwrap_or("attachment")
            .to_string();
        let attachment =
            self.media
                .store_generic_file(&bytes, filename, "application/octet-stream")?;
        self.send_attachment_body(MessageBody::File(attachment))
    }

    pub fn send_voice_note(&mut self, duration_secs: u32, bytes: &[u8]) -> CoreResult<Message> {
        let file = self
            .media
            .store_generic_file(bytes, "voice-note.ogg", "audio/ogg")?;
        let voice = VoiceNoteAttachment {
            hash: file.hash,
            filename: file.filename,
            duration_secs,
            size_bytes: file.size_bytes,
            waveform: Vec::new(),
        };
        self.send_attachment_body(MessageBody::VoiceNote(voice))
    }

    fn send_attachment_body(&mut self, body: MessageBody) -> CoreResult<Message> {
        let chat_id = self
            .active_chat_id
            .clone()
            .ok_or_else(|| CoreError::ChatNotFound("no active chat selected".into()))?;
        self.ensure_send_allowed(&chat_id)?;
        let ts = self.now_ms();
        let mut msg = self.service.send_message(
            &chat_id,
            &self.self_contact.id,
            &self.self_contact.name,
            body,
            ts,
        )?;
        if msg.link_preview.is_none() {
            msg.link_preview = extract_link_preview(&msg.body);
        }
        msg.reply_to = self.reply_target.clone();
        if let Some(chat) = self.store.get_chat(&chat_id)?
            && let Some(secs) = chat.disappearing_timer_secs
        {
            msg.expires_at_ms = Some(ts.saturating_add(secs as i64 * 1000));
        }
        self.store.insert_message(&msg, false)?;
        self.reply_target = None;
        Ok(msg)
    }

    /// Sends the pending picture (using composer text as caption if any) or
    /// sends the current text message in the active chat.
    pub fn send_current_composer(&mut self) -> CoreResult<Option<Message>> {
        let Some(chat_id) = self.active_chat_id.clone() else {
            return Ok(None);
        };
        self.ensure_send_allowed(&chat_id)?;

        let ts = self.now_ms();
        let text = self.composer_text.trim().to_string();

        let body = if let Some(mut pic) = self.pending_picture.take() {
            if !text.is_empty() {
                pic.caption = Some(text);
            }
            MessageBody::Picture(pic)
        } else if !text.is_empty() {
            MessageBody::Text(text)
        } else {
            return Ok(None);
        };

        let mut msg = self.service.send_message(
            &chat_id,
            &self.self_contact.id,
            &self.self_contact.name,
            body,
            ts,
        )?;
        if msg.link_preview.is_none() {
            msg.link_preview = extract_link_preview(&msg.body);
        }
        msg.reply_to = self.reply_target.clone();
        if let Some(chat) = self.store.get_chat(&chat_id)?
            && let Some(secs) = chat.disappearing_timer_secs
        {
            msg.expires_at_ms = Some(ts.saturating_add(secs as i64 * 1000));
        }
        self.store.insert_message(&msg, false)?;
        self.store.delete_sync_meta(&format!("draft:{chat_id}"))?;
        self.composer_text.clear();
        self.reply_target = None;
        self.status_banner = None;
        self.active_picker = ActivePicker::None;
        Ok(Some(msg))
    }

    pub fn send_sticker(&mut self, pack_id: &str, sticker_id: &str) -> CoreResult<Message> {
        let chat_id = self
            .active_chat_id
            .clone()
            .ok_or_else(|| CoreError::ChatNotFound("no active chat selected".into()))?;
        self.ensure_send_allowed(&chat_id)?;

        let sticker_ref = self.stickers.find_sticker(pack_id, sticker_id)?.to_ref();
        let ts = self.now_ms();
        let mut msg = self.service.send_message(
            &chat_id,
            &self.self_contact.id,
            &self.self_contact.name,
            MessageBody::Sticker(sticker_ref),
            ts,
        )?;
        msg.reply_to = self.reply_target.clone();
        if let Some(chat) = self.store.get_chat(&chat_id)?
            && let Some(secs) = chat.disappearing_timer_secs
        {
            msg.expires_at_ms = Some(ts.saturating_add(secs as i64 * 1000));
        }
        self.store.insert_message(&msg, false)?;
        self.reply_target = None;
        self.active_picker = ActivePicker::None;
        Ok(msg)
    }

    /// Forwards a message body into another chat, rejecting deleted or view-once media.
    pub fn forward_message(
        &mut self,
        message_id: &str,
        target_chat_id: &str,
    ) -> CoreResult<Message> {
        let source = self
            .store
            .get_message(message_id)?
            .ok_or_else(|| CoreError::MessageNotFound(message_id.to_string()))?;
        if source.deleted {
            return Err(CoreError::Service(
                "cannot forward a deleted message".into(),
            ));
        }
        if let MessageBody::Picture(pic) = &source.body
            && pic.view_once
        {
            return Err(CoreError::Service("cannot forward view-once media".into()));
        }
        if self.store.get_chat(target_chat_id)?.is_none() {
            return Err(CoreError::ChatNotFound(target_chat_id.to_string()));
        }
        self.ensure_send_allowed(target_chat_id)?;
        let body = source.body.clone();
        let ts = self.now_ms();
        let mut msg = self.service.send_message(
            target_chat_id,
            &self.self_contact.id,
            &self.self_contact.name,
            body,
            ts,
        )?;
        msg.forwarded = true;
        msg.reply_to = None;
        if msg.link_preview.is_none() {
            msg.link_preview = extract_link_preview(&msg.body);
        }
        if let Some(chat) = self.store.get_chat(target_chat_id)?
            && let Some(secs) = chat.disappearing_timer_secs
        {
            msg.expires_at_ms = Some(ts.saturating_add(secs as i64 * 1000));
        }
        self.store.insert_message(&msg, false)?;
        Ok(msg)
    }

    /// Sends an in-chat poll to the active chat.
    pub fn send_poll(
        &mut self,
        question: impl Into<String>,
        options: Vec<String>,
        allow_multiple: bool,
    ) -> CoreResult<Message> {
        let chat_id = self
            .active_chat_id
            .clone()
            .ok_or_else(|| CoreError::ChatNotFound("no active chat selected".into()))?;
        self.ensure_send_allowed(&chat_id)?;
        if options.is_empty() {
            return Err(CoreError::Service(
                "poll requires at least one option".into(),
            ));
        }
        let poll = Poll {
            question: question.into(),
            options: options
                .into_iter()
                .map(|text| PollOption {
                    text,
                    voter_ids: Vec::new(),
                })
                .collect(),
            allow_multiple,
            closed: false,
        };
        let ts = self.now_ms();
        let mut msg = self.service.send_message(
            &chat_id,
            &self.self_contact.id,
            &self.self_contact.name,
            MessageBody::Poll(poll),
            ts,
        )?;
        msg.reply_to = self.reply_target.clone();
        if let Some(chat) = self.store.get_chat(&chat_id)?
            && let Some(secs) = chat.disappearing_timer_secs
        {
            msg.expires_at_ms = Some(ts.saturating_add(secs as i64 * 1000));
        }
        self.store.insert_message(&msg, false)?;
        self.reply_target = None;
        Ok(msg)
    }

    /// Casts the local user's vote in a poll and returns the updated message.
    pub fn vote_poll(&mut self, message_id: &str, option_index: usize) -> CoreResult<Message> {
        let mut msg = self
            .store
            .get_message(message_id)?
            .ok_or_else(|| CoreError::MessageNotFound(message_id.to_string()))?;
        let self_id = self.self_contact.id.clone();
        let MessageBody::Poll(poll) = &mut msg.body else {
            return Err(CoreError::Service("message is not a poll".into()));
        };
        if poll.closed {
            return Err(CoreError::Service("poll is closed".into()));
        }
        if option_index >= poll.options.len() {
            return Err(CoreError::Service("invalid poll option".into()));
        }
        if poll.allow_multiple {
            let voters = &mut poll.options[option_index].voter_ids;
            if let Some(pos) = voters.iter().position(|id| id == &self_id) {
                voters.remove(pos);
            } else {
                voters.push(self_id);
            }
        } else {
            for option in &mut poll.options {
                option.voter_ids.retain(|id| id != &self_id);
            }
            poll.options[option_index].voter_ids.push(self_id);
        }
        self.store.insert_message(&msg, false)?;
        Ok(msg)
    }

    /// Closes a poll so no further votes can be cast.
    pub fn close_poll(&mut self, message_id: &str) -> CoreResult<Message> {
        let mut msg = self
            .store
            .get_message(message_id)?
            .ok_or_else(|| CoreError::MessageNotFound(message_id.to_string()))?;
        let MessageBody::Poll(poll) = &mut msg.body else {
            return Err(CoreError::Service("message is not a poll".into()));
        };
        poll.closed = true;
        self.store.insert_message(&msg, false)?;
        Ok(msg)
    }

    /// Pins a message in a chat, persisted under `pinned_msg:<chat_id>`.
    pub fn pin_message_in_chat(&mut self, chat_id: &str, message_id: &str) -> CoreResult<()> {
        if self.store.get_chat(chat_id)?.is_none() {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        let msg = self
            .store
            .get_message(message_id)?
            .ok_or_else(|| CoreError::MessageNotFound(message_id.to_string()))?;
        if msg.chat_id != chat_id {
            return Err(CoreError::Service("message does not belong to chat".into()));
        }
        self.store
            .set_sync_meta(&format!("pinned_msg:{chat_id}"), message_id)
    }

    /// Clears the pinned message for a chat.
    pub fn unpin_message_in_chat(&mut self, chat_id: &str) -> CoreResult<()> {
        if self.store.get_chat(chat_id)?.is_none() {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        self.store
            .delete_sync_meta(&format!("pinned_msg:{chat_id}"))
    }

    /// Returns the pinned message for a chat, if any.
    pub fn pinned_message(&self, chat_id: &str) -> CoreResult<Option<Message>> {
        if self.store.get_chat(chat_id)?.is_none() {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        let Some(message_id) = self.store.get_sync_meta(&format!("pinned_msg:{chat_id}"))? else {
            return Ok(None);
        };
        let message = self.store.get_message(&message_id)?;
        Ok(message.filter(|msg| msg.chat_id == chat_id))
    }

    fn load_group_chat(&self, chat_id: &str) -> CoreResult<Chat> {
        let chat = self
            .store
            .get_chat(chat_id)?
            .ok_or_else(|| CoreError::ChatNotFound(chat_id.to_string()))?;
        if !chat.is_group() {
            return Err(CoreError::Service("chat is not a group".into()));
        }
        Ok(chat)
    }

    /// Renames a group chat and persists the updated title.
    pub fn rename_group(
        &mut self,
        chat_id: &str,
        new_title: impl Into<String>,
    ) -> CoreResult<Chat> {
        let new_title = new_title.into();
        if new_title.trim().is_empty() {
            return Err(CoreError::Service("group title cannot be empty".into()));
        }
        let mut chat = self.load_group_chat(chat_id)?;
        chat.title = new_title;
        self.store.upsert_chat(&chat)?;
        Ok(chat)
    }

    /// Adds a new member contact to a group chat and persists membership.
    pub fn add_group_member(
        &mut self,
        chat_id: &str,
        member_name: impl Into<String>,
    ) -> CoreResult<Chat> {
        let mut chat = self.load_group_chat(chat_id)?;
        let contact = Contact {
            id: format!("contact-{}", Uuid::new_v4().simple()),
            name: member_name.into(),
            phone_number: None,
            avatar_hex: ChatColorPreset::Plum.hex().to_string(),
            is_self: false,
            blocked: false,
        };
        self.store.upsert_contact(&contact)?;
        if let ChatKind::Group { member_ids } = &mut chat.kind
            && !member_ids.contains(&contact.id)
        {
            member_ids.push(contact.id);
        }
        self.store.upsert_chat(&chat)?;
        Ok(chat)
    }

    /// Removes a member from a group chat and persists membership.
    pub fn remove_group_member(&mut self, chat_id: &str, member_id: &str) -> CoreResult<Chat> {
        let mut chat = self.load_group_chat(chat_id)?;
        if let ChatKind::Group { member_ids } = &mut chat.kind {
            member_ids.retain(|id| id != member_id);
        }
        self.store.upsert_chat(&chat)?;
        Ok(chat)
    }

    /// Removes the local user from a group chat and persists membership.
    pub fn leave_group(&mut self, chat_id: &str) -> CoreResult<Chat> {
        let mut chat = self.load_group_chat(chat_id)?;
        let self_id = self.self_contact.id.clone();
        if let ChatKind::Group { member_ids } = &mut chat.kind {
            member_ids.retain(|id| id != &self_id);
        }
        self.store.upsert_chat(&chat)?;
        Ok(chat)
    }

    pub fn toggle_reaction(&mut self, message_id: &str, emoji: &str) -> CoreResult<bool> {
        let msg = self
            .store
            .get_message(message_id)?
            .ok_or_else(|| CoreError::MessageNotFound(message_id.to_string()))?;
        let ts = self.now_ms();
        let added = self
            .store
            .toggle_reaction(message_id, emoji, &self.self_contact.id, ts)?;
        self.service.send_reaction(
            &msg.chat_id,
            message_id,
            emoji,
            &self.self_contact.id,
            !added,
            ts,
        )?;
        if matches!(&self.active_picker, ActivePicker::Reaction { message_id: mid } if mid == message_id)
        {
            self.active_picker = ActivePicker::None;
        }
        Ok(added)
    }

    pub fn receive_incoming_event(&mut self, event: IncomingEvent) -> CoreResult<()> {
        match event {
            IncomingEvent::MessageReceived(mut msg) => {
                if msg.link_preview.is_none() {
                    msg.link_preview = extract_link_preview(&msg.body);
                }
                let is_active = self.active_chat_id.as_deref() == Some(msg.chat_id.as_str());
                self.store.insert_message(&msg, !is_active)?;
            }
            IncomingEvent::TypingIndicator {
                chat_id,
                sender_name,
                is_typing,
            } => {
                let peers = self.typing_peers.entry(chat_id).or_default();
                if is_typing && !peers.contains(&sender_name) {
                    peers.push(sender_name);
                } else if !is_typing {
                    peers.retain(|name| name != &sender_name);
                }
            }
            IncomingEvent::ReactionReceived {
                message_id,
                emoji,
                sender_id,
                timestamp_ms,
                ..
            } => {
                self.store
                    .toggle_reaction(&message_id, &emoji, &sender_id, timestamp_ms)?;
            }
            IncomingEvent::DeliveryReceipt { message_id, status } => {
                self.store.update_delivery_status(&message_id, status)?;
            }
        }
        Ok(())
    }

    pub fn poll_incoming(&mut self) -> CoreResult<usize> {
        let events = self.service.drain_incoming();
        let count = events.len();
        for ev in events {
            self.receive_incoming_event(ev)?;
        }
        Ok(count)
    }

    fn persist_link_state(&self) -> CoreResult<()> {
        match &self.link_state {
            LinkState::Unlinked => self.store.delete_sync_meta(META_LINK_STATE),
            state => {
                let json = serde_json::to_string(state)?;
                self.store.set_sync_meta(META_LINK_STATE, &json)
            }
        }
    }

    fn persist_sync_status(&self) -> CoreResult<()> {
        let json = serde_json::to_string(&self.sync_status)?;
        self.store.set_sync_meta(META_SYNC_STATUS, &json)
    }

    fn load_sync_cursor(&self) -> CoreResult<u64> {
        Ok(self
            .store
            .get_sync_meta(META_SYNC_CURSOR)?
            .and_then(|raw| raw.parse().ok())
            .unwrap_or(0))
    }

    /// Begins QR device linking, generating a scannable provisioning URI plus
    /// QR matrix and terminal-friendly ASCII rendering.
    pub fn start_device_linking(
        &mut self,
        device_name: impl Into<String>,
    ) -> CoreResult<LinkState> {
        let state = start_link_state(device_name)?;
        self.link_state = state.clone();
        self.persist_link_state()?;
        Ok(state)
    }

    /// Completes local device linking and persists the linked device metadata.
    pub fn complete_local_device_link(&mut self, device_id: u32) -> CoreResult<LinkState> {
        let device_name = match &self.link_state {
            LinkState::PendingQr { device_name, .. } | LinkState::Linked { device_name, .. } => {
                device_name.clone()
            }
            LinkState::Unlinked => "signal-rs desktop".to_string(),
        };
        let state = LinkState::Linked {
            device_id,
            device_name,
            linked_at_ms: Utc::now().timestamp_millis(),
        };
        self.link_state = state.clone();
        self.persist_link_state()?;
        Ok(state)
    }

    /// Unlinks the current device and clears persisted link state.
    pub fn unlink_device(&mut self) -> CoreResult<()> {
        self.link_state = LinkState::Unlinked;
        self.store.delete_sync_meta(META_LINK_STATE)
    }

    pub fn background_sync_tick(&mut self) -> CoreResult<(SyncReport, Vec<NotificationEvent>)> {
        let report = self.sync_now()?;
        let now = Utc::now().timestamp_millis();
        self.purge_expired_messages(now)?;
        let notifications = std::mem::take(&mut self.pending_notifications);
        Ok((report, notifications))
    }

    /// Runs a synchronization pass against the backing service, applying
    /// contacts, chats, messages, reactions, and receipts to local storage.
    pub fn sync_now(&mut self) -> CoreResult<SyncReport> {
        self.sync_status = SyncStatus::Syncing;
        self.pending_notifications.clear();
        match self.run_sync() {
            Ok(report) => {
                self.sync_status = SyncStatus::Synced {
                    last_sync_ms: report.synced_at_ms,
                    cursor: report.new_cursor,
                };
                self.persist_sync_status()?;
                Ok(report)
            }
            Err(err) => {
                self.sync_status = SyncStatus::Error(err.to_string());
                self.persist_sync_status()?;
                Err(err)
            }
        }
    }

    fn run_sync(&mut self) -> CoreResult<SyncReport> {
        let cursor = self.load_sync_cursor()?;
        let delta = self.service.pull_sync_delta(cursor)?;
        self.apply_external_delta(delta)
    }

    /// Applies an externally produced [`SyncDelta`] (for example from a live
    /// `presage` Signal transport) directly into local SQLCipher storage.
    pub fn apply_external_delta(&mut self, delta: SyncDelta) -> CoreResult<SyncReport> {
        let cursor = self.load_sync_cursor()?;
        let new_cursor = delta.next_cursor.max(cursor);
        let mut report = SyncReport {
            contacts_synced: 0,
            chats_synced: 0,
            messages_synced: 0,
            reactions_synced: 0,
            receipts_applied: 0,
            new_cursor,
            synced_at_ms: 0,
        };

        for contact in &delta.contacts {
            let mut contact = contact.clone();
            if let Some(existing) = self.store.get_contact(&contact.id)? {
                contact.blocked = existing.blocked;
            }
            self.store.upsert_contact(&contact)?;
            report.contacts_synced += 1;
        }

        for incoming_chat in &delta.chats {
            let mut chat = incoming_chat.clone();
            if let Some(existing) = self.store.get_chat(&chat.id)? {
                chat.unread_count = existing.unread_count;
                chat.archived = existing.archived;
            }
            self.store.upsert_chat(&chat)?;
            report.chats_synced += 1;
        }

        for (chat_id, avatar_path) in &delta.avatar_paths {
            self.set_chat_avatar_path(chat_id, avatar_path)?;
        }

        let has_live_signal_chats = delta
            .chats
            .iter()
            .any(|c| c.id.starts_with("sig-dm:") || c.id.starts_with("sig-grp:"));
        if has_live_signal_chats {
            let _ = self.archive_demo_chats_when_linked();
            if self
                .active_chat_id
                .as_deref()
                .is_some_and(|id| matches!(id, "chat-alice" | "chat-bob" | "chat-rust-devs"))
                && let Some(first_real) = delta.chats.first()
            {
                self.active_chat_id = Some(first_real.id.clone());
            }
        }

        for event in delta.events {
            self.apply_sync_event(event, &mut report)?;
        }

        let synced_at_ms = Utc::now().timestamp_millis();
        report.synced_at_ms = synced_at_ms;
        self.store
            .set_sync_meta(META_SYNC_CURSOR, &new_cursor.to_string())?;
        self.store
            .set_sync_meta(META_LAST_SYNC_MS, &synced_at_ms.to_string())?;
        self.sync_status = SyncStatus::Synced {
            last_sync_ms: synced_at_ms,
            cursor: new_cursor,
        };
        self.persist_sync_status()?;
        Ok(report)
    }

    fn apply_sync_event(
        &mut self,
        event: IncomingEvent,
        report: &mut SyncReport,
    ) -> CoreResult<()> {
        match event {
            IncomingEvent::MessageReceived(msg) => {
                if self.store.get_message(&msg.id)?.is_none() {
                    let is_active = self.active_chat_id.as_deref() == Some(msg.chat_id.as_str());
                    let mut msg = msg;
                    if msg.link_preview.is_none() {
                        msg.link_preview = extract_link_preview(&msg.body);
                    }
                    if let Some(chat) = self.store.get_chat(&msg.chat_id)? {
                        if let Some(secs) = chat.disappearing_timer_secs {
                            msg.expires_at_ms =
                                Some(msg.timestamp_ms.saturating_add(secs as i64 * 1000));
                        }
                        if !chat.muted {
                            self.pending_notifications.push(NotificationEvent {
                                chat_id: chat.id.clone(),
                                chat_title: chat.title.clone(),
                                sender_name: msg.sender_name.clone(),
                                preview: msg.body.preview_text(),
                            });
                        }
                    }
                    self.store.insert_message(&msg, !is_active)?;
                    report.messages_synced += 1;
                }
            }
            IncomingEvent::TypingIndicator {
                chat_id,
                sender_name,
                is_typing,
            } => {
                let peers = self.typing_peers.entry(chat_id).or_default();
                if is_typing && !peers.contains(&sender_name) {
                    peers.push(sender_name);
                } else if !is_typing {
                    peers.retain(|name| name != &sender_name);
                }
            }
            IncomingEvent::ReactionReceived {
                message_id,
                emoji,
                sender_id,
                remove,
                timestamp_ms,
                ..
            } => {
                if self.store.get_message(&message_id)?.is_some() {
                    if remove {
                        self.store
                            .remove_reaction(&message_id, &emoji, &sender_id)?;
                    } else {
                        self.store
                            .set_reaction(&message_id, &emoji, &sender_id, timestamp_ms)?;
                    }
                    report.reactions_synced += 1;
                }
            }
            IncomingEvent::DeliveryReceipt { message_id, status } => {
                if self.store.get_message(&message_id)?.is_some() {
                    self.store.update_delivery_status(&message_id, status)?;
                    report.receipts_applied += 1;
                }
            }
        }
        Ok(())
    }

    pub fn set_search_query(&mut self, query: impl Into<String>) -> CoreResult<()> {
        self.search_query = query.into();
        if self.search_query.trim().is_empty() {
            self.search_results.clear();
        } else {
            self.search_results = self.store.search_messages(&self.search_query, None)?;
        }
        Ok(())
    }

    pub fn install_custom_sticker_pack(&mut self, pack: StickerPack) {
        self.selected_sticker_pack_id = pack.id.clone();
        self.stickers.install_pack(pack);
    }

    pub fn total_unread_count(&self) -> CoreResult<u32> {
        Ok(self
            .store
            .list_chats()?
            .iter()
            .map(|c| c.unread_count)
            .sum())
    }
}
