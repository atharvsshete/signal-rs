use std::path::Path;

use chrono::Utc;

use crate::emoji::{EmojiCatalog, EmojiCategory};
use crate::error::{CoreError, CoreResult};
use crate::media::{MediaStore, generate_sample_png};
use crate::models::{
    Chat, ChatKind, Contact, DeliveryStatus, Message, MessageBody, PictureAttachment, Reaction,
    SearchHit,
};
use crate::service::{IncomingEvent, LocalSignalService, SignalService};
use crate::stickers::{StickerPack, StickerRegistry};
use crate::storage::LocalStore;
use crate::theme::AmoledPalette;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivePicker {
    None,
    Emoji,
    Sticker,
    Reaction { message_id: String },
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
    clock_offset_ms: i64,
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
            clock_offset_ms: 0,
        })
    }

    pub fn new_in_memory(media_root: impl AsRef<Path>) -> CoreResult<Self> {
        let store = LocalStore::open_in_memory()?;
        let media = MediaStore::new(media_root)?;
        let service = Box::new(LocalSignalService::new());
        let self_contact = Contact {
            id: "self".into(),
            name: "You".into(),
            phone_number: Some("+1-555-0100".into()),
            avatar_hex: "#2C6BED".into(),
            is_self: true,
        };
        Self::new(store, media, service, self_contact)
    }

    /// Creates a pre-populated in-memory controller with 1:1 chats, a group chat,
    /// sample picture attachment, stickers, reactions, and unread count for instant UI preview.
    pub fn with_demo_data(media_root: impl AsRef<Path>) -> CoreResult<Self> {
        let mut ctrl = Self::new_in_memory(media_root)?;
        let base_ts = Utc::now().timestamp_millis() - 3_600_000;

        let alice = Contact {
            id: "contact-alice".into(),
            name: "Alice Chen".into(),
            phone_number: Some("+1-555-0142".into()),
            avatar_hex: "#2C6BED".into(),
            is_self: false,
        };
        let bob = Contact {
            id: "contact-bob".into(),
            name: "Bob Rivera".into(),
            phone_number: Some("+1-555-0199".into()),
            avatar_hex: "#7C3AED".into(),
            is_self: false,
        };
        let maya = Contact {
            id: "contact-maya".into(),
            name: "Maya Patel".into(),
            phone_number: Some("+1-555-0177".into()),
            avatar_hex: "#0891B2".into(),
            is_self: false,
        };
        for c in [&alice, &bob, &maya] {
            ctrl.store.upsert_contact(c)?;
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
        };
        let chat_rust_group = Chat {
            id: "chat-rust-devs".into(),
            title: "Rust Signal Devs".into(),
            kind: ChatKind::Group {
                member_ids: vec![
                    ctrl.self_contact.id.clone(),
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
        };

        for chat in [&chat_alice, &chat_rust_group, &chat_bob] {
            ctrl.store.upsert_chat(chat)?;
        }

        // Seed Alice 1:1 messages including a picture and a sticker
        let png_bytes = generate_sample_png(320, 180, (44, 107, 237))?;
        let demo_pic = ctrl.media.store_picture(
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
                sender_id: ctrl.self_contact.id.clone(),
                timestamp_ms: base_ts + 15_000,
            }],
            status: DeliveryStatus::Read,
            is_outgoing: false,
        };
        let m2 = Message {
            id: "demo-2".into(),
            chat_id: chat_alice.id.clone(),
            sender_id: ctrl.self_contact.id.clone(),
            sender_name: ctrl.self_contact.name.clone(),
            timestamp_ms: base_ts + 25_000,
            body: MessageBody::Picture(demo_pic),
            reactions: vec![Reaction {
                emoji: "🔥".into(),
                sender_id: alice.id.clone(),
                timestamp_ms: base_ts + 30_000,
            }],
            status: DeliveryStatus::Read,
            is_outgoing: true,
        };
        let sticker = ctrl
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
        };

        ctrl.store.insert_message(&m1, false)?;
        ctrl.store.insert_message(&m2, false)?;
        ctrl.store.insert_message(&m3, false)?;
        ctrl.store.insert_message(&g1, true)?;
        ctrl.store.insert_message(&g2, true)?;
        ctrl.store.insert_message(&b1, true)?;

        ctrl.active_chat_id = Some(chat_alice.id);
        Ok(ctrl)
    }

    fn now_ms(&mut self) -> i64 {
        self.clock_offset_ms += 1;
        Utc::now().timestamp_millis() + self.clock_offset_ms
    }

    pub fn chats(&self) -> CoreResult<Vec<Chat>> {
        self.store.list_chats()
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

    pub fn select_chat(&mut self, chat_id: &str) -> CoreResult<()> {
        if self.store.get_chat(chat_id)?.is_none() {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        self.active_chat_id = Some(chat_id.to_string());
        self.store.mark_chat_read(chat_id)?;
        self.active_picker = ActivePicker::None;
        Ok(())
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

    pub fn clear_pending_picture(&mut self) {
        self.pending_picture = None;
        self.status_banner = None;
    }

    /// Sends the pending picture (using composer text as caption if any) or
    /// sends the current text message in the active chat.
    pub fn send_current_composer(&mut self) -> CoreResult<Option<Message>> {
        let Some(chat_id) = self.active_chat_id.clone() else {
            return Ok(None);
        };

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

        let msg = self.service.send_message(
            &chat_id,
            &self.self_contact.id,
            &self.self_contact.name,
            body,
            ts,
        )?;
        self.store.insert_message(&msg, false)?;
        self.composer_text.clear();
        self.status_banner = None;
        self.active_picker = ActivePicker::None;
        Ok(Some(msg))
    }

    pub fn send_sticker(&mut self, pack_id: &str, sticker_id: &str) -> CoreResult<Message> {
        let chat_id = self
            .active_chat_id
            .clone()
            .ok_or_else(|| CoreError::ChatNotFound("no active chat selected".into()))?;

        let sticker_ref = self.stickers.find_sticker(pack_id, sticker_id)?.to_ref();
        let ts = self.now_ms();
        let msg = self.service.send_message(
            &chat_id,
            &self.self_contact.id,
            &self.self_contact.name,
            MessageBody::Sticker(sticker_ref),
            ts,
        )?;
        self.store.insert_message(&msg, false)?;
        self.active_picker = ActivePicker::None;
        Ok(msg)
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
            IncomingEvent::MessageReceived(msg) => {
                let is_active = self.active_chat_id.as_deref() == Some(msg.chat_id.as_str());
                self.store.insert_message(&msg, !is_active)?;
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
