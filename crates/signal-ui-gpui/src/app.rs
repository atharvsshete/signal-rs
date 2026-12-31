use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use gpui::{
    ClipboardItem, Context, FocusHandle, FontWeight, KeyDownEvent, ScrollHandle, SharedString,
    Task, Window, div, img, prelude::*, px,
};
use signal_core::emoji::SkinTone;
use signal_core::{
    ActivePicker, AppController, AppPaths, Chat, ChatColorPreset, ChatKind, CoreResult,
    DeliveryStatus, EmojiCategory, LinkState, Message as CoreMessage, MessageBody,
    NotificationEvent, PictureAttachment, QUICK_REACTIONS, Rgb, SafetyNumber, SyncStatus,
    extract_urls, generate_sample_png, import_signal_desktop_db, load_or_create_db_key,
    read_signal_desktop_plaintext_key,
};
use signal_presage::{PresageBridge, PresageEvent, parse_chat_target};
use tempfile::TempDir;

use crate::gifs::{GifPreset, encode_animated_gif, ensure_cached_gif, filter_presets};
use crate::icons::mono_icon;
use crate::theme::{GpuiAmoledTheme, to_gpui_color};

const DISAPPEARING_TIMER_PRESETS: [Option<u64>; 4] = [None, Some(30), Some(300), Some(3600)];
const UI_FONT: &str = "Inter";
const EMOJI_HOST_FONT: &str = "Carlito";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ChatFilter {
    All,
    Unread,
    Archived,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerTab {
    Emoji,
    Stickers,
    Gifs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTab {
    Chats,
    Calls,
    Stories,
}

#[derive(Debug, Clone)]
pub struct ActiveCall {
    pub peer_title: String,
    pub is_video: bool,
    pub muted: bool,
    pub camera_on: bool,
    pub screen_sharing: bool,
    pub started_at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct CallRecord {
    pub id: String,
    pub peer_title: String,
    pub is_video: bool,
    pub outgoing: bool,
    pub timestamp_ms: i64,
}

#[derive(Debug, Clone)]
pub struct StoryItem {
    pub id: String,
    pub author: String,
    pub text: String,
    pub bg_hex: u32,
    pub timestamp_ms: i64,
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
    PickerSearch,
    StoryDraft,
}

#[derive(Debug, Clone, Copy)]
struct BubbleContext {
    is_group: bool,
    prev_same_sender: bool,
    next_same_sender: bool,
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
    presage_bridge: Option<PresageBridge>,
    _media_dir: Option<TempDir>,
    _background_sync_task: Option<Task<()>>,
    _presage_poll_task: Option<Task<()>>,
    focus_handle: Option<FocusHandle>,
    search_focused: bool,
    chat_filter: ChatFilter,
    in_chat_search_open: bool,
    in_chat_search_query: String,
    device_link_panel_open: bool,
    new_chat_open: bool,
    preferences_open: bool,
    shortcuts_open: bool,
    chat_info_open: bool,
    media_drawer_open: bool,
    poll_creator_open: bool,
    view_once_enabled: bool,
    attach_menu_open: bool,
    sidebar_more_open: bool,
    feed_scroll_handle: ScrollHandle,
    needs_scroll_bottom: bool,
    open_message_menu_id: Option<String>,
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
    pub picker_tab: PickerTab,
    pub picker_search: String,
    pub skin_tone_menu_open: bool,
    pub playing_voice_message_id: Option<String>,
    pub reaction_target_message_id: Option<String>,
    pub nav_tab: NavTab,
    pub sidebar_collapsed: bool,
    pub composer_cursor: usize,
    pub recording_voice: bool,
    pub reaction_viewer_message_id: Option<String>,
    pub message_detail_id: Option<String>,
    pub select_mode: bool,
    pub selected_message_ids: Vec<String>,
    pub active_call: Option<ActiveCall>,
    pub call_history: Vec<CallRecord>,
    pub stories: Vec<StoryItem>,
    pub viewing_story_id: Option<String>,
    pub story_draft: String,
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
            presage_bridge: None,
            _media_dir: Some(media_dir),
            _background_sync_task: None,
            _presage_poll_task: None,
            focus_handle,
            search_focused: false,
            chat_filter: ChatFilter::All,
            in_chat_search_open: false,
            in_chat_search_query: String::new(),
            device_link_panel_open: false,
            new_chat_open: false,
            preferences_open: false,
            shortcuts_open: false,
            chat_info_open: false,
            media_drawer_open: false,
            poll_creator_open: false,
            view_once_enabled: false,
            attach_menu_open: false,
            sidebar_more_open: false,
            feed_scroll_handle: ScrollHandle::new(),
            needs_scroll_bottom: true,
            open_message_menu_id: None,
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
            picker_tab: PickerTab::Emoji,
            picker_search: String::new(),
            skin_tone_menu_open: false,
            playing_voice_message_id: None,
            reaction_target_message_id: None,
            nav_tab: NavTab::Chats,
            sidebar_collapsed: false,
            composer_cursor: 0,
            recording_voice: false,
            reaction_viewer_message_id: None,
            message_detail_id: None,
            select_mode: false,
            selected_message_ids: Vec::new(),
            active_call: None,
            call_history: Vec::new(),
            stories: vec![StoryItem {
                id: "story-welcome".into(),
                author: "Alice Chen".into(),
                text: "Testing pure #000000 AMOLED Signal Desktop on Rust + GPUI!".into(),
                bg_hex: 0x1B3B82,
                timestamp_ms: Utc::now().timestamp_millis() - 1_800_000,
            }],
            viewing_story_id: None,
            story_draft: String::new(),
            lightbox_picture: None,
            editing_message_id: None,
        }
    }

    pub fn new_persistent(cx: Option<&mut Context<Self>>) -> Self {
        let paths = AppPaths::default();
        let db_key = load_or_create_db_key(paths.data_dir()).ok();
        let opened = db_key
            .as_deref()
            .map(|key| AppController::open_encrypted_persistent(paths.data_dir(), key))
            .unwrap_or_else(|| AppController::open_persistent(paths.data_dir()))
            .or_else(|_| AppController::open_persistent(paths.data_dir()));
        match opened {
            Ok(controller) => {
                let presage_bridge = PresageBridge::spawn_with_media(
                    paths.data_dir().join("presage.db"),
                    Some(paths.media_dir().to_path_buf()),
                    db_key,
                );
                presage_bridge.connect_if_registered();
                let mut app = Self {
                    controller,
                    presage_bridge: Some(presage_bridge),
                    _media_dir: None,
                    _background_sync_task: None,
                    _presage_poll_task: None,
                    focus_handle: cx.as_ref().map(|c| c.focus_handle()),
                    search_focused: false,
                    chat_filter: ChatFilter::All,
                    in_chat_search_open: false,
                    in_chat_search_query: String::new(),
                    device_link_panel_open: false,
                    new_chat_open: false,
                    preferences_open: false,
                    shortcuts_open: false,
                    chat_info_open: false,
                    media_drawer_open: false,
                    poll_creator_open: false,
                    view_once_enabled: false,
                    attach_menu_open: false,
                    sidebar_more_open: false,
                    feed_scroll_handle: ScrollHandle::new(),
                    needs_scroll_bottom: true,
                    open_message_menu_id: None,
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
                    picker_tab: PickerTab::Emoji,
                    picker_search: String::new(),
                    skin_tone_menu_open: false,
                    playing_voice_message_id: None,
                    reaction_target_message_id: None,
                    nav_tab: NavTab::Chats,
                    sidebar_collapsed: false,
                    composer_cursor: 0,
                    recording_voice: false,
                    reaction_viewer_message_id: None,
                    message_detail_id: None,
                    select_mode: false,
                    selected_message_ids: Vec::new(),
                    active_call: None,
                    call_history: Vec::new(),
                    stories: vec![StoryItem {
                        id: "story-welcome".into(),
                        author: "My Story".into(),
                        text: "Welcome to signal-rs Stories — pure AMOLED & encrypted.".into(),
                        bg_hex: 0x1B3B82,
                        timestamp_ms: Utc::now().timestamp_millis(),
                    }],
                    viewing_story_id: None,
                    story_draft: String::new(),
                    lightbox_picture: None,
                    editing_message_id: None,
                };
                if let Some(cx) = cx {
                    app._background_sync_task = Some(app.spawn_background_sync(cx));
                    app._presage_poll_task = Some(app.spawn_presage_poller(cx));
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
        if let Some(bridge) = &self.presage_bridge
            && bridge.status().is_linked
        {
            bridge.refresh_contacts_and_groups();
            self.controller.status_banner = Some("Syncing with Signal servers...".into());
            return;
        }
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
        if let Some(bridge) = &self.presage_bridge {
            self.device_link_panel_open = true;
            self.controller.status_banner =
                Some("Connecting to Signal servers to generate QR code...".into());
            bridge.start_linking("signal-rs");
            return;
        }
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

    pub fn import_from_signal_desktop(&mut self, custom_key_hex: Option<String>) {
        let home = match std::env::var("HOME") {
            Ok(h) => std::path::PathBuf::from(h),
            Err(_) => {
                self.controller.status_banner = Some("Could not determine HOME directory".into());
                return;
            }
        };
        let signal_dir = home.join(".config").join("Signal");
        let db_path = signal_dir.join("sql").join("db.sqlite");
        if !db_path.is_file() {
            self.controller.status_banner = Some(format!(
                "Signal Desktop database not found at {}",
                db_path.display()
            ));
            return;
        }
        let key_hex = custom_key_hex
            .or_else(|| std::env::var("SIGNAL_DESKTOP_KEY").ok())
            .or_else(|| {
                read_signal_desktop_plaintext_key(&signal_dir)
                    .ok()
                    .flatten()
            });
        let Some(key_hex) = key_hex else {
            self.controller.status_banner = Some(
                "Signal Desktop uses OS keyring (safeStorage). Pass your 64-hex SQLCipher key via SIGNAL_DESKTOP_KEY or `signal-rs --import-desktop <key>`".into(),
            );
            return;
        };
        match import_signal_desktop_db(&db_path, &key_hex, &mut self.controller) {
            Ok(report) => {
                self.needs_scroll_bottom = true;
                self.controller.status_banner = Some(format!(
                    "Imported {} contacts, {} chats, {} messages from Signal Desktop (read-only)",
                    report.contacts_imported, report.chats_imported, report.messages_imported
                ));
            }
            Err(err) => {
                self.controller.status_banner = Some(format!("Desktop import failed: {err}"));
            }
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

    fn spawn_presage_poller(&self, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                let result = this.update(cx, |app, cx| {
                    if app.poll_presage_events() {
                        cx.notify();
                    }
                });
                if result.is_err() {
                    break;
                }
            }
        })
    }

    pub fn poll_presage_events(&mut self) -> bool {
        let Some(bridge) = &self.presage_bridge else {
            return false;
        };
        let events = bridge.drain_events();
        if events.is_empty() {
            return false;
        }
        for event in events {
            match event {
                PresageEvent::ProvisioningUrl { url, qr_matrix } => {
                    self.controller.link_state = LinkState::PendingQr {
                        provisioning_uri: url,
                        qr_matrix,
                        qr_ascii: String::new(),
                        device_name: "signal-rs".into(),
                    };
                    self.device_link_panel_open = true;
                    self.controller.status_banner =
                        Some("Scan the QR code in Signal on your phone to link".into());
                }
                PresageEvent::Linked { aci, phone } => {
                    let _ = self.controller.complete_local_device_link(2);
                    self.device_link_panel_open = false;
                    let label = phone.unwrap_or(aci);
                    self.controller.status_banner = Some(format!("Linked with Signal ({label})"));
                }
                PresageEvent::Delta(delta) => {
                    let had_messages = !delta.events.is_empty();
                    match self.controller.apply_external_delta(delta) {
                        Ok(report) => {
                            if had_messages {
                                self.needs_scroll_bottom = true;
                            }
                            if report.chats_synced > 0 || report.messages_synced > 0 {
                                self.controller.status_banner = Some(format!(
                                    "Signal synced: {} contacts, {} chats, {} messages",
                                    report.contacts_synced,
                                    report.chats_synced,
                                    report.messages_synced
                                ));
                            }
                        }
                        Err(err) => {
                            self.controller.status_banner = Some(err.to_string());
                        }
                    }
                }
                PresageEvent::Status(msg) => {
                    self.controller.status_banner = Some(msg);
                }
                PresageEvent::Error(err) => {
                    self.controller.status_banner = Some(err);
                }
            }
        }
        true
    }

    pub fn insert_emoji(&mut self, glyph: &str) {
        let toned = self
            .controller
            .emojis
            .apply_skin_tone(glyph, self.selected_skin_tone);
        self.controller.emojis.record_recent(&toned);
        if let Some(target_msg_id) = self.reaction_target_message_id.take() {
            self.toggle_reaction(&target_msg_id, &toned);
            self.controller.active_picker = ActivePicker::None;
            if self.form_focus == Some(FormField::PickerSearch) {
                self.form_focus = None;
            }
            return;
        }
        self.controller.append_emoji_to_composer(&toned);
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
        let live_target = self
            .controller
            .active_chat_id
            .clone()
            .filter(|id| parse_chat_target(id).is_some());
        let outgoing_text = self.controller.composer_text.trim().to_string();
        if let Err(err) = self.controller.send_current_composer() {
            self.controller.status_banner = Some(err.to_string());
        } else {
            self.needs_scroll_bottom = true;
            if let (Some(bridge), Some(chat_id)) = (&self.presage_bridge, live_target)
                && !outgoing_text.is_empty()
                && bridge.status().is_linked
            {
                bridge.send_text(chat_id, outgoing_text);
            }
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
        if let Some(bridge) = &self.presage_bridge
            && bridge.status().is_linked
        {
            bridge.refresh_contacts_and_groups();
        }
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
                qr_matrix,
                device_name,
                ..
            } => {
                let mut qr = div()
                    .flex()
                    .flex_col()
                    .gap_0()
                    .p_4()
                    .rounded_2xl()
                    .bg(gpui::rgb(0xffffff));
                for row in qr_matrix {
                    let mut qr_row = div().flex().gap_0();
                    for &is_dark in row {
                        qr_row = qr_row.child(div().w(px(6.0)).h(px(6.0)).bg(if is_dark {
                            gpui::rgb(0x000000)
                        } else {
                            gpui::rgb(0xffffff)
                        }));
                    }
                    qr = qr.child(qr_row);
                }
                details = details
                    .items_center()
                    .child(
                        div()
                            .text_size(px(20.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(format!("Link {device_name} to Signal")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.text_secondary)
                            .child("1. Open Signal on your phone  ·  2. Settings → Linked Devices  ·  3. Link New Device"),
                    )
                    .child(qr)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .pt_2()
                            .child(
                                div()
                                    .id("refresh-link-qr")
                                    .px_4()
                                    .py_2()
                                    .rounded_full()
                                    .bg(theme.accent_signal_blue)
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_on_accent)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_device_linking();
                                        cx.notify();
                                    }))
                                    .child("Refresh QR"),
                            )
                            .child(
                                div()
                                    .id("close-link-panel")
                                    .px_4()
                                    .py_2()
                                    .rounded_full()
                                    .bg(theme.surface_3)
                                    .text_sm()
                                    .text_color(theme.text_primary)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.device_link_panel_open = false;
                                        cx.notify();
                                    }))
                                    .child("Close"),
                            )
                            .child(self.render_unlink_button(theme, cx)),
                    );

                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .p_6()
                    .bg(gpui::rgb(0x0A0A0E))
                    .border_b_1()
                    .border_color(gpui::rgb(0x22222C))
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
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .p_6()
                .bg(gpui::rgb(0x0A0A0E))
                .border_b_1()
                .border_color(gpui::rgb(0x22222C))
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.text_primary)
                        .child("Link your phone to Signal"),
                )
                .child(
                    div().text_xs().text_color(theme.text_secondary).child(
                        self.controller
                            .status_banner
                            .clone()
                            .unwrap_or_else(|| "Click below to generate a Signal QR code".into()),
                    ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .id("start-device-link")
                                .px_4()
                                .py_2()
                                .rounded_full()
                                .bg(theme.accent_signal_blue)
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_on_accent)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.start_device_linking();
                                    cx.notify();
                                }))
                                .child("Generate Signal QR"),
                        )
                        .child(
                            div()
                                .id("close-unlinked-panel")
                                .px_4()
                                .py_2()
                                .rounded_full()
                                .bg(theme.surface_3)
                                .text_sm()
                                .text_color(theme.text_primary)
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.device_link_panel_open = false;
                                    cx.notify();
                                }))
                                .child("Close"),
                        ),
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
        self.sidebar_more_open = false;
        self.open_message_menu_id = None;
        self.needs_scroll_bottom = true;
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
            Some(FormField::PickerSearch) => &mut self.picker_search,
            Some(FormField::StoryDraft) => &mut self.story_draft,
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
            Some(FormField::PickerSearch) => &mut self.picker_search,
            Some(FormField::StoryDraft) => &mut self.story_draft,
            None => return false,
        };
        target.pop().is_some()
    }

    fn clamp_composer_cursor(&mut self) -> usize {
        let len = self.controller.composer_text.len();
        let mut idx = self.composer_cursor.min(len);
        while idx > 0 && !self.controller.composer_text.is_char_boundary(idx) {
            idx -= 1;
        }
        self.composer_cursor = idx;
        idx
    }

    pub fn insert_composer_text(&mut self, text: &str) {
        let idx = self.clamp_composer_cursor();
        self.controller.composer_text.insert_str(idx, text);
        self.composer_cursor = idx + text.len();
    }

    pub fn backspace_composer(&mut self) {
        let idx = self.clamp_composer_cursor();
        if idx == 0 {
            return;
        }
        let prev = self.controller.composer_text[..idx]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.controller.composer_text.drain(prev..idx);
        self.composer_cursor = prev;
    }

    pub fn delete_composer_forward(&mut self) {
        let idx = self.clamp_composer_cursor();
        if idx >= self.controller.composer_text.len() {
            return;
        }
        if let Some(ch) = self.controller.composer_text[idx..].chars().next() {
            self.controller
                .composer_text
                .drain(idx..idx + ch.len_utf8());
        }
    }

    pub fn delete_word_composer(&mut self) {
        let idx = self.clamp_composer_cursor();
        if idx == 0 {
            return;
        }
        let prefix = &self.controller.composer_text[..idx];
        let trimmed_end = prefix.trim_end().len();
        let word_start = prefix[..trimmed_end]
            .rfind(|c: char| c.is_whitespace())
            .map(|i| i + 1)
            .unwrap_or(0);
        self.controller.composer_text.drain(word_start..idx);
        self.composer_cursor = word_start;
    }

    pub fn move_composer_cursor_left(&mut self) {
        let idx = self.clamp_composer_cursor();
        if idx > 0 {
            self.composer_cursor = self.controller.composer_text[..idx]
                .char_indices()
                .next_back()
                .map(|(i, _)| i)
                .unwrap_or(0);
        }
    }

    pub fn move_composer_cursor_right(&mut self) {
        let idx = self.clamp_composer_cursor();
        if let Some(ch) = self.controller.composer_text[idx..].chars().next() {
            self.composer_cursor = idx + ch.len_utf8();
        }
    }

    pub fn start_call(&mut self, peer_title: impl Into<String>, is_video: bool) {
        let title = peer_title.into();
        let now = Utc::now().timestamp_millis();
        self.call_history.insert(
            0,
            CallRecord {
                id: format!("call-{now}"),
                peer_title: title.clone(),
                is_video,
                outgoing: true,
                timestamp_ms: now,
            },
        );
        self.active_call = Some(ActiveCall {
            peer_title: title,
            is_video,
            muted: false,
            camera_on: is_video,
            screen_sharing: false,
            started_at_ms: now,
        });
    }

    pub fn end_active_call(&mut self) {
        self.active_call = None;
    }

    pub fn create_call_link(&mut self) -> String {
        let slug = format!("{:x}", Utc::now().timestamp_nanos_opt().unwrap_or(0));
        let url = format!("https://signal.call/#{slug}");
        self.controller.status_banner = Some(format!("Call link created: {url}"));
        url
    }

    pub fn publish_story(&mut self, text: &str) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return false;
        }
        let now = Utc::now().timestamp_millis();
        self.stories.insert(
            0,
            StoryItem {
                id: format!("story-{now}"),
                author: "My Story".into(),
                text: trimmed.to_string(),
                bg_hex: 0x2C6BED,
                timestamp_ms: now,
            },
        );
        self.story_draft.clear();
        self.controller.status_banner = Some("Published to My Story".into());
        true
    }

    pub fn toggle_select_message(&mut self, message_id: &str) {
        if let Some(pos) = self
            .selected_message_ids
            .iter()
            .position(|id| id == message_id)
        {
            self.selected_message_ids.remove(pos);
        } else {
            self.selected_message_ids.push(message_id.to_string());
        }
    }

    pub fn delete_selected_messages(&mut self) -> usize {
        let ids: Vec<String> = std::mem::take(&mut self.selected_message_ids);
        let mut deleted = 0usize;
        for id in ids {
            if self.controller.delete_message(&id).is_ok() {
                deleted += 1;
            }
        }
        self.select_mode = false;
        if deleted > 0 {
            self.controller.status_banner = Some(format!("Deleted {deleted} selected message(s)"));
        }
        deleted
    }

    pub fn active_mention_candidates(&self) -> Vec<String> {
        let Ok(Some(chat)) = self.controller.active_chat() else {
            return Vec::new();
        };
        let ChatKind::Group { member_ids } = chat.kind else {
            return Vec::new();
        };
        let cursor = self
            .composer_cursor
            .min(self.controller.composer_text.len());
        if !self.controller.composer_text.is_char_boundary(cursor) {
            return Vec::new();
        }
        let prefix = &self.controller.composer_text[..cursor];
        let Some(at_pos) = prefix.rfind('@') else {
            return Vec::new();
        };
        let query = &prefix[at_pos + 1..];
        if query.contains(' ') || query.contains('\n') {
            return Vec::new();
        }
        let q = query.to_ascii_lowercase();
        let contacts = self.controller.store.list_contacts().unwrap_or_default();
        member_ids
            .into_iter()
            .filter(|id| id != "me")
            .filter_map(|id| contacts.iter().find(|c| c.id == id).map(|c| c.name.clone()))
            .filter(|name| q.is_empty() || name.to_ascii_lowercase().contains(&q))
            .collect()
    }

    pub fn apply_mention(&mut self, member_name: &str) {
        let cursor = self.clamp_composer_cursor();
        let prefix = &self.controller.composer_text[..cursor];
        if let Some(at_pos) = prefix.rfind('@') {
            let replacement = format!("@{member_name} ");
            self.controller
                .composer_text
                .replace_range(at_pos..cursor, &replacement);
            self.composer_cursor = at_pos + replacement.len();
        }
    }

    pub fn open_picker_tab(&mut self, tab: PickerTab) {
        self.attach_menu_open = false;
        self.picker_tab = tab;
        self.picker_search.clear();
        self.skin_tone_menu_open = false;
        self.controller.active_picker = match tab {
            PickerTab::Emoji | PickerTab::Gifs => ActivePicker::Emoji,
            PickerTab::Stickers => ActivePicker::Sticker,
        };
    }

    pub fn toggle_unified_picker(&mut self) {
        self.attach_menu_open = false;
        self.reaction_target_message_id = None;
        if matches!(
            self.controller.active_picker,
            ActivePicker::Emoji | ActivePicker::Sticker
        ) {
            self.controller.active_picker = ActivePicker::None;
            if self.form_focus == Some(FormField::PickerSearch) {
                self.form_focus = None;
            }
        } else {
            self.open_picker_tab(self.picker_tab);
        }
    }

    pub fn filtered_gif_presets(&self) -> Vec<GifPreset> {
        filter_presets(&self.picker_search)
    }

    pub fn send_gif_preset(&mut self, preset: GifPreset) {
        let bytes = match encode_animated_gif(preset) {
            Ok(bytes) => bytes,
            Err(err) => {
                self.controller.status_banner = Some(format!("GIF encode error: {err}"));
                return;
            }
        };
        let saved_text = std::mem::take(&mut self.controller.composer_text);
        let saved_pic = self.controller.pending_picture.take();
        let filename = format!("{}.gif", preset.slug);
        if let Err(err) = self
            .controller
            .attach_picture_bytes(&bytes, &filename, None)
        {
            self.controller.status_banner = Some(err.to_string());
        } else if let Err(err) = self.controller.send_current_composer() {
            self.controller.status_banner = Some(err.to_string());
        } else {
            self.needs_scroll_bottom = true;
            self.controller.active_picker = ActivePicker::None;
            if self.form_focus == Some(FormField::PickerSearch) {
                self.form_focus = None;
            }
        }
        self.controller.composer_text = saved_text;
        self.controller.pending_picture = saved_pic;
    }

    fn emoji_category_icon(cat: EmojiCategory) -> &'static str {
        match cat {
            EmojiCategory::Smileys => "icons/smile.svg",
            EmojiCategory::People => "icons/cat_people.svg",
            EmojiCategory::Animals => "icons/cat_animals.svg",
            EmojiCategory::Food => "icons/cat_food.svg",
            EmojiCategory::Activities => "icons/cat_activities.svg",
            EmojiCategory::Travel => "icons/cat_travel.svg",
            EmojiCategory::Objects => "icons/cat_objects.svg",
            EmojiCategory::Symbols => "icons/cat_symbols.svg",
            EmojiCategory::Flags => "icons/cat_flags.svg",
        }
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
                    self.insert_composer_text(&text);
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
                self.composer_cursor = 0;
            }
            cx.notify();
            return;
        }

        if self.form_focus.is_some() {
            match key {
                "backspace" => {
                    self.pop_form_text();
                }
                "escape" => {
                    if self.form_focus == Some(FormField::PickerSearch) {
                        self.controller.active_picker = ActivePicker::None;
                    }
                    self.form_focus = None;
                }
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
            "enter" if shift => {
                self.insert_composer_text("\n");
            }
            "enter" => {
                self.send_composer();
                self.composer_cursor = self.controller.composer_text.len();
            }
            "backspace" if command => {
                self.delete_word_composer();
            }
            "backspace" => {
                self.backspace_composer();
            }
            "delete" => {
                self.delete_composer_forward();
            }
            "left" => {
                self.move_composer_cursor_left();
            }
            "right" => {
                self.move_composer_cursor_right();
            }
            "home" => {
                self.composer_cursor = 0;
            }
            "end" => {
                self.composer_cursor = self.controller.composer_text.len();
            }
            "escape" => {
                if self.lightbox_picture.is_some() {
                    self.close_lightbox();
                } else if self.reaction_viewer_message_id.is_some() {
                    self.reaction_viewer_message_id = None;
                } else if self.message_detail_id.is_some() {
                    self.message_detail_id = None;
                } else if self.viewing_story_id.is_some() {
                    self.viewing_story_id = None;
                } else if self.active_call.is_some() {
                    self.end_active_call();
                } else if self.select_mode {
                    self.select_mode = false;
                    self.selected_message_ids.clear();
                } else if self.recording_voice {
                    self.recording_voice = false;
                } else {
                    self.controller.active_picker = ActivePicker::None;
                    self.attach_menu_open = false;
                    self.sidebar_more_open = false;
                    self.open_message_menu_id = None;
                }
            }
            _ => {
                if let Some(ch) = &event.keystroke.key_char {
                    self.insert_composer_text(ch);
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
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .p_3()
                            .rounded_lg()
                            .bg(theme.surface_2)
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child("Message History Import"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("import-desktop-db-btn")
                                            .flex_1()
                                            .px_3()
                                            .py_1p5()
                                            .rounded_md()
                                            .bg(theme.accent_signal_blue)
                                            .text_xs()
                                            .text_color(theme.text_on_accent)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.import_from_signal_desktop(None);
                                                this.preferences_open = false;
                                                cx.notify();
                                            }))
                                            .child("Import Signal Desktop DB"),
                                    )
                                    .child(
                                        div()
                                            .id("import-backup-archive-btn")
                                            .flex_1()
                                            .px_3()
                                            .py_1p5()
                                            .rounded_md()
                                            .bg(theme.surface_3)
                                            .text_xs()
                                            .text_color(theme.text_primary)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                if let Some(path) = rfd::FileDialog::new()
                                                    .add_filter(
                                                        "Signal Backup Archive",
                                                        &["bin", "backup"],
                                                    )
                                                    .pick_file()
                                                {
                                                    if let Ok(key) =
                                                        std::env::var("SIGNAL_BACKUP_KEY")
                                                    {
                                                        if let Some(bridge) = &this.presage_bridge {
                                                            bridge
                                                                .import_backup_archive(path, key);
                                                            this.controller.status_banner = Some(
                                                                "Decrypting Signal Transfer Archive..."
                                                                    .into(),
                                                            );
                                                        }
                                                    } else {
                                                        this.controller.status_banner = Some(
                                                            "Set SIGNAL_BACKUP_KEY (64-hex) to decrypt Transfer Archive".into(),
                                                        );
                                                    }
                                                }
                                                this.preferences_open = false;
                                                cx.notify();
                                            }))
                                            .child("Import Backup Archive"),
                                    ),
                            ),
                    )
                    .child({
                        let link_summary = match &self.controller.link_state {
                            LinkState::Unlinked => "Unlinked".to_string(),
                            LinkState::PendingQr { .. } => "Linking…".to_string(),
                            LinkState::Linked { device_id, .. } => format!("Linked #{device_id}"),
                        };
                        let sync_summary = match &self.controller.sync_status {
                            SyncStatus::Idle => "Not synced yet".to_string(),
                            SyncStatus::Syncing => "Syncing…".to_string(),
                            SyncStatus::Synced { cursor, .. } => {
                                format!("Synced · cursor {cursor}")
                            }
                            SyncStatus::Error(err) => format!("Sync error: {err}"),
                        };
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .p_3()
                            .rounded_lg()
                            .bg(theme.surface_2)
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .child(format!("Linked devices · {link_summary}")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .child(sync_summary),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("sync-now")
                                            .flex_1()
                                            .px_3()
                                            .py_1p5()
                                            .rounded_md()
                                            .bg(theme.accent_signal_blue)
                                            .text_xs()
                                            .text_color(theme.text_on_accent)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.sync_now();
                                                cx.notify();
                                            }))
                                            .child("Sync Now"),
                                    )
                                    .child(
                                        div()
                                            .id("link-device")
                                            .flex_1()
                                            .px_3()
                                            .py_1p5()
                                            .rounded_md()
                                            .bg(theme.surface_3)
                                            .text_xs()
                                            .text_color(theme.text_primary)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.preferences_open = false;
                                                this.toggle_device_link_panel();
                                                cx.notify();
                                            }))
                                            .child("Link Device"),
                                    ),
                            )
                    })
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

    fn render_nav_rail(&self, theme: GpuiAmoledTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let unread_total = self.controller.total_unread_count().unwrap_or(0);
        let in_chats = self.chat_filter != ChatFilter::Archived;

        div()
            .w(px(56.0))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .py_3()
            .bg(gpui::rgb(0x080808))
            .border_r_1()
            .border_color(gpui::rgb(0x161618))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .id("rail-menu")
                            .size(px(36.0))
                            .rounded(px(8.0))
                            .hover(|s| s.bg(gpui::rgb(0x18181D)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar_collapsed = !this.sidebar_collapsed;
                                cx.notify();
                            }))
                            .child(mono_icon("icons/menu.svg", px(20.0), theme.text_primary)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("rail-chats")
                                    .relative()
                                    .size(px(40.0))
                                    .rounded(px(10.0))
                                    .bg(if self.nav_tab == NavTab::Chats && in_chats {
                                        gpui::rgb(0x1C1C20)
                                    } else {
                                        gpui::rgb(0x080808)
                                    })
                                    .hover(|s| s.bg(gpui::rgb(0x18181D)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.nav_tab = NavTab::Chats;
                                        this.chat_filter = ChatFilter::All;
                                        cx.notify();
                                    }))
                                    .child(mono_icon(
                                        "icons/chats.svg",
                                        px(20.0),
                                        if self.nav_tab == NavTab::Chats && in_chats {
                                            theme.text_primary
                                        } else {
                                            theme.text_secondary
                                        },
                                    ))
                                    .when(unread_total > 0, |el| {
                                        el.child(
                                            div()
                                                .absolute()
                                                .top(px(5.0))
                                                .right(px(5.0))
                                                .size(px(8.0))
                                                .rounded_full()
                                                .bg(theme.accent_signal_blue),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .id("rail-calls")
                                    .size(px(40.0))
                                    .rounded(px(10.0))
                                    .bg(if self.nav_tab == NavTab::Calls {
                                        gpui::rgb(0x1C1C20)
                                    } else {
                                        gpui::rgb(0x080808)
                                    })
                                    .hover(|s| s.bg(gpui::rgb(0x18181D)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.nav_tab = NavTab::Calls;
                                        this.sidebar_collapsed = false;
                                        cx.notify();
                                    }))
                                    .child(mono_icon(
                                        "icons/calls.svg",
                                        px(19.0),
                                        if self.nav_tab == NavTab::Calls {
                                            theme.text_primary
                                        } else {
                                            theme.text_secondary
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("rail-stories")
                                    .size(px(40.0))
                                    .rounded(px(10.0))
                                    .bg(if self.nav_tab == NavTab::Stories {
                                        gpui::rgb(0x1C1C20)
                                    } else {
                                        gpui::rgb(0x080808)
                                    })
                                    .hover(|s| s.bg(gpui::rgb(0x18181D)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.nav_tab = NavTab::Stories;
                                        this.sidebar_collapsed = false;
                                        cx.notify();
                                    }))
                                    .child(mono_icon(
                                        "icons/stories.svg",
                                        px(19.0),
                                        if self.nav_tab == NavTab::Stories {
                                            theme.text_primary
                                        } else {
                                            theme.text_secondary
                                        },
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .id("rail-settings")
                    .size(px(40.0))
                    .rounded(px(10.0))
                    .bg(if self.preferences_open {
                        gpui::rgb(0x1C1C20)
                    } else {
                        gpui::rgb(0x080808)
                    })
                    .hover(|s| s.bg(gpui::rgb(0x18181D)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.preferences_open = !this.preferences_open;
                        this.shortcuts_open = false;
                        cx.notify();
                    }))
                    .child(mono_icon(
                        "icons/settings.svg",
                        px(20.0),
                        if self.preferences_open {
                            theme.text_primary
                        } else {
                            theme.text_secondary
                        },
                    )),
            )
    }

    fn render_sidebar(&self, theme: GpuiAmoledTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let chats = if self.chat_filter == ChatFilter::Archived {
            self.controller.archived_chats().unwrap_or_default()
        } else {
            self.controller.active_chats().unwrap_or_default()
        };
        let archived_count = self
            .controller
            .archived_chats()
            .map_or(0, |items| items.len());
        let has_search = !self.controller.search_query.trim().is_empty();

        let search_placeholder: SharedString = if self.controller.search_query.is_empty() {
            "Search".into()
        } else {
            self.controller.search_query.clone().into()
        };

        let mut list = div()
            .id("chat-list")
            .flex()
            .flex_col()
            .gap_0p5()
            .flex_1()
            .overflow_y_scroll()
            .px_2()
            .pb_2();

        if self.nav_tab == NavTab::Calls {
            list = list.child(
                div()
                    .id("create-call-link-btn")
                    .mx_1()
                    .mb_2()
                    .px_3()
                    .py_2p5()
                    .rounded(px(12.0))
                    .bg(gpui::rgb(0x16161E))
                    .hover(|s| s.bg(gpui::rgb(0x1E1E28)))
                    .flex()
                    .items_center()
                    .gap_3()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        let url = this.create_call_link();
                        cx.write_to_clipboard(ClipboardItem::new_string(url));
                        cx.notify();
                    }))
                    .child(
                        div()
                            .size(px(38.0))
                            .rounded_full()
                            .bg(theme.accent_signal_blue)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(mono_icon("icons/link.svg", px(18.0), theme.text_on_accent)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child("Create a Call Link"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .child("Share a link for a Signal call"),
                            ),
                    ),
            );
            if self.call_history.is_empty() {
                list = list.child(
                    div()
                        .px_3()
                        .py_4()
                        .text_sm()
                        .text_color(theme.text_muted)
                        .child("No recent calls yet"),
                );
            } else {
                for (c_idx, rec) in self.call_history.iter().enumerate() {
                    let peer = rec.peer_title.clone();
                    let is_video = rec.is_video;
                    list = list.child(
                        div()
                            .id(("call-rec", c_idx))
                            .px_3()
                            .py_2()
                            .rounded(px(10.0))
                            .hover(|s| s.bg(gpui::rgb(0x16161C)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.start_call(peer.clone(), is_video);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child(rec.peer_title.clone()),
                                    )
                                    .child(div().text_xs().text_color(theme.text_secondary).child(
                                        if rec.is_video {
                                            "Outgoing video call"
                                        } else {
                                            "Outgoing voice call"
                                        },
                                    )),
                            )
                            .child(mono_icon(
                                if rec.is_video {
                                    "icons/video.svg"
                                } else {
                                    "icons/calls.svg"
                                },
                                px(17.0),
                                theme.text_secondary,
                            )),
                    );
                }
            }
        } else if self.nav_tab == NavTab::Stories {
            let draft_focused = self.form_focus == Some(FormField::StoryDraft);
            list = list.child(
                div()
                    .mx_1()
                    .mb_2()
                    .p_2p5()
                    .rounded(px(12.0))
                    .bg(gpui::rgb(0x14141A))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .id("story-draft-input")
                            .px_2p5()
                            .py_2()
                            .rounded(px(8.0))
                            .bg(gpui::rgb(0x1C1C24))
                            .border_1()
                            .border_color(if draft_focused {
                                theme.accent_signal_blue
                            } else {
                                gpui::rgb(0x282834)
                            })
                            .text_xs()
                            .text_color(if self.story_draft.is_empty() {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.form_focus = Some(FormField::StoryDraft);
                                cx.notify();
                            }))
                            .child(if self.story_draft.is_empty() {
                                "Write a story update...".into()
                            } else {
                                self.story_draft.clone()
                            }),
                    )
                    .child(
                        div()
                            .id("publish-story-btn")
                            .px_3()
                            .py_1p5()
                            .rounded_full()
                            .bg(theme.accent_signal_blue)
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_on_accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let text = this.story_draft.clone();
                                this.publish_story(&text);
                                this.form_focus = None;
                                cx.notify();
                            }))
                            .child("Post to My Story"),
                    ),
            );
            for (s_idx, story) in self.stories.iter().enumerate() {
                let sid = story.id.clone();
                list = list.child(
                    div()
                        .id(("story-row", s_idx))
                        .px_3()
                        .py_2()
                        .rounded(px(10.0))
                        .hover(|s| s.bg(gpui::rgb(0x16161C)))
                        .flex()
                        .items_center()
                        .gap_3()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.viewing_story_id = Some(sid.clone());
                            cx.notify();
                        }))
                        .child(
                            div()
                                .size(px(44.0))
                                .rounded_full()
                                .border_2()
                                .border_color(theme.accent_signal_blue)
                                .bg(gpui::rgb(story.bg_hex))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_on_accent)
                                .child(
                                    story
                                        .author
                                        .chars()
                                        .next()
                                        .unwrap_or('S')
                                        .to_uppercase()
                                        .to_string(),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(story.author.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(theme.text_secondary)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(story.text.clone()),
                                ),
                        ),
                );
            }
        } else if has_search {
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
                        .px_3()
                        .py_4()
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
                            .px_3()
                            .py_2()
                            .rounded_xl()
                            .bg(gpui::rgb(0x121217))
                            .hover(|s| s.bg(gpui::rgb(0x1B1B22)))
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
            let filtered = filter_chats(chats, self.chat_filter == ChatFilter::Unread);
            let has_pinned =
                self.chat_filter == ChatFilter::All && filtered.iter().any(|c| c.pinned);
            let has_unpinned =
                self.chat_filter == ChatFilter::All && filtered.iter().any(|c| !c.pinned);
            let mut emitted_pinned_hdr = false;
            let mut emitted_chats_hdr = false;

            for (idx, chat) in filtered.into_iter().enumerate() {
                if has_pinned && chat.pinned && !emitted_pinned_hdr {
                    emitted_pinned_hdr = true;
                    list = list.child(
                        div()
                            .px_3()
                            .pt_1()
                            .pb_1()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_secondary)
                            .child("Pinned"),
                    );
                } else if has_pinned && has_unpinned && !chat.pinned && !emitted_chats_hdr {
                    emitted_chats_hdr = true;
                    list = list.child(
                        div()
                            .px_3()
                            .pt_3()
                            .pb_1()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_secondary)
                            .child("Chats"),
                    );
                }
                list = list.child(self.render_chat_row(idx, chat, theme, cx));
            }

            if self.chat_filter == ChatFilter::All {
                list = list.child(
                    div()
                        .id("inline-archived-chats")
                        .mt_3()
                        .py_2()
                        .rounded_lg()
                        .hover(|s| s.bg(gpui::rgb(0x121216)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.chat_filter = ChatFilter::Archived;
                            cx.notify();
                        }))
                        .child(mono_icon("icons/archive.svg", px(16.0), theme.text_primary))
                        .child(
                            div()
                                .text_size(px(14.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child("Archived Chats"),
                        )
                        .when(archived_count > 0, |row| {
                            row.child(
                                div()
                                    .min_w(px(18.0))
                                    .h(px(18.0))
                                    .px_1p5()
                                    .rounded_full()
                                    .bg(gpui::rgb(0x282830))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child(archived_count.to_string()),
                            )
                        }),
                );
            }
        }

        let heading = match self.nav_tab {
            NavTab::Calls => "Calls",
            NavTab::Stories => "Stories",
            NavTab::Chats if self.chat_filter == ChatFilter::Archived => "Archived",
            NavTab::Chats => "Chats",
        };

        let sidebar_width = if self.sidebar_collapsed {
            px(80.0)
        } else {
            px(280.0)
        };

        let mut sidebar = div()
            .w(sidebar_width)
            .h_full()
            .flex()
            .flex_col()
            .bg(gpui::rgb(0x080808))
            .border_r_1()
            .border_color(gpui::rgb(0x161618))
            .child(
                div()
                    .h(px(52.0))
                    .px_4()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(20.0))
                            .line_height(px(22.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(if self.sidebar_collapsed { "" } else { heading }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("new-chat")
                                    .size(px(32.0))
                                    .rounded_full()
                                    .hover(|s| s.bg(gpui::rgb(0x1B1B22)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.new_chat_open = !this.new_chat_open;
                                        this.sidebar_more_open = false;
                                        cx.notify();
                                    }))
                                    .child(mono_icon(
                                        "icons/compose.svg",
                                        px(18.0),
                                        theme.text_primary,
                                    )),
                            )
                            .child(
                                div()
                                    .id("sidebar-more")
                                    .size(px(32.0))
                                    .rounded_full()
                                    .when(self.sidebar_more_open, |el| el.bg(gpui::rgb(0x1B1B22)))
                                    .hover(|s| s.bg(gpui::rgb(0x1B1B22)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sidebar_more_open = !this.sidebar_more_open;
                                        cx.notify();
                                    }))
                                    .child(mono_icon(
                                        "icons/more.svg",
                                        px(18.0),
                                        theme.text_primary,
                                    )),
                            ),
                    ),
            );

        if self.sidebar_more_open {
            sidebar = sidebar.child(
                div()
                    .mx_3()
                    .mb_2()
                    .p_1p5()
                    .rounded_xl()
                    .bg(gpui::rgb(0x14141A))
                    .border_1()
                    .border_color(gpui::rgb(0x23232C))
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .id("menu-note-to-self")
                            .px_3()
                            .py_1p5()
                            .rounded_lg()
                            .hover(|s| s.bg(gpui::rgb(0x20202A)))
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar_more_open = false;
                                if let Err(err) = this.open_note_to_self() {
                                    this.controller.status_banner = Some(err.to_string());
                                }
                                cx.notify();
                            }))
                            .child("Note to Self"),
                    )
                    .child(
                        div()
                            .id("menu-archived")
                            .px_3()
                            .py_1p5()
                            .rounded_lg()
                            .hover(|s| s.bg(gpui::rgb(0x20202A)))
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar_more_open = false;
                                this.chat_filter = if this.chat_filter == ChatFilter::Archived {
                                    ChatFilter::All
                                } else {
                                    ChatFilter::Archived
                                };
                                cx.notify();
                            }))
                            .child(if self.chat_filter == ChatFilter::Archived {
                                "Back to Chats".to_string()
                            } else {
                                format!("Archived chats ({archived_count})")
                            }),
                    )
                    .child(
                        div()
                            .id("menu-preferences")
                            .px_3()
                            .py_1p5()
                            .rounded_lg()
                            .hover(|s| s.bg(gpui::rgb(0x20202A)))
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar_more_open = false;
                                this.preferences_open = true;
                                cx.notify();
                            }))
                            .child("Settings"),
                    ),
            );
        }

        sidebar = sidebar
            .child(
                div()
                    .px_3()
                    .pb_2p5()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("fts5-search-bar")
                            .flex_1()
                            .h(px(34.0))
                            .px_3()
                            .rounded(px(8.0))
                            .bg(gpui::rgb(0x141416))
                            .border_1()
                            .border_color(if self.search_focused {
                                theme.accent_signal_blue
                            } else {
                                gpui::rgb(0x141416)
                            })
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_size(px(14.0))
                            .text_color(if self.controller.search_query.is_empty() {
                                theme.text_muted
                            } else {
                                theme.text_primary
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.search_focused = true;
                                this.form_focus = None;
                                cx.notify();
                            }))
                            .child(mono_icon("icons/search.svg", px(15.0), theme.text_muted))
                            .child({
                                let mut input = div().flex().items_center().overflow_hidden();
                                if self.search_focused && self.controller.search_query.is_empty() {
                                    input = input.child(
                                        div()
                                            .w(px(1.5))
                                            .h(px(15.0))
                                            .mr(px(1.0))
                                            .bg(theme.accent_signal_blue),
                                    );
                                }
                                input = input.child(search_placeholder);
                                if self.search_focused && !self.controller.search_query.is_empty() {
                                    input = input.child(
                                        div()
                                            .w(px(1.5))
                                            .h(px(15.0))
                                            .ml(px(1.0))
                                            .bg(theme.accent_signal_blue),
                                    );
                                }
                                input
                            }),
                    )
                    .child(
                        div()
                            .id("filter-unread")
                            .size(px(32.0))
                            .rounded_full()
                            .when(self.chat_filter == ChatFilter::Unread, |el| {
                                el.bg(theme.accent_signal_blue)
                            })
                            .hover(|s| {
                                s.bg(if self.chat_filter == ChatFilter::Unread {
                                    theme.accent_signal_blue_hover
                                } else {
                                    gpui::rgb(0x1B1B22)
                                })
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.chat_filter = if this.chat_filter == ChatFilter::Unread {
                                    ChatFilter::All
                                } else {
                                    ChatFilter::Unread
                                };
                                cx.notify();
                            }))
                            .child(mono_icon(
                                "icons/filter.svg",
                                px(17.0),
                                if self.chat_filter == ChatFilter::Unread {
                                    theme.text_on_accent
                                } else {
                                    theme.text_secondary
                                },
                            )),
                    ),
            )
            .child(list);

        sidebar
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
        let time_label = chat
            .last_message_at
            .and_then(DateTime::<Utc>::from_timestamp_millis)
            .map(|ts| ts.with_timezone(&Local).format("%H:%M").to_string())
            .unwrap_or_default();
        let draft = self.controller.draft_for_chat(&chat.id);
        let chat_id = chat.id.clone();

        div()
            .id(("chat-row", idx))
            .h(px(64.0))
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .rounded_xl()
            .bg(if is_active {
                gpui::rgb(0x1A1A1F)
            } else {
                gpui::rgb(0x080808)
            })
            .hover(|s| {
                s.bg(if is_active {
                    gpui::rgb(0x1A1A1F)
                } else {
                    gpui::rgb(0x121216)
                })
            })
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_chat(&chat_id);
                cx.notify();
            }))
            .child({
                let avatar_file = self
                    .controller
                    .chat_avatar_path(&chat.id)
                    .ok()
                    .flatten()
                    .map(std::path::PathBuf::from)
                    .filter(|p| p.is_file());
                let mut av = div()
                    .size(px(48.0))
                    .flex_shrink_0()
                    .rounded_full()
                    .overflow_hidden()
                    .bg(avatar_color)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_on_accent);
                if let Some(path) = avatar_file {
                    av = av.child(
                        img(path)
                            .size_full()
                            .object_fit(gpui::ObjectFit::Cover)
                            .rounded_full(),
                    );
                } else {
                    av = av.child(chat.initials());
                }
                av
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(15.0))
                                            .line_height(px(20.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(theme.text_primary)
                                            .child(chat.title.clone()),
                                    )
                                    .when(chat.muted, |row| {
                                        row.child(mono_icon(
                                            "icons/mute.svg",
                                            px(13.0),
                                            theme.text_muted,
                                        ))
                                    }),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(11.0))
                                    .line_height(px(14.0))
                                    .text_color(theme.text_muted)
                                    .child(time_label),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(if let Some(draft) = draft {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(13.0))
                                    .line_height(px(18.0))
                                    .text_color(theme.accent_signal_blue)
                                    .child(format!("Draft: {draft}"))
                            } else {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(13.0))
                                    .line_height(px(18.0))
                                    .text_color(theme.text_secondary)
                                    .child(preview)
                            })
                            .when(chat.unread_count > 0, |row| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .min_w(px(20.0))
                                        .h(px(20.0))
                                        .px_1p5()
                                        .rounded_full()
                                        .bg(theme.accent_signal_blue)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_on_accent)
                                        .child(chat.unread_count.to_string()),
                                )
                            }),
                    ),
            )
    }

    fn render_message_bubble(
        &self,
        idx: usize,
        msg: CoreMessage,
        ctx: BubbleContext,
        theme: GpuiAmoledTheme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let BubbleContext {
            is_group,
            prev_same_sender,
            next_same_sender,
        } = ctx;
        let msg_id = msg.id.clone();
        let is_sticker = matches!(msg.body, MessageBody::Sticker(_));
        let is_picture = matches!(msg.body, MessageBody::Picture(ref pic) if !pic.view_once);
        let menu_open = self.open_message_menu_id.as_deref() == Some(msg_id.as_str());
        let rx_picker_open = matches!(
            &self.controller.active_picker,
            ActivePicker::Reaction { message_id } if message_id == &msg_id
        );

        let mut bubble = div()
            .flex()
            .flex_col()
            .max_w(px(370.0))
            .overflow_hidden()
            .rounded(px(18.0));

        if !is_picture {
            bubble = bubble.gap_1();
        }

        if is_sticker {
            bubble = bubble.bg(theme.canvas).p_0();
        } else if msg.is_outgoing {
            let color = self
                .controller
                .active_chat_id
                .as_deref()
                .map(|chat_id| self.controller.chat_bubble_color(chat_id))
                .map(to_gpui_color)
                .unwrap_or(theme.bubble_outgoing);
            bubble = bubble.bg(color);
            if prev_same_sender {
                bubble = bubble.rounded_tr(px(4.0));
            }
            if next_same_sender {
                bubble = bubble.rounded_br(px(4.0));
            }
            if is_picture {
                bubble = bubble.w(px(300.0)).p_0();
            } else {
                bubble = bubble.px_3().py_2();
            }
        } else {
            bubble = bubble.bg(gpui::rgb(0x1C1C1F));
            if prev_same_sender {
                bubble = bubble.rounded_tl(px(4.0));
            }
            if next_same_sender {
                bubble = bubble.rounded_bl(px(4.0));
            }
            if is_picture {
                bubble = bubble.w(px(300.0)).p_0();
            } else {
                bubble = bubble.px_3().py_2();
            }
        }

        if is_group && !msg.is_outgoing {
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
                        gpui::rgba(0xffffffb8)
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
                    .gap_0p5()
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .border_l_2()
                    .border_color(if msg.is_outgoing {
                        theme.text_on_accent
                    } else {
                        theme.accent_signal_blue
                    })
                    .bg(if msg.is_outgoing {
                        gpui::rgba(0x00000033)
                    } else {
                        gpui::rgb(0x22222A)
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(if msg.is_outgoing {
                                theme.text_on_accent
                            } else {
                                theme.accent_signal_blue
                            })
                            .child(reply.sender_name.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if msg.is_outgoing {
                                gpui::rgba(0xffffffcc)
                            } else {
                                theme.text_secondary
                            })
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
                let urls = extract_urls(body);
                if !urls.is_empty() {
                    let mut links_row = div().flex().flex_wrap().gap_1().pt_1();
                    for (u_idx, url) in urls.into_iter().take(3).enumerate() {
                        let open_url = url.clone();
                        links_row = links_row.child(
                            div()
                                .id(("msg-link", idx * 10 + u_idx))
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(if msg.is_outgoing {
                                    gpui::rgba(0x00000033)
                                } else {
                                    gpui::rgb(0x242430)
                                })
                                .hover(|s| s.opacity(0.85))
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .text_color(if msg.is_outgoing {
                                    theme.text_on_accent
                                } else {
                                    theme.accent_signal_blue
                                })
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let _ = std::process::Command::new("xdg-open")
                                        .arg(&open_url)
                                        .spawn();
                                    this.controller.status_banner =
                                        Some(format!("Opened {open_url}"));
                                    cx.notify();
                                }))
                                .child(mono_icon(
                                    "icons/link.svg",
                                    px(11.0),
                                    if msg.is_outgoing {
                                        theme.text_on_accent
                                    } else {
                                        theme.accent_signal_blue
                                    },
                                ))
                                .child(url),
                        );
                    }
                    bubble = bubble.child(links_row);
                }
            }
            MessageBody::Picture(pic) => {
                let img_path = self.controller.media.path_for(&pic.hash, pic.format);
                let mut pic_col = div().flex().flex_col().gap_1p5();
                if pic.view_once {
                    let label = if pic.viewed_at_ms.is_some() {
                        "Viewed"
                    } else {
                        "1  View-Once Photo"
                    };
                    let message_id = msg_id.clone();
                    let mut badge = div()
                        .id(("view-once", idx))
                        .px_3()
                        .py_2()
                        .rounded_xl()
                        .bg(if msg.is_outgoing {
                            gpui::rgba(0x00000030)
                        } else {
                            gpui::rgb(0x22222A)
                        })
                        .text_sm()
                        .text_color(if pic.viewed_at_ms.is_some() {
                            theme.text_muted
                        } else if msg.is_outgoing {
                            theme.text_on_accent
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
                    let is_gif = pic.format == signal_core::ImageFormat::Gif;
                    let has_caption = pic.caption.is_some();
                    let aspect_h = if pic.width > 0 {
                        (300.0 * pic.height as f32 / pic.width as f32).clamp(140.0, 320.0)
                    } else {
                        180.0
                    };
                    let mut media_box = div()
                        .id(("pic-media", idx))
                        .relative()
                        .w_full()
                        .h(px(aspect_h))
                        .overflow_hidden()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_lightbox(picture.clone());
                            cx.notify();
                        }))
                        .child(
                            img(img_path)
                                .w_full()
                                .h_full()
                                .object_fit(gpui::ObjectFit::Cover)
                                .when(has_caption, |el| el.rounded_t(px(18.0)))
                                .when(!has_caption, |el| el.rounded(px(18.0))),
                        );
                    if is_gif {
                        media_box = media_box.child(
                            div()
                                .absolute()
                                .top(px(8.0))
                                .left(px(8.0))
                                .px_1p5()
                                .py(px(2.0))
                                .rounded(px(5.0))
                                .bg(gpui::rgba(0x000000b8))
                                .text_size(px(10.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.text_primary)
                                .child("GIF"),
                        );
                    }
                    pic_col = pic_col.child(media_box);
                }
                if let Some(caption) = &pic.caption {
                    pic_col = pic_col.child(
                        div()
                            .px_3()
                            .pt_2()
                            .text_size(px(14.0))
                            .line_height(px(20.0))
                            .text_color(if msg.is_outgoing {
                                theme.text_on_accent
                            } else {
                                theme.text_primary
                            })
                            .child(caption.clone()),
                    );
                }
                bubble = bubble.child(pic_col);
            }
            MessageBody::Sticker(sticker) => {
                bubble = bubble.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .px_2()
                        .py_1()
                        .font_family(EMOJI_HOST_FONT)
                        .text_size(px(68.0))
                        .line_height(px(76.0))
                        .child(sticker.emoji.clone()),
                );
            }
            MessageBody::File(file) => {
                bubble = bubble.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2p5()
                        .px_2()
                        .py_1p5()
                        .rounded_xl()
                        .bg(if msg.is_outgoing {
                            gpui::rgba(0x00000028)
                        } else {
                            gpui::rgb(0x22222A)
                        })
                        .child(
                            div()
                                .size(px(34.0))
                                .rounded_full()
                                .bg(if msg.is_outgoing {
                                    gpui::rgba(0xffffff28)
                                } else {
                                    gpui::rgb(0x2C2C36)
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_sm()
                                .child("📎"),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(if msg.is_outgoing {
                                            theme.text_on_accent
                                        } else {
                                            theme.text_primary
                                        })
                                        .child(file.filename.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if msg.is_outgoing {
                                            gpui::rgba(0xffffffb8)
                                        } else {
                                            theme.text_secondary
                                        })
                                        .child(format!("{} bytes", file.size_bytes)),
                                ),
                        ),
                );
            }
            MessageBody::VoiceNote(voice) => {
                let is_playing = self.playing_voice_message_id.as_deref() == Some(msg.id.as_str());
                let voice_msg_id = msg.id.clone();
                let mut bars = div().flex().items_center().gap(px(2.0));
                let heights: Vec<u8> = if voice.waveform.is_empty() {
                    (0..24).map(|i| 4 + ((i * 11 + 5) % 16) as u8).collect()
                } else {
                    voice.waveform.iter().take(24).copied().collect()
                };
                for (bar_idx, height) in heights.into_iter().enumerate() {
                    let active_bar = is_playing && bar_idx < 12;
                    bars = bars.child(
                        div()
                            .id(("voice-bar", idx * 100 + bar_idx))
                            .w(px(2.5))
                            .h(px(6.0 + (height % 16) as f32))
                            .rounded_full()
                            .bg(if msg.is_outgoing {
                                if active_bar {
                                    gpui::rgba(0xffffffff)
                                } else {
                                    gpui::rgba(0xffffffa8)
                                }
                            } else if active_bar {
                                theme.text_primary
                            } else {
                                theme.accent_signal_blue
                            }),
                    );
                }
                let mins = voice.duration_secs / 60;
                let secs = voice.duration_secs % 60;
                bubble = bubble.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .py_0p5()
                        .child(
                            div()
                                .id(("voice-play-btn", idx))
                                .size(px(36.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .bg(if msg.is_outgoing {
                                    gpui::rgba(0xffffff2c)
                                } else {
                                    theme.accent_signal_blue
                                })
                                .hover(|s| {
                                    s.bg(if msg.is_outgoing {
                                        gpui::rgba(0xffffff44)
                                    } else {
                                        theme.accent_signal_blue_hover
                                    })
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(!is_playing, |el| el.pl(px(2.0)))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if this.playing_voice_message_id.as_deref()
                                        == Some(voice_msg_id.as_str())
                                    {
                                        this.playing_voice_message_id = None;
                                    } else {
                                        this.playing_voice_message_id = Some(voice_msg_id.clone());
                                    }
                                    cx.notify();
                                }))
                                .child(mono_icon(
                                    if is_playing {
                                        "icons/pause.svg"
                                    } else {
                                        "icons/play.svg"
                                    },
                                    px(15.0),
                                    theme.text_on_accent,
                                )),
                        )
                        .child(
                            div().flex().flex_col().gap_1().child(bars).child(
                                div()
                                    .text_size(px(11.0))
                                    .line_height(px(14.0))
                                    .text_color(if msg.is_outgoing {
                                        gpui::rgba(0xffffffd0)
                                    } else {
                                        theme.text_secondary
                                    })
                                    .child(if is_playing {
                                        format!("Playing · {mins}:{secs:02}")
                                    } else {
                                        format!("{mins}:{secs:02}")
                                    }),
                            ),
                        ),
                );
            }
            MessageBody::Poll(poll) => {
                let total_votes: usize = poll.options.iter().map(|o| o.voter_ids.len()).sum();
                let title = if poll.closed {
                    format!("{} (Ended)", poll.question)
                } else {
                    poll.question.clone()
                };
                let mut poll_card = div().flex().flex_col().gap_2().min_w(px(260.0)).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .text_size(px(14.0))
                                .line_height(px(20.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if msg.is_outgoing {
                                    theme.text_on_accent
                                } else {
                                    theme.text_primary
                                })
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(if msg.is_outgoing {
                                    gpui::rgba(0xffffffb8)
                                } else {
                                    theme.text_secondary
                                })
                                .child(if poll.allow_multiple {
                                    "Select one or more"
                                } else {
                                    "Select one"
                                }),
                        ),
                );
                for (option_index, option) in poll.options.iter().enumerate() {
                    let message_id = msg_id.clone();
                    let voted = option
                        .voter_ids
                        .iter()
                        .any(|id| id == &self.controller.self_contact.id);
                    let pct = if total_votes > 0 {
                        (option.voter_ids.len() as f32 / total_votes as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let mut option_row = div()
                        .id(("poll-option", idx * 100 + option_index))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .py_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .size(px(16.0))
                                                .rounded_full()
                                                .border_2()
                                                .border_color(if msg.is_outgoing {
                                                    theme.text_on_accent
                                                } else {
                                                    theme.text_secondary
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .when(voted, |dot| {
                                                    dot.child(
                                                        div().size(px(8.0)).rounded_full().bg(
                                                            if msg.is_outgoing {
                                                                theme.text_on_accent
                                                            } else {
                                                                theme.accent_signal_blue
                                                            },
                                                        ),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .text_color(if msg.is_outgoing {
                                                    theme.text_on_accent
                                                } else {
                                                    theme.text_primary
                                                })
                                                .child(option.text.clone()),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if msg.is_outgoing {
                                            gpui::rgba(0xffffffd8)
                                        } else {
                                            theme.text_secondary
                                        })
                                        .child(format!("{}", option.voter_ids.len())),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(4.0))
                                .rounded_full()
                                .bg(if msg.is_outgoing {
                                    gpui::rgba(0x00000033)
                                } else {
                                    gpui::rgb(0x2A2A32)
                                })
                                .child(div().h_full().w(gpui::relative(pct)).rounded_full().bg(
                                    if msg.is_outgoing {
                                        theme.text_on_accent
                                    } else {
                                        theme.accent_signal_blue
                                    },
                                )),
                        );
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
                            .w_full()
                            .pt_1()
                            .border_t_1()
                            .border_color(gpui::rgba(0xffffff24))
                            .flex()
                            .justify_center()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(gpui::rgba(0xffffffe8))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Err(err) = this.close_chat_poll(&message_id) {
                                    this.controller.status_banner = Some(err.to_string());
                                }
                                cx.notify();
                            }))
                            .child(format!(
                                "View votes ({})  ·  End poll",
                                if total_votes == 1 {
                                    "1 vote".to_string()
                                } else {
                                    format!("{total_votes} votes")
                                }
                            )),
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
                    .gap_0p5()
                    .px_2p5()
                    .py_1p5()
                    .rounded_lg()
                    .bg(if msg.is_outgoing {
                        gpui::rgba(0x00000033)
                    } else {
                        gpui::rgb(0x22222A)
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(if msg.is_outgoing {
                                gpui::rgba(0xffffffcc)
                            } else {
                                theme.accent_signal_blue
                            })
                            .child(preview.domain.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if msg.is_outgoing {
                                theme.text_on_accent
                            } else {
                                theme.text_primary
                            })
                            .child(preview.title.clone()),
                    ),
            );
        }

        let timestamp = DateTime::<Utc>::from_timestamp_millis(msg.timestamp_ms)
            .map(|timestamp| timestamp.with_timezone(&Local).format("%H:%M").to_string())
            .unwrap_or_else(|| "--:--".to_string());
        let receipt_icon_path = match msg.status {
            DeliveryStatus::Read => "icons/check_read.svg",
            DeliveryStatus::Delivered => "icons/check_delivered.svg",
            _ => "icons/check_sent.svg",
        };
        let meta_color = if msg.is_outgoing && !is_sticker {
            gpui::rgba(0xffffffcc)
        } else {
            theme.text_muted
        };
        bubble = bubble.child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap_1()
                .when(is_picture, |r| r.px_3().pb_1p5())
                .when(!is_picture, |r| r.px_0p5())
                .text_size(px(11.0))
                .line_height(px(14.0))
                .text_color(meta_color)
                .when(msg.edited_at_ms.is_some(), |row| row.child("Edited"))
                .child(timestamp)
                .when(msg.is_outgoing, |row| {
                    let is_double =
                        matches!(msg.status, DeliveryStatus::Read | DeliveryStatus::Delivered);
                    let icon_color = if msg.is_outgoing && !is_sticker {
                        gpui::rgb(0xE8F0FE)
                    } else {
                        theme.text_muted
                    };
                    row.child(if is_double {
                        gpui::svg()
                            .path(receipt_icon_path)
                            .w(px(18.0))
                            .h(px(12.0))
                            .text_color(icon_color)
                    } else {
                        mono_icon(receipt_icon_path, px(13.0), icon_color)
                    })
                }),
        );

        let group_name: SharedString = format!("msg-row-{idx}").into();
        let open_rx_id = msg_id.clone();
        let reply_id = msg_id.clone();
        let menu_msg_id = msg_id.clone();

        let hover_actions = div()
            .flex()
            .items_center()
            .gap_1()
            .when(!menu_open && !rx_picker_open, |el| {
                el.invisible()
                    .group_hover(group_name.clone(), |s| s.visible())
            })
            .child(
                div()
                    .id(("add-rx", idx))
                    .size(px(26.0))
                    .rounded_full()
                    .hover(|s| s.bg(gpui::rgb(0x22222C)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.controller.set_active_picker(ActivePicker::Reaction {
                            message_id: open_rx_id.clone(),
                        });
                        this.open_message_menu_id = None;
                        cx.notify();
                    }))
                    .child(mono_icon(
                        "icons/heart_plus.svg",
                        px(17.0),
                        theme.text_secondary,
                    )),
            )
            .child(
                div()
                    .id(("reply", idx))
                    .size(px(26.0))
                    .rounded_full()
                    .hover(|s| s.bg(gpui::rgb(0x22222C)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Err(err) = this.controller.set_reply_target(&reply_id) {
                            this.controller.status_banner = Some(err.to_string());
                        } else {
                            this.controller.active_picker = ActivePicker::None;
                            this.open_message_menu_id = None;
                        }
                        cx.notify();
                    }))
                    .child(mono_icon("icons/reply.svg", px(15.0), theme.text_secondary)),
            )
            .child(
                div()
                    .id(("msg-more", idx))
                    .size(px(26.0))
                    .rounded_full()
                    .hover(|s| s.bg(gpui::rgb(0x22222C)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.open_message_menu_id.as_deref() == Some(menu_msg_id.as_str()) {
                            this.open_message_menu_id = None;
                        } else {
                            this.open_message_menu_id = Some(menu_msg_id.clone());
                        }
                        cx.notify();
                    }))
                    .child(mono_icon("icons/more.svg", px(15.0), theme.text_secondary)),
            );

        let bubble_with_hover = if msg.is_outgoing {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(hover_actions)
                .child(bubble)
        } else {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(bubble)
                .child(hover_actions)
        };

        let mut stack = div().flex().flex_col().child(bubble_with_hover);

        if !msg.reactions.is_empty() {
            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            for r in &msg.reactions {
                *counts.entry(r.emoji.clone()).or_insert(0) += 1;
            }
            let mut reactions_row = div()
                .flex()
                .items_center()
                .gap_1()
                .mt(px(-10.0))
                .mx_2()
                .when(msg.is_outgoing, |r| r.justify_start().pl(px(94.0)))
                .when(!msg.is_outgoing, |r| r.justify_start());
            for (r_idx, (emoji, count)) in counts.into_iter().enumerate() {
                let label = if count > 1 {
                    format!("{emoji} {count}")
                } else {
                    emoji.clone()
                };
                let viewer_id = msg_id.clone();
                reactions_row = reactions_row.child(
                    div()
                        .id(("rx", idx * 100 + r_idx))
                        .h(px(24.0))
                        .min_w(px(30.0))
                        .px_2()
                        .rounded_full()
                        .bg(gpui::rgb(0x1E1E26))
                        .border_2()
                        .border_color(theme.canvas)
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(EMOJI_HOST_FONT)
                        .text_xs()
                        .text_color(theme.text_primary)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.reaction_viewer_message_id = Some(viewer_id.clone());
                            cx.notify();
                        }))
                        .child(label),
                );
            }
            stack = stack.child(reactions_row);
        }

        if menu_open {
            let forward_id = msg_id.clone();
            let pin_id = msg_id.clone();
            let info_id = msg_id.clone();
            let select_id = msg_id.clone();
            let mut menu = div()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .py_1()
                .rounded_xl()
                .bg(gpui::rgb(0x14141A))
                .border_1()
                .border_color(gpui::rgb(0x262630))
                .when(msg.is_outgoing, |m| m.self_end())
                .child(
                    div()
                        .id(("msg-info", idx))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .hover(|s| s.bg(gpui::rgb(0x22222C)))
                        .text_xs()
                        .text_color(theme.text_primary)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.message_detail_id = Some(info_id.clone());
                            this.open_message_menu_id = None;
                            cx.notify();
                        }))
                        .child("Info"),
                )
                .child(
                    div()
                        .id(("msg-select", idx))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .hover(|s| s.bg(gpui::rgb(0x22222C)))
                        .text_xs()
                        .text_color(theme.text_primary)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_mode = true;
                            this.toggle_select_message(&select_id);
                            this.open_message_menu_id = None;
                            cx.notify();
                        }))
                        .child("Select"),
                )
                .child(
                    div()
                        .id(("forward", idx))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .hover(|s| s.bg(gpui::rgb(0x22222C)))
                        .text_xs()
                        .text_color(theme.text_primary)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.forward_message_id = Some(forward_id.clone());
                            this.open_message_menu_id = None;
                            cx.notify();
                        }))
                        .child("Forward"),
                )
                .child(
                    div()
                        .id(("pin-message", idx))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .hover(|s| s.bg(gpui::rgb(0x22222C)))
                        .text_xs()
                        .text_color(theme.text_primary)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Err(err) = this.pin_chat_message(&pin_id) {
                                this.controller.status_banner = Some(err.to_string());
                            }
                            this.open_message_menu_id = None;
                            cx.notify();
                        }))
                        .child("Pin"),
                );
            if msg.is_outgoing {
                let edit_id = msg_id.clone();
                let delete_id = msg_id.clone();
                menu = menu
                    .child(
                        div()
                            .id(("edit", idx))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .hover(|s| s.bg(gpui::rgb(0x22222C)))
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.start_editing_message(&edit_id);
                                this.open_message_menu_id = None;
                                cx.notify();
                            }))
                            .child("Edit"),
                    )
                    .child(
                        div()
                            .id(("delete", idx))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .hover(|s| s.bg(gpui::rgb(0x2A1619)))
                            .text_xs()
                            .text_color(theme.danger)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Err(err) = this.controller.delete_message(&delete_id) {
                                    this.controller.status_banner = Some(err.to_string());
                                } else if this.editing_message_id.as_deref()
                                    == Some(delete_id.as_str())
                                {
                                    this.cancel_edit();
                                }
                                this.open_message_menu_id = None;
                                cx.notify();
                            }))
                            .child("Delete"),
                    );
            }
            stack = stack.child(menu);
        }

        if rx_picker_open {
            let more_rx_id = msg_id.clone();
            let mut quick_bar = div()
                .flex()
                .items_center()
                .gap_0p5()
                .px_2()
                .py_1()
                .rounded_full()
                .bg(gpui::rgb(0x16161E))
                .border_1()
                .border_color(gpui::rgb(0x2A2A36))
                .when(msg.is_outgoing, |el| el.self_end())
                .when(!msg.is_outgoing, |el| el.self_start());
            for (q_idx, emoji) in QUICK_REACTIONS.iter().enumerate() {
                let target_id = msg_id.clone();
                let emoji_str = (*emoji).to_string();
                quick_bar = quick_bar.child(
                    div()
                        .id(("qrx", idx * 100 + q_idx))
                        .size(px(32.0))
                        .rounded_full()
                        .hover(|s| s.bg(gpui::rgb(0x262632)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(EMOJI_HOST_FONT)
                        .text_size(px(20.0))
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.toggle_reaction(&target_id, &emoji_str);
                            cx.notify();
                        }))
                        .child(*emoji),
                );
            }
            quick_bar = quick_bar.child(
                div()
                    .id(("qrx-more", idx))
                    .size(px(30.0))
                    .rounded_full()
                    .bg(gpui::rgb(0x22222C))
                    .hover(|s| s.bg(gpui::rgb(0x2E2E3A)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.reaction_target_message_id = Some(more_rx_id.clone());
                        this.open_picker_tab(PickerTab::Emoji);
                        cx.notify();
                    }))
                    .child(mono_icon("icons/more.svg", px(15.0), theme.text_secondary)),
            );
            stack = stack.child(quick_bar);
        }

        if self.forward_message_id.as_deref() == Some(msg_id.as_str()) {
            let mut picker = div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded_xl()
                .bg(gpui::rgb(0x14141A))
                .border_1()
                .border_color(gpui::rgb(0x262630))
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
                                .bg(gpui::rgb(0x1D1D25))
                                .hover(|s| s.bg(gpui::rgb(0x282834)))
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

        let wrapper = div().w_full().flex().group(group_name);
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
        let is_open = matches!(
            self.controller.active_picker,
            ActivePicker::Emoji | ActivePicker::Sticker
        );
        if !is_open {
            return None;
        }

        let active_tab = if self.controller.active_picker == ActivePicker::Sticker {
            PickerTab::Stickers
        } else {
            self.picker_tab
        };

        let tab_btn = |id: &'static str, label: &'static str, tab: PickerTab| {
            let selected = active_tab == tab;
            div()
                .id(id)
                .flex_1()
                .h(px(32.0))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(if selected {
                    gpui::rgb(0x23232B)
                } else {
                    gpui::rgb(0x111115)
                })
                .border_1()
                .border_color(if selected {
                    gpui::rgb(0xB8BAC6)
                } else {
                    gpui::rgb(0x111115)
                })
                .hover(|s| {
                    s.bg(if selected {
                        gpui::rgb(0x272730)
                    } else {
                        gpui::rgb(0x1A1A22)
                    })
                })
                .text_size(px(13.0))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if selected {
                    theme.text_primary
                } else {
                    gpui::rgb(0xB4B6C0)
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_picker_tab(tab);
                    cx.notify();
                }))
                .child(label)
        };

        let top_tabs = div()
            .w_full()
            .px_3()
            .pt_3()
            .pb_2()
            .flex()
            .items_center()
            .gap_1()
            .child(tab_btn("picker-tab-emoji", "Emoji", PickerTab::Emoji))
            .child(tab_btn(
                "picker-tab-stickers",
                "Stickers",
                PickerTab::Stickers,
            ))
            .child(tab_btn("picker-tab-gifs", "GIFs", PickerTab::Gifs));

        let search_placeholder = match active_tab {
            PickerTab::Emoji => "Search emoji",
            PickerTab::Stickers => "Search stickers",
            PickerTab::Gifs => "Search GIFs",
        };
        let search_focused = self.form_focus == Some(FormField::PickerSearch);
        let search_bar = div()
            .id("picker-search-input")
            .mx_3()
            .mb_2()
            .h(px(36.0))
            .px_3()
            .rounded_full()
            .bg(gpui::rgb(0x191920))
            .border_1()
            .border_color(if search_focused {
                gpui::rgb(0xD8DAE2)
            } else {
                gpui::rgb(0x2A2A34)
            })
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.search_focused = false;
                this.form_focus = Some(FormField::PickerSearch);
                cx.notify();
            }))
            .child(mono_icon(
                "icons/search.svg",
                px(15.0),
                theme.text_secondary,
            ))
            .child(
                div()
                    .flex_1()
                    .text_size(px(13.0))
                    .text_color(if self.picker_search.is_empty() {
                        theme.text_muted
                    } else {
                        theme.text_primary
                    })
                    .child(if self.picker_search.is_empty() {
                        if search_focused {
                            format!("|{search_placeholder}")
                        } else {
                            search_placeholder.to_string()
                        }
                    } else if search_focused {
                        format!("{}|", self.picker_search)
                    } else {
                        self.picker_search.clone()
                    }),
            );

        let mut popover = div()
            .id("unified-media-popover")
            .absolute()
            .left(px(14.0))
            .bottom(px(58.0))
            .w(px(344.0))
            .h(px(420.0))
            .rounded(px(14.0))
            .bg(gpui::rgb(0x111115))
            .border_1()
            .border_color(gpui::rgb(0x262630))
            .shadow_lg()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(top_tabs)
            .child(search_bar);

        match active_tab {
            PickerTab::Emoji => {
                let mut scroll = div()
                    .id("emoji-picker-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_2();

                let query = self.picker_search.trim();
                if query.is_empty() {
                    let recent_list = self.controller.emojis.recent();
                    if !recent_list.is_empty() {
                        let mut recent_grid = div().flex().flex_wrap().gap(px(2.0));
                        for (idx, glyph) in recent_list.iter().take(16).enumerate() {
                            let g = glyph.clone();
                            let display = glyph.clone();
                            recent_grid = recent_grid.child(
                                div()
                                    .id(("recent-emoji", idx))
                                    .w(px(38.0))
                                    .h(px(38.0))
                                    .rounded(px(8.0))
                                    .hover(|s| s.bg(gpui::rgb(0x24242E)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .font_family(EMOJI_HOST_FONT)
                                    .text_size(px(24.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.insert_emoji(&g);
                                        cx.notify();
                                    }))
                                    .child(display),
                            );
                        }
                        scroll = scroll
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(gpui::rgb(0x9A9CA6))
                                    .child("Recently Used"),
                            )
                            .child(recent_grid);
                    }

                    let cat_header = div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .pt_1()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(gpui::rgb(0x9A9CA6))
                                .child(self.controller.emoji_category.label()),
                        )
                        .child(
                            div()
                                .id("toggle-skin-tone-menu")
                                .size(px(22.0))
                                .rounded_full()
                                .border_1()
                                .border_color(if self.skin_tone_menu_open {
                                    theme.accent_signal_blue
                                } else {
                                    gpui::rgb(0x6C6E7A)
                                })
                                .hover(|s| s.bg(gpui::rgb(0x24242E)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.skin_tone_menu_open = !this.skin_tone_menu_open;
                                    cx.notify();
                                }))
                                .child(mono_icon("icons/more.svg", px(12.0), theme.text_secondary)),
                        );
                    scroll = scroll.child(cat_header);

                    if self.skin_tone_menu_open {
                        let mut tones = div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .p_1()
                            .rounded(px(8.0))
                            .bg(gpui::rgb(0x1B1B22));
                        for (idx, tone) in SkinTone::ALL.iter().enumerate() {
                            let active = self.selected_skin_tone == *tone;
                            let tone_val = *tone;
                            tones = tones.child(
                                div()
                                    .id(("tone", idx))
                                    .size(px(30.0))
                                    .rounded(px(6.0))
                                    .bg(if active {
                                        theme.accent_signal_blue
                                    } else {
                                        gpui::rgb(0x1B1B22)
                                    })
                                    .hover(|s| s.bg(gpui::rgb(0x282834)))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .font_family(EMOJI_HOST_FONT)
                                    .text_size(px(16.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.selected_skin_tone = tone_val;
                                        this.skin_tone_menu_open = false;
                                        cx.notify();
                                    }))
                                    .child(tone.swatch()),
                            );
                        }
                        scroll = scroll.child(tones);
                    }

                    let entries = self
                        .controller
                        .emojis
                        .by_category(self.controller.emoji_category);
                    let mut grid = div().flex().flex_wrap().gap(px(2.0));
                    for (idx, entry) in entries.into_iter().enumerate() {
                        let glyph = entry.glyph.to_string();
                        let display = self
                            .controller
                            .emojis
                            .apply_skin_tone(entry.glyph, self.selected_skin_tone);
                        grid = grid.child(
                            div()
                                .id(("emoji", idx))
                                .w(px(38.0))
                                .h(px(38.0))
                                .rounded(px(8.0))
                                .hover(|s| s.bg(gpui::rgb(0x24242E)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .font_family(EMOJI_HOST_FONT)
                                .text_size(px(24.0))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.insert_emoji(&glyph);
                                    cx.notify();
                                }))
                                .child(display),
                        );
                    }
                    scroll = scroll.child(grid);
                } else {
                    let results = self.controller.emojis.search(query);
                    let mut grid = div().flex().flex_wrap().gap(px(2.0));
                    for (idx, entry) in results.into_iter().enumerate() {
                        let glyph = entry.glyph.to_string();
                        let display = self
                            .controller
                            .emojis
                            .apply_skin_tone(entry.glyph, self.selected_skin_tone);
                        grid = grid.child(
                            div()
                                .id(("emoji-search", idx))
                                .w(px(38.0))
                                .h(px(38.0))
                                .rounded(px(8.0))
                                .hover(|s| s.bg(gpui::rgb(0x24242E)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .font_family(EMOJI_HOST_FONT)
                                .text_size(px(24.0))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.insert_emoji(&glyph);
                                    cx.notify();
                                }))
                                .child(display),
                        );
                    }
                    scroll = scroll
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(gpui::rgb(0x9A9CA6))
                                .child("Search Results"),
                        )
                        .child(grid);
                }

                let mut bottom_cats = div()
                    .w_full()
                    .h(px(42.0))
                    .px_2()
                    .border_t_1()
                    .border_color(gpui::rgb(0x22222B))
                    .flex()
                    .items_center()
                    .justify_between();
                for (idx, cat) in EmojiCategory::ALL.iter().enumerate() {
                    let active = self.controller.emoji_category == *cat;
                    let cat_val = *cat;
                    bottom_cats = bottom_cats.child(
                        div()
                            .id(("ecat", idx))
                            .size(px(30.0))
                            .rounded(px(8.0))
                            .bg(if active {
                                gpui::rgb(0x24242E)
                            } else {
                                gpui::rgb(0x111115)
                            })
                            .hover(|s| s.bg(gpui::rgb(0x1E1E26)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.controller.emoji_category = cat_val;
                                this.picker_search.clear();
                                cx.notify();
                            }))
                            .child(mono_icon(
                                Self::emoji_category_icon(cat_val),
                                px(17.0),
                                if active {
                                    theme.text_primary
                                } else {
                                    gpui::rgb(0x8E909C)
                                },
                            )),
                    );
                }

                popover = popover.child(scroll).child(bottom_cats);
            }
            PickerTab::Stickers => {
                let mut scroll = div()
                    .id("sticker-picker-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_2();

                let query = self.picker_search.trim().to_ascii_lowercase();
                if query.is_empty() {
                    if let Some(pack) = self
                        .controller
                        .stickers
                        .get_pack(&self.controller.selected_sticker_pack_id)
                    {
                        let mut grid = div().flex().flex_wrap().gap_1();
                        for (idx, sticker) in pack.stickers.iter().enumerate() {
                            let pid = pack.id.clone();
                            let sid = sticker.id.clone();
                            grid = grid.child(
                                div()
                                    .id(("stk", idx))
                                    .w(px(76.0))
                                    .h(px(78.0))
                                    .rounded(px(10.0))
                                    .hover(|s| s.bg(gpui::rgb(0x22222C)))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap_1()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.send_sticker(&pid, &sid);
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .font_family(EMOJI_HOST_FONT)
                                            .text_size(px(38.0))
                                            .child(sticker.emoji.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(theme.text_muted)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(sticker.label.clone()),
                                    ),
                            );
                        }
                        scroll = scroll
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(gpui::rgb(0x9A9CA6))
                                    .child(pack.title.clone()),
                            )
                            .child(grid);
                    }
                } else {
                    let mut grid = div().flex().flex_wrap().gap_1();
                    let mut idx = 0usize;
                    for pack in self.controller.stickers.packs() {
                        for sticker in &pack.stickers {
                            if sticker.label.to_ascii_lowercase().contains(&query)
                                || pack.title.to_ascii_lowercase().contains(&query)
                            {
                                let pid = pack.id.clone();
                                let sid = sticker.id.clone();
                                grid = grid.child(
                                    div()
                                        .id(("stk-search", idx))
                                        .w(px(76.0))
                                        .h(px(78.0))
                                        .rounded(px(10.0))
                                        .hover(|s| s.bg(gpui::rgb(0x22222C)))
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .gap_1()
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.send_sticker(&pid, &sid);
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .font_family(EMOJI_HOST_FONT)
                                                .text_size(px(38.0))
                                                .child(sticker.emoji.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.0))
                                                .text_color(theme.text_muted)
                                                .child(sticker.label.clone()),
                                        ),
                                );
                                idx += 1;
                            }
                        }
                    }
                    scroll = scroll
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(gpui::rgb(0x9A9CA6))
                                .child("Matching Stickers"),
                        )
                        .child(grid);
                }

                let mut bottom_packs = div()
                    .w_full()
                    .h(px(42.0))
                    .px_2()
                    .border_t_1()
                    .border_color(gpui::rgb(0x22222B))
                    .flex()
                    .items_center()
                    .justify_between();
                let mut pack_icons = div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .size(px(30.0))
                            .rounded(px(8.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(mono_icon("icons/star.svg", px(16.0), gpui::rgb(0x8E909C))),
                    )
                    .child(
                        div()
                            .size(px(30.0))
                            .rounded(px(8.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(mono_icon("icons/clock.svg", px(16.0), gpui::rgb(0x8E909C))),
                    );
                for (idx, pack) in self.controller.stickers.packs().iter().enumerate() {
                    let active = pack.id == self.controller.selected_sticker_pack_id;
                    let pid = pack.id.clone();
                    let icon_glyph = pack
                        .stickers
                        .first()
                        .map(|s| s.emoji.clone())
                        .unwrap_or_else(|| "✨".into());
                    pack_icons = pack_icons.child(
                        div()
                            .id(("spack", idx))
                            .size(px(30.0))
                            .rounded(px(8.0))
                            .bg(if active {
                                gpui::rgb(0x24242E)
                            } else {
                                gpui::rgb(0x111115)
                            })
                            .hover(|s| s.bg(gpui::rgb(0x1E1E26)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .font_family(EMOJI_HOST_FONT)
                            .text_size(px(18.0))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.controller.selected_sticker_pack_id = pid.clone();
                                this.picker_search.clear();
                                cx.notify();
                            }))
                            .child(icon_glyph),
                    );
                }
                bottom_packs = bottom_packs.child(pack_icons).child(
                    div()
                        .id("import-sticker-json")
                        .size(px(28.0))
                        .rounded_full()
                        .border_1()
                        .border_color(gpui::rgb(0x6C6E7A))
                        .hover(|s| s.bg(gpui::rgb(0x24242E)))
                        .flex()
                        .items_center()
                        .justify_center()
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
                        .child(mono_icon("icons/plus.svg", px(14.0), theme.text_secondary)),
                );

                popover = popover.child(scroll).child(bottom_packs);
            }
            PickerTab::Gifs => {
                let cache_dir = std::env::temp_dir().join("signal-rs-gifs");
                let presets = self.filtered_gif_presets();
                let mut grid = div().flex().flex_wrap().gap_2();
                for (idx, preset) in presets.into_iter().enumerate() {
                    let mut card = div()
                        .id(("gif-preset", idx))
                        .relative()
                        .w(px(152.0))
                        .h(px(92.0))
                        .rounded(px(10.0))
                        .bg(gpui::rgb(0x1B1B24))
                        .hover(|s| s.opacity(0.9))
                        .overflow_hidden()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.send_gif_preset(preset);
                            cx.notify();
                        }));
                    if let Some(gif_path) = ensure_cached_gif(&cache_dir, preset) {
                        card = card.child(
                            img(gif_path)
                                .w_full()
                                .h_full()
                                .object_fit(gpui::ObjectFit::Cover)
                                .rounded(px(10.0)),
                        );
                    }
                    card = card.child(
                        div()
                            .absolute()
                            .top(px(6.0))
                            .right(px(6.0))
                            .px_1p5()
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(gpui::rgba(0x000000b8))
                            .text_size(px(9.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child("GIF"),
                    );
                    grid = grid.child(card);
                }

                let scroll = div()
                    .id("gif-picker-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .px_3()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(gpui::rgb(0x9A9CA6))
                            .child("Trending GIFs"),
                    )
                    .child(grid);

                let footer = div()
                    .w_full()
                    .h(px(40.0))
                    .px_3()
                    .border_t_1()
                    .border_color(gpui::rgb(0x22222B))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child("Animated GIF89a"),
                    )
                    .child(
                        div()
                            .id("upload-custom-gif")
                            .px_2()
                            .py_1()
                            .rounded(px(6.0))
                            .bg(gpui::rgb(0x1F1F28))
                            .hover(|s| s.bg(gpui::rgb(0x2A2A36)))
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("GIF", &["gif"])
                                    .pick_file()
                                {
                                    this.attach_picture_from_path(&path);
                                    this.send_composer();
                                    this.controller.active_picker = ActivePicker::None;
                                }
                                cx.notify();
                            }))
                            .child("+ Upload GIF"),
                    );

                popover = popover.child(scroll).child(footer);
            }
        }

        Some(popover)
    }
}

impl Render for SignalGpuiApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.needs_scroll_bottom {
            self.feed_scroll_handle.scroll_to_bottom();
            self.needs_scroll_bottom = false;
        }
        let theme = self.amoled_theme();
        let active_chat = self.controller.active_chat().ok().flatten();
        let active_is_group = active_chat.as_ref().is_some_and(Chat::is_group);
        let messages = self.controller.active_messages().unwrap_or_default();

        let header = div()
            .w_full()
            .h(px(52.0))
            .flex()
            .items_center()
            .justify_between()
            .px_4()
            .bg(theme.canvas)
            .border_b_1()
            .border_color(gpui::rgb(0x161618))
            .child(match active_chat.as_ref() {
                Some(chat) => {
                    let avatar_color = Rgb::from_hex(&chat.avatar_hex)
                        .map(to_gpui_color)
                        .unwrap_or(theme.accent_signal_blue);
                    let typing = self.typing_subtitle();
                    let timer_subtitle = chat.disappearing_timer_secs.map(|secs| match secs {
                        30 => "Disappearing messages: 30s".to_string(),
                        300 => "Disappearing messages: 5m".to_string(),
                        3600 => "Disappearing messages: 1h".to_string(),
                        other => format!("Disappearing messages: {other}s"),
                    });
                    let subtitle = typing.clone().or(timer_subtitle);
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child({
                            let avatar_file = self
                                .controller
                                .chat_avatar_path(&chat.id)
                                .ok()
                                .flatten()
                                .map(std::path::PathBuf::from)
                                .filter(|p| p.is_file());
                            let mut av = div()
                                .size(px(32.0))
                                .rounded_full()
                                .overflow_hidden()
                                .bg(avatar_color)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_on_accent);
                            if let Some(path) = avatar_file {
                                av = av.child(
                                    img(path)
                                        .size_full()
                                        .object_fit(gpui::ObjectFit::Cover)
                                        .rounded_full(),
                                );
                            } else {
                                av = av.child(chat.initials());
                            }
                            av
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .text_size(px(16.0))
                                        .line_height(px(20.0))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(theme.text_primary)
                                        .child(chat.title.clone()),
                                )
                                .when_some(subtitle, |col, sub| {
                                    col.child(
                                        div()
                                            .text_size(px(11.0))
                                            .line_height(px(14.0))
                                            .text_color(if typing.is_some() {
                                                theme.accent_signal_blue
                                            } else {
                                                theme.text_secondary
                                            })
                                            .child(sub),
                                    )
                                }),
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
                    .gap_3()
                    .child(
                        div()
                            .id("header-video-call")
                            .size(px(32.0))
                            .rounded_full()
                            .hover(|s| s.bg(gpui::rgb(0x1B1B22)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let peer = this
                                    .controller
                                    .active_chat()
                                    .ok()
                                    .flatten()
                                    .map(|c| c.title)
                                    .unwrap_or_else(|| "Signal Call".into());
                                this.start_call(peer, true);
                                cx.notify();
                            }))
                            .child(mono_icon("icons/video.svg", px(20.0), theme.text_primary)),
                    )
                    .child(
                        div()
                            .id("header-audio-call")
                            .size(px(32.0))
                            .rounded_full()
                            .hover(|s| s.bg(gpui::rgb(0x1B1B22)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let peer = this
                                    .controller
                                    .active_chat()
                                    .ok()
                                    .flatten()
                                    .map(|c| c.title)
                                    .unwrap_or_else(|| "Signal Call".into());
                                this.start_call(peer, false);
                                cx.notify();
                            }))
                            .child(mono_icon("icons/calls.svg", px(18.0), theme.text_primary)),
                    )
                    .child(
                        div()
                            .id("toggle-in-chat-search")
                            .size(px(32.0))
                            .rounded_full()
                            .when(self.in_chat_search_open, |el| el.bg(gpui::rgb(0x1E1E28)))
                            .hover(|s| s.bg(gpui::rgb(0x1B1B22)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.in_chat_search_open = !this.in_chat_search_open;
                                this.in_chat_search_query.clear();
                                this.search_focused = false;
                                cx.notify();
                            }))
                            .child(mono_icon("icons/search.svg", px(18.0), theme.text_primary)),
                    )
                    .child(
                        div()
                            .id("toggle-chat-info")
                            .size(px(32.0))
                            .rounded_full()
                            .when(self.chat_info_open || self.media_drawer_open, |el| {
                                el.bg(gpui::rgb(0x1E1E28))
                            })
                            .hover(|s| s.bg(gpui::rgb(0x1B1B22)))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.chat_info_open = !this.chat_info_open;
                                if this.chat_info_open {
                                    this.media_drawer_open = false;
                                }
                                cx.notify();
                            }))
                            .child(mono_icon("icons/more.svg", px(20.0), theme.text_primary)),
                    ),
            );

        let filtered_messages: Vec<CoreMessage> = messages
            .into_iter()
            .filter(|message| {
                self.in_chat_search_query.trim().is_empty()
                    || message
                        .body
                        .searchable_text()
                        .to_lowercase()
                        .contains(&self.in_chat_search_query.to_lowercase())
            })
            .collect();

        let mut feed = div()
            .id("message-feed")
            .track_scroll(&self.feed_scroll_handle)
            .flex_1()
            .w_full()
            .flex()
            .flex_col()
            .px_6()
            .pt_4()
            .pb_5()
            .bg(theme.canvas)
            .overflow_y_scroll();

        if let Some(chat) = &active_chat {
            let hero_bg = Rgb::from_hex(&chat.avatar_hex)
                .map(to_gpui_color)
                .unwrap_or(theme.accent_signal_blue);
            let hero_sub = match &chat.kind {
                ChatKind::Group { member_ids } => {
                    format!(
                        "Group · {} members · End-to-end encrypted",
                        member_ids.len()
                    )
                }
                ChatKind::Direct { .. } => "End-to-end encrypted with Signal Protocol".into(),
            };
            feed = feed.child(
                div()
                    .w_full()
                    .py_5()
                    .mb_2()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child({
                        let avatar_file = self
                            .controller
                            .chat_avatar_path(&chat.id)
                            .ok()
                            .flatten()
                            .map(std::path::PathBuf::from)
                            .filter(|p| p.is_file());
                        let mut av = div()
                            .size(px(72.0))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(hero_bg)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(24.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_on_accent);
                        if let Some(path) = avatar_file {
                            av = av.child(
                                img(path)
                                    .size_full()
                                    .object_fit(gpui::ObjectFit::Cover)
                                    .rounded_full(),
                            );
                        } else {
                            av = av.child(chat.initials());
                        }
                        av
                    })
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.text_primary)
                            .child(chat.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .child(hero_sub),
                    ),
            );
        } else {
            feed = feed.child(
                div()
                    .flex_1()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_between()
                    .py_12()
                    .child(div())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_3()
                            .child(mono_icon(
                                "icons/signal_logo.svg",
                                px(72.0),
                                theme.text_primary,
                            ))
                            .child(
                                div()
                                    .text_size(px(20.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(theme.text_primary)
                                    .child("Welcome to Signal"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.text_secondary)
                                    .child("Select a conversation to start messaging"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child("Signal is a 501c3 nonprofit"),
                    ),
            );
        }

        let today = Local::now().date_naive();
        let mut last_date = None;

        for idx in 0..filtered_messages.len() {
            let msg = &filtered_messages[idx];
            let msg_date = DateTime::<Utc>::from_timestamp_millis(msg.timestamp_ms)
                .map(|ts| ts.with_timezone(&Local).date_naive());
            let date_changed = msg_date.is_some() && msg_date != last_date;
            if date_changed {
                last_date = msg_date;
                let date_label = match msg_date {
                    Some(d) if d == today => "Today".to_string(),
                    Some(d) if d.succ_opt() == Some(today) => "Yesterday".to_string(),
                    Some(d) => d.format("%b %e, %Y").to_string(),
                    None => String::new(),
                };
                if !date_label.is_empty() {
                    feed = feed.child(
                        div().w_full().flex().justify_center().pt_2().pb_5().child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_secondary)
                                .child(date_label),
                        ),
                    );
                }
            }

            let is_standalone_kind =
                |m: &CoreMessage| matches!(m.body, MessageBody::Sticker(_) | MessageBody::Poll(_));
            let prev_same_sender = !date_changed
                && idx > 0
                && !is_standalone_kind(msg)
                && !is_standalone_kind(&filtered_messages[idx - 1])
                && filtered_messages[idx - 1].is_outgoing == msg.is_outgoing
                && filtered_messages[idx - 1].sender_id == msg.sender_id
                && (msg.timestamp_ms - filtered_messages[idx - 1].timestamp_ms).abs() <= 120_000
                && filtered_messages[idx - 1].reactions.is_empty();
            let next_same_sender = idx + 1 < filtered_messages.len()
                && !is_standalone_kind(msg)
                && !is_standalone_kind(&filtered_messages[idx + 1])
                && filtered_messages[idx + 1].is_outgoing == msg.is_outgoing
                && filtered_messages[idx + 1].sender_id == msg.sender_id
                && (filtered_messages[idx + 1].timestamp_ms - msg.timestamp_ms).abs() <= 120_000
                && msg.reactions.is_empty();

            let row_margin = if prev_same_sender {
                px(2.0)
            } else if idx == 0 {
                px(0.0)
            } else {
                px(10.0)
            };

            feed = feed.child(div().mt(row_margin).child(self.render_message_bubble(
                idx,
                msg.clone(),
                BubbleContext {
                    is_group: active_is_group,
                    prev_same_sender,
                    next_same_sender,
                },
                theme,
                cx,
            )));
        }

        let mut main_pane = div()
            .relative()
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
            } else {
                bar = bar.child(
                    div()
                        .id("dismiss-status-banner")
                        .px_2()
                        .py_0p5()
                        .rounded_md()
                        .hover(|s| s.bg(theme.surface_3))
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.controller.status_banner = None;
                            cx.notify();
                        }))
                        .child("✕"),
                );
            }
            main_pane = main_pane.child(bar);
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

        if self.attach_menu_open {
            main_pane = main_pane.child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .bg(gpui::rgb(0x111116))
                    .border_t_1()
                    .border_color(gpui::rgb(0x1C1C24))
                    .child(
                        div()
                            .id("btn-attach-pic")
                            .px_3()
                            .py_1p5()
                            .rounded_full()
                            .bg(gpui::rgb(0x1B1B24))
                            .hover(|s| s.bg(gpui::rgb(0x252530)))
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.attach_menu_open = false;
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
                                    .pick_file()
                                {
                                    this.attach_picture_from_path(&path);
                                }
                                cx.notify();
                            }))
                            .child("📷  Photo"),
                    )
                    .child(
                        div()
                            .id("toggle-view-once")
                            .px_3()
                            .py_1p5()
                            .rounded_full()
                            .bg(gpui::rgb(0x1B1B24))
                            .hover(|s| s.bg(gpui::rgb(0x252530)))
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.attach_menu_open = false;
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
                                    .pick_file()
                                {
                                    this.attach_view_once_picture_from_path(&path);
                                }
                                cx.notify();
                            }))
                            .child("1  View-Once Photo"),
                    )
                    .child(
                        div()
                            .id("btn-attach-file")
                            .px_3()
                            .py_1p5()
                            .rounded_full()
                            .bg(gpui::rgb(0x1B1B24))
                            .hover(|s| s.bg(gpui::rgb(0x252530)))
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.attach_menu_open = false;
                                if let Some(path) = rfd::FileDialog::new().pick_file() {
                                    this.send_file_attachment(&path);
                                }
                                cx.notify();
                            }))
                            .child("📎  File"),
                    )
                    .child(
                        div()
                            .id("toggle-poll-creator")
                            .px_3()
                            .py_1p5()
                            .rounded_full()
                            .bg(gpui::rgb(0x1B1B24))
                            .hover(|s| s.bg(gpui::rgb(0x252530)))
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.attach_menu_open = false;
                                this.poll_creator_open = !this.poll_creator_open;
                                this.form_focus = None;
                                cx.notify();
                            }))
                            .child("📊  Poll"),
                    )
                    .child(
                        div()
                            .id("btn-sticker-picker")
                            .px_3()
                            .py_1p5()
                            .rounded_full()
                            .bg(gpui::rgb(0x1B1B24))
                            .hover(|s| s.bg(gpui::rgb(0x252530)))
                            .text_xs()
                            .text_color(theme.text_primary)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_picker_tab(PickerTab::Stickers);
                                cx.notify();
                            }))
                            .child("🏷  Stickers"),
                    ),
            );
        }

        let composer_display: SharedString = if self.controller.composer_text.is_empty() {
            "Message".into()
        } else {
            self.controller.composer_text.clone().into()
        };
        let has_sendable = !self.controller.composer_text.trim().is_empty()
            || self.controller.pending_picture.is_some();
        let composer_focused = !self.search_focused && self.form_focus.is_none();

        let composer = div()
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .px_4()
            .py(px(10.0))
            .bg(theme.canvas)
            .child(
                div()
                    .id("btn-emoji-picker")
                    .size(px(34.0))
                    .rounded_full()
                    .hover(|s| s.bg(gpui::rgb(0x181820)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.toggle_unified_picker();
                        cx.notify();
                    }))
                    .child(mono_icon(
                        "icons/smile.svg",
                        px(20.0),
                        if matches!(
                            self.controller.active_picker,
                            ActivePicker::Emoji | ActivePicker::Sticker
                        ) {
                            theme.accent_signal_blue
                        } else {
                            theme.text_secondary
                        },
                    )),
            )
            .child(
                div()
                    .id("composer-input")
                    .flex_1()
                    .min_h(px(36.0))
                    .px_3p5()
                    .py_1p5()
                    .rounded(px(18.0))
                    .bg(gpui::rgb(0x18181D))
                    .flex()
                    .items_center()
                    .text_size(px(14.0))
                    .line_height(px(20.0))
                    .text_color(if self.controller.composer_text.is_empty() {
                        theme.text_muted
                    } else {
                        theme.text_primary
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.search_focused = false;
                        this.form_focus = None;
                        cx.notify();
                    }))
                    .child({
                        let mut input = div().flex().items_center().flex_wrap();
                        if self.controller.composer_text.is_empty() {
                            if composer_focused {
                                input = input.child(
                                    div()
                                        .w(px(1.5))
                                        .h(px(16.0))
                                        .mr(px(1.0))
                                        .bg(theme.accent_signal_blue),
                                );
                            }
                            input = input.child(composer_display);
                        } else {
                            let c = self
                                .composer_cursor
                                .min(self.controller.composer_text.len());
                            let split = if self.controller.composer_text.is_char_boundary(c) {
                                c
                            } else {
                                self.controller.composer_text.len()
                            };
                            let (before, after) = self.controller.composer_text.split_at(split);
                            if !before.is_empty() {
                                input = input.child(before.to_string());
                            }
                            if composer_focused {
                                input = input.child(
                                    div()
                                        .w(px(1.5))
                                        .h(px(16.0))
                                        .mx(px(0.5))
                                        .bg(theme.accent_signal_blue),
                                );
                            }
                            if !after.is_empty() {
                                input = input.child(after.to_string());
                            }
                        }
                        input
                    }),
            )
            .child(if has_sendable {
                div()
                    .id("btn-send")
                    .size(px(34.0))
                    .rounded_full()
                    .bg(theme.accent_signal_blue)
                    .hover(|s| s.bg(theme.accent_signal_blue_hover))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send_composer();
                        cx.notify();
                    }))
                    .child(mono_icon("icons/send.svg", px(17.0), theme.text_on_accent))
            } else {
                div()
                    .id("btn-voice-note")
                    .size(px(34.0))
                    .rounded_full()
                    .hover(|s| s.bg(gpui::rgb(0x181820)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.recording_voice = !this.recording_voice;
                        cx.notify();
                    }))
                    .child(mono_icon(
                        "icons/mic.svg",
                        px(20.0),
                        if self.recording_voice {
                            theme.danger
                        } else {
                            theme.text_secondary
                        },
                    ))
            })
            .child(
                div()
                    .id("btn-attach-menu")
                    .size(px(34.0))
                    .rounded_full()
                    .bg(if self.attach_menu_open {
                        theme.accent_signal_blue
                    } else {
                        theme.canvas
                    })
                    .hover(|s| {
                        s.bg(if self.attach_menu_open {
                            theme.accent_signal_blue_hover
                        } else {
                            gpui::rgb(0x181820)
                        })
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.attach_menu_open = !this.attach_menu_open;
                        this.controller.active_picker = ActivePicker::None;
                        cx.notify();
                    }))
                    .child(mono_icon(
                        "icons/plus.svg",
                        px(20.0),
                        if self.attach_menu_open {
                            theme.text_on_accent
                        } else {
                            theme.text_secondary
                        },
                    )),
            );

        if self.select_mode {
            let count = self.selected_message_ids.len();
            main_pane = main_pane.child(
                div()
                    .w_full()
                    .px_4()
                    .py_2()
                    .bg(gpui::rgb(0x111118))
                    .border_t_1()
                    .border_color(gpui::rgb(0x22222E))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(format!("{count} selected")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("bulk-delete-selected")
                                    .px_3()
                                    .py_1p5()
                                    .rounded_full()
                                    .bg(theme.danger)
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_on_accent)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.delete_selected_messages();
                                        cx.notify();
                                    }))
                                    .child("Delete Selected"),
                            )
                            .child(
                                div()
                                    .id("cancel-select-mode")
                                    .px_3()
                                    .py_1p5()
                                    .rounded_full()
                                    .bg(theme.surface_3)
                                    .text_xs()
                                    .text_color(theme.text_primary)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.select_mode = false;
                                        this.selected_message_ids.clear();
                                        cx.notify();
                                    }))
                                    .child("Cancel"),
                            ),
                    ),
            );
        }

        if self.recording_voice {
            main_pane = main_pane.child(
                div()
                    .w_full()
                    .px_4()
                    .py_2()
                    .bg(gpui::rgb(0x16121A))
                    .border_t_1()
                    .border_color(gpui::rgb(0x2A2034))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().size(px(10.0)).rounded_full().bg(theme.danger))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(theme.text_primary)
                                    .child("Recording voice note..."),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("cancel-voice-rec")
                                    .px_3()
                                    .py_1p5()
                                    .rounded_full()
                                    .bg(theme.surface_3)
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.recording_voice = false;
                                        cx.notify();
                                    }))
                                    .child("Cancel"),
                            )
                            .child(
                                div()
                                    .id("send-voice-rec")
                                    .px_3()
                                    .py_1p5()
                                    .rounded_full()
                                    .bg(theme.accent_signal_blue)
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_on_accent)
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.recording_voice = false;
                                        this.send_quick_voice_note();
                                        this.needs_scroll_bottom = true;
                                        cx.notify();
                                    }))
                                    .child("Send Voice Note"),
                            ),
                    ),
            );
        }

        let mention_candidates = self.active_mention_candidates();
        if !mention_candidates.is_empty() {
            let mut mbox = div()
                .absolute()
                .left(px(56.0))
                .bottom(px(58.0))
                .w(px(220.0))
                .rounded(px(12.0))
                .bg(gpui::rgb(0x14141C))
                .border_1()
                .border_color(gpui::rgb(0x282834))
                .shadow_lg()
                .p_1()
                .flex()
                .flex_col()
                .gap_0p5();
            for (m_idx, name) in mention_candidates.into_iter().take(6).enumerate() {
                let pick = name.clone();
                mbox = mbox.child(
                    div()
                        .id(("mention-pick", m_idx))
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(8.0))
                        .hover(|s| s.bg(gpui::rgb(0x22222E)))
                        .text_sm()
                        .text_color(theme.text_primary)
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.apply_mention(&pick);
                            cx.notify();
                        }))
                        .child(format!("@{name}")),
                );
            }
            main_pane = main_pane.child(mbox);
        }

        // Floating Scroll-to-Bottom FAB
        main_pane = main_pane.child(
            div()
                .id("scroll-to-bottom-fab")
                .absolute()
                .right(px(18.0))
                .bottom(px(68.0))
                .size(px(36.0))
                .rounded_full()
                .bg(gpui::rgb(0x181820))
                .border_1()
                .border_color(gpui::rgb(0x2A2A36))
                .hover(|s| s.bg(gpui::rgb(0x242430)))
                .shadow_md()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.needs_scroll_bottom = true;
                    cx.notify();
                }))
                .child(mono_icon(
                    "icons/arrow_down.svg",
                    px(16.0),
                    theme.text_primary,
                )),
        );

        if let Some(chat) = active_chat.as_ref()
            && self
                .controller
                .is_message_request(&chat.id)
                .unwrap_or(false)
        {
            let accept_id = chat.id.clone();
            let decline_id = chat.id.clone();
            main_pane = main_pane.child(
                div()
                    .w_full()
                    .px_4()
                    .py_3()
                    .bg(gpui::rgb(0x12121A))
                    .border_t_1()
                    .border_color(gpui::rgb(0x242432))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child("Message Request"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .child("Accept to allow messages and share your profile"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("decline-msg-request")
                                    .px_3()
                                    .py_1p5()
                                    .rounded_full()
                                    .bg(theme.surface_3)
                                    .text_xs()
                                    .text_color(theme.danger)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let _ =
                                            this.controller.decline_message_request(&decline_id);
                                        cx.notify();
                                    }))
                                    .child("Block & Decline"),
                            )
                            .child(
                                div()
                                    .id("accept-msg-request")
                                    .px_3()
                                    .py_1p5()
                                    .rounded_full()
                                    .bg(theme.accent_signal_blue)
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_on_accent)
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let _ = this.controller.accept_message_request(&accept_id);
                                        cx.notify();
                                    }))
                                    .child("Accept"),
                            ),
                    ),
            );
        }

        main_pane = main_pane.child(composer);
        if let Some(picker) = self.render_picker(theme, cx) {
            main_pane = main_pane.child(picker);
        }

        let mut root = div()
            .size_full()
            .flex()
            .font_family(UI_FONT)
            .bg(theme.canvas)
            .text_color(theme.text_primary)
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(self.render_nav_rail(theme, cx))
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

        if let Some(call) = &self.active_call {
            let peer = call.peer_title.clone();
            let is_video = call.is_video;
            let muted = call.muted;
            let camera_on = call.camera_on;
            let screen_sharing = call.screen_sharing;
            root =
                root.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(gpui::rgba(0x000000ee))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap_5()
                        .child(
                            div()
                                .size(px(96.0))
                                .rounded_full()
                                .bg(theme.accent_signal_blue)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(32.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.text_on_accent)
                                .child(
                                    peer.chars()
                                        .next()
                                        .unwrap_or('S')
                                        .to_uppercase()
                                        .to_string(),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(22.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(theme.text_primary)
                                .child(peer),
                        )
                        .child(div().text_sm().text_color(theme.text_secondary).child(
                            if is_video {
                                "End-to-end encrypted Video Call"
                            } else {
                                "End-to-end encrypted Voice Call"
                            },
                        ))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_4()
                                .child(
                                    div()
                                        .id("call-toggle-mute")
                                        .px_4()
                                        .py_2p5()
                                        .rounded_full()
                                        .bg(if muted {
                                            theme.text_primary
                                        } else {
                                            gpui::rgb(0x22222C)
                                        })
                                        .text_sm()
                                        .text_color(if muted {
                                            gpui::rgb(0x000000)
                                        } else {
                                            theme.text_primary
                                        })
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(c) = &mut this.active_call {
                                                c.muted = !c.muted;
                                            }
                                            cx.notify();
                                        }))
                                        .child(if muted { "Unmute" } else { "Mute" }),
                                )
                                .child(
                                    div()
                                        .id("call-toggle-cam")
                                        .px_4()
                                        .py_2p5()
                                        .rounded_full()
                                        .bg(if camera_on {
                                            theme.accent_signal_blue
                                        } else {
                                            gpui::rgb(0x22222C)
                                        })
                                        .text_sm()
                                        .text_color(theme.text_primary)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(c) = &mut this.active_call {
                                                c.camera_on = !c.camera_on;
                                            }
                                            cx.notify();
                                        }))
                                        .child(if camera_on { "Camera On" } else { "Camera Off" }),
                                )
                                .child(
                                    div()
                                        .id("call-toggle-screen")
                                        .px_4()
                                        .py_2p5()
                                        .rounded_full()
                                        .bg(if screen_sharing {
                                            theme.accent_signal_blue
                                        } else {
                                            gpui::rgb(0x22222C)
                                        })
                                        .text_sm()
                                        .text_color(theme.text_primary)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(c) = &mut this.active_call {
                                                c.screen_sharing = !c.screen_sharing;
                                            }
                                            cx.notify();
                                        }))
                                        .child(if screen_sharing {
                                            "Stop Share"
                                        } else {
                                            "Share Screen"
                                        }),
                                )
                                .child(
                                    div()
                                        .id("call-hang-up")
                                        .px_5()
                                        .py_2p5()
                                        .rounded_full()
                                        .bg(theme.danger)
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_on_accent)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.end_active_call();
                                            cx.notify();
                                        }))
                                        .child(mono_icon(
                                            "icons/phone_off.svg",
                                            px(16.0),
                                            theme.text_on_accent,
                                        ))
                                        .child("End Call"),
                                ),
                        ),
                );
        }

        if let Some(rx_msg_id) = self.reaction_viewer_message_id.clone()
            && let Ok(Some(target_msg)) = self.controller.store.get_message(&rx_msg_id)
        {
            let mut list = div().flex().flex_col().gap_2();
            for (r_i, rx) in target_msg.reactions.iter().enumerate() {
                let emoji_rm = rx.emoji.clone();
                let msg_rm = rx_msg_id.clone();
                let is_me = rx.sender_id == "me";
                list =
                    list.child(
                        div()
                            .id(("rx-viewer-row", r_i))
                            .flex()
                            .items_center()
                            .justify_between()
                            .px_3()
                            .py_2()
                            .rounded(px(10.0))
                            .bg(gpui::rgb(0x1B1B24))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .font_family(EMOJI_HOST_FONT)
                                            .text_size(px(22.0))
                                            .child(rx.emoji.clone()),
                                    )
                                    .child(div().text_sm().text_color(theme.text_primary).child(
                                        if is_me { "You" } else { &rx.sender_id }.to_string(),
                                    )),
                            )
                            .when(is_me, |row| {
                                row.child(
                                    div()
                                        .id(("rx-viewer-remove", r_i))
                                        .px_2()
                                        .py_1()
                                        .rounded(px(6.0))
                                        .bg(theme.surface_3)
                                        .text_xs()
                                        .text_color(theme.danger)
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.toggle_reaction(&msg_rm, &emoji_rm);
                                            this.reaction_viewer_message_id = None;
                                            cx.notify();
                                        }))
                                        .child("Remove"),
                                )
                            }),
                    );
            }
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui::rgba(0x000000c8))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(340.0))
                            .rounded(px(16.0))
                            .bg(gpui::rgb(0x121218))
                            .border_1()
                            .border_color(gpui::rgb(0x282834))
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_primary)
                                            .child("Reactions"),
                                    )
                                    .child(
                                        div()
                                            .id("close-rx-viewer")
                                            .px_2()
                                            .py_1()
                                            .rounded(px(6.0))
                                            .hover(|s| s.bg(theme.surface_3))
                                            .text_sm()
                                            .text_color(theme.text_secondary)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.reaction_viewer_message_id = None;
                                                cx.notify();
                                            }))
                                            .child("✕"),
                                    ),
                            )
                            .child(list),
                    ),
            );
        }

        if let Some(detail_id) = self.message_detail_id.clone()
            && let Ok(Some(target_msg)) = self.controller.store.get_message(&detail_id)
        {
            let sent_str = DateTime::from_timestamp_millis(target_msg.timestamp_ms)
                .map(|dt| {
                    dt.with_timezone(&Local)
                        .format("%Y-%m-%d %H:%M:%S")
                        .to_string()
                })
                .unwrap_or_else(|| "Unknown".into());
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui::rgba(0x000000c8))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .w(px(360.0))
                            .rounded(px(16.0))
                            .bg(gpui::rgb(0x121218))
                            .border_1()
                            .border_color(gpui::rgb(0x282834))
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_2p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.text_primary)
                                            .child("Message Details"),
                                    )
                                    .child(
                                        div()
                                            .id("close-msg-detail")
                                            .px_2()
                                            .py_1()
                                            .rounded(px(6.0))
                                            .hover(|s| s.bg(theme.surface_3))
                                            .text_sm()
                                            .text_color(theme.text_secondary)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.message_detail_id = None;
                                                cx.notify();
                                            }))
                                            .child("✕"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .child(format!("From: {}", target_msg.sender_name)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .child(format!("Sent: {sent_str}")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_secondary)
                                    .child(format!("Status: {:?}", target_msg.status)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.accent_signal_blue)
                                    .child("Encryption: Signal Protocol (PQXDH + SQLCipher)"),
                            ),
                    ),
            );
        }

        if let Some(story_id) = self.viewing_story_id.clone()
            && let Some(story) = self.stories.iter().find(|s| s.id == story_id).cloned()
        {
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui::rgba(0x000000f0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .child(
                        div()
                            .w(px(380.0))
                            .h(px(580.0))
                            .rounded(px(20.0))
                            .bg(gpui::rgb(story.bg_hex))
                            .p_5()
                            .flex()
                            .flex_col()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(3.0))
                                            .rounded_full()
                                            .bg(gpui::rgba(0xffffffcc)),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(theme.text_on_accent)
                                                    .child(story.author),
                                            )
                                            .child(
                                                div()
                                                    .id("close-story-viewer")
                                                    .px_2()
                                                    .py_1()
                                                    .rounded_full()
                                                    .bg(gpui::rgba(0x00000055))
                                                    .text_xs()
                                                    .text_color(theme.text_on_accent)
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.viewing_story_id = None;
                                                        cx.notify();
                                                    }))
                                                    .child("✕"),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(20.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_on_accent)
                                    .child(story.text),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(gpui::rgba(0xffffffb0))
                                    .child("Signal Story · End-to-end encrypted"),
                            ),
                    ),
            );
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

    #[test]
    fn unified_picker_switches_between_emoji_stickers_and_gifs_with_search() {
        let mut app = SignalGpuiApp::new_demo(None);
        assert_eq!(app.controller.active_picker, ActivePicker::None);

        app.toggle_unified_picker();
        assert_eq!(app.controller.active_picker, ActivePicker::Emoji);
        assert_eq!(app.picker_tab, PickerTab::Emoji);

        app.open_picker_tab(PickerTab::Stickers);
        assert_eq!(app.controller.active_picker, ActivePicker::Sticker);
        assert_eq!(app.picker_tab, PickerTab::Stickers);

        app.open_picker_tab(PickerTab::Gifs);
        assert_eq!(app.picker_tab, PickerTab::Gifs);
        app.picker_search = "rocket".to_string();
        let filtered = app.filtered_gif_presets();
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].slug, "rocket");

        let before = app.controller.active_messages().unwrap().len();
        app.send_gif_preset(filtered[0]);
        let messages = app.controller.active_messages().unwrap();
        assert_eq!(messages.len(), before + 1);
        assert!(matches!(
            &messages.last().unwrap().body,
            MessageBody::Picture(pic)
                if pic.format == signal_core::ImageFormat::Gif
                    && pic.width == 240
                    && pic.height == 144
        ));
        assert_eq!(app.controller.active_picker, ActivePicker::None);
    }

    #[test]
    fn cursor_and_multiline_composer_editing_works() {
        let mut app = SignalGpuiApp::new_demo(None);
        app.insert_composer_text("hello world");
        assert_eq!(app.controller.composer_text, "hello world");
        assert_eq!(app.composer_cursor, 11);

        for _ in 0..5 {
            app.move_composer_cursor_left();
        }
        app.insert_composer_text("signal ");
        assert_eq!(app.controller.composer_text, "hello signal world");

        app.delete_word_composer();
        assert_eq!(app.controller.composer_text, "hello world");

        app.insert_composer_text("\nline2");
        assert!(app.controller.composer_text.contains('\n'));
    }

    #[test]
    fn calls_stories_sidebar_collapse_and_select_mode_work() {
        let mut app = SignalGpuiApp::new_demo(None);
        app.sidebar_collapsed = true;
        assert!(app.sidebar_collapsed);

        let link = app.create_call_link();
        assert!(link.starts_with("https://signal.call/#"));

        app.start_call("Alice Chen", true);
        assert!(app.active_call.is_some());
        assert_eq!(app.call_history.len(), 1);
        app.end_active_call();
        assert!(app.active_call.is_none());

        assert!(app.publish_story("Hello AMOLED Story!"));
        assert_eq!(app.stories[0].text, "Hello AMOLED Story!");

        app.insert_composer_text("bulk delete me");
        app.send_composer();
        let last_id = app
            .controller
            .active_messages()
            .unwrap()
            .last()
            .unwrap()
            .id
            .clone();
        app.select_mode = true;
        app.toggle_select_message(&last_id);
        assert_eq!(app.delete_selected_messages(), 1);
        assert!(!app.select_mode);
    }
}
