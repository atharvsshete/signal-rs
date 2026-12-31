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
    ActivePicker, AppController, AppPaths, Chat, EmojiCategory, LinkState, Message as CoreMessage,
    MessageBody, NotificationEvent, PictureAttachment, QUICK_REACTIONS, Rgb, SyncStatus,
    generate_sample_png, load_or_create_db_key,
};
use tempfile::TempDir;

use crate::theme::{GpuiAmoledTheme, to_gpui_color};

const DISAPPEARING_TIMER_PRESETS: [Option<u64>; 4] = [None, Some(30), Some(300), Some(3600)];

pub struct SignalGpuiApp {
    pub controller: AppController,
    _media_dir: Option<TempDir>,
    _background_sync_task: Option<Task<()>>,
    focus_handle: Option<FocusHandle>,
    search_focused: bool,
    unread_only: bool,
    sync_panel_open: bool,
    device_link_panel_open: bool,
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
            unread_only: false,
            sync_panel_open: false,
            device_link_panel_open: false,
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
                    unread_only: false,
                    sync_panel_open: false,
                    device_link_panel_open: false,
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

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let command = event.keystroke.modifiers.control || event.keystroke.modifiers.platform;
        if command && key.eq_ignore_ascii_case("v") {
            if let Some(item) = cx.read_from_clipboard()
                && let Some(text) = item.text()
            {
                if self.search_focused {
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

    fn render_sidebar(&self, theme: GpuiAmoledTheme, cx: &mut Context<Self>) -> impl IntoElement {
        let unread_total = self.controller.total_unread_count().unwrap_or(0);
        let chats = self.controller.chats().unwrap_or_default();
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
                    !self.unread_only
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
            for (idx, chat) in filter_chats(chats, self.unread_only)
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
                            .gap_2()
                            .child(
                                div()
                                    .id("toggle-unread-filter")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(if self.unread_only {
                                        theme.accent_signal_blue
                                    } else {
                                        theme.surface_3
                                    })
                                    .text_xs()
                                    .text_color(if self.unread_only {
                                        theme.text_on_accent
                                    } else {
                                        theme.text_secondary
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.unread_only = !this.unread_only;
                                        cx.notify();
                                    }))
                                    .child(if self.unread_only { "Unread" } else { "All" }),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .bg(theme.accent_signal_blue)
                                    .text_xs()
                                    .text_color(theme.text_on_accent)
                                    .child(if unread_total > 0 {
                                        format!("AMOLED • {unread_total}")
                                    } else {
                                        "AMOLED".to_string()
                                    }),
                            ),
                    ),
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
        let chat_id = chat.id.clone();

        let mut title_row = div().flex().items_center().justify_between().child(
            div()
                .text_sm()
                .text_color(theme.text_primary)
                .child(chat.title.clone()),
        );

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
            .child(
                div()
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
                    )),
            )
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
            bubble = bubble.bg(theme.bubble_outgoing);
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
                if img_path.is_file() {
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
                for option in &poll.options {
                    poll_card =
                        poll_card.child(div().text_xs().text_color(theme.text_secondary).child(
                            format!("{} ({} votes)", option.text, option.voter_ids.len()),
                        ));
                }
                bubble = bubble.child(poll_card);
            }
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

        for (idx, msg) in messages.into_iter().enumerate() {
            feed = feed.child(self.render_message_bubble(idx, msg, theme, cx));
        }

        let mut main_pane = div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.canvas)
            .child(header);

        if self.device_link_panel_open {
            main_pane = main_pane.child(self.render_device_link_panel(theme, cx));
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
                            this.attach_picture_from_path(&path);
                        }
                        cx.notify();
                    }))
                    .child("📷"),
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
    if unread_only {
        chats
            .into_iter()
            .filter(|chat| chat.unread_count > 0)
            .collect()
    } else {
        chats
    }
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
}
