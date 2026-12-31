use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use gpui::{
    ClipboardItem, Context, FocusHandle, KeyDownEvent, SharedString, Task, Window, div, img,
    prelude::*, px,
};
use signal_core::emoji::SkinTone;
use signal_core::{
    ActivePicker, AppController, AppPaths, Chat, ChatColorPreset, ChatKind, CoreResult,
    EmojiCategory, LinkState, Message as CoreMessage, MessageBody, NotificationEvent,
    PictureAttachment, QUICK_REACTIONS, Rgb, SafetyNumber, SyncStatus, generate_sample_png,
    load_or_create_db_key,
};
use tempfile::TempDir;

use crate::theme::{GpuiAmoledTheme, to_gpui_color};

const DISAPPEARING_TIMER_PRESETS: [Option<u64>; 4] = [None, Some(30), Some(300), Some(3600)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChatFilter {
    All,
    Unread,
    Archived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FormField {
    DirectName,
    DirectPhone,
    GroupName,
    GroupMembers,
    PollQuestion,
    PollOptions,
    RenameGroup,
    AddGroupMember,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SharedMediaItems {
    pub photos: Vec<String>,
    pub files: Vec<String>,
    pub voice_notes: Vec<String>,
    pub links: Vec<String>,
}

pub struct SignalGpuiApp {
    pub controller: AppController,
    _media_dir: Option<TempDir>,
    _background_sync_task: Option<Task<()>>,
    focus_handle: Option<FocusHandle>,
    search_focused: bool,
    chat_filter: ChatFilter,
    in_chat_search_open: bool,
    in_chat_search_query: String,
    sync_panel_open: bool,
    device_link_panel_open: bool,
    new_chat_open: bool,
    preferences_open: bool,
    shortcuts_open: bool,
    chat_info_open: bool,
    media_drawer_open: bool,
    poll_creator_open: bool,
    view_once_enabled: bool,
    forward_message_id: Option<String>,
    form_focus: Option<FormField>,
    direct_name: String,
    direct_phone: String,
    group_name: String,
    group_members: String,
    poll_question: String,
    poll_options: String,
    rename_group: String,
    add_group_member: String,
    pub selected_skin_tone: SkinTone,
    pub lightbox_picture: Option<PictureAttachment>,
    pub editing_message_id: Option<String>,
}

impl SignalGpuiApp {
    pub fn new_demo(cx: Option<&mut Context<Self>>) -> Self {
        let media_dir = TempDir::new().expect("create temp media dir");
        let controller =
            AppController::with_demo_data(media_dir.path()).expect("init demo signal-core");
        let focus_handle = cx.map(|c| c.focus_handle());
        Self {
            controller,
            _media_dir: Some(media_dir),
            _background_sync_task: None,
            focus_handle,
            search_focused: false,
            chat_filter: ChatFilter::All,
            in_chat_search_open: false,
            in_chat_search_query: String::new(),
            sync_panel_open: false,
            device_link_panel_open: false,
            new_chat_open: false,
            preferences_open: false,
            shortcuts_open: false,
            chat_info_open: false,
            media_drawer_open: false,
            poll_creator_open: false,
            view_once_enabled: false,
            forward_message_id: None,
            form_focus: None,
            direct_name: String::new(),
            direct_phone: String::new(),
            group_name: String::new(),
            group_members: String::new(),
            poll_question: String::new(),
            poll_options: String::new(),
            rename_group: String::new(),
            add_group_member: String::new(),
            selected_skin_tone: SkinTone::Default,
            lightbox_picture: None,
            editing_message_id: None,
        }
    }

    pub fn new_persistent(cx: Option<&mut Context<Self>>) -> Self {
        let paths = AppPaths::default();
        let opened = load_or_create_db_key(paths.data_dir())
            .and_then(|key| AppController::open_encrypted_persistent(paths.data_dir(), &key))
            .or_else(|_| AppController::open_persistent(paths.data_dir()));
        match opened {
            Ok(controller) => {
                let mut app = Self {
                    controller,
                    _media_dir: None,
                    _background_sync_task: None,
                    focus_handle: cx.as_ref().map(|c| c.focus_handle()),
                    search_focused: false,
                    chat_filter: ChatFilter::All,
                    in_chat_search_open: false,
                    in_chat_search_query: String::new(),
                    sync_panel_open: false,
                    device_link_panel_open: false,
                    new_chat_open: false,
                    preferences_open: false,
                    shortcuts_open: false,
                    chat_info_open: false,
                    media_drawer_open: false,
                    poll_creator_open: false,
                    view_once_enabled: false,
                    forward_message_id: None,
                    form_focus: None,
                    direct_name: String::new(),
                    direct_phone: String::new(),
                    group_name: String::new(),
                    group_members: String::new(),
                    poll_question: String::new(),
                    poll_options: String::new(),
                    rename_group: String::new(),
                    add_group_member: String::new(),
                    selected_skin_tone: SkinTone::Default,
                    lightbox_picture: None,
                    editing_message_id: None,
                };
                if let Some(cx) = cx {
                    app._background_sync_task = Some(app.spawn_background_sync(cx));
                }
                app
            }
            Err(err) => {
                let mut app = Self::new_demo(cx);
                app.controller.status_banner = Some(format!(
                    "Persistent storage unavailable; using demo data: {err}"
                ));
                app
            }
        }
    }

    pub fn amoled_theme(&self) -> GpuiAmoledTheme {
        GpuiAmoledTheme::from(&self.controller.palette)
    }

    pub fn sync_now(&mut self) {
        match self.controller.sync_now() {
            Ok(report) => {
                self.controller.status_banner = Some(format!(
                    "Sync complete: {} contacts, {} chats, {} messages, {} reactions, {} receipts (cursor {})",
                    report.contacts_synced,
                    report.chats_synced,
                    report.messages_synced,
                    report.reactions_synced,
                    report.receipts_applied,
                    report.new_cursor,
                ));
            }
            Err(err) => self.controller.status_banner = Some(err.to_string()),
        }
    }

    pub fn start_device_linking(&mut self) {
        if let Err(err) = self.controller.start_device_linking("signal-rs (GPUI)") {
            self.controller.status_banner = Some(err.to_string());
        }
    }

    pub fn complete_local_device_link(&mut self, device_id: u32) {
        if let Err(err) = self.controller.complete_local_device_link(device_id) {
            self.controller.status_banner = Some(err.to_string());
        } else {
            self.controller.status_banner = Some(format!("Linked device #{device_id}"));
        }
    }

    pub fn unlink_device(&mut self) {
        if let Err(err) = self.controller.unlink_device() {
            self.controller.status_banner = Some(err.to_string());
        } else {
            self.controller.status_banner = Some("Device unlinked".to_string());
        }
    }

    fn spawn_background_sync(&self, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(15))
                    .await;
                let result = this.update(cx, |app, cx| {
                    app.run_background_sync_tick();
                    cx.notify();
                });
                if result.is_err() {
                    break;
                }
            }
        })
    }

    pub fn insert_emoji(&mut self, glyph: &str) {
        let toned = self
            .controller
            .emojis
            .apply_skin_tone(glyph, self.selected_skin_tone);
        self.controller.append_emoji_to_composer(&toned);
        self.controller.emojis.record_recent(&toned);
    }

    pub fn open_lightbox(&mut self, picture: PictureAttachment) {
        self.lightbox_picture = Some(picture);
    }

    pub fn close_lightbox(&mut self) {
        self.lightbox_picture = None;
    }

    pub fn typing_subtitle(&self) -> Option<String> {
        let chat_id = self.controller.active_chat_id.as_deref()?;
        let typers = self.controller.typing_peers.get(chat_id)?;
        if typers.is_empty() {
            return None;
        }
        if typers.len() == 1 {
            Some(format!("{} is typing...", typers[0]))
        } else {
            Some(format!("{} are typing...", typers.join(", ")))
        }
    }

    pub fn cycle_disappearing_timer(&mut self) {
        let Some(chat_id) = self.controller.active_chat_id.clone() else {
            return;
        };
        let current = self
            .controller
            .active_chat()
            .ok()
            .flatten()
            .and_then(|chat| chat.disappearing_timer_secs);
        let current_idx = DISAPPEARING_TIMER_PRESETS
            .iter()
            .position(|preset| *preset == current)
            .unwrap_or(0);
        let next = DISAPPEARING_TIMER_PRESETS[(current_idx + 1) % DISAPPEARING_TIMER_PRESETS.len()];
        if let Err(err) = self
            .controller
            .set_disappearing_timer(&chat_id, next.unwrap_or(0))
        {
            self.controller.status_banner = Some(err.to_string());
        }
    }

    pub fn toggle_read_receipts(&mut self) {
        let enabled = !self.controller.read_receipts_enabled;
        if let Err(err) = self.controller.set_read_receipts_enabled(enabled) {
            self.controller.status_banner = Some(err.to_string());
        }
    }

    pub fn start_editing_message(&mut self, message_id: &str) {
        let text = self
            .controller
            .active_messages()
            .unwrap_or_default()
            .into_iter()
            .find(|msg| msg.id == message_id && !msg.deleted)
            .and_then(|msg| match msg.body {
                MessageBody::Text(text) if msg.is_outgoing => Some(text),
                _ => None,
            });
        if let Some(text) = text {
            self.controller.composer_text = text;
            self.controller.clear_reply_target();
            self.controller.active_picker = ActivePicker::None;
            self.editing_message_id = Some(message_id.to_string());
        }
    }

    pub fn cancel_edit(&mut self) {
        if self.editing_message_id.take().is_some() {
            self.controller.composer_text.clear();
        }
    }

    fn submit_composer(&mut self) {
        if let Some(message_id) = self.editing_message_id.clone() {
            let text = self.controller.composer_text.trim().to_string();
            if text.is_empty() {
                return;
            }
            match self.controller.edit_message(&message_id, &text) {
                Ok(()) => {
                    self.editing_message_id = None;
                    self.controller.composer_text.clear();
                    self.controller.status_banner = None;
                }
                Err(err) => self.controller.status_banner = Some(err.to_string()),
            }
            return;
        }
        if let Err(err) = self.controller.send_current_composer() {
            self.controller.status_banner = Some(err.to_string());
        }
    }

    fn send_quick_voice_note(&mut self) {
        if let Err(err) = self
            .controller
            .send_voice_note(3, b"OggS\x00signal-rs-quick-voice-note")
        {
            self.controller.status_banner = Some(err.to_string());
        }
    }

    fn send_file_attachment(&mut self, path: &Path) {
        if let Err(err) = self.controller.send_file_attachment(path) {
            self.controller.status_banner = Some(err.to_string());
        }
    }

    fn import_sticker_pack_path(&mut self, path: &Path) {
        let json = match std::fs::read_to_string(path) {
            Ok(json) => json,
            Err(err) => {
                self.controller.status_banner = Some(err.to_string());
                return;
            }
        };
        match self.controller.import_sticker_pack_json(&json) {
            Ok(pack) => {
                self.controller.selected_sticker_pack_id = pack.id;
                self.controller.status_banner =
                    Some(format!("Imported sticker pack: {}", pack.title));
            }
            Err(err) => self.controller.status_banner = Some(err.to_string()),
        }
    }

    pub fn run_background_sync_tick(&mut self) {
        match self.controller.background_sync_tick() {
            Ok((_report, events)) => {
                for NotificationEvent {
                    chat_title,
                    sender_name,
                    preview,
                    ..
                } in events
                {
                    let _ = notify_rust::Notification::new()
                        .appname("signal-rs")
                        .summary(&format!("{chat_title} • {sender_name}"))
                        .body(&preview)
                        .show();
                }
            }
            Err(err) => {
                self.controller.status_banner = Some(format!("Background sync failed: {err}"));
            }
        }
    }

    fn toggle_device_link_panel(&mut self) {
        self.device_link_panel_open = !self.device_link_panel_open;
        if self.device_link_panel_open && matches!(self.controller.link_state, LinkState::Unlinked)
        {
            self.start_device_linking();
        }
    }

    fn render_device_link_panel(
        &self,
        theme: GpuiAmoledTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut details = div().flex().flex_col().gap_2().flex_1();
        match &self.controller.link_state {
            LinkState::PendingQr {
                provisioning_uri,
                qr_matrix,
                device_name,
                ..
            } => {
                let mut qr = div()
                    .flex()
                    .flex_col()
                    .gap_0()
                    .p_2()
                    .bg(gpui::rgb(0xffffff));
                for row in qr_matrix {
                    let mut qr_row = div().flex().gap_0();
                    for &is_dark in row {
                        qr_row = qr_row.child(div().w(px(4.0)).h(px(4.0)).bg(if is_dark {
                            gpui::rgb(0x000000)
                        } else {
                            gpui::rgb(0xffffff)
                        }));
                    }
                    qr = qr.child(qr_row);
                }
                details = details
                    .child(
                        div()
                            .text_base()
                            .text_color(theme.text_primary)
                            .child(format!("Link {device_name}")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .child("Scan this QR code from Signal's linked devices settings."),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_xs()
                            .text_color(theme.accent_signal_blue)
                            .child(provisioning_uri.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .id("complete-local-link")
                                    .px_3()
                                    .py_2()
                                    .rounded_md()
                                    .bg(theme.accent_signal_blue)
                                    .text_sm()
                                    .text_color(theme.text_on_accent)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.complete_local_device_link(2);
                                        cx.notify();
                                    }))
                                    .child("Complete Local Link"),
                            )
                            .child(self.render_unlink_button(theme, cx)),
                    );

                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_4()
                    .p_4()
                    .bg(theme.surface_1)
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .child(qr)
                    .child(details)
            }
            LinkState::Linked {
                device_id,
                device_name,
                linked_at_ms,
            } => {
                details = details
                    .child(
                        div()
                            .text_base()
                            .text_color(theme.text_primary)
                            .child(format!("Linked device #{device_id}")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.text_secondary)
                            .child(device_name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(format!("Linked at {linked_at_ms}")),
                    )
                    .child(self.render_unlink_button(theme, cx));
                div()
                    .w_full()
                    .flex()
                    .p_4()
                    .bg(theme.surface_1)
                    .border_b_1()
                    .border_color(theme.border_subtle)
                    .child(details)
            }
            LinkState::Unlinked => div()
                .w_full()
                .flex()
                .p_4()
                .bg(theme.surface_1)
                .border_b_1()
                .border_color(theme.border_subtle)
                .child(
                    div()
                        .id("start-device-link")
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .bg(theme.accent_signal_blue)
                        .text_sm()
                        .text_color(theme.text_on_accent)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.start_device_linking();
                            cx.notify();
                        }))
                        .child("Generate Link QR"),
                ),
        }
    }

    fn render_unlink_button(
        &self,
        theme: GpuiAmoledTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id("unlink-device")
            .px_3()
            .py_2()
            .rounded_md()
            .bg(theme.surface_3)
            .text_sm()
            .text_color(theme.danger)
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.unlink_device();
                cx.notify();
            }))
            .child("Unlink")
    }

    pub fn select_chat(&mut self, chat_id: &str) {
        let _ = self.controller.select_chat(chat_id);
        self.search_focused = false;
    }

    pub fn send_composer(&mut self) {
        self.submit_composer();
    }

    pub fn attach_sample_picture(&mut self) {
        if let Ok(bytes) = generate_sample_png(320, 180, (44, 107, 237))
            && let Err(err) =
                self.controller
                    .attach_picture_bytes(&bytes, "amoled-gpui-shot.png", None)
        {
            self.controller.status_banner = Some(err.to_string());
        }
    }

    pub fn attach_picture_from_path(&mut self, path: &Path) {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) => {
                self.controller.status_banner = Some(err.to_string());
                return;
            }
        };
        let filename = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "picture".to_string());
        if let Err(err) = self
            .controller
            .attach_picture_bytes(&bytes, &filename, None)
        {
            self.controller.status_banner = Some(err.to_string());
        }
    }

    fn attach_view_once_picture_from_path(&mut self, path: &Path) {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) => {
                self.controller.status_banner = Some(err.to_string());
                return;
            }
        };
        let filename = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "picture".to_string());
        if let Err(err) = self.attach_view_once_picture(&bytes, &filename) {
            self.controller.status_banner = Some(err.to_string());
        }
    }

    pub fn send_sticker(&mut self, pack_id: &str, sticker_id: &str) {
        if let Err(err) = self.controller.send_sticker(pack_id, sticker_id) {
            self.controller.status_banner = Some(err.to_string());
        }
    }

    pub fn toggle_reaction(&mut self, message_id: &str, emoji: &str) {
        if let Err(err) = self.controller.toggle_reaction(message_id, emoji) {
            self.controller.status_banner = Some(err.to_string());
        }
    }

    pub fn open_note_to_self(&mut self) -> CoreResult<Chat> {
        let chat = self.controller.open_or_create_note_to_self()?;
        self.new_chat_open = false;
        self.search_focused = false;
        Ok(chat)
    }

    pub fn create_direct_chat(
        &mut self,
        name: impl Into<String>,
        phone: Option<String>,
    ) -> CoreResult<Chat> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(signal_core::CoreError::Service(
                "contact name cannot be empty".into(),
            ));
        }
        let chat = self.controller.create_direct_chat(name.trim(), phone)?;
        self.new_chat_open = false;
        self.direct_name.clear();
        self.direct_phone.clear();
        Ok(chat)
    }

    pub fn create_group_chat(
        &mut self,
        title: impl Into<String>,
        members: Vec<String>,
    ) -> CoreResult<Chat> {
        let title = title.into();
        if title.trim().is_empty() {
            return Err(signal_core::CoreError::Service(
                "group name cannot be empty".into(),
            ));
        }
        let chat = self.controller.create_group_chat(title.trim(), members)?;
        self.new_chat_open = false;
        self.group_name.clear();
        self.group_members.clear();
        Ok(chat)
    }

    pub fn toggle_chat_pin(&mut self, chat_id: &str) -> CoreResult<bool> {
        self.controller.toggle_pin_chat(chat_id)
    }

    pub fn toggle_chat_mute(&mut self, chat_id: &str) -> CoreResult<bool> {
        self.controller.toggle_mute_chat(chat_id)
    }

    pub fn toggle_chat_archive(&mut self, chat_id: &str) -> CoreResult<bool> {
        self.controller.toggle_archive_chat(chat_id)
    }

    pub fn mark_chat_unread(&mut self, chat_id: &str) -> CoreResult<()> {
        self.controller.mark_chat_unread(chat_id)
    }

    pub fn set_chat_color(&mut self, chat_id: &str, preset: ChatColorPreset) -> CoreResult<()> {
        self.controller.set_chat_bubble_color(chat_id, preset)
    }

    pub fn toggle_chat_verification(&mut self, chat_id: &str) -> CoreResult<SafetyNumber> {
        let current = self.controller.safety_number_for_chat(chat_id)?;
        self.controller
            .set_chat_verified(chat_id, !current.verified)
    }

    pub fn toggle_contact_block(&mut self, contact_id: &str) -> CoreResult<bool> {
        self.controller.toggle_block_contact(contact_id)
    }

    pub fn create_poll(
        &mut self,
        question: impl Into<String>,
        options: Vec<String>,
        allow_multiple: bool,
    ) -> CoreResult<CoreMessage> {
        let question = question.into();
        if question.trim().is_empty() {
            return Err(signal_core::CoreError::Service(
                "poll question cannot be empty".into(),
            ));
        }
        self.controller.send_poll(question, options, allow_multiple)
    }

    pub fn vote_in_poll(
        &mut self,
        message_id: &str,
        option_index: usize,
    ) -> CoreResult<CoreMessage> {
        self.controller.vote_poll(message_id, option_index)
    }

    pub fn close_chat_poll(&mut self, message_id: &str) -> CoreResult<CoreMessage> {
        self.controller.close_poll(message_id)
    }

    pub fn forward_message_to(
        &mut self,
        message_id: &str,
        target_chat_id: &str,
    ) -> CoreResult<CoreMessage> {
        self.controller.forward_message(message_id, target_chat_id)
    }

    pub fn pin_chat_message(&mut self, message_id: &str) -> CoreResult<()> {
        let chat_id = self.active_chat_id()?;
        self.controller.pin_message_in_chat(&chat_id, message_id)
    }

    pub fn unpin_chat_message(&mut self) -> CoreResult<()> {
        let chat_id = self.active_chat_id()?;
        self.controller.unpin_message_in_chat(&chat_id)
    }

    pub fn attach_view_once_picture(&mut self, bytes: &[u8], filename: &str) -> CoreResult<()> {
        self.controller
            .attach_view_once_picture_bytes(bytes, filename)?;
        self.view_once_enabled = false;
        Ok(())
    }

    pub fn open_view_once_message(&mut self, message_id: &str) -> CoreResult<bool> {
        let bytes = self.controller.open_view_once_media(message_id)?;
        let Some(bytes) = bytes else {
            self.lightbox_picture = None;
            self.controller.status_banner = Some("Viewed".into());
            return Ok(false);
        };
        drop(bytes);
        let message = self
            .controller
            .store
            .get_message(message_id)?
            .ok_or_else(|| {
                signal_core::CoreError::Service("view-once message disappeared".into())
            })?;
        let MessageBody::Picture(picture) = message.body else {
            return Err(signal_core::CoreError::Service(
                "message is not a picture".into(),
            ));
        };
        self.controller.status_banner = None;
        self.lightbox_picture = Some(picture);
        Ok(true)
    }

    pub fn shared_media_for_active_chat(&self) -> CoreResult<SharedMediaItems> {
        let messages = self.controller.active_messages()?;
        let mut media = SharedMediaItems::default();
        for message in messages.into_iter().filter(|message| !message.deleted) {
            match &message.body {
                MessageBody::Picture(picture) => media.photos.push(picture.filename.clone()),
                MessageBody::File(file) => media.files.push(file.filename.clone()),
                MessageBody::VoiceNote(voice) => media.voice_notes.push(voice.filename.clone()),
                _ => {}
            }
            if let Some(preview) = message.link_preview {
                media
                    .links
                    .push(format!("{} — {}", preview.domain, preview.title));
            }
        }
        Ok(media)
    }

    pub fn rename_active_group(&mut self, title: &str) -> CoreResult<Chat> {
        let chat_id = self.active_chat_id()?;
        self.controller.rename_group(&chat_id, title.trim())
    }

    pub fn add_active_group_member(&mut self, name: &str) -> CoreResult<Chat> {
        let chat_id = self.active_chat_id()?;
        if name.trim().is_empty() {
            return Err(signal_core::CoreError::Service(
                "member name cannot be empty".into(),
            ));
        }
        self.controller.add_group_member(&chat_id, name.trim())
    }

    pub fn remove_active_group_member(&mut self, member_id: &str) -> CoreResult<Chat> {
        let chat_id = self.active_chat_id()?;
        self.controller.remove_group_member(&chat_id, member_id)
    }

    pub fn leave_active_group(&mut self) -> CoreResult<Chat> {
        let chat_id = self.active_chat_id()?;
        self.controller.leave_group(&chat_id)
    }

    fn active_chat_id(&self) -> CoreResult<String> {
        self.controller
            .active_chat_id
            .clone()
            .ok_or_else(|| signal_core::CoreError::ChatNotFound("no active chat selected".into()))
    }

    fn set_form_text(&mut self, text: &str) {
        let target = match self.form_focus {
            Some(FormField::DirectName) => &mut self.direct_name,
            Some(FormField::DirectPhone) => &mut self.direct_phone,
            Some(FormField::GroupName) => &mut self.group_name,
            Some(FormField::GroupMembers) => &mut self.group_members,
            Some(FormField::PollQuestion) => &mut self.poll_question,
            Some(FormField::PollOptions) => &mut self.poll_options,
            Some(FormField::RenameGroup) => &mut self.rename_group,
            Some(FormField::AddGroupMember) => &mut self.add_group_member,
            None => return,
        };
        target.push_str(text);
    }

    fn pop_form_text(&mut self) -> bool {
        let target = match self.form_focus {
            Some(FormField::DirectName) => &mut self.direct_name,
            Some(FormField::DirectPhone) => &mut self.direct_phone,
            Some(FormField::GroupName) => &mut self.group_name,
            Some(FormField::GroupMembers) => &mut self.group_members,
            Some(FormField::PollQuestion) => &mut self.poll_question,
            Some(FormField::PollOptions) => &mut self.poll_options,
            Some(FormField::RenameGroup) => &mut self.rename_group,
            Some(FormField::AddGroupMember) => &mut self.add_group_member,
            None => return false,
        };
        target.pop().is_some()
    }

    fn handle_command_shortcut(&mut self, key: &str, shift: bool) -> bool {
        match key.to_ascii_lowercase().as_str() {
            "n" if !shift => self.new_chat_open = true,
            "f" if shift => {
                self.in_chat_search_open = true;
                self.in_chat_search_query.clear();
                self.search_focused = false;
            }
            "f" => {
                self.search_focused = !self.search_focused;
                self.in_chat_search_open = false;
            }
            "m" if shift => {
                self.media_drawer_open = !self.media_drawer_open;
                if self.media_drawer_open {
                    self.chat_info_open = false;
                }
            }
            "a" if shift => {
                if let Some(chat_id) = self.controller.active_chat_id.clone()
                    && let Err(err) = self.toggle_chat_archive(&chat_id)
                {
                    self.controller.status_banner = Some(err.to_string());
                }
            }
            "," | "comma" => self.preferences_open = !self.preferences_open,
            "/" | "slash" => {
                self.shortcuts_open = !self.shortcuts_open;
                if self.shortcuts_open {
                    self.preferences_open = false;
                }
            }
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" if !shift => {
                let index = key.parse::<usize>().unwrap_or(1) - 1;
                match self.controller.active_chats() {
                    Ok(chats) => {
                        if let Some(chat) = chats.get(index) {
                            let chat_id = chat.id.clone();
                            self.select_chat(&chat_id);
                        }
                    }
                    Err(err) => self.controller.status_banner = Some(err.to_string()),
                }
            }
            _ => return false,
        }
        true
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let command = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        let shift = event.keystroke.modifiers.shift;

        if command && self.handle_command_shortcut(key, shift) {
            cx.notify();
            return;
        }

        if command && key.eq_ignore_ascii_case("v") {
            if let Some(item) = cx.read_from_clipboard()
                && let Some(text) = item.text()
            {
                if self.form_focus.is_some() {
                    self.set_form_text(&text);
                } else if self.in_chat_search_open {
                    self.in_chat_search_query.push_str(&text);
                } else if self.search_focused {
                    let mut query = self.controller.search_query.clone();
                    query.push_str(&text);
                    let _ = self.controller.set_search_query(query);
                } else {
                    self.controller.composer_text.push_str(&text);
                }
            }
            cx.notify();
            return;
        }
        if command && key.eq_ignore_ascii_case("c") {
            let text = if self.search_focused {
                self.controller.search_query.clone()
            } else {
                self.controller.composer_text.clone()
            };
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            cx.notify();
            return;
        }
        if key == "tab" {
            self.search_focused = !self.search_focused;
            cx.notify();
            return;
        }
        if key == "u" && (event.keystroke.modifiers.control || event.keystroke.modifiers.platform) {
            if self.search_focused {
                let _ = self.controller.set_search_query("");
            } else {
                self.controller.composer_text.clear();
            }
            cx.notify();
            return;
        }

        if self.form_focus.is_some() {
            match key {
                "backspace" => {
                    if !self.pop_form_text() {
                        self.form_focus = None;
                    }
                }
                "escape" => self.form_focus = None,
                _ => {
                    if let Some(ch) = &event.keystroke.key_char {
                        self.set_form_text(ch);
                    }
                }
            }
            cx.notify();
            return;
        }

        if self.in_chat_search_open {
            match key {
                "backspace" => {
                    self.in_chat_search_query.pop();
                }
                "escape" => {
                    self.in_chat_search_open = false;
                    self.in_chat_search_query.clear();
                }
                _ => {
                    if let Some(ch) = &event.keystroke.key_char {
                        self.in_chat_search_query.push_str(ch);
                    }
                }
            }
            cx.notify();
            return;
        }

        if self.search_focused {
            match key {
                "backspace" => {
                    let mut q = self.controller.search_query.clone();
                    q.pop();
                    let _ = self.controller.set_search_query(q);
                }
                "escape" => {
                    let _ = self.controller.set_search_query("");
                    self.search_focused = false;
                }
                _ => {
                    if let Some(ch) = &event.keystroke.key_char {
                        let mut q = self.controller.search_query.clone();
                        q.push_str(ch);
                        let _ = self.controller.set_search_query(q);
                    }
                }
            }
            cx.notify();
            return;
        }

        match key {
            "enter" => {
                self.send_composer();
            }
            "backspace" => {
                self.controller.composer_text.pop();
            }
            "escape" => {
                if self.lightbox_picture.is_some() {
                    self.close_lightbox();
                }
                self.controller.active_picker = ActivePicker::None;
            }
            _ => {
                if let Some(ch) = &event.keystroke.key_char {
                    self.controller.composer_text.push_str(ch);
                }
            }
        }
        cx.notify();
    }

    fn render_text_field(
        &self,
        label: &'static str,
        value: &str,
        field: FormField,
        theme: GpuiAmoledTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let focused = self.form_focus == Some(field);
        let display = if value.is_empty() {
            format!("{label}: click and type")
        } else {
            format!("{label}: {value}")
        };
        div()
            .id(label)
            .w_full()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(theme.surface_2)
            .border_1()
            .border_color(if focused {
                theme.accent_signal_blue
            } else {
                theme.border_subtle
            })
            .text_sm()
            .text_color(if value.is_empty() {
                theme.text_muted
            } else {
                theme.text_primary
            })
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.form_focus = Some(field);
                this.search_focused = false;
                cx.notify();
            }))
            .child(display)
    }

    fn render_new_chat_panel(
        &self,
        theme: GpuiAmoledTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x000000d8))
            .child(
                div()
                    .w(px(430.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .rounded_xl()
                    .bg(theme.surface_1)
                    .border_1()
                    .border_color(theme.border_strong)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_base()
                                    .text_color(theme.text_primary)
                                    .child("New conversation"),
                            )
                            .child(
                                div()
                                    .id("close-new-chat")
                                    .cursor_pointer()
                                    .text_color(theme.text_secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.new_chat_open = false;
                                        this.form_focus = None;
                                        cx.notify();
                                    }))
                                    .child("✕"),
                            ),
                    )
                    .child(
                        div()
                            .id("new-note-to-self")
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(theme.surface_2)
                            .text_sm()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Err(err) = this.open_note_to_self() {
                                    this.controller.status_banner = Some(err.to_string());
                                }
                                cx.notify();
                            }))
                            .child("📝  Note to Self"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .child("Create a direct chat"),
                    )
                    .child(self.render_text_field(
                        "Name",
                        &self.direct_name,
                        FormField::DirectName,
                        theme,
                        cx,
                    ))
                    .child(self.render_text_field(
                        "Phone (optional)",
                        &self.direct_phone,
                        FormField::DirectPhone,
                        theme,
                        cx,
                    ))
                    .child(
                        div()
                            .id("create-direct-chat")
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(theme.accent_signal_blue)
                            .text_sm()
                            .text_color(theme.text_on_accent)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let phone = (!this.direct_phone.trim().is_empty())
                                    .then(|| this.direct_phone.trim().to_string());
                                if let Err(err) = this
                                    .create_direct_chat(this.direct_name.trim().to_string(), phone)
                                {
                                    this.controller.status_banner = Some(err.to_string());
                                }
                                this.form_focus = None;
                                cx.notify();
                            }))
                            .child("Create Direct Chat"),
                    )
                    .child(
                        div()
                            .border_t_1()
                            .border_color(theme.border_subtle)
                            .pt_2()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .child("Create a group · separate member names with commas"),
                    )
                    .child(self.render_text_field(
                        "Group name",
                        &self.group_name,
                        FormField::GroupName,
                        theme,
                        cx,
                    ))
                    .child(self.render_text_field(
                        "Members",
                        &self.group_members,
                        FormField::GroupMembers,
                        theme,
                        cx,
                    ))
                    .child(
                        div()
                            .id("create-group-chat")
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(theme.accent_signal_blue)
                            .text_sm()
                            .text_color(theme.text_on_accent)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let members = this
                                    .group_members
                                    .split(',')
                                    .map(str::trim)
                                    .filter(|name| !name.is_empty())
                                    .map(str::to_string)
                                    .collect();
                                let title = this.group_name.trim().to_string();
                                if let Err(err) = this.create_group_chat(title, members) {
                                    this.controller.status_banner = Some(err.to_string());
                                }
                                this.form_focus = None;
                                cx.notify();
                            }))
                            .child("Create Group Chat"),
                    ),
            )
    }

    fn render_preferences_modal(
        &self,
        theme: GpuiAmoledTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x000000d8))
            .child(
                div()
                    .w(px(430.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .rounded_xl()
                    .bg(theme.surface_1)
                    .border_1()
                    .border_color(theme.border_strong)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_base()
                                    .text_color(theme.text_primary)
                                    .child("Preferences"),
                            )
                            .child(
                                div()
                                    .id("close-preferences")
                                    .cursor_pointer()
                                    .text_color(theme.text_secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.preferences_open = false;
                                        cx.notify();
                                    }))
                                    .child("✕"),
                            ),
                    )
                    .child(
                        div()
                            .id("preferences-receipts")
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(theme.surface_2)
                            .text_sm()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_read_receipts();
                                cx.notify();
                            }))
                            .child(format!(
                                "Read receipts  ·  {}",
                                if self.controller.read_receipts_enabled {
                                    "On"
                                } else {
                                    "Off"
                                }
                            )),
                    )
                    .child(div().text_xs().text_color(theme.text_secondary).child(
                        "Signal Blue • AMOLED black • device linking and sync are in the sidebar",
                    ))
                    .child(
                        div()
                            .id("open-shortcuts")
                            .px_3()
                            .py_2()
                            .rounded_md()
                            .bg(theme.surface_3)
                            .text_sm()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.preferences_open = false;
                                this.shortcuts_open = true;
                                cx.notify();
                            }))
                            .child("Keyboard shortcuts"),
                    ),
            )
    }

    fn render_shortcuts_modal(
        &self,
        theme: GpuiAmoledTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgba(0x000000d8))
            .child(
                div()
                    .w(px(430.0))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_4()
                    .rounded_xl()
                    .bg(theme.surface_1)
                    .border_1()
                    .border_color(theme.border_strong)
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .child(
                                div()
                                    .text_base()
                                    .text_color(theme.text_primary)
                                    .child("Keyboard shortcuts"),
                            )
                            .child(
                                div()
                                    .id("close-shortcuts")
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.shortcuts_open = false;
                                        cx.notify();
                                    }))
                                    .child("✕"),
                            ),
                    )
                    .children(
                        [
                            "Ctrl+N  ·  New chat",
                            "Ctrl+F  ·  Search messages",
                            "Ctrl+Shift+F  ·  Search this chat",
                            "Ctrl+Shift+M  ·  All media",
                            "Ctrl+Shift+A  ·  Archive chat",
                            "Ctrl+,  ·  Preferences",
                            "Ctrl+/  ·  Keyboard shortcuts",
                            "Ctrl+1…9  ·  Jump to chat",
                        ]
                        .into_iter()
                        .map(|shortcut| {
                            div()
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .bg(theme.surface_2)
                                .text_sm()
                                .text_color(theme.text_secondary)
                                .child(shortcut)
                        }),
                    ),
            )
    }

    fn render_chat_info_drawer(
        &self,
        theme: GpuiAmoledTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(chat) = self.controller.active_chat().ok().flatten() else {
            return div().w(px(300.0));
        };
        let chat_id = chat.id.clone();
        let mut drawer = div()
            .w(px(330.0))
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .bg(theme.surface_1)
            .border_l_1()
            .border_color(theme.border_subtle)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_base()
                            .text_color(theme.text_primary)
                            .child(chat.title.clone()),
                    )
                    .child(
                        div()
                            .id("close-chat-info")
                            .cursor_pointer()
                            .text_color(theme.text_secondary)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.chat_info_open = false;
                                cx.notify();
                            }))
                            .child("✕"),
                    ),
            );

        let mut controls = div().flex().flex_wrap().gap_1();
        let pinned_label = if chat.pinned {
            "Unpin chat"
        } else {
            "Pin chat"
        };
        let muted_label = if chat.muted { "Unmute" } else { "Mute" };
        let archived_label = if chat.archived {
            "Unarchive"
        } else {
            "Archive"
        };
        for (control_id, label, action) in [
            ("info-pin-chat", pinned_label, 0_u8),
            ("info-mute-chat", muted_label, 1_u8),
            ("info-archive-chat", archived_label, 2_u8),
            ("info-mark-unread", "Mark unread", 3_u8),
        ] {
            let chat_id = chat_id.clone();
            controls = controls.child(
                div()
                    .id(control_id)
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme.surface_2)
                    .text_xs()
                    .text_color(theme.text_primary)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let result = match action {
                            0 => this.toggle_chat_pin(&chat_id).map(|_| ()),
                            1 => this.toggle_chat_mute(&chat_id).map(|_| ()),
                            2 => this.toggle_chat_archive(&chat_id).map(|_| ()),
                            _ => this.mark_chat_unread(&chat_id),
                        };
                        if let Err(err) = result {
                            this.controller.status_banner = Some(err.to_string());
                        }
                        cx.notify();
                    }))
                    .child(label),
            );
        }
        drawer = drawer.child(controls).child(
            div()
                .text_sm()
                .text_color(theme.text_primary)
                .child("Message color"),
        );
        let current_color = self.controller.chat_bubble_color(&chat_id);
        let mut swatches = div().flex().flex_wrap().gap_2();
        for (index, preset) in ChatColorPreset::ALL.into_iter().enumerate() {
            let chat_id = chat_id.clone();
            let color = to_gpui_color(preset.rgb());
            swatches = swatches.child(
                div()
                    .id(("chat-color", index))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme.surface_2)
                    .border_1()
                    .border_color(if current_color == preset.rgb() {
                        theme.accent_signal_blue
                    } else {
                        theme.border_subtle
                    })
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Err(err) = this.set_chat_color(&chat_id, preset) {
                            this.controller.status_banner = Some(err.to_string());
                        }
                        cx.notify();
                    }))
                    .child(div().size(px(10.0)).rounded_full().bg(color))
                    .child(preset.label()),
            );
        }
        drawer = drawer.child(swatches);

        match self.controller.safety_number_for_chat(&chat_id) {
            Ok(safety_number) => {
                drawer = drawer.child(
                    div()
                        .text_sm()
                        .text_color(theme.text_primary)
                        .child("Safety number"),
                );
                let mut grid = div().flex().flex_wrap().gap_1();
                for (index, group) in safety_number.groups.iter().enumerate() {
                    grid = grid.child(
                        div()
                            .id(("safety-group", index))
                            .w(px(62.0))
                            .px_1()
                            .py_1()
                            .rounded_md()
                            .bg(theme.surface_2)
                            .text_center()
                            .text_xs()
                            .text_color(theme.text_primary)
                            .child(group.clone()),
                    );
                }
                let verified = safety_number.verified;
                let chat_id = chat_id.clone();
                drawer = drawer.child(grid).child(
                    div()
                        .id("toggle-verified")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(if verified {
                            theme.accent_signal_blue
                        } else {
                            theme.surface_2
                        })
                        .text_xs()
                        .text_color(if verified {
                            theme.text_on_accent
                        } else {
                            theme.text_primary
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Err(err) = this.toggle_chat_verification(&chat_id) {
                                this.controller.status_banner = Some(err.to_string());
                            }
                            cx.notify();
                        }))
                        .child(if verified {
                            "✓ Verified · Unverify"
                        } else {
                            "Verify safety number"
                        }),
                );
            }
            Err(err) => {
                drawer = drawer.child(
                    div()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(err.to_string()),
                );
            }
        }

        match chat.kind {
            ChatKind::Direct { peer_id } => {
                let blocked = self.controller.is_contact_blocked(&peer_id);
                drawer = drawer.child(
                    div()
                        .id("toggle-contact-block")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(theme.surface_2)
                        .text_xs()
                        .text_color(theme.danger)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Err(err) = this.toggle_contact_block(&peer_id) {
                                this.controller.status_banner = Some(err.to_string());
                            }
                            cx.notify();
                        }))
                        .child(if blocked {
                            "Unblock contact"
                        } else {
                            "Block contact"
                        }),
                );
            }
            ChatKind::Group { member_ids } => {
                drawer = drawer
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.text_primary)
                            .child("Group members"),
                    )
                    .child(self.render_text_field(
                        "Rename group",
                        &self.rename_group,
                        FormField::RenameGroup,
                        theme,
                        cx,
                    ))
                    .child(
                        div()
                            .id("rename-group")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(theme.surface_2)
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let title = this.rename_group.trim().to_string();
                                match this.rename_active_group(&title) {
                                    Ok(_) => this.rename_group.clear(),
                                    Err(err) => {
                                        this.controller.status_banner = Some(err.to_string())
                                    }
                                }
                                this.form_focus = None;
                                cx.notify();
                            }))
                            .child("Rename"),
                    )
                    .child(self.render_text_field(
                        "Add member",
                        &self.add_group_member,
                        FormField::AddGroupMember,
                        theme,
                        cx,
                    ))
                    .child(
                        div()
                            .id("add-group-member")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(theme.surface_2)
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let name = this.add_group_member.trim().to_string();
                                match this.add_active_group_member(&name) {
                                    Ok(_) => this.add_group_member.clear(),
                                    Err(err) => {
                                        this.controller.status_banner = Some(err.to_string())
                                    }
                                }
                                this.form_focus = None;
                                cx.notify();
                            }))
                            .child("Add member"),
                    );
                for (index, member_id) in member_ids.iter().enumerate() {
                    let name = self
                        .controller
                        .store
                        .get_contact(member_id)
                        .ok()
                        .flatten()
                        .map_or_else(|| member_id.clone(), |contact| contact.name);
                    let member_id = member_id.clone();
                    if member_id != self.controller.self_contact.id {
                        drawer = drawer.child(
                            div()
                                .id(("remove-member", index))
                                .flex()
                                .items_center()
                                .justify_between()
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .bg(theme.surface_2)
                                .text_xs()
                                .text_color(theme.text_secondary)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Err(err) = this.remove_active_group_member(&member_id) {
                                        this.controller.status_banner = Some(err.to_string());
                                    }
                                    cx.notify();
                                }))
                                .child(format!("{name}  ·  Remove")),
                        );
                    }
                }
                drawer = drawer.child(
                    div()
                        .id("leave-group")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(theme.surface_2)
                        .text_xs()
                        .text_color(theme.danger)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Err(err) = this.leave_active_group() {
                                this.controller.status_banner = Some(err.to_string());
                            }
                            cx.notify();
                        }))
                        .child("Leave group"),
                );
            }
        }
        drawer
    }

    fn render_media_drawer(
        &self,
        theme: GpuiAmoledTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut drawer = div()
            .w(px(300.0))
            .h_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(theme.surface_1)
            .border_l_1()
            .border_color(theme.border_subtle)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(
                        div()
                            .text_base()
                            .text_color(theme.text_primary)
                            .child("Shared media"),
                    )
                    .child(
                        div()
                            .id("close-media-drawer")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.media_drawer_open = false;
                                cx.notify();
                            }))
                            .child("✕"),
                    ),
            );
        match self.shared_media_for_active_chat() {
            Ok(media) => {
                for (section, items) in [
                    ("Photos", media.photos),
                    ("Files", media.files),
                    ("Voice Notes", media.voice_notes),
                    ("Links", media.links),
                ] {
                    drawer = drawer.child(
                        div()
                            .text_sm()
                            .text_color(theme.accent_signal_blue)
                            .child(section),
                    );
                    if items.is_empty() {
                        drawer = drawer.child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child("None shared"),
                        );
                    } else {
                        for (index, item) in items.into_iter().enumerate() {
                            drawer = drawer.child(
                                div()
                                    .id(("media-item", index))
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(theme.surface_2)
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .child(item),
                            );
                        }
                    }
                }
            }
            Err(err) => {
                drawer = drawer.child(
                    div()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(err.to_string()),
                );
            }
        }
        drawer
    }

    fn render_poll_creator(
        &self,
        theme: GpuiAmoledTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(theme.surface_1)
            .border_t_1()
            .border_color(theme.border_subtle)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.text_primary)
                            .child("Create a poll"),
                    )
                    .child(
                        div()
                            .id("close-poll-creator")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.poll_creator_open = false;
                                this.form_focus = None;
                                cx.notify();
                            }))
                            .child("✕"),
                    ),
            )
            .child(self.render_text_field(
                "Question",
                &self.poll_question,
                FormField::PollQuestion,
                theme,
                cx,
            ))
            .child(self.render_text_field(
                "Options (comma-separated)",
                &self.poll_options,
                FormField::PollOptions,
                theme,
                cx,
            ))
            .child(
                div()
                    .id("send-poll")
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(theme.accent_signal_blue)
                    .text_sm()
                    .text_color(theme.text_on_accent)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        let options = this
                            .poll_options
                            .split(',')
                            .map(str::trim)
                            .filter(|option| !option.is_empty())
                            .map(str::to_string)
                            .collect();
                        let question = this.poll_question.trim().to_string();
                        match this.create_poll(question, options, false) {
                            Ok(_) => {
                                this.poll_creator_open = false;
                                this.poll_question.clear();
                                this.poll_options.clear();
                                this.form_focus = None;
                            }
                            Err(err) => this.controller.status_banner = Some(err.to_string()),
                        }
                        cx.notify();
                    }))
                    .child("Create Poll"),
            )
    }

    fn render_sidebar(&self, theme: GpuiAmoledTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let unread_total = self.controller.total_unread_count().unwrap_or(0);
        let chats = if self.chat_filter == ChatFilter::Archived {
            self.controller.archived_chats().unwrap_or_default()
        } else {
            self.controller.active_chats().unwrap_or_default()
        };
        let archived_count = self
            .controller
            .archived_chats()
            .map_or(0, |chats| chats.len());
        let has_search = !self.controller.search_query.trim().is_empty();
        let link_summary = match &self.controller.link_state {
            LinkState::Unlinked => "Unlinked".to_string(),
            LinkState::PendingQr { .. } => "Linking…".to_string(),
            LinkState::Linked { device_id, .. } => format!("Linked #{device_id}"),
        };
        let sync_summary = match &self.controller.sync_status {
            SyncStatus::Idle => "Not synced yet".to_string(),
            SyncStatus::Syncing => "Syncing…".to_string(),
            SyncStatus::Synced { cursor, .. } => format!("Synced • cursor {cursor}"),
            SyncStatus::Error(error) => format!("Sync failed: {error}"),
        };

        let search_placeholder: SharedString = if self.controller.search_query.is_empty() {
            "Search messages (FTS5)...".into()
        } else {
            self.controller.search_query.clone().into()
        };

        let mut list = div().flex().flex_col().gap_2().flex_1().overflow_hidden();

        if has_search {
            let results: Vec<_> = self
                .controller
                .search_results
                .iter()
                .filter(|hit| {
                    self.chat_filter != ChatFilter::Unread
                        || chats
                            .iter()
                            .any(|chat| chat.id == hit.chat_id && chat.unread_count > 0)
                })
                .collect();
            if results.is_empty() {
                list = list.child(
                    div()
                        .text_sm()
                        .text_color(theme.text_muted)
                        .child("No matching messages"),
                );
            } else {
                for (idx, hit) in results.into_iter().enumerate() {
                    let chat_id = hit.chat_id.clone();
                    list = list.child(
                        div()
                            .id(("search-hit", idx))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .p_2()
                            .rounded_md()
                            .bg(theme.surface_2)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.select_chat(&chat_id);
                                let _ = this.controller.set_search_query("");
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.accent_signal_blue)
                                    .child(format!("{} • {}", hit.chat_title, hit.sender_name)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.text_primary)
                                    .child(hit.snippet.clone()),
                            ),
                    );
                }
            }
        } else {
            for (idx, chat) in filter_chats(chats, self.chat_filter == ChatFilter::Unread)
                .into_iter()
                .enumerate()
            {
                list = list.child(self.render_chat_row(idx, chat, theme, cx));
            }
        }

        div()
            .w(px(300.0))
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_3()
            .bg(theme.surface_1)
            .border_r_1()
            .border_color(theme.border_subtle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_lg()
                            .text_color(theme.text_primary)
                            .child("signal-rs"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("new-chat")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(theme.surface_3)
                                    .text_xs()
                                    .text_color(theme.text_primary)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.new_chat_open = !this.new_chat_open;
                                        cx.notify();
                                    }))
                                    .child("+"),
                            )
                            .child(
                                div()
                                    .id("sidebar-note-to-self")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(theme.surface_3)
                                    .text_xs()
                                    .text_color(theme.text_primary)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Err(err) = this.open_note_to_self() {
                                            this.controller.status_banner = Some(err.to_string());
                                        }
                                        cx.notify();
                                    }))
                                    .child("📝"),
                            )
                            .child(
                                div()
                                    .id("sidebar-preferences")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(theme.surface_3)
                                    .text_xs()
                                    .text_color(theme.text_primary)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.preferences_open = !this.preferences_open;
                                        this.shortcuts_open = false;
                                        cx.notify();
                                    }))
                                    .child("⚙"),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(filter_tab(
                        "filter-all",
                        "All".into(),
                        self.chat_filter == ChatFilter::All,
                        theme,
                        cx,
                        ChatFilter::All,
                    ))
                    .child(filter_tab(
                        "filter-unread",
                        if unread_total > 0 {
                            format!("Unread {unread_total}")
                        } else {
                            "Unread".into()
                        },
                        self.chat_filter == ChatFilter::Unread,
                        theme,
                        cx,
                        ChatFilter::Unread,
                    ))
                    .child(filter_tab(
                        "filter-archived",
                        format!("Archived ({archived_count})"),
                        self.chat_filter == ChatFilter::Archived,
                        theme,
                        cx,
                        ChatFilter::Archived,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_2()
                    .rounded_md()
                    .bg(theme.surface_2)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.text_primary)
                                    .child("Sync & Device Linking"),
                            )
                            .child(
                                div()
                                    .id("toggle-sync-panel")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(theme.surface_3)
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sync_panel_open = !this.sync_panel_open;
                                        cx.notify();
                                    }))
                                    .child(if self.sync_panel_open {
                                        "Hide"
                                    } else {
                                        "Manage"
                                    }),
                            ),
                    )
                    .child(if self.sync_panel_open {
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .child(format!("Device: {link_summary}")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .child(format!("Sync: {sync_summary}")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("sync-now")
                                            .flex_1()
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .bg(theme.accent_signal_blue)
                                            .text_xs()
                                            .text_color(theme.text_on_accent)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.sync_now();
                                                cx.notify();
                                            }))
                                            .child("Sync"),
                                    )
                                    .child(
                                        div()
                                            .id("link-device")
                                            .flex_1()
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .bg(theme.surface_3)
                                            .text_xs()
                                            .text_color(theme.text_primary)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.toggle_device_link_panel();
                                                cx.notify();
                                            }))
                                            .child(if self.device_link_panel_open {
                                                "Close Link"
                                            } else {
                                                "Link Device"
                                            }),
                                    ),
                            )
                    } else {
                        div()
                    }),
            )
            .child(
                div()
                    .id("fts5-search-bar")
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(theme.surface_2)
                    .border_1()
                    .border_color(if self.search_focused {
                        theme.accent_signal_blue
                    } else {
                        theme.border_subtle
                    })
                    .text_sm()
                    .text_color(if self.controller.search_query.is_empty() {
                        theme.text_muted
                    } else {
                        theme.text_primary
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.search_focused = true;
                        cx.notify();
                    }))
                    .child({
                        let mut input = div().flex().items_center().child(search_placeholder);
                        if self.search_focused {
                            input = input.child(div().text_color(theme.text_muted).child("|"));
                        }
                        input
                    }),
            )
            .child(list)
    }

    fn render_chat_row(
        &self,
        idx: usize,
        chat: Chat,
        theme: GpuiAmoledTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_active = self.controller.active_chat_id.as_deref() == Some(chat.id.as_str());
        let avatar_color = Rgb::from_hex(&chat.avatar_hex)
            .map(to_gpui_color)
            .unwrap_or(theme.accent_signal_blue);
        let preview = chat
            .last_message_preview
            .clone()
            .unwrap_or_else(|| "No messages yet".to_string());
        let draft = self.controller.draft_for_chat(&chat.id);
        let chat_id = chat.id.clone();

        let mut title_row = div().flex().items_center().justify_between().child(
            div()
                .text_sm()
                .text_color(theme.text_primary)
                .child(chat.title.clone()),
        );
        if chat.pinned || chat.muted {
            let indicators = format!(
                "{}{}",
                if chat.pinned { "📌" } else { "" },
                if chat.muted { " 🔇" } else { "" }
            );
            title_row = title_row.child(
                div()
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(indicators),
            );
        }

        if chat.unread_count > 0 {
            title_row = title_row.child(
                div()
                    .px_2()
                    .rounded_md()
                    .bg(theme.accent_signal_blue)
                    .text_xs()
                    .text_color(theme.text_on_accent)
                    .child(chat.unread_count.to_string()),
            );
        }

        div()
            .id(("chat-row", idx))
            .flex()
            .items_center()
            .gap_3()
            .p_2()
            .rounded_lg()
            .bg(if is_active {
                theme.surface_3
            } else {
                theme.surface_1
            })
            .border_1()
            .border_color(if is_active {
                theme.accent_signal_blue
            } else {
                theme.surface_1
            })
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_chat(&chat_id);
                cx.notify();
            }))
            .child(
                div()
                    .size(px(36.0))
                    .rounded_full()
                    .bg(avatar_color)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(theme.text_on_accent)
                    .child(chat.initials()),
            )
            .child({
                let mut details = div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .overflow_hidden()
                    .child(title_row)
                    .child(div().text_xs().text_color(theme.text_secondary).child(
                        if chat.is_group() {
                            format!("Group • {preview}")
                        } else {
                            preview
                        },
                    ));
                if let Some(draft) = draft {
                    details = details.child(
                        div()
                            .text_xs()
                            .text_color(theme.accent_signal_blue)
                            .child(format!("Draft: {draft}")),
                    );
                }
                details
            })
    }

    fn render_message_bubble(
        &self,
        idx: usize,
        msg: CoreMessage,
        theme: GpuiAmoledTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let msg_id = msg.id.clone();

        let mut bubble = div()
            .flex()
            .flex_col()
            .gap_1()
            .max_w(px(440.0))
            .p_3()
            .rounded_xl();

        if matches!(msg.body, MessageBody::Sticker(_)) {
            bubble = bubble.bg(theme.canvas);
        } else if msg.is_outgoing {
            let color = self
                .controller
                .active_chat_id
                .as_deref()
                .map(|chat_id| self.controller.chat_bubble_color(chat_id))
                .map(to_gpui_color)
                .unwrap_or(theme.bubble_outgoing);
            bubble = bubble.bg(color);
        } else {
            bubble = bubble
                .bg(theme.bubble_incoming)
                .border_1()
                .border_color(theme.border_subtle);
        }

        if !msg.is_outgoing {
            bubble = bubble.child(
                div()
                    .text_xs()
                    .text_color(theme.accent_signal_blue)
                    .child(msg.sender_name.clone()),
            );
        }
        if msg.forwarded {
            bubble = bubble.child(
                div()
                    .text_xs()
                    .text_color(if msg.is_outgoing {
                        theme.text_on_accent
                    } else {
                        theme.text_secondary
                    })
                    .child("↪ Forwarded"),
            );
        }

        if msg.deleted {
            bubble = bubble.child(
                div()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child("This message was deleted"),
            );
        } else if let Some(reply) = &msg.reply_to {
            bubble = bubble.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .border_l_2()
                    .border_color(theme.accent_signal_blue)
                    .bg(theme.surface_2)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.accent_signal_blue)
                            .child(reply.sender_name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .child(reply.preview_text.clone()),
                    ),
            );
        }

        match &msg.body {
            MessageBody::Text(body) => {
                bubble = bubble.child(
                    div()
                        .text_sm()
                        .text_color(if msg.is_outgoing {
                            theme.text_on_accent
                        } else {
                            theme.text_primary
                        })
                        .child(body.clone()),
                );
            }
            MessageBody::Picture(pic) => {
                let img_path = self.controller.media.path_for(&pic.hash, pic.format);
                let mut pic_col = div().flex().flex_col().gap_2();
                if pic.view_once {
                    let label = if pic.viewed_at_ms.is_some() {
                        "Viewed"
                    } else {
                        "1️⃣ View-Once Photo"
                    };
                    let message_id = msg_id.clone();
                    let mut badge = div()
                        .id(("view-once", idx))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(theme.surface_2)
                        .text_xs()
                        .text_color(if pic.viewed_at_ms.is_some() {
                            theme.text_muted
                        } else {
                            theme.accent_signal_blue
                        })
                        .child(label);
                    if pic.viewed_at_ms.is_none() {
                        badge =
                            badge
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Err(err) = this.open_view_once_message(&message_id) {
                                        this.controller.status_banner = Some(err.to_string());
                                    }
                                    cx.notify();
                                }));
                    }
                    pic_col = pic_col.child(badge);
                } else if img_path.is_file() {
                    let picture = pic.clone();
                    pic_col = pic_col.child(
                        img(img_path)
                            .w(px(240.0))
                            .h(px(135.0))
                            .rounded_md()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_lightbox(picture.clone());
                                cx.notify();
                            })),
                    );
                }
                if let Some(caption) = &pic.caption {
                    pic_col = pic_col.child(
                        div()
                            .text_sm()
                            .text_color(if msg.is_outgoing {
                                theme.text_on_accent
                            } else {
                                theme.text_primary
                            })
                            .child(caption.clone()),
                    );
                }
                pic_col = pic_col.child(
                    div()
                        .text_xs()
                        .text_color(if msg.is_outgoing {
                            theme.text_on_accent
                        } else {
                            theme.text_secondary
                        })
                        .child(format!(
                            "{} • {}×{} {}",
                            pic.filename,
                            pic.width,
                            pic.height,
                            pic.format.display_name()
                        )),
                );
                bubble = bubble.child(pic_col);
            }
            MessageBody::Sticker(sticker) => {
                let accent = Rgb::from_hex(&sticker.accent_hex)
                    .map(to_gpui_color)
                    .unwrap_or(theme.accent_signal_blue);
                bubble = bubble.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .px_4()
                        .py_3()
                        .rounded_xl()
                        .bg(theme.surface_2)
                        .border_1()
                        .border_color(accent)
                        .child(div().text_2xl().child(sticker.emoji.clone()))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_primary)
                                .child(sticker.label.clone()),
                        ),
                );
            }
            MessageBody::File(file) => {
                bubble = bubble.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .p_2()
                        .rounded_md()
                        .bg(theme.surface_2)
                        .border_1()
                        .border_color(theme.border_subtle)
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.text_primary)
                                .child(format!("📎 {}", file.filename)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_secondary)
                                .child(format!("{} • {} bytes", file.mime_type, file.size_bytes)),
                        ),
                );
            }
            MessageBody::VoiceNote(voice) => {
                let mut voice_card = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .p_2()
                    .rounded_md()
                    .bg(theme.surface_2)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .child(div().text_sm().child("🎤"))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_primary)
                            .child(format!("{}s", voice.duration_secs)),
                    );
                let mut bars = div().flex().items_center().gap_1();
                let heights: Vec<u8> = if voice.waveform.is_empty() {
                    (0..12).map(|idx| 3 + (idx * 5 % 9) as u8).collect()
                } else {
                    voice.waveform.iter().take(12).copied().collect()
                };
                for (bar_idx, height) in heights.into_iter().enumerate() {
                    bars = bars.child(
                        div()
                            .id(("voice-bar", bar_idx))
                            .w(px(2.0))
                            .h(px(4.0 + (height % 12) as f32))
                            .rounded_md()
                            .bg(theme.accent_signal_blue),
                    );
                }
                voice_card = voice_card.child(bars);
                bubble = bubble.child(voice_card);
            }
            MessageBody::Poll(poll) => {
                let title = if poll.closed {
                    format!("📊 {} (closed)", poll.question)
                } else {
                    format!("📊 {}", poll.question)
                };
                let mut poll_card = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .rounded_md()
                    .bg(theme.surface_2)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .child(div().text_sm().text_color(theme.text_primary).child(title));
                for (option_index, option) in poll.options.iter().enumerate() {
                    let message_id = msg_id.clone();
                    let mut option_row = div()
                        .id(("poll-option", idx * 100 + option_index))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(theme.surface_3)
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child(format!(
                            "{} ({} votes)",
                            option.text,
                            option.voter_ids.len()
                        ));
                    if !poll.closed {
                        option_row = option_row.cursor_pointer().on_click(cx.listener(
                            move |this, _, _, cx| {
                                if let Err(err) = this.vote_in_poll(&message_id, option_index) {
                                    this.controller.status_banner = Some(err.to_string());
                                }
                                cx.notify();
                            },
                        ));
                    }
                    poll_card = poll_card.child(option_row);
                }
                if msg.is_outgoing && !poll.closed {
                    let message_id = msg_id.clone();
                    poll_card = poll_card.child(
                        div()
                            .id(("close-poll", idx))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(theme.surface_3)
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Err(err) = this.close_chat_poll(&message_id) {
                                    this.controller.status_banner = Some(err.to_string());
                                }
                                cx.notify();
                            }))
                            .child("Close Poll"),
                    );
                }
                bubble = bubble.child(poll_card);
            }
        }

        if let Some(preview) = &msg.link_preview {
            bubble = bubble.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .rounded_md()
                    .bg(theme.surface_2)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.accent_signal_blue)
                            .child(preview.domain.clone()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.text_primary)
                            .child(preview.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .child(preview.url.clone()),
                    ),
            );
        }

        let timestamp = DateTime::<Utc>::from_timestamp_millis(msg.timestamp_ms)
            .map(|timestamp| timestamp.with_timezone(&Local).format("%H:%M").to_string())
            .unwrap_or_else(|| "--:--".to_string());
        bubble = bubble.child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap_1()
                .text_xs()
                .text_color(if msg.is_outgoing {
                    theme.text_on_accent
                } else {
                    theme.text_muted
                })
                .when(msg.edited_at_ms.is_some(), |row| row.child("(edited)"))
                .child(msg.status.glyph())
                .child(timestamp),
        );

        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for r in &msg.reactions {
            *counts.entry(r.emoji.clone()).or_insert(0) += 1;
        }
        let mut reactions_row = div().flex().items_center().gap_1();
        for (r_idx, (emoji, count)) in counts.into_iter().enumerate() {
            let label = if count > 1 {
                format!("{emoji} {count}")
            } else {
                emoji.clone()
            };
            let target_id = msg_id.clone();
            let emoji_clone = emoji.clone();
            reactions_row = reactions_row.child(
                div()
                    .id(("rx", idx * 100 + r_idx))
                    .px_2()
                    .py_0p5()
                    .rounded_lg()
                    .bg(theme.surface_2)
                    .border_1()
                    .border_color(theme.border_subtle)
                    .text_xs()
                    .text_color(theme.text_primary)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_reaction(&target_id, &emoji_clone);
                        cx.notify();
                    }))
                    .child(label),
            );
        }

        let open_rx_id = msg_id.clone();
        reactions_row = reactions_row.child(
            div()
                .id(("add-rx", idx))
                .px_2()
                .py_0p5()
                .rounded_lg()
                .bg(theme.surface_1)
                .border_1()
                .border_color(theme.border_subtle)
                .text_xs()
                .text_color(theme.text_secondary)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.controller.set_active_picker(ActivePicker::Reaction {
                        message_id: open_rx_id.clone(),
                    });
                    cx.notify();
                }))
                .child("+"),
        );

        let reply_id = msg_id.clone();
        reactions_row = reactions_row.child(
            div()
                .id(("reply", idx))
                .px_1()
                .text_xs()
                .text_color(theme.text_secondary)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Err(err) = this.controller.set_reply_target(&reply_id) {
                        this.controller.status_banner = Some(err.to_string());
                    } else {
                        this.controller.active_picker = ActivePicker::None;
                    }
                    cx.notify();
                }))
                .child("↩"),
        );
        let forward_id = msg_id.clone();
        reactions_row = reactions_row.child(
            div()
                .id(("forward", idx))
                .px_1()
                .text_xs()
                .text_color(theme.text_secondary)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.forward_message_id = Some(forward_id.clone());
                    cx.notify();
                }))
                .child("↪"),
        );
        let pin_id = msg_id.clone();
        reactions_row = reactions_row.child(
            div()
                .id(("pin-message", idx))
                .px_1()
                .text_xs()
                .text_color(theme.text_secondary)
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Err(err) = this.pin_chat_message(&pin_id) {
                        this.controller.status_banner = Some(err.to_string());
                    }
                    cx.notify();
                }))
                .child("📌"),
        );
        if msg.is_outgoing {
            let edit_id = msg_id.clone();
            reactions_row = reactions_row.child(
                div()
                    .id(("edit", idx))
                    .px_1()
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.start_editing_message(&edit_id);
                        cx.notify();
                    }))
                    .child("✎"),
            );
            let delete_id = msg_id.clone();
            reactions_row = reactions_row.child(
                div()
                    .id(("delete", idx))
                    .px_1()
                    .text_xs()
                    .text_color(theme.danger)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Err(err) = this.controller.delete_message(&delete_id) {
                            this.controller.status_banner = Some(err.to_string());
                        } else if this.editing_message_id.as_deref() == Some(delete_id.as_str()) {
                            this.cancel_edit();
                        }
                        cx.notify();
                    }))
                    .child("🗑"),
            );
        }

        let mut stack = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(bubble)
            .child(reactions_row);

        if matches!(&self.controller.active_picker, ActivePicker::Reaction { message_id } if message_id == &msg_id)
        {
            let mut quick_bar = div().flex().gap_1();
            for (q_idx, emoji) in QUICK_REACTIONS.iter().enumerate() {
                let target_id = msg_id.clone();
                let emoji_str = (*emoji).to_string();
                quick_bar = quick_bar.child(
                    div()
                        .id(("qrx", idx * 100 + q_idx))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(theme.surface_2)
                        .border_1()
                        .border_color(theme.border_strong)
                        .text_sm()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_reaction(&target_id, &emoji_str);
                            cx.notify();
                        }))
                        .child(*emoji),
                );
            }
            stack = stack.child(quick_bar);
        }

        if self.forward_message_id.as_deref() == Some(msg_id.as_str()) {
            let mut picker = div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_md()
                .bg(theme.surface_1)
                .border_1()
                .border_color(theme.border_subtle)
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child("Forward to"),
                );
            match self.controller.active_chats() {
                Ok(chats) => {
                    let source_chat_id = msg.chat_id.clone();
                    for (target_index, chat) in chats
                        .into_iter()
                        .filter(|chat| chat.id != source_chat_id)
                        .enumerate()
                    {
                        let target_id = chat.id;
                        let source_id = msg_id.clone();
                        picker = picker.child(
                            div()
                                .id(("forward-target", target_index))
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .bg(theme.surface_2)
                                .text_xs()
                                .text_color(theme.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    match this.forward_message_to(&source_id, &target_id) {
                                        Ok(_) => this.forward_message_id = None,
                                        Err(err) => {
                                            this.controller.status_banner = Some(err.to_string())
                                        }
                                    }
                                    cx.notify();
                                }))
                                .child(chat.title),
                        );
                    }
                }
                Err(err) => {
                    picker = picker.child(
                        div()
                            .text_xs()
                            .text_color(theme.danger)
                            .child(err.to_string()),
                    );
                }
            }
            stack = stack.child(picker);
        }

        let wrapper = div().w_full().flex();
        if msg.is_outgoing {
            wrapper.justify_end().child(stack)
        } else {
            wrapper.justify_start().child(stack)
        }
    }

    fn render_picker(
        &self,
        theme: GpuiAmoledTheme,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        match &self.controller.active_picker {
            ActivePicker::Emoji => {
                let mut tabs = div().flex().gap_1();
                for (idx, cat) in EmojiCategory::ALL.iter().enumerate() {
                    let active = self.controller.emoji_category == *cat;
                    let cat_val = *cat;
                    tabs = tabs.child(
                        div()
                            .id(("ecat", idx))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(if active {
                                theme.accent_signal_blue
                            } else {
                                theme.surface_3
                            })
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.controller.emoji_category = cat_val;
                                cx.notify();
                            }))
                            .child(format!("{} {}", cat.icon(), cat.label())),
                    );
                }

                let mut tones = div().flex().gap_1();
                for (idx, tone) in SkinTone::ALL.iter().enumerate() {
                    let active = self.selected_skin_tone == *tone;
                    let tone_val = *tone;
                    tones = tones.child(
                        div()
                            .id(("tone", idx))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(if active {
                                theme.accent_signal_blue
                            } else {
                                theme.surface_3
                            })
                            .text_sm()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.selected_skin_tone = tone_val;
                                cx.notify();
                            }))
                            .child(tone.swatch()),
                    );
                }

                let mut recent = div().flex().gap_1();
                for (idx, glyph) in self.controller.emojis.recent().iter().take(24).enumerate() {
                    let glyph = glyph.clone();
                    let display_glyph = glyph.clone();
                    recent = recent.child(
                        div()
                            .id(("recent-emoji", idx))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .text_lg()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.insert_emoji(&glyph);
                                cx.notify();
                            }))
                            .child(display_glyph),
                    );
                }

                let entries = self
                    .controller
                    .emojis
                    .by_category(self.controller.emoji_category);
                let mut grid = div().flex().flex_wrap().gap_2();
                for (idx, entry) in entries.into_iter().take(80).enumerate() {
                    let glyph = entry.glyph.to_string();
                    grid = grid.child(
                        div()
                            .id(("emoji", idx))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(theme.surface_1)
                            .border_1()
                            .border_color(theme.border_subtle)
                            .text_lg()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.insert_emoji(&glyph);
                                cx.notify();
                            }))
                            .child(
                                self.controller
                                    .emojis
                                    .apply_skin_tone(entry.glyph, self.selected_skin_tone),
                            ),
                    );
                }

                Some(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .px_4()
                        .py_2()
                        .bg(theme.surface_2)
                        .border_t_1()
                        .border_color(theme.border_subtle)
                        .child(tabs)
                        .child(tones)
                        .when(!self.controller.emojis.recent().is_empty(), |picker| {
                            picker.child(recent)
                        })
                        .child(grid),
                )
            }
            ActivePicker::Sticker => {
                let mut tabs = div().flex().gap_2();
                for (idx, pack) in self.controller.stickers.packs().iter().enumerate() {
                    let active = pack.id == self.controller.selected_sticker_pack_id;
                    let pid = pack.id.clone();
                    tabs = tabs.child(
                        div()
                            .id(("spack", idx))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(if active {
                                theme.accent_signal_blue
                            } else {
                                theme.surface_3
                            })
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.controller.selected_sticker_pack_id = pid.clone();
                                cx.notify();
                            }))
                            .child(pack.title.clone()),
                    );
                }

                let mut grid = div().flex().gap_2();
                if let Some(pack) = self
                    .controller
                    .stickers
                    .get_pack(&self.controller.selected_sticker_pack_id)
                {
                    for (idx, sticker) in pack.stickers.iter().enumerate() {
                        let pid = pack.id.clone();
                        let sid = sticker.id.clone();
                        let accent = Rgb::from_hex(&sticker.accent_hex)
                            .map(to_gpui_color)
                            .unwrap_or(theme.accent_signal_blue);
                        grid = grid.child(
                            div()
                                .id(("stk", idx))
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap_1()
                                .px_3()
                                .py_2()
                                .rounded_lg()
                                .bg(theme.surface_1)
                                .border_1()
                                .border_color(accent)
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.send_sticker(&pid, &sid);
                                    cx.notify();
                                }))
                                .child(div().text_xl().child(sticker.emoji.clone()))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.text_primary)
                                        .child(sticker.label.clone()),
                                ),
                        );
                    }
                }

                Some(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .px_4()
                        .py_2()
                        .bg(theme.surface_2)
                        .border_t_1()
                        .border_color(theme.border_subtle)
                        .child(tabs)
                        .child(
                            div()
                                .id("import-sticker-json")
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .bg(theme.surface_3)
                                .text_xs()
                                .text_color(theme.text_secondary)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .add_filter("Sticker JSON", &["json"])
                                        .pick_file()
                                    {
                                        this.import_sticker_pack_path(&path);
                                    }
                                    cx.notify();
                                }))
                                .child("+ Import JSON"),
                        )
                        .child(grid),
                )
            }
            ActivePicker::None | ActivePicker::Reaction { .. } => None,
        }
    }
}

impl Render for SignalGpuiApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.amoled_theme();
        let active_chat = self.controller.active_chat().ok().flatten();
        let messages = self.controller.active_messages().unwrap_or_default();

        let header = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .px_4()
            .py_3()
            .bg(theme.surface_1)
            .border_b_1()
            .border_color(theme.border_subtle)
            .child(match active_chat {
                Some(chat) => {
                    let is_group = chat.is_group();
                    let typing = self.typing_subtitle();
                    let subtitle = typing.clone().unwrap_or_else(|| {
                        format!(
                            "{} • {}",
                            if is_group {
                                "Encrypted Group"
                            } else {
                                "Encrypted Direct Chat"
                            },
                            self.controller.service.backend_name()
                        )
                    });
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_base()
                                .text_color(theme.text_primary)
                                .child(chat.title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(if typing.is_some() {
                                    theme.accent_signal_blue
                                } else {
                                    theme.text_secondary
                                })
                                .child(subtitle),
                        )
                }
                None => div()
                    .text_sm()
                    .text_color(theme.text_secondary)
                    .child("Select a conversation"),
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("toggle-in-chat-search")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(if self.in_chat_search_open {
                                theme.accent_signal_blue
                            } else {
                                theme.surface_2
                            })
                            .text_xs()
                            .text_color(if self.in_chat_search_open {
                                theme.text_on_accent
                            } else {
                                theme.text_secondary
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.in_chat_search_open = !this.in_chat_search_open;
                                this.in_chat_search_query.clear();
                                this.search_focused = false;
                                cx.notify();
                            }))
                            .child("🔍"),
                    )
                    .child(
                        div()
                            .id("toggle-media-drawer")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(if self.media_drawer_open {
                                theme.accent_signal_blue
                            } else {
                                theme.surface_2
                            })
                            .text_xs()
                            .text_color(if self.media_drawer_open {
                                theme.text_on_accent
                            } else {
                                theme.text_secondary
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.media_drawer_open = !this.media_drawer_open;
                                if this.media_drawer_open {
                                    this.chat_info_open = false;
                                }
                                cx.notify();
                            }))
                            .child("🖼"),
                    )
                    .child(
                        div()
                            .id("toggle-chat-info")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(if self.chat_info_open {
                                theme.accent_signal_blue
                            } else {
                                theme.surface_2
                            })
                            .text_xs()
                            .text_color(if self.chat_info_open {
                                theme.text_on_accent
                            } else {
                                theme.text_secondary
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.chat_info_open = !this.chat_info_open;
                                if this.chat_info_open {
                                    this.media_drawer_open = false;
                                }
                                cx.notify();
                            }))
                            .child("ℹ"),
                    )
                    .child({
                        let timer_secs = self
                            .controller
                            .active_chat()
                            .ok()
                            .flatten()
                            .and_then(|chat| chat.disappearing_timer_secs);
                        let label = match timer_secs {
                            Some(30) => "⏱ 30s",
                            Some(300) => "⏱ 5m",
                            Some(3600) => "⏱ 1h",
                            Some(_) => "timer",
                            None => "⏱ Off",
                        };
                        div()
                            .id("cycle-disappearing")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(if timer_secs.is_some() {
                                theme.surface_3
                            } else {
                                theme.surface_2
                            })
                            .text_xs()
                            .text_color(if timer_secs.is_some() {
                                theme.accent_signal_blue
                            } else {
                                theme.text_secondary
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cycle_disappearing_timer();
                                cx.notify();
                            }))
                            .child(
                                if let Some(secs) =
                                    timer_secs.filter(|secs| !matches!(*secs, 30 | 300 | 3600))
                                {
                                    format!("⏱ {secs}s")
                                } else {
                                    label.to_string()
                                },
                            )
                    })
                    .child(
                        div()
                            .id("toggle-read-receipts")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(theme.surface_2)
                            .text_xs()
                            .text_color(if self.controller.read_receipts_enabled {
                                theme.accent_signal_blue
                            } else {
                                theme.text_secondary
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_read_receipts();
                                cx.notify();
                            }))
                            .child(if self.controller.read_receipts_enabled {
                                "✓✓ On"
                            } else {
                                "✓✓ Off"
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.accent_signal_blue)
                            .child("🔒 E2EE"),
                    ),
            );

        let mut feed = div()
            .flex_1()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(theme.canvas)
            .overflow_hidden();

        for (idx, msg) in messages
            .into_iter()
            .filter(|message| {
                self.in_chat_search_query.trim().is_empty()
                    || message
                        .body
                        .searchable_text()
                        .to_lowercase()
                        .contains(&self.in_chat_search_query.to_lowercase())
            })
            .enumerate()
        {
            feed = feed.child(self.render_message_bubble(idx, msg, theme, cx));
        }

        let mut main_pane = div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.canvas)
            .child(header);

        if self.in_chat_search_open {
            main_pane = main_pane.child(
                div()
                    .w_full()
                    .px_4()
                    .py_2()
                    .bg(theme.surface_2)
                    .text_sm()
                    .text_color(if self.in_chat_search_query.is_empty() {
                        theme.text_muted
                    } else {
                        theme.text_primary
                    })
                    .child(if self.in_chat_search_query.is_empty() {
                        "Search this conversation...".to_string()
                    } else {
                        self.in_chat_search_query.clone()
                    }),
            );
        }
        if let Some(chat_id) = self.controller.active_chat_id.as_deref() {
            match self.controller.pinned_message(chat_id) {
                Ok(Some(pinned)) => {
                    let preview = pinned.body.preview_text();
                    main_pane = main_pane.child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_4()
                            .py_2()
                            .bg(theme.surface_2)
                            .border_b_1()
                            .border_color(theme.border_subtle)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.accent_signal_blue)
                                            .child("📌 Pinned"),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(theme.text_primary)
                                            .child(preview),
                                    ),
                            )
                            .child(
                                div()
                                    .id("unpin-message-banner")
                                    .cursor_pointer()
                                    .text_color(theme.text_secondary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Err(err) = this.unpin_chat_message() {
                                            this.controller.status_banner = Some(err.to_string());
                                        }
                                        cx.notify();
                                    }))
                                    .child("✕"),
                            ),
                    );
                }
                Ok(None) => {}
                Err(err) => self.controller.status_banner = Some(err.to_string()),
            }
        }

        if self.device_link_panel_open {
            main_pane = main_pane.child(self.render_device_link_panel(theme, cx));
        }
        if self.poll_creator_open {
            main_pane = main_pane.child(self.render_poll_creator(theme, cx));
        }
        main_pane = main_pane.child(feed);

        if let Some(banner) = &self.controller.status_banner {
            let mut bar = div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .px_4()
                .py_2()
                .bg(theme.surface_2)
                .border_t_1()
                .border_color(theme.border_subtle)
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_primary)
                        .child(banner.clone()),
                );
            if self.controller.pending_picture.is_some() {
                bar = bar.child(
                    div()
                        .id("clear-pending-pic")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(theme.surface_3)
                        .text_xs()
                        .text_color(theme.danger)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.controller.clear_pending_picture();
                            cx.notify();
                        }))
                        .child("Remove"),
                );
            }
            main_pane = main_pane.child(bar);
        }

        if let Some(picker) = self.render_picker(theme, cx) {
            main_pane = main_pane.child(picker);
        }

        if let Some(reply) = &self.controller.reply_target {
            main_pane = main_pane.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py_2()
                    .bg(theme.surface_2)
                    .border_l_2()
                    .border_color(theme.accent_signal_blue)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.accent_signal_blue)
                                    .child(format!("Replying to {}", reply.sender_name)),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.text_primary)
                                    .child(reply.preview_text.clone()),
                            ),
                    )
                    .child(
                        div()
                            .id("cancel-reply")
                            .cursor_pointer()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.controller.clear_reply_target();
                                cx.notify();
                            }))
                            .child("✕"),
                    ),
            );
        }
        if let Some(edit_id) = &self.editing_message_id {
            let edit_id = edit_id.clone();
            main_pane = main_pane.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .py_2()
                    .bg(theme.surface_2)
                    .text_xs()
                    .text_color(theme.accent_signal_blue)
                    .child(format!("Editing message {}", edit_id))
                    .child(
                        div()
                            .id("cancel-edit")
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.cancel_edit();
                                cx.notify();
                            }))
                            .child("Cancel"),
                    ),
            );
        }

        let composer_display: SharedString = if self.controller.composer_text.is_empty() {
            "Type a Signal message (Enter to send)...".into()
        } else {
            self.controller.composer_text.clone().into()
        };

        let composer = div()
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .px_4()
            .py_3()
            .bg(theme.surface_2)
            .border_t_1()
            .border_color(theme.border_subtle)
            .child(
                div()
                    .id("btn-attach-file")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme.surface_3)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(path) = rfd::FileDialog::new().pick_file() {
                            this.send_file_attachment(&path);
                        }
                        cx.notify();
                    }))
                    .child("📎"),
            )
            .child(
                div()
                    .id("btn-voice-note")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme.surface_3)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send_quick_voice_note();
                        cx.notify();
                    }))
                    .child("🎤"),
            )
            .child(
                div()
                    .id("btn-attach-pic")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(theme.surface_3)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
                            .pick_file()
                        {
                            if this.view_once_enabled {
                                this.attach_view_once_picture_from_path(&path);
                            } else {
                                this.attach_picture_from_path(&path);
                            }
                        }
                        cx.notify();
                    }))
                    .child("📷"),
            )
            .child(
                div()
                    .id("toggle-view-once")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(if self.view_once_enabled {
                        theme.accent_signal_blue
                    } else {
                        theme.surface_3
                    })
                    .text_xs()
                    .text_color(if self.view_once_enabled {
                        theme.text_on_accent
                    } else {
                        theme.text_secondary
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.view_once_enabled = !this.view_once_enabled;
                        cx.notify();
                    }))
                    .child("1️⃣"),
            )
            .child(
                div()
                    .id("toggle-poll-creator")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(if self.poll_creator_open {
                        theme.accent_signal_blue
                    } else {
                        theme.surface_3
                    })
                    .text_xs()
                    .text_color(if self.poll_creator_open {
                        theme.text_on_accent
                    } else {
                        theme.text_secondary
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.poll_creator_open = !this.poll_creator_open;
                        this.form_focus = None;
                        cx.notify();
                    }))
                    .child("📊"),
            )
            .child(
                div()
                    .id("btn-emoji-picker")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(if self.controller.active_picker == ActivePicker::Emoji {
                        theme.accent_signal_blue
                    } else {
                        theme.surface_3
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.controller.set_active_picker(ActivePicker::Emoji);
                        cx.notify();
                    }))
                    .child("😀"),
            )
            .child(
                div()
                    .id("btn-sticker-picker")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .bg(if self.controller.active_picker == ActivePicker::Sticker {
                        theme.accent_signal_blue
                    } else {
                        theme.surface_3
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.controller.set_active_picker(ActivePicker::Sticker);
                        cx.notify();
                    }))
                    .child("🏷️"),
            )
            .child(
                div()
                    .id("composer-input")
                    .flex_1()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .bg(theme.surface_1)
                    .border_1()
                    .border_color(if !self.search_focused {
                        theme.border_strong
                    } else {
                        theme.border_subtle
                    })
                    .text_sm()
                    .text_color(if self.controller.composer_text.is_empty() {
                        theme.text_muted
                    } else {
                        theme.text_primary
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.search_focused = false;
                        cx.notify();
                    }))
                    .child({
                        let mut input = div().flex().items_center().child(composer_display);
                        if !self.search_focused {
                            input = input.child(div().text_color(theme.text_muted).child("|"));
                        }
                        input
                    }),
            )
            .child(
                div()
                    .id("btn-send")
                    .px_4()
                    .py_2()
                    .rounded_md()
                    .bg(theme.accent_signal_blue)
                    .text_sm()
                    .text_color(theme.text_on_accent)
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send_composer();
                        cx.notify();
                    }))
                    .child("Send"),
            );

        main_pane = main_pane.child(composer);

        let mut root = div()
            .size_full()
            .flex()
            .bg(theme.canvas)
            .text_color(theme.text_primary)
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(self.render_sidebar(theme, cx))
            .child(main_pane);

        if self.chat_info_open {
            root = root.child(self.render_chat_info_drawer(theme, cx));
        } else if self.media_drawer_open {
            root = root.child(self.render_media_drawer(theme, cx));
        }
        if self.new_chat_open {
            root = root.child(self.render_new_chat_panel(theme, cx));
        }
        if self.preferences_open {
            root = root.child(self.render_preferences_modal(theme, cx));
        }
        if self.shortcuts_open {
            root = root.child(self.render_shortcuts_modal(theme, cx));
        }

        if let Some(pic) = &self.lightbox_picture {
            let pic_path = self.controller.media.path_for(&pic.hash, pic.format);
            let filename = pic.filename.clone();
            let caption = pic.caption.clone();
            let dimensions = format!(
                "{}×{} • {}",
                pic.width,
                pic.height,
                pic.format.display_name()
            );
            let mut overlay = div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .p_6()
                .bg(gpui::rgba(0x000000e8))
                .child(
                    div()
                        .id("close-lightbox")
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .bg(theme.surface_3)
                        .text_sm()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.close_lightbox();
                            cx.notify();
                        }))
                        .child("Close"),
                );
            if pic_path.is_file() {
                overlay =
                    overlay.child(img(pic_path).max_w(px(900.0)).max_h(px(560.0)).rounded_md());
            }
            overlay = overlay
                .child(
                    div()
                        .text_base()
                        .text_color(theme.text_primary)
                        .child(filename),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.text_secondary)
                        .child(dimensions),
                );
            if let Some(caption) = caption {
                overlay = overlay.child(
                    div()
                        .text_sm()
                        .text_color(theme.text_primary)
                        .child(caption),
                );
            }
            root = root.child(overlay);
        }

        if let Some(handle) = &self.focus_handle {
            root = root.track_focus(handle);
        }

        root
    }
}

fn filter_chats(chats: Vec<Chat>, unread_only: bool) -> Vec<Chat> {
    let mut chats: Vec<_> = if unread_only {
        chats
            .into_iter()
            .filter(|chat| chat.unread_count > 0)
            .collect()
    } else {
        chats
    };
    chats.sort_by_key(|chat| !chat.pinned);
    chats
}

fn filter_tab(
    id: &'static str,
    label: String,
    active: bool,
    theme: GpuiAmoledTheme,
    cx: &mut Context<SignalGpuiApp>,
    filter: ChatFilter,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2()
        .py_1()
        .rounded_md()
        .bg(if active {
            theme.accent_signal_blue
        } else {
            theme.surface_3
        })
        .text_xs()
        .text_color(if active {
            theme.text_on_accent
        } else {
            theme.text_secondary
        })
        .cursor_pointer()
        .on_click(cx.listener(move |this, _, _, cx| {
            this.chat_filter = filter;
            cx.notify();
        }))
        .child(label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use signal_core::emoji::{EmojiCategory, SkinTone};

    #[test]
    fn emoji_categories_skin_tones_and_recents() {
        let mut app = SignalGpuiApp::new_demo(None);
        assert_eq!(EmojiCategory::ALL.len(), 9);
        app.selected_skin_tone = SkinTone::Dark;
        app.insert_emoji("👍");
        assert_eq!(app.controller.composer_text, "👍🏿");
        assert_eq!(
            app.controller.emojis.recent().first(),
            Some(&"👍🏿".to_string())
        );
    }

    #[test]
    fn lightbox_open_and_close() {
        let mut app = SignalGpuiApp::new_demo(None);
        let pic = PictureAttachment {
            hash: "test".to_string(),
            filename: "zoom.png".to_string(),
            format: signal_core::ImageFormat::Png,
            width: 640,
            height: 480,
            size_bytes: 123,
            caption: Some("Test caption".to_string()),
            view_once: false,
            viewed_at_ms: None,
        };
        app.open_lightbox(pic.clone());
        assert_eq!(app.lightbox_picture, Some(pic));
        app.close_lightbox();
        assert!(app.lightbox_picture.is_none());
    }

    #[test]
    fn reply_edit_and_delete_message_state_transitions() {
        let mut app = SignalGpuiApp::new_demo(None);
        let message_id = app.controller.active_messages().unwrap()[0].id.clone();
        app.controller.set_reply_target(&message_id).unwrap();
        assert!(app.controller.reply_target.is_some());
        app.controller.clear_reply_target();
        assert!(app.controller.reply_target.is_none());

        app.controller.set_composer_text("outgoing for edit");
        app.send_composer();
        let outgoing = app
            .controller
            .active_messages()
            .unwrap()
            .last()
            .unwrap()
            .id
            .clone();
        app.start_editing_message(&outgoing);
        assert_eq!(app.editing_message_id.as_deref(), Some(outgoing.as_str()));
        app.controller.set_composer_text("edited GPUI");
        app.submit_composer();
        assert!(app.editing_message_id.is_none());
        assert!(
            app.controller
                .store
                .get_message(&outgoing)
                .unwrap()
                .unwrap()
                .edited_at_ms
                .is_some()
        );

        app.controller.delete_message(&outgoing).unwrap();
        assert!(
            app.controller
                .store
                .get_message(&outgoing)
                .unwrap()
                .unwrap()
                .deleted
        );
    }

    #[test]
    fn header_toggles_and_attachment_sends() {
        let mut app = SignalGpuiApp::new_demo(None);
        let chat_id = app.controller.active_chat_id.clone().unwrap();

        for expected in [Some(30), Some(300), Some(3600), None] {
            app.cycle_disappearing_timer();
            assert_eq!(
                app.controller
                    .active_chat()
                    .unwrap()
                    .unwrap()
                    .disappearing_timer_secs,
                expected
            );
        }
        assert!(
            app.controller
                .active_chat()
                .unwrap()
                .unwrap()
                .disappearing_timer_secs
                .is_none()
        );
        assert_eq!(chat_id, app.controller.active_chat_id.clone().unwrap());

        assert!(app.controller.read_receipts_enabled);
        app.toggle_read_receipts();
        assert!(!app.controller.read_receipts_enabled);
        app.toggle_read_receipts();
        assert!(app.controller.read_receipts_enabled);

        let voice = app.controller.send_voice_note(3, b"ogg").unwrap();
        assert!(matches!(voice.body, MessageBody::VoiceNote(_)));
        let dir = tempfile::tempdir().unwrap();
        let file_path = dir.path().join("test.txt");
        std::fs::write(&file_path, b"hello").unwrap();
        let file = app.controller.send_file_attachment(&file_path).unwrap();
        assert!(matches!(file.body, MessageBody::File(_)));
    }

    #[test]
    fn sticker_json_import_and_background_sync_tick() {
        let mut app = SignalGpuiApp::new_demo(None);
        let json = r##"{"id":"gpui-pack","title":"GPUI Pack","author":"Test","is_builtin":false,"stickers":[{"id":"one","pack_id":"gpui-pack","emoji":"🦀","label":"Rust","accent_hex":"#2C6BED","image_hash":null}]}"##;
        let pack = app.controller.import_sticker_pack_json(json).unwrap();
        assert_eq!(pack.title, "GPUI Pack");
        app.run_background_sync_tick();
        assert!(matches!(
            app.controller.sync_status,
            SyncStatus::Synced { .. }
        ));
    }

    #[test]
    fn gpui_app_amoled_theme_and_state_transitions() {
        let mut app = SignalGpuiApp::new_demo(None);
        let theme = app.amoled_theme();

        // True #000000 pure black canvas
        assert_eq!(theme.canvas, gpui::rgb(0x000000));
        assert_eq!(theme.accent_signal_blue, gpui::rgb(0x2C6BED));

        // Composer + emoji + send
        app.controller.set_composer_text("Hello GPUI ");
        app.controller.append_emoji_to_composer("⚡");
        app.send_composer();
        let msgs = app.controller.active_messages().unwrap();
        assert!(matches!(
            msgs.last().unwrap().body,
            MessageBody::Text(ref t) if t == "Hello GPUI ⚡"
        ));

        // Picture attachment & send
        app.attach_sample_picture();
        assert!(app.controller.pending_picture.is_some());
        app.send_composer();
        let msgs = app.controller.active_messages().unwrap();
        assert!(matches!(msgs.last().unwrap().body, MessageBody::Picture(_)));

        // Sticker send
        app.send_sticker("signal-privacy-vibes", "priv-rust");
        let msgs = app.controller.active_messages().unwrap();
        assert!(matches!(msgs.last().unwrap().body, MessageBody::Sticker(_)));

        // Reaction toggle
        let last_id = msgs.last().unwrap().id.clone();
        app.toggle_reaction(&last_id, "🦀");
        let updated = app.controller.store.get_message(&last_id).unwrap().unwrap();
        assert!(updated.reactions.iter().any(|r| r.emoji == "🦀"));

        // Selecting unread group chat clears unread badge
        app.select_chat("chat-rust-devs");
        assert_eq!(
            app.controller.active_chat().unwrap().unwrap().unread_count,
            0
        );
    }

    #[test]
    fn attach_picture_from_path_reads_file_and_preserves_filename() {
        let mut app = SignalGpuiApp::new_demo(None);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("picked-picture.png");
        let png = generate_sample_png(12, 8, (44, 107, 237)).unwrap();
        std::fs::write(&path, png).unwrap();

        app.attach_picture_from_path(&path);

        let picture = app.controller.pending_picture.as_ref().unwrap();
        assert_eq!(picture.filename, "picked-picture.png");
        assert_eq!(picture.width, 12);
        assert_eq!(picture.height, 8);
    }

    #[test]
    fn attach_picture_from_nonexistent_path_sets_status_banner() {
        let mut app = SignalGpuiApp::new_demo(None);
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("missing.png");

        app.attach_picture_from_path(&path);

        assert!(app.controller.status_banner.is_some());
        assert!(app.controller.pending_picture.is_none());
    }

    #[test]
    fn device_link_and_sync_actions_update_controller_and_status() {
        let mut app = SignalGpuiApp::new_demo(None);

        app.start_device_linking();
        assert!(matches!(
            &app.controller.link_state,
            LinkState::PendingQr {
                device_name,
                qr_matrix,
                provisioning_uri,
                ..
            } if device_name == "signal-rs (GPUI)"
                && !qr_matrix.is_empty()
                && provisioning_uri.starts_with("sgnl://linkdevice?")
        ));

        app.complete_local_device_link(2);
        assert!(matches!(
            app.controller.link_state,
            LinkState::Linked { device_id: 2, .. }
        ));

        app.sync_now();
        assert!(matches!(
            app.controller.sync_status,
            SyncStatus::Synced { .. }
        ));
        assert!(
            app.controller
                .status_banner
                .as_deref()
                .is_some_and(|banner| banner.starts_with("Sync complete:"))
        );

        app.unlink_device();
        assert_eq!(app.controller.link_state, LinkState::Unlinked);
        assert_eq!(
            app.controller.status_banner.as_deref(),
            Some("Device unlinked")
        );
    }

    #[test]
    fn unread_filter_keeps_only_chats_with_unread_messages() {
        let app = SignalGpuiApp::new_demo(None);
        let mut chats = app.controller.chats().unwrap();
        for chat in &mut chats {
            chat.unread_count = if chat.id == "chat-rust-devs" { 2 } else { 0 };
        }

        let all_chats = filter_chats(chats.clone(), false);
        let unread_chats = filter_chats(chats, true);

        assert_eq!(all_chats.len(), 3);
        assert_eq!(unread_chats.len(), 1);
        assert_eq!(unread_chats[0].id, "chat-rust-devs");
        assert!(unread_chats.iter().all(|chat| chat.unread_count > 0));
    }

    #[test]
    fn note_to_self_and_new_chat_creation_select_the_new_chat() {
        let mut app = SignalGpuiApp::new_demo(None);

        let note = app.open_note_to_self().unwrap();
        assert_eq!(note.id, "chat-note-to-self");
        assert_eq!(
            app.controller.active_chat_id.as_deref(),
            Some(note.id.as_str())
        );

        let direct = app
            .create_direct_chat("New Person", Some("+15550101".into()))
            .unwrap();
        assert_eq!(direct.title, "New Person");
        assert!(!direct.is_group());
        assert_eq!(
            app.controller.active_chat_id.as_deref(),
            Some(direct.id.as_str())
        );

        let group = app
            .create_group_chat("New Group", vec!["Alice".into(), "Bob".into()])
            .unwrap();
        assert_eq!(group.title, "New Group");
        assert!(group.is_group());
        assert_eq!(
            app.controller.active_chat_id.as_deref(),
            Some(group.id.as_str())
        );
    }

    #[test]
    fn archive_unread_pin_mute_and_chat_color_actions_use_controller() {
        let mut app = SignalGpuiApp::new_demo(None);
        let chat_id = app.controller.active_chat_id.clone().unwrap();
        let before = app.controller.chats().unwrap();
        let was_pinned = before
            .iter()
            .find(|chat| chat.id == chat_id)
            .unwrap()
            .pinned;
        let was_muted = before.iter().find(|chat| chat.id == chat_id).unwrap().muted;

        assert_eq!(app.toggle_chat_pin(&chat_id).unwrap(), !was_pinned);
        assert_eq!(app.toggle_chat_mute(&chat_id).unwrap(), !was_muted);
        assert!(app.toggle_chat_archive(&chat_id).unwrap());
        app.chat_filter = ChatFilter::Archived;
        assert!(
            app.controller
                .archived_chats()
                .unwrap()
                .iter()
                .any(|chat| chat.id == chat_id)
        );
        app.mark_chat_unread(&chat_id).unwrap();
        assert!(
            app.controller
                .chats()
                .unwrap()
                .iter()
                .find(|chat| chat.id == chat_id)
                .unwrap()
                .unread_count
                > 0
        );

        app.set_chat_color(&chat_id, signal_core::ChatColorPreset::Plum)
            .unwrap();
        assert_eq!(
            app.controller.chat_bubble_color(&chat_id),
            signal_core::ChatColorPreset::Plum.rgb()
        );
    }

    #[test]
    fn safety_number_verification_and_contact_blocking_toggle() {
        let mut app = SignalGpuiApp::new_demo(None);
        let chat_id = app.controller.active_chat_id.clone().unwrap();
        let safety_number = app.controller.safety_number_for_chat(&chat_id).unwrap();
        assert_eq!(safety_number.groups.len(), 12);
        assert!(safety_number.groups.iter().all(|group| group.len() == 5));

        let verified = app.toggle_chat_verification(&chat_id).unwrap();
        assert!(verified.verified);
        assert!(!app.toggle_chat_verification(&chat_id).unwrap().verified);

        let chat = app.controller.active_chat().unwrap().unwrap();
        let signal_core::ChatKind::Direct { peer_id } = chat.kind else {
            panic!("demo active chat is direct");
        };
        assert!(app.toggle_contact_block(&peer_id).unwrap());
        assert!(app.controller.is_contact_blocked(&peer_id));
        assert!(!app.toggle_contact_block(&peer_id).unwrap());
        assert!(!app.controller.is_contact_blocked(&peer_id));
    }

    #[test]
    fn polls_can_be_created_voted_and_closed() {
        let mut app = SignalGpuiApp::new_demo(None);
        let poll = app
            .create_poll("Lunch?", vec!["Pizza".into(), "Salad".into()], false)
            .unwrap();
        let MessageBody::Poll(poll_body) = poll.body else {
            panic!("message is a poll");
        };
        assert_eq!(poll_body.question, "Lunch?");

        let voted = app.vote_in_poll(&poll.id, 1).unwrap();
        let MessageBody::Poll(voted_poll) = voted.body else {
            panic!("message remains a poll");
        };
        assert_eq!(voted_poll.options[1].voter_ids.len(), 1);

        let closed = app.close_chat_poll(&poll.id).unwrap();
        let MessageBody::Poll(closed_poll) = closed.body else {
            panic!("message remains a poll");
        };
        assert!(closed_poll.closed);
    }

    #[test]
    fn messages_can_be_forwarded_and_pinned_then_unpinned() {
        let mut app = SignalGpuiApp::new_demo(None);
        let source = app.controller.active_messages().unwrap()[0].id.clone();
        let target = app.create_direct_chat("Forward Target", None).unwrap().id;
        let forwarded = app.forward_message_to(&source, &target).unwrap();
        assert!(forwarded.forwarded);
        assert_eq!(forwarded.chat_id, target);

        app.select_chat(&target);
        app.pin_chat_message(&forwarded.id).unwrap();
        assert_eq!(
            app.controller.pinned_message(&target).unwrap().unwrap().id,
            forwarded.id
        );
        app.unpin_chat_message().unwrap();
        assert!(app.controller.pinned_message(&target).unwrap().is_none());
    }

    #[test]
    fn view_once_picture_opens_only_once() {
        let mut app = SignalGpuiApp::new_demo(None);
        let bytes = generate_sample_png(12, 8, (44, 107, 237)).unwrap();
        app.attach_view_once_picture(&bytes, "once.png").unwrap();
        app.send_composer();
        let message = app.controller.active_messages().unwrap().pop().unwrap();
        assert!(matches!(
            &message.body,
            MessageBody::Picture(picture) if picture.view_once && picture.viewed_at_ms.is_none()
        ));

        assert!(app.open_view_once_message(&message.id).unwrap());
        assert!(app.lightbox_picture.is_some());
        assert!(!app.open_view_once_message(&message.id).unwrap());
        assert!(app.lightbox_picture.is_none());
        assert!(matches!(
            app.controller.store.get_message(&message.id).unwrap().unwrap().body,
            MessageBody::Picture(picture) if picture.viewed_at_ms.is_some()
        ));
    }

    #[test]
    fn shared_media_collects_photos_files_voice_notes_and_links() {
        let mut app = SignalGpuiApp::new_demo(None);
        app.create_direct_chat("Media Chat", None).unwrap();
        app.attach_sample_picture();
        app.send_composer();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("shared.txt");
        std::fs::write(&path, b"shared").unwrap();
        app.send_file_attachment(&path);
        app.controller.send_voice_note(2, b"voice").unwrap();
        app.controller
            .set_composer_text("https://example.com/updates");
        app.send_composer();

        let media = app.shared_media_for_active_chat().unwrap();
        assert_eq!(media.photos.len(), 1);
        assert_eq!(media.files.len(), 1);
        assert_eq!(media.voice_notes.len(), 1);
        assert_eq!(media.links.len(), 1);
    }

    #[test]
    fn group_management_renames_adds_removes_and_leaves_group() {
        let mut app = SignalGpuiApp::new_demo(None);
        let group = app
            .create_group_chat("Planning", vec!["Alice".into()])
            .unwrap();
        let renamed = app.rename_active_group("Weekend Planning").unwrap();
        assert_eq!(renamed.title, "Weekend Planning");

        let updated = app.add_active_group_member("Bob").unwrap();
        let signal_core::ChatKind::Group { member_ids } = updated.kind else {
            panic!("chat remains a group");
        };
        assert_eq!(member_ids.len(), 3);
        let without_bob = app.remove_active_group_member(&member_ids[2]).unwrap();
        let signal_core::ChatKind::Group { member_ids } = without_bob.kind else {
            panic!("chat remains a group");
        };
        assert_eq!(member_ids.len(), 2);

        let left = app.leave_active_group().unwrap();
        assert_eq!(left.id, group.id);
        let signal_core::ChatKind::Group { member_ids } = left.kind else {
            panic!("chat remains a group");
        };
        assert_eq!(member_ids.len(), 1);
    }

    #[test]
    fn desktop_command_shortcuts_toggle_panels_and_archive_selected_chat() {
        let mut app = SignalGpuiApp::new_demo(None);

        assert!(app.handle_command_shortcut("n", false));
        assert!(app.new_chat_open);
        assert!(app.handle_command_shortcut("f", false));
        assert!(app.search_focused);
        assert!(app.handle_command_shortcut("f", true));
        assert!(app.in_chat_search_open);
        assert!(!app.search_focused);
        assert!(app.handle_command_shortcut("m", true));
        assert!(app.media_drawer_open);
        assert!(app.handle_command_shortcut(",", false));
        assert!(app.preferences_open);
        assert!(app.handle_command_shortcut("/", false));
        assert!(app.shortcuts_open);

        assert!(app.handle_command_shortcut("1", false));
        let active_chat_id = app.controller.active_chat_id.clone().unwrap();
        assert!(app.handle_command_shortcut("a", true));
        assert!(
            app.controller
                .archived_chats()
                .unwrap()
                .iter()
                .any(|chat| chat.id == active_chat_id)
        );
    }
}
