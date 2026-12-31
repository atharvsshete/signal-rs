use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use iced::widget::{
    Column, MouseArea, Row, Space, Stack, button, column, container, image, row, scrollable, text,
    text_input,
};
use iced::{Alignment, Background, Color, Element, Font, Length, Subscription, Task, Theme};
use signal_core::emoji::SkinTone;
use signal_core::{
    ActivePicker, AppController, AppPaths, Chat, EmojiCategory, LinkState, Message as CoreMessage,
    MessageBody, NotificationEvent, PictureAttachment, QUICK_REACTIONS, Rgb, SyncStatus,
    generate_sample_png, load_or_create_db_key,
};
use tempfile::TempDir;

/// Cycles through the Signal disappearing-message presets.
const DISAPPEARING_TIMER_PRESETS: [Option<u64>; 4] = [None, Some(30), Some(300), Some(3600)];

use crate::theme::{
    amoled_iced_theme, amoled_input_style, pill_button_style, surface_container, to_iced_color,
};

#[derive(Debug, Clone)]
pub enum UiMessage {
    SelectChat(String),
    SearchChanged(String),
    JumpToSearchHit(String),
    ComposerChanged(String),
    SendMessage,
    AttachSamplePicture,
    PickPictureFile,
    AttachPictureFromPath(PathBuf),
    SyncNow,
    ToggleLinkPanel,
    StartDeviceLinking,
    CompleteLocalLink,
    UnlinkDevice,
    ToggleUnreadFilter,
    ClearPendingPicture,
    ToggleEmojiPicker,
    SelectEmojiCategory(EmojiCategory),
    SelectSkinTone(SkinTone),
    EmojiSearchChanged(String),
    InsertEmoji(String),
    OpenLightbox(PictureAttachment),
    CloseLightbox,
    ToggleStickerPicker,
    SelectStickerPack(String),
    SendSticker { pack_id: String, sticker_id: String },
    OpenReactionPicker(String),
    ToggleReaction { message_id: String, emoji: String },
    CycleDisappearingTimer,
    ToggleReadReceipts,
    ReplyToMessage(String),
    CancelReply,
    StartEditMessage(String),
    CancelEdit,
    DeleteMessage(String),
    PickAttachmentFile,
    AttachFileFromPath(PathBuf),
    SendQuickVoiceNote,
    PickStickerPackJson,
    ImportStickerPackFromPath(PathBuf),
    BackgroundSyncTick,
}

pub struct SignalIcedApp {
    pub controller: AppController,
    _media_dir: Option<TempDir>,
    pub unread_only: bool,
    pub show_link_panel: bool,
    pub selected_skin_tone: SkinTone,
    pub lightbox_picture: Option<PictureAttachment>,
    pub editing_message_id: Option<String>,
}

impl SignalIcedApp {
    pub fn boot() -> (Self, Task<UiMessage>) {
        let paths = AppPaths::default();
        let opened = load_or_create_db_key(paths.data_dir())
            .and_then(|key| AppController::open_encrypted_persistent(paths.data_dir(), &key))
            .or_else(|_| AppController::open_persistent(paths.data_dir()));
        match opened {
            Ok(controller) => (
                Self {
                    controller,
                    _media_dir: None,
                    unread_only: false,
                    show_link_panel: false,
                    selected_skin_tone: SkinTone::Default,
                    lightbox_picture: None,
                    editing_message_id: None,
                },
                Task::none(),
            ),
            Err(err) => {
                let (mut app, task) = Self::boot_demo();
                app.controller.status_banner = Some(format!(
                    "Persistent storage unavailable; using demo data: {err}"
                ));
                (app, task)
            }
        }
    }

    pub fn boot_demo() -> (Self, Task<UiMessage>) {
        let media_dir = TempDir::new().expect("create temp media dir");
        let controller =
            AppController::with_demo_data(media_dir.path()).expect("init demo signal-core");
        (
            Self {
                controller,
                _media_dir: Some(media_dir),
                unread_only: false,
                show_link_panel: false,
                selected_skin_tone: SkinTone::Default,
                lightbox_picture: None,
                editing_message_id: None,
            },
            Task::none(),
        )
    }

    pub fn subscription(&self) -> Subscription<UiMessage> {
        iced::time::every(Duration::from_secs(15)).map(|_| UiMessage::BackgroundSyncTick)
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
        if let Err(err) = self.controller.start_device_linking("signal-rs (Iced)") {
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

    fn toggle_link_panel(&mut self) {
        self.show_link_panel = !self.show_link_panel;
        if self.show_link_panel && matches!(self.controller.link_state, LinkState::Unlinked) {
            self.start_device_linking();
        }
    }

    fn attach_picture_path(&mut self, path: &Path) {
        if let Err(err) = self.controller.attach_picture_file(path, None) {
            self.controller.status_banner = Some(err.to_string());
        }
    }

    fn attach_file_path(&mut self, path: &Path) {
        match self.controller.send_file_attachment(path) {
            Ok(_) => self.controller.status_banner = None,
            Err(err) => self.controller.status_banner = Some(err.to_string()),
        }
    }

    fn send_quick_voice_note(&mut self) {
        match self
            .controller
            .send_voice_note(3, b"OggS\x00signal-rs-quick-voice-note")
        {
            Ok(_) => self.controller.status_banner = None,
            Err(err) => self.controller.status_banner = Some(err.to_string()),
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
                self.controller.selected_sticker_pack_id = pack.id.clone();
                self.controller.status_banner =
                    Some(format!("Imported sticker pack: {}", pack.title));
            }
            Err(err) => self.controller.status_banner = Some(err.to_string()),
        }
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

    pub fn title(&self) -> String {
        match self.controller.active_chat().ok().flatten() {
            Some(chat) => format!("{} — signal-rs (Iced AMOLED)", chat.title),
            None => "signal-rs (Iced AMOLED)".to_string(),
        }
    }

    pub fn theme(&self) -> Theme {
        amoled_iced_theme(&self.controller.palette)
    }

    pub fn update(&mut self, message: UiMessage) -> Task<UiMessage> {
        match message {
            UiMessage::SelectChat(chat_id) => {
                let _ = self.controller.select_chat(&chat_id);
            }
            UiMessage::SearchChanged(query) => {
                let _ = self.controller.set_search_query(query);
            }
            UiMessage::JumpToSearchHit(chat_id) => {
                let _ = self.controller.select_chat(&chat_id);
                let _ = self.controller.set_search_query("");
            }
            UiMessage::ComposerChanged(value) => {
                self.controller.set_composer_text(value);
            }
            UiMessage::SendMessage => {
                self.submit_composer();
            }
            UiMessage::AttachSamplePicture => {
                if let Ok(bytes) = generate_sample_png(320, 180, (44, 107, 237))
                    && let Err(err) =
                        self.controller
                            .attach_picture_bytes(&bytes, "amoled-snapshot.png", None)
                {
                    self.controller.status_banner = Some(err.to_string());
                }
            }
            UiMessage::PickPictureFile => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
                    .pick_file()
                {
                    self.attach_picture_path(&path);
                }
            }
            UiMessage::AttachPictureFromPath(path) => {
                self.attach_picture_path(&path);
            }
            UiMessage::ClearPendingPicture => {
                self.controller.clear_pending_picture();
            }
            UiMessage::ToggleUnreadFilter => {
                self.unread_only = !self.unread_only;
            }
            UiMessage::SyncNow => {
                self.sync_now();
            }
            UiMessage::ToggleLinkPanel => {
                self.toggle_link_panel();
            }
            UiMessage::StartDeviceLinking => {
                self.start_device_linking();
            }
            UiMessage::CompleteLocalLink => {
                self.complete_local_device_link(2);
            }
            UiMessage::UnlinkDevice => {
                self.unlink_device();
            }
            UiMessage::ToggleEmojiPicker => {
                self.controller.set_active_picker(ActivePicker::Emoji);
            }
            UiMessage::SelectEmojiCategory(category) => {
                self.controller.emoji_category = category;
                self.controller.emoji_query.clear();
            }
            UiMessage::SelectSkinTone(tone) => {
                self.selected_skin_tone = tone;
            }
            UiMessage::EmojiSearchChanged(query) => {
                self.controller.emoji_query = query;
            }
            UiMessage::InsertEmoji(glyph) => {
                let toned = self
                    .controller
                    .emojis
                    .apply_skin_tone(&glyph, self.selected_skin_tone);
                self.controller.append_emoji_to_composer(&toned);
                self.controller.emojis.record_recent(&toned);
            }
            UiMessage::OpenLightbox(picture) => {
                self.lightbox_picture = Some(picture);
            }
            UiMessage::CloseLightbox => {
                self.lightbox_picture = None;
            }
            UiMessage::ToggleStickerPicker => {
                self.controller.set_active_picker(ActivePicker::Sticker);
            }
            UiMessage::SelectStickerPack(pack_id) => {
                self.controller.selected_sticker_pack_id = pack_id;
            }
            UiMessage::SendSticker {
                pack_id,
                sticker_id,
            } => {
                if let Err(err) = self.controller.send_sticker(&pack_id, &sticker_id) {
                    self.controller.status_banner = Some(err.to_string());
                }
            }
            UiMessage::OpenReactionPicker(message_id) => {
                self.controller
                    .set_active_picker(ActivePicker::Reaction { message_id });
            }
            UiMessage::ToggleReaction { message_id, emoji } => {
                if let Err(err) = self.controller.toggle_reaction(&message_id, &emoji) {
                    self.controller.status_banner = Some(err.to_string());
                }
            }
            UiMessage::CycleDisappearingTimer => {
                self.cycle_disappearing_timer();
            }
            UiMessage::ToggleReadReceipts => {
                self.toggle_read_receipts();
            }
            UiMessage::ReplyToMessage(message_id) => {
                if let Err(err) = self.controller.set_reply_target(&message_id) {
                    self.controller.status_banner = Some(err.to_string());
                } else {
                    self.controller.active_picker = ActivePicker::None;
                }
            }
            UiMessage::CancelReply => {
                self.controller.clear_reply_target();
            }
            UiMessage::StartEditMessage(message_id) => {
                self.start_editing_message(&message_id);
            }
            UiMessage::CancelEdit => {
                self.cancel_edit();
            }
            UiMessage::DeleteMessage(message_id) => {
                if let Err(err) = self.controller.delete_message(&message_id) {
                    self.controller.status_banner = Some(err.to_string());
                } else if self.editing_message_id.as_deref() == Some(message_id.as_str()) {
                    self.cancel_edit();
                }
            }
            UiMessage::PickAttachmentFile => {
                if let Some(path) = rfd::FileDialog::new().pick_file() {
                    self.attach_file_path(&path);
                }
            }
            UiMessage::AttachFileFromPath(path) => {
                self.attach_file_path(&path);
            }
            UiMessage::SendQuickVoiceNote => {
                self.send_quick_voice_note();
            }
            UiMessage::PickStickerPackJson => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Sticker pack JSON", &["json"])
                    .pick_file()
                {
                    self.import_sticker_pack_path(&path);
                }
            }
            UiMessage::ImportStickerPackFromPath(path) => {
                self.import_sticker_pack_path(&path);
            }
            UiMessage::BackgroundSyncTick => {
                self.run_background_sync_tick();
            }
        }
        Task::none()
    }

    pub fn view(&self) -> Element<'_, UiMessage> {
        let p = self.controller.palette;
        let sidebar = self.view_sidebar();
        let main_pane = self.view_chat_pane();

        let layout = row![sidebar, main_pane]
            .width(Length::Fill)
            .height(Length::Fill);

        let base: Element<'_, UiMessage> = container(layout)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| surface_container(p.canvas, None, 0.0))
            .into();

        if let Some(picture) = &self.lightbox_picture {
            Stack::new()
                .width(Length::Fill)
                .height(Length::Fill)
                .push(base)
                .push(self.view_lightbox(picture))
                .into()
        } else {
            base
        }
    }

    fn view_lightbox(&self, picture: &PictureAttachment) -> Element<'_, UiMessage> {
        let p = self.controller.palette;

        let image_size = {
            let max_w = 560.0_f32;
            let max_h = 360.0_f32;
            let aspect = picture.width.max(1) as f32 / picture.height.max(1) as f32;
            if max_w / aspect <= max_h {
                (max_w, max_w / aspect)
            } else {
                (max_h * aspect, max_h)
            }
        };

        let media: Element<'_, UiMessage> = match self
            .controller
            .media
            .read_bytes(&picture.hash, picture.format)
        {
            Ok(bytes) => {
                let handle = image::Handle::from_bytes(bytes);
                image(handle)
                    .width(Length::Fixed(image_size.0))
                    .height(Length::Fixed(image_size.1))
                    .content_fit(iced::ContentFit::Contain)
                    .into()
            }
            Err(_) => container(
                text("Image unavailable")
                    .size(13)
                    .color(to_iced_color(p.text_muted)),
            )
            .width(Length::Fixed(image_size.0))
            .height(Length::Fixed(image_size.1))
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_| surface_container(p.surface_2, Some(p.border_subtle), 10.0))
            .into(),
        };

        let mut details = Column::new().spacing(6).align_x(Alignment::Center);
        details = details.push(
            text(picture.filename.clone())
                .size(15)
                .color(to_iced_color(p.text_primary)),
        );
        details = details.push(
            text(format!(
                "{} × {} • {} • {:.1} KB",
                picture.width,
                picture.height,
                picture.format.display_name(),
                picture.size_bytes as f64 / 1024.0
            ))
            .size(11)
            .color(to_iced_color(p.text_secondary)),
        );
        if let Some(caption) = picture
            .caption
            .as_ref()
            .filter(|caption| !caption.trim().is_empty())
        {
            details = details.push(
                text(caption.clone())
                    .size(13)
                    .color(to_iced_color(p.text_primary)),
            );
        }

        let close_btn = button(text("Close").size(13))
            .padding([7, 16])
            .style(pill_button_style(
                p.accent_signal_blue,
                p.accent_signal_blue_hover,
                p.text_on_accent,
                None,
                8.0,
            ))
            .on_press(UiMessage::CloseLightbox);

        let card = container(
            column![
                row![
                    text("Image")
                        .size(13)
                        .color(to_iced_color(p.accent_signal_blue)),
                    Space::new().width(Length::Fill),
                    text(picture.format.display_name())
                        .size(11)
                        .color(to_iced_color(p.text_secondary)),
                ]
                .align_y(Alignment::Center),
                container(media)
                    .width(Length::Fill)
                    .align_x(Alignment::Center),
                details,
                row![Space::new().width(Length::Fill), close_btn].align_y(Alignment::Center),
            ]
            .spacing(12),
        )
        .max_width(640.0)
        .padding(18)
        .style(move |_| surface_container(p.surface_1, Some(p.border_subtle), 16.0));

        let overlay = container(card)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .padding(24)
            .style(|_| container::Style {
                background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.82))),
                ..Default::default()
            });

        MouseArea::new(overlay)
            .on_press(UiMessage::CloseLightbox)
            .into()
    }

    fn view_sidebar(&self) -> Element<'_, UiMessage> {
        let p = self.controller.palette;
        let unread_total = self.controller.total_unread_count().unwrap_or(0);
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

        let header = row![
            text("signal-rs")
                .size(20)
                .color(to_iced_color(p.text_primary)),
            Space::new().width(Length::Fill),
            button(text(if self.unread_only { "Unread" } else { "All" }).size(11))
                .padding([3, 8])
                .style(pill_button_style(
                    if self.unread_only {
                        p.accent_signal_blue
                    } else {
                        p.surface_3
                    },
                    p.accent_signal_blue_hover,
                    if self.unread_only {
                        p.text_on_accent
                    } else {
                        p.text_secondary
                    },
                    None,
                    8.0,
                ))
                .on_press(UiMessage::ToggleUnreadFilter),
            container(
                text(if unread_total > 0 {
                    format!("AMOLED • {unread_total}")
                } else {
                    "AMOLED".to_string()
                })
                .size(11)
                .color(to_iced_color(p.text_on_accent))
            )
            .padding([3, 8])
            .style(move |_| surface_container(p.accent_signal_blue, None, 10.0)),
        ]
        .spacing(6)
        .align_y(Alignment::Center);

        let sync_controls = container(
            column![
                row![
                    text(format!("Device: {link_summary}"))
                        .size(11)
                        .color(to_iced_color(p.text_secondary)),
                    Space::new().width(Length::Fill),
                    text(format!("Sync: {sync_summary}"))
                        .size(11)
                        .color(to_iced_color(p.text_secondary)),
                ]
                .align_y(Alignment::Center),
                row![
                    button(text("Sync").size(12))
                        .width(Length::Fill)
                        .padding([5, 8])
                        .style(pill_button_style(
                            p.accent_signal_blue,
                            p.accent_signal_blue_hover,
                            p.text_on_accent,
                            None,
                            8.0,
                        ))
                        .on_press(UiMessage::SyncNow),
                    button(
                        text(if self.show_link_panel {
                            "Close Link"
                        } else {
                            "Link"
                        })
                        .size(12)
                    )
                    .width(Length::Fill)
                    .padding([5, 8])
                    .style(pill_button_style(
                        p.surface_3,
                        p.surface_2,
                        p.text_primary,
                        Some(p.border_subtle),
                        8.0,
                    ))
                    .on_press(UiMessage::ToggleLinkPanel),
                ]
                .spacing(6),
            ]
            .spacing(6),
        )
        .width(Length::Fill)
        .padding(10)
        .style(move |_| surface_container(p.surface_2, Some(p.border_subtle), 10.0));

        let search = text_input("Search messages (FTS5)...", &self.controller.search_query)
            .on_input(UiMessage::SearchChanged)
            .padding(9)
            .size(13)
            .style(amoled_input_style(p));

        let list_content: Element<'_, UiMessage> =
            if !self.controller.search_query.trim().is_empty() {
                let mut col = Column::new().spacing(6);
                if self.controller.search_results.is_empty() {
                    col = col.push(
                        text("No matching messages")
                            .size(13)
                            .color(to_iced_color(p.text_muted)),
                    );
                } else {
                    for hit in self.controller.search_results.iter().filter(|hit| {
                        !self.unread_only
                            || self
                                .controller
                                .chats()
                                .unwrap_or_default()
                                .iter()
                                .any(|chat| chat.id == hit.chat_id && chat.unread_count > 0)
                    }) {
                        let chat_id = hit.chat_id.clone();
                        let card = button(
                            column![
                                text(format!("{} • {}", hit.chat_title, hit.sender_name))
                                    .size(12)
                                    .color(to_iced_color(p.accent_signal_blue)),
                                text(hit.snippet.clone())
                                    .size(13)
                                    .color(to_iced_color(p.text_primary)),
                            ]
                            .spacing(2),
                        )
                        .width(Length::Fill)
                        .padding(10)
                        .style(pill_button_style(
                            p.surface_2,
                            p.surface_3,
                            p.text_primary,
                            Some(p.border_subtle),
                            10.0,
                        ))
                        .on_press(UiMessage::JumpToSearchHit(chat_id));
                        col = col.push(card);
                    }
                }
                scrollable(col).height(Length::Fill).into()
            } else {
                let chats = self
                    .controller
                    .chats()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|chat| !self.unread_only || chat.unread_count > 0)
                    .collect::<Vec<_>>();
                let mut col = Column::new().spacing(6);
                for chat in chats {
                    col = col.push(self.view_chat_row(chat));
                }
                scrollable(col).height(Length::Fill).into()
            };

        container(
            column![header, sync_controls, search, list_content]
                .spacing(10)
                .height(Length::Fill),
        )
        .width(Length::Fixed(300.0))
        .height(Length::Fill)
        .padding(14)
        .style(move |_| surface_container(p.surface_1, Some(p.border_subtle), 0.0))
        .into()
    }

    fn view_chat_row(&self, chat: Chat) -> Element<'_, UiMessage> {
        let p = self.controller.palette;
        let is_active = self.controller.active_chat_id.as_deref() == Some(chat.id.as_str());
        let avatar_rgb = Rgb::from_hex(&chat.avatar_hex).unwrap_or(p.accent_signal_blue);
        let preview = chat
            .last_message_preview
            .clone()
            .unwrap_or_else(|| "No messages yet".to_string());

        let avatar = container(
            text(chat.initials())
                .size(13)
                .color(to_iced_color(p.text_on_accent)),
        )
        .width(Length::Fixed(38.0))
        .height(Length::Fixed(38.0))
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .style(move |_| surface_container(avatar_rgb, None, 19.0));

        let mut top_line = Row::new()
            .push(
                text(chat.title.clone())
                    .size(14)
                    .color(to_iced_color(p.text_primary)),
            )
            .push(Space::new().width(Length::Fill))
            .align_y(Alignment::Center);

        if chat.unread_count > 0 {
            top_line = top_line.push(
                container(
                    text(chat.unread_count.to_string())
                        .size(11)
                        .color(to_iced_color(p.text_on_accent)),
                )
                .padding([2, 7])
                .style(move |_| surface_container(p.accent_signal_blue, None, 10.0)),
            );
        }

        let subtitle = text(if chat.is_group() {
            format!("Group • {preview}")
        } else {
            preview
        })
        .size(12)
        .color(to_iced_color(p.text_secondary));

        let row_body = row![
            avatar,
            column![top_line, subtitle].spacing(3).width(Length::Fill)
        ]
        .spacing(10)
        .align_y(Alignment::Center);

        let bg = if is_active { p.surface_3 } else { p.surface_1 };
        let border = if is_active {
            Some(p.accent_signal_blue)
        } else {
            None
        };

        button(row_body)
            .width(Length::Fill)
            .padding(10)
            .style(pill_button_style(
                bg,
                p.surface_2,
                p.text_primary,
                border,
                12.0,
            ))
            .on_press(UiMessage::SelectChat(chat.id))
            .into()
    }

    fn view_chat_pane(&self) -> Element<'_, UiMessage> {
        let p = self.controller.palette;
        let active_chat = self.controller.active_chat().ok().flatten();

        let header_content: Element<'_, UiMessage> = match active_chat {
            Some(chat) => {
                let kind_label = if chat.is_group() {
                    "Encrypted Group"
                } else {
                    "Encrypted Direct Chat"
                };
                let typing = self.typing_subtitle();
                let subtitle = typing.clone().unwrap_or_else(|| {
                    format!("{kind_label} • {}", self.controller.service.backend_name())
                });
                let subtitle_color = if typing.is_some() {
                    p.accent_signal_blue
                } else {
                    p.text_secondary
                };

                let timer_secs = chat.disappearing_timer_secs;
                let timer_label = match timer_secs {
                    Some(30) => "⏱ 30s".to_string(),
                    Some(300) => "⏱ 5m".to_string(),
                    Some(3600) => "⏱ 1h".to_string(),
                    Some(secs) => format!("⏱ {secs}s"),
                    None => "⏱ Off".to_string(),
                };
                let timer_btn = button(text(timer_label).size(11))
                    .padding([3, 8])
                    .style(pill_button_style(
                        if timer_secs.is_some() {
                            p.surface_3
                        } else {
                            p.surface_2
                        },
                        p.accent_signal_blue,
                        if timer_secs.is_some() {
                            p.accent_signal_blue
                        } else {
                            p.text_secondary
                        },
                        Some(p.border_subtle),
                        10.0,
                    ))
                    .on_press(UiMessage::CycleDisappearingTimer);

                let receipts_enabled = self.controller.read_receipts_enabled;
                let receipts_btn = button(
                    text(if receipts_enabled {
                        "✓✓ On"
                    } else {
                        "✓✓ Off"
                    })
                    .size(11),
                )
                .padding([3, 8])
                .style(pill_button_style(
                    if receipts_enabled {
                        p.surface_3
                    } else {
                        p.surface_2
                    },
                    p.accent_signal_blue,
                    if receipts_enabled {
                        p.accent_signal_blue
                    } else {
                        p.text_secondary
                    },
                    Some(p.border_subtle),
                    10.0,
                ))
                .on_press(UiMessage::ToggleReadReceipts);

                row![
                    column![
                        text(chat.title)
                            .size(16)
                            .color(to_iced_color(p.text_primary)),
                        text(subtitle).size(11).color(to_iced_color(subtitle_color)),
                    ]
                    .spacing(2),
                    Space::new().width(Length::Fill),
                    timer_btn,
                    receipts_btn,
                    text("🔒 E2EE")
                        .size(12)
                        .color(to_iced_color(p.accent_signal_blue)),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .into()
            }
            None => text("Select a conversation")
                .size(15)
                .color(to_iced_color(p.text_secondary))
                .into(),
        };

        let header = container(header_content)
            .width(Length::Fill)
            .padding([12, 18])
            .style(move |_| surface_container(p.surface_1, Some(p.border_subtle), 0.0));

        let messages = self.controller.active_messages().unwrap_or_default();
        let mut feed = Column::new().spacing(12).padding([16, 20]);
        for msg in messages {
            feed = feed.push(self.view_message_bubble(msg));
        }
        let feed_scroll = scrollable(feed).width(Length::Fill).height(Length::Fill);

        let mut pane = Column::new().push(header);
        if self.show_link_panel {
            pane = pane.push(self.view_link_panel());
        }
        pane = pane.push(feed_scroll);

        if let Some(banner) = &self.controller.status_banner {
            let mut banner_row = Row::new()
                .push(
                    text(banner.clone())
                        .size(12)
                        .color(to_iced_color(p.text_primary)),
                )
                .push(Space::new().width(Length::Fill))
                .align_y(Alignment::Center);

            if self.controller.pending_picture.is_some() {
                banner_row = banner_row.push(
                    button(text("Remove").size(11))
                        .padding([4, 8])
                        .style(pill_button_style(
                            p.surface_3,
                            p.danger,
                            p.text_primary,
                            None,
                            6.0,
                        ))
                        .on_press(UiMessage::ClearPendingPicture),
                );
            }

            pane = pane.push(
                container(banner_row)
                    .width(Length::Fill)
                    .padding([8, 16])
                    .style(move |_| surface_container(p.surface_2, Some(p.border_subtle), 0.0)),
            );
        }

        match &self.controller.active_picker {
            ActivePicker::Emoji => {
                pane = pane.push(self.view_emoji_picker());
            }
            ActivePicker::Sticker => {
                pane = pane.push(self.view_sticker_picker());
            }
            ActivePicker::Reaction { .. } | ActivePicker::None => {}
        }

        pane = pane.push(self.view_composer());

        container(pane)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| surface_container(p.canvas, None, 0.0))
            .into()
    }

    fn view_message_bubble(&self, msg: CoreMessage) -> Element<'_, UiMessage> {
        let p = self.controller.palette;
        let msg_id = msg.id.clone();
        let text_fg = if msg.is_outgoing {
            p.text_on_accent
        } else {
            p.text_primary
        };
        let sub_fg = if msg.is_outgoing {
            p.text_on_accent
        } else {
            p.text_secondary
        };

        let body_widget: Element<'_, UiMessage> = if msg.deleted {
            let deleted_text = match &msg.body {
                MessageBody::Text(body) => body.clone(),
                _ => "This message was deleted".to_string(),
            };
            text(deleted_text)
                .size(13)
                .font(Font {
                    style: iced::font::Style::Italic,
                    ..Font::DEFAULT
                })
                .color(to_iced_color(p.text_muted))
                .into()
        } else {
            match &msg.body {
                MessageBody::Text(body) => text(body.clone())
                    .size(14)
                    .color(to_iced_color(text_fg))
                    .into(),
                MessageBody::Picture(pic) => {
                    let mut col = Column::new().spacing(6);
                    if let Ok(bytes) = self.controller.media.read_bytes(&pic.hash, pic.format) {
                        let handle = image::Handle::from_bytes(bytes);
                        col = col.push(
                            button(
                                image(handle)
                                    .width(Length::Fixed(240.0))
                                    .height(Length::Fixed(135.0)),
                            )
                            .padding(0)
                            .style(pill_button_style(
                                p.surface_1,
                                p.surface_3,
                                p.text_primary,
                                Some(p.border_subtle),
                                8.0,
                            ))
                            .on_press(UiMessage::OpenLightbox(pic.clone())),
                        );
                    }
                    if let Some(caption) = &pic.caption {
                        col =
                            col.push(text(caption.clone()).size(13).color(to_iced_color(text_fg)));
                    }
                    col = col.push(
                        text(format!(
                            "{} • {}×{} {}",
                            pic.filename,
                            pic.width,
                            pic.height,
                            pic.format.display_name()
                        ))
                        .size(11)
                        .color(to_iced_color(sub_fg)),
                    );
                    col.into()
                }
                MessageBody::Sticker(sticker) => {
                    let accent = Rgb::from_hex(&sticker.accent_hex).unwrap_or(p.accent_signal_blue);
                    container(
                        column![
                            text(sticker.emoji.clone()).size(42),
                            text(sticker.label.clone())
                                .size(12)
                                .color(to_iced_color(p.text_primary)),
                        ]
                        .align_x(Alignment::Center)
                        .spacing(4),
                    )
                    .padding([12, 18])
                    .style(move |_| surface_container(p.surface_2, Some(accent), 14.0))
                    .into()
                }
                MessageBody::File(file) => {
                    let card_bg = if msg.is_outgoing {
                        p.accent_signal_blue_hover
                    } else {
                        p.surface_2
                    };
                    container(
                        row![
                            text("📎").size(16),
                            column![
                                text(format!(
                                    "{} • {}",
                                    file.filename,
                                    format_file_size(file.size_bytes)
                                ))
                                .size(13)
                                .color(to_iced_color(text_fg)),
                                text(file.mime_type.clone())
                                    .size(10)
                                    .color(to_iced_color(sub_fg)),
                            ]
                            .spacing(2),
                        ]
                        .spacing(8)
                        .align_y(Alignment::Center),
                    )
                    .padding([8, 10])
                    .style(move |_| {
                        surface_container(
                            card_bg,
                            if msg.is_outgoing {
                                None
                            } else {
                                Some(p.border_subtle)
                            },
                            10.0,
                        )
                    })
                    .into()
                }
                MessageBody::VoiceNote(voice) => {
                    let card_bg = if msg.is_outgoing {
                        p.accent_signal_blue_hover
                    } else {
                        p.surface_2
                    };
                    let waveform_color = if msg.is_outgoing {
                        p.text_on_accent
                    } else {
                        p.accent_signal_blue
                    };
                    let waveform = waveform_glyphs(&voice.waveform);
                    container(
                        column![
                            row![
                                text("🎤").size(16),
                                text(format_duration(voice.duration_secs))
                                    .size(13)
                                    .color(to_iced_color(text_fg)),
                            ]
                            .spacing(6)
                            .align_y(Alignment::Center),
                            text(waveform)
                                .size(13)
                                .font(Font::MONOSPACE)
                                .color(to_iced_color(waveform_color)),
                        ]
                        .spacing(4),
                    )
                    .padding([8, 10])
                    .style(move |_| {
                        surface_container(
                            card_bg,
                            if msg.is_outgoing {
                                None
                            } else {
                                Some(p.border_subtle)
                            },
                            10.0,
                        )
                    })
                    .into()
                }
                MessageBody::Poll(poll) => {
                    let title = if poll.closed {
                        format!("📊 {} (closed)", poll.question)
                    } else {
                        format!("📊 {}", poll.question)
                    };
                    let mut col =
                        column![text(title).size(13).color(to_iced_color(text_fg))].spacing(3);
                    for option in &poll.options {
                        col = col.push(
                            text(format!(
                                "{} — {} vote{}",
                                option.text,
                                option.voter_ids.len(),
                                if option.voter_ids.len() == 1 { "" } else { "s" }
                            ))
                            .size(12)
                            .color(to_iced_color(sub_fg)),
                        );
                    }
                    col.into()
                }
            }
        };

        let mut bubble_col = Column::new().spacing(4);
        if !msg.is_outgoing {
            bubble_col = bubble_col.push(
                text(msg.sender_name.clone())
                    .size(11)
                    .color(to_iced_color(p.accent_signal_blue)),
            );
        }
        if let Some(reply) = &msg.reply_to
            && !msg.deleted
        {
            let preview: String = reply.preview_text.chars().take(80).collect();
            let quote = row![
                container(
                    Space::new()
                        .width(Length::Fixed(3.0))
                        .height(Length::Fixed(28.0))
                )
                .style(move |_| surface_container(p.accent_signal_blue, None, 2.0)),
                column![
                    text(reply.sender_name.clone())
                        .size(11)
                        .color(to_iced_color(p.accent_signal_blue)),
                    text(preview).size(12).color(to_iced_color(p.text_primary)),
                ]
                .spacing(1),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            bubble_col = bubble_col.push(
                container(quote)
                    .padding([6, 8])
                    .style(move |_| surface_container(p.surface_2, Some(p.border_subtle), 8.0)),
            );
        }
        bubble_col = bubble_col.push(body_widget);
        let timestamp = DateTime::<Utc>::from_timestamp_millis(msg.timestamp_ms)
            .map(|ts| ts.with_timezone(&Local).format("%H:%M").to_string())
            .unwrap_or_else(|| "--:--".to_string());
        let status_color = to_iced_color(if msg.is_outgoing {
            p.text_on_accent
        } else {
            p.text_muted
        });
        let mut meta_row = row![
            text(msg.status.glyph()).size(10).color(status_color),
            text(timestamp).size(10).color(status_color),
        ]
        .spacing(4)
        .align_y(Alignment::Center);
        if msg.edited_at_ms.is_some() && !msg.deleted {
            meta_row = meta_row.push(text("(edited)").size(10).color(status_color));
        }
        bubble_col = bubble_col.push(meta_row);

        let bubble_bg = if matches!(&msg.body, MessageBody::Sticker(_)) {
            p.canvas
        } else if msg.is_outgoing {
            p.bubble_outgoing
        } else {
            p.bubble_incoming
        };
        let bubble_border = if msg.is_outgoing || matches!(&msg.body, MessageBody::Sticker(_)) {
            None
        } else {
            Some(p.border_subtle)
        };

        let bubble = container(bubble_col)
            .max_width(440.0)
            .padding([10, 14])
            .style(move |_| surface_container(bubble_bg, bubble_border, 16.0));

        let mut stack = Column::new().spacing(4).push(bubble);

        if !msg.deleted {
            // Aggregate reactions by emoji
            let mut counts: BTreeMap<String, usize> = BTreeMap::new();
            for r in &msg.reactions {
                *counts.entry(r.emoji.clone()).or_insert(0) += 1;
            }
            let mut reaction_row = Row::new().spacing(6).align_y(Alignment::Center);
            for (emoji, count) in counts {
                let label = if count > 1 {
                    format!("{emoji} {count}")
                } else {
                    emoji.clone()
                };
                reaction_row = reaction_row.push(
                    button(text(label).size(12))
                        .padding([3, 7])
                        .style(pill_button_style(
                            p.surface_2,
                            p.surface_3,
                            p.text_primary,
                            Some(p.border_subtle),
                            12.0,
                        ))
                        .on_press(UiMessage::ToggleReaction {
                            message_id: msg_id.clone(),
                            emoji,
                        }),
                );
            }
            reaction_row = reaction_row.push(
                button(text("+").size(11))
                    .padding([2, 7])
                    .style(pill_button_style(
                        p.surface_1,
                        p.surface_3,
                        p.text_secondary,
                        Some(p.border_subtle),
                        10.0,
                    ))
                    .on_press(UiMessage::OpenReactionPicker(msg_id.clone())),
            );
            reaction_row = reaction_row.push(
                button(text("↩").size(11))
                    .padding([2, 7])
                    .style(pill_button_style(
                        p.surface_1,
                        p.surface_3,
                        p.text_secondary,
                        Some(p.border_subtle),
                        10.0,
                    ))
                    .on_press(UiMessage::ReplyToMessage(msg_id.clone())),
            );
            if msg.is_outgoing && matches!(&msg.body, MessageBody::Text(_)) {
                reaction_row = reaction_row.push(
                    button(text("✎").size(11))
                        .padding([2, 7])
                        .style(pill_button_style(
                            p.surface_1,
                            p.surface_3,
                            p.text_secondary,
                            Some(p.border_subtle),
                            10.0,
                        ))
                        .on_press(UiMessage::StartEditMessage(msg_id.clone())),
                );
                reaction_row = reaction_row.push(
                    button(text("🗑").size(11))
                        .padding([2, 7])
                        .style(pill_button_style(
                            p.surface_1,
                            p.surface_3,
                            p.danger,
                            Some(p.border_subtle),
                            10.0,
                        ))
                        .on_press(UiMessage::DeleteMessage(msg_id.clone())),
                );
            }
            stack = stack.push(reaction_row);

            if matches!(&self.controller.active_picker, ActivePicker::Reaction { message_id } if message_id == &msg_id)
            {
                let mut quick_bar = Row::new().spacing(6);
                for emoji in QUICK_REACTIONS {
                    quick_bar = quick_bar.push(
                        button(text(*emoji).size(15))
                            .padding([4, 8])
                            .style(pill_button_style(
                                p.surface_2,
                                p.surface_3,
                                p.text_primary,
                                Some(p.border_strong),
                                10.0,
                            ))
                            .on_press(UiMessage::ToggleReaction {
                                message_id: msg_id.clone(),
                                emoji: (*emoji).to_string(),
                            }),
                    );
                }
                stack = stack.push(quick_bar);
            }
        }

        if msg.is_outgoing {
            row![Space::new().width(Length::Fill), stack].into()
        } else {
            row![stack, Space::new().width(Length::Fill)].into()
        }
    }

    fn view_link_panel(&self) -> Element<'_, UiMessage> {
        let p = self.controller.palette;
        let body: Element<'_, UiMessage> = match &self.controller.link_state {
            LinkState::PendingQr {
                provisioning_uri,
                qr_matrix: _,
                qr_ascii,
                device_name,
            } => column![
                text(format!("Link {device_name}"))
                    .size(15)
                    .color(to_iced_color(p.text_primary)),
                text("Scan this QR code from Signal's linked devices settings.")
                    .size(12)
                    .color(to_iced_color(p.text_secondary)),
                scrollable(
                    text(qr_ascii.clone())
                        .size(10)
                        .font(Font::MONOSPACE)
                        .color(to_iced_color(p.text_primary)),
                )
                .width(Length::Fill)
                .height(Length::Fixed(220.0)),
                text(provisioning_uri.clone())
                    .size(10)
                    .font(Font::MONOSPACE)
                    .color(to_iced_color(p.accent_signal_blue)),
                row![
                    button(text("Complete Local Link").size(12))
                        .padding([6, 12])
                        .style(pill_button_style(
                            p.accent_signal_blue,
                            p.accent_signal_blue_hover,
                            p.text_on_accent,
                            None,
                            8.0,
                        ))
                        .on_press(UiMessage::CompleteLocalLink),
                    button(text("Unlink").size(12))
                        .padding([6, 12])
                        .style(pill_button_style(
                            p.surface_3,
                            p.surface_2,
                            p.danger,
                            None,
                            8.0,
                        ))
                        .on_press(UiMessage::UnlinkDevice),
                ]
                .spacing(8),
            ]
            .spacing(8)
            .into(),
            LinkState::Linked {
                device_id,
                device_name,
                linked_at_ms,
            } => {
                let linked_at = DateTime::<Utc>::from_timestamp_millis(*linked_at_ms)
                    .map(|ts| {
                        ts.with_timezone(&Local)
                            .format("%Y-%m-%d %H:%M:%S")
                            .to_string()
                    })
                    .unwrap_or_else(|| linked_at_ms.to_string());
                column![
                    text(format!("Linked device #{device_id}"))
                        .size(15)
                        .color(to_iced_color(p.text_primary)),
                    text(device_name.clone())
                        .size(13)
                        .color(to_iced_color(p.text_secondary)),
                    text(format!("Linked at {linked_at}"))
                        .size(11)
                        .color(to_iced_color(p.text_muted)),
                    row![
                        button(text("Generate New Link QR").size(12))
                            .padding([6, 12])
                            .style(pill_button_style(
                                p.accent_signal_blue,
                                p.accent_signal_blue_hover,
                                p.text_on_accent,
                                None,
                                8.0,
                            ))
                            .on_press(UiMessage::StartDeviceLinking),
                        button(text("Unlink").size(12))
                            .padding([6, 12])
                            .style(pill_button_style(
                                p.surface_3,
                                p.surface_2,
                                p.danger,
                                None,
                                8.0,
                            ))
                            .on_press(UiMessage::UnlinkDevice),
                    ]
                    .spacing(8),
                ]
                .spacing(8)
                .into()
            }
            LinkState::Unlinked => column![
                text("Device not linked")
                    .size(15)
                    .color(to_iced_color(p.text_primary)),
                text("Generate a QR code to link this device.")
                    .size(12)
                    .color(to_iced_color(p.text_secondary)),
                button(text("Generate Link QR").size(12))
                    .padding([6, 12])
                    .style(pill_button_style(
                        p.accent_signal_blue,
                        p.accent_signal_blue_hover,
                        p.text_on_accent,
                        None,
                        8.0,
                    ))
                    .on_press(UiMessage::StartDeviceLinking),
            ]
            .spacing(8)
            .into(),
        };

        container(body)
            .width(Length::Fill)
            .padding([12, 18])
            .style(move |_| surface_container(p.surface_1, Some(p.border_subtle), 0.0))
            .into()
    }

    fn emoji_grid(&self, items: Vec<(String, String)>) -> Element<'_, UiMessage> {
        let p = self.controller.palette;
        let mut grid = Column::new().spacing(6);
        let mut grid_row = Row::new().spacing(6);
        let mut count = 0usize;
        for (display, raw) in items {
            grid_row = grid_row.push(
                button(text(display).size(19))
                    .padding([4, 8])
                    .style(pill_button_style(
                        p.surface_1,
                        p.surface_3,
                        p.text_primary,
                        Some(p.border_subtle),
                        8.0,
                    ))
                    .on_press(UiMessage::InsertEmoji(raw)),
            );
            count += 1;
            if count % 10 == 0 {
                grid = grid.push(grid_row);
                grid_row = Row::new().spacing(6);
            }
        }
        if count % 10 != 0 {
            grid = grid.push(grid_row);
        }

        scrollable(grid)
            .width(Length::Fill)
            .height(Length::Fixed(220.0))
            .into()
    }

    fn view_emoji_picker(&self) -> Element<'_, UiMessage> {
        let p = self.controller.palette;
        let query_empty = self.controller.emoji_query.trim().is_empty();
        let tone = self.selected_skin_tone;

        // Compact Signal-style icon strip of all 9 categories.
        let mut tabs = Row::new().spacing(5).align_y(Alignment::Center);
        for cat in EmojiCategory::ALL {
            let active = self.controller.emoji_category == *cat && query_empty;
            tabs = tabs.push(
                button(text(cat.icon()).size(15))
                    .padding([4, 7])
                    .style(pill_button_style(
                        if active {
                            p.accent_signal_blue
                        } else {
                            p.surface_3
                        },
                        p.accent_signal_blue_hover,
                        p.text_primary,
                        if active {
                            Some(p.accent_signal_blue)
                        } else {
                            None
                        },
                        8.0,
                    ))
                    .on_press(UiMessage::SelectEmojiCategory(*cat)),
            );
        }
        tabs = tabs.push(Space::new().width(Length::Fill));
        if query_empty {
            tabs = tabs.push(
                text(self.controller.emoji_category.label())
                    .size(11)
                    .color(to_iced_color(p.text_secondary)),
            );
        }

        // Skin-tone swatches next to the search field.
        let mut tones = Row::new().spacing(4).align_y(Alignment::Center);
        for tone_option in SkinTone::ALL {
            let active = tone == *tone_option;
            tones = tones.push(
                button(text(tone_option.swatch()).size(13))
                    .padding([4, 6])
                    .style(pill_button_style(
                        if active {
                            p.accent_signal_blue
                        } else {
                            p.surface_3
                        },
                        p.accent_signal_blue_hover,
                        p.text_primary,
                        if active {
                            Some(p.accent_signal_blue)
                        } else {
                            Some(p.border_subtle)
                        },
                        8.0,
                    ))
                    .on_press(UiMessage::SelectSkinTone(*tone_option)),
            );
        }

        let search = text_input(
            "Search shortcode or keyword (e.g. :lock:, rust)...",
            &self.controller.emoji_query,
        )
        .on_input(UiMessage::EmojiSearchChanged)
        .padding(8)
        .size(12)
        .style(amoled_input_style(p));

        let search_row = row![container(search).width(Length::Fill), tones]
            .spacing(8)
            .align_y(Alignment::Center);

        let mut picker = Column::new().spacing(8).push(tabs).push(search_row);

        // Recent row at the top when there is no active search.
        let recent = self.controller.emojis.recent();
        if query_empty && !recent.is_empty() {
            let recent_items = recent
                .iter()
                .map(|glyph| {
                    (
                        self.controller.emojis.apply_skin_tone(glyph, tone),
                        glyph.clone(),
                    )
                })
                .collect::<Vec<_>>();
            let mut recent_rows = Column::new().spacing(6);
            for chunk in recent_items.chunks(10) {
                let mut recent_row = Row::new().spacing(6);
                for (display, raw) in chunk {
                    recent_row = recent_row.push(
                        button(text(display.clone()).size(18))
                            .padding([3, 7])
                            .style(pill_button_style(
                                p.surface_1,
                                p.surface_3,
                                p.text_primary,
                                Some(p.border_subtle),
                                8.0,
                            ))
                            .on_press(UiMessage::InsertEmoji(raw.clone())),
                    );
                }
                recent_rows = recent_rows.push(recent_row);
            }
            picker = picker.push(
                column![
                    text("Recent")
                        .size(11)
                        .color(to_iced_color(p.text_secondary)),
                    recent_rows,
                ]
                .spacing(4),
            );
        }

        let entries = if query_empty {
            self.controller
                .emojis
                .by_category(self.controller.emoji_category)
        } else {
            self.controller.emojis.search(&self.controller.emoji_query)
        };

        let items = entries
            .into_iter()
            .map(|entry| {
                (
                    self.controller.emojis.apply_skin_tone(entry.glyph, tone),
                    entry.glyph.to_string(),
                )
            })
            .collect::<Vec<_>>();

        if items.is_empty() {
            picker = picker.push(
                text("No matching emojis")
                    .size(12)
                    .color(to_iced_color(p.text_muted)),
            );
        } else {
            picker = picker.push(self.emoji_grid(items));
        }

        container(picker)
            .width(Length::Fill)
            .padding([10, 16])
            .style(move |_| surface_container(p.surface_2, Some(p.border_subtle), 0.0))
            .into()
    }

    fn view_sticker_picker(&self) -> Element<'_, UiMessage> {
        let p = self.controller.palette;
        let mut pack_tabs = Row::new().spacing(6).align_y(Alignment::Center);
        for pack in self.controller.stickers.packs() {
            let active = pack.id == self.controller.selected_sticker_pack_id;
            pack_tabs = pack_tabs.push(
                button(text(pack.title.clone()).size(12))
                    .padding([5, 10])
                    .style(pill_button_style(
                        if active {
                            p.accent_signal_blue
                        } else {
                            p.surface_3
                        },
                        p.accent_signal_blue_hover,
                        p.text_primary,
                        None,
                        8.0,
                    ))
                    .on_press(UiMessage::SelectStickerPack(pack.id.clone())),
            );
        }
        pack_tabs = pack_tabs.push(Space::new().width(Length::Fill));
        pack_tabs = pack_tabs.push(
            button(text("+ Import JSON").size(11))
                .padding([5, 10])
                .style(pill_button_style(
                    p.surface_3,
                    p.accent_signal_blue,
                    p.text_primary,
                    Some(p.border_subtle),
                    8.0,
                ))
                .on_press(UiMessage::PickStickerPackJson),
        );

        let mut sticker_row = Row::new().spacing(10);
        if let Some(pack) = self
            .controller
            .stickers
            .get_pack(&self.controller.selected_sticker_pack_id)
        {
            for sticker in &pack.stickers {
                let accent = Rgb::from_hex(&sticker.accent_hex).unwrap_or(p.accent_signal_blue);
                sticker_row = sticker_row.push(
                    button(
                        column![
                            text(sticker.emoji.clone()).size(28),
                            text(sticker.label.clone())
                                .size(11)
                                .color(to_iced_color(p.text_primary)),
                        ]
                        .align_x(Alignment::Center)
                        .spacing(3),
                    )
                    .padding([8, 12])
                    .style(pill_button_style(
                        p.surface_1,
                        p.surface_3,
                        p.text_primary,
                        Some(accent),
                        10.0,
                    ))
                    .on_press(UiMessage::SendSticker {
                        pack_id: pack.id.clone(),
                        sticker_id: sticker.id.clone(),
                    }),
                );
            }
        }

        container(column![pack_tabs, sticker_row].spacing(8))
            .width(Length::Fill)
            .padding([10, 16])
            .style(move |_| surface_container(p.surface_2, Some(p.border_subtle), 0.0))
            .into()
    }

    fn view_composer(&self) -> Element<'_, UiMessage> {
        let p = self.controller.palette;
        let emoji_active = self.controller.active_picker == ActivePicker::Emoji;
        let sticker_active = self.controller.active_picker == ActivePicker::Sticker;
        let editing = self.editing_message_id.is_some();

        let attach_btn = button(text("📎").size(16))
            .padding([8, 10])
            .style(pill_button_style(
                p.surface_3,
                p.accent_signal_blue,
                p.text_primary,
                None,
                10.0,
            ))
            .on_press(UiMessage::PickAttachmentFile);

        let pic_btn = button(text("📷").size(16))
            .padding([8, 10])
            .style(pill_button_style(
                p.surface_3,
                p.accent_signal_blue,
                p.text_primary,
                None,
                10.0,
            ))
            .on_press(UiMessage::PickPictureFile);

        let voice_btn = button(text("🎤").size(16))
            .padding([8, 10])
            .style(pill_button_style(
                p.surface_3,
                p.accent_signal_blue,
                p.text_primary,
                None,
                10.0,
            ))
            .on_press(UiMessage::SendQuickVoiceNote);

        let emoji_btn = button(text("😀").size(16))
            .padding([8, 10])
            .style(pill_button_style(
                if emoji_active {
                    p.accent_signal_blue
                } else {
                    p.surface_3
                },
                p.accent_signal_blue_hover,
                p.text_primary,
                None,
                10.0,
            ))
            .on_press(UiMessage::ToggleEmojiPicker);

        let sticker_btn = button(text("🏷️").size(16))
            .padding([8, 10])
            .style(pill_button_style(
                if sticker_active {
                    p.accent_signal_blue
                } else {
                    p.surface_3
                },
                p.accent_signal_blue_hover,
                p.text_primary,
                None,
                10.0,
            ))
            .on_press(UiMessage::ToggleStickerPicker);

        let input = text_input(
            if editing {
                "Edit message..."
            } else {
                "Signal message..."
            },
            &self.controller.composer_text,
        )
        .on_input(UiMessage::ComposerChanged)
        .on_submit(UiMessage::SendMessage)
        .padding(10)
        .size(14)
        .style(amoled_input_style(p));

        let send_btn = button(text(if editing { "Save" } else { "Send" }).size(14))
            .padding([9, 16])
            .style(pill_button_style(
                p.accent_signal_blue,
                p.accent_signal_blue_hover,
                p.text_on_accent,
                None,
                10.0,
            ))
            .on_press(UiMessage::SendMessage);

        let mut composer = Column::new().spacing(8);

        if let Some(reply) = &self.controller.reply_target {
            let preview: String = reply.preview_text.chars().take(100).collect();
            let strip = row![
                container(
                    Space::new()
                        .width(Length::Fixed(3.0))
                        .height(Length::Fixed(30.0))
                )
                .style(move |_| surface_container(p.accent_signal_blue, None, 2.0)),
                column![
                    text(format!("Replying to {}", reply.sender_name))
                        .size(11)
                        .color(to_iced_color(p.accent_signal_blue)),
                    text(preview)
                        .size(12)
                        .color(to_iced_color(p.text_secondary)),
                ]
                .spacing(1)
                .width(Length::Fill),
                button(text("✕").size(11))
                    .padding([3, 7])
                    .style(pill_button_style(
                        p.surface_3,
                        p.danger,
                        p.text_primary,
                        None,
                        8.0,
                    ))
                    .on_press(UiMessage::CancelReply),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            composer = composer.push(
                container(strip)
                    .width(Length::Fill)
                    .padding([6, 10])
                    .style(move |_| surface_container(p.surface_1, Some(p.border_subtle), 8.0)),
            );
        }

        if editing {
            let banner = row![
                text("✎ Editing message")
                    .size(12)
                    .color(to_iced_color(p.accent_signal_blue)),
                Space::new().width(Length::Fill),
                button(text("Cancel").size(11))
                    .padding([3, 8])
                    .style(pill_button_style(
                        p.surface_3,
                        p.surface_2,
                        p.text_primary,
                        Some(p.border_subtle),
                        8.0,
                    ))
                    .on_press(UiMessage::CancelEdit),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            composer = composer.push(
                container(banner)
                    .width(Length::Fill)
                    .padding([6, 10])
                    .style(move |_| {
                        surface_container(p.surface_2, Some(p.accent_signal_blue), 8.0)
                    }),
            );
        }

        composer = composer.push(
            row![
                attach_btn,
                pic_btn,
                voice_btn,
                emoji_btn,
                sticker_btn,
                input,
                send_btn
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );

        container(composer)
            .width(Length::Fill)
            .padding([10, 14])
            .style(move |_| surface_container(p.surface_2, Some(p.border_subtle), 0.0))
            .into()
    }
}

fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if (bytes as f64) < MB {
        format!("{:.1} KB", bytes as f64 / KB)
    } else {
        format!("{:.1} MB", bytes as f64 / MB)
    }
}

fn format_duration(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn waveform_glyphs(waveform: &[u8]) -> String {
    const GLYPHS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    if waveform.is_empty() {
        return "▂▄▆█▆▄▂▃▅▇▅▃▂▄▆▄▂".to_string();
    }
    waveform
        .iter()
        .take(24)
        .map(|sample| GLYPHS[(usize::from(*sample)) % GLYPHS.len()])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::Color;

    #[test]
    fn iced_app_amoled_theme_and_state_transitions() {
        let (mut app, _) = SignalIcedApp::boot_demo();

        // Verify true black AMOLED background
        assert_eq!(app.theme().palette().background, Color::BLACK);

        // Send a text message with inserted emoji
        let _ = app.update(UiMessage::ComposerChanged("Hello Iced ".into()));
        let _ = app.update(UiMessage::InsertEmoji("🖤".into()));
        let _ = app.update(UiMessage::SendMessage);
        let msgs = app.controller.active_messages().unwrap();
        assert!(matches!(
            msgs.last().unwrap().body,
            MessageBody::Text(ref t) if t == "Hello Iced 🖤"
        ));

        // Attach and send a picture
        let _ = app.update(UiMessage::AttachSamplePicture);
        assert!(app.controller.pending_picture.is_some());
        let _ = app.update(UiMessage::ComposerChanged("OLED shot".into()));
        let _ = app.update(UiMessage::SendMessage);
        let msgs = app.controller.active_messages().unwrap();
        assert!(matches!(msgs.last().unwrap().body, MessageBody::Picture(_)));

        // Send a sticker
        let _ = app.update(UiMessage::ToggleStickerPicker);
        assert_eq!(app.controller.active_picker, ActivePicker::Sticker);
        let _ = app.update(UiMessage::SendSticker {
            pack_id: "signal-midnight-cats".into(),
            sticker_id: "cat-wave".into(),
        });
        assert_eq!(app.controller.active_picker, ActivePicker::None);
        let msgs = app.controller.active_messages().unwrap();
        assert!(matches!(msgs.last().unwrap().body, MessageBody::Sticker(_)));

        // Switch to unread group chat -> unread count clears
        let _ = app.update(UiMessage::SelectChat("chat-rust-devs".into()));
        assert_eq!(
            app.controller.active_chat().unwrap().unwrap().unread_count,
            0
        );
    }

    #[test]
    fn attach_picture_from_path_reads_file_and_preserves_filename() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("picked-picture.png");
        let png = generate_sample_png(12, 8, (44, 107, 237)).unwrap();
        std::fs::write(&path, png).unwrap();

        let _ = app.update(UiMessage::AttachPictureFromPath(path));

        let picture = app.controller.pending_picture.as_ref().unwrap();
        assert_eq!(picture.filename, "picked-picture.png");
        assert_eq!(picture.width, 12);
        assert_eq!(picture.height, 8);
        assert!(app.controller.status_banner.is_some());
    }

    #[test]
    fn attach_picture_from_nonexistent_path_sets_status_banner() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("missing.png");

        let _ = app.update(UiMessage::AttachPictureFromPath(path));

        assert!(app.controller.status_banner.is_some());
        assert!(app.controller.pending_picture.is_none());
    }

    #[test]
    fn unread_filter_toggle_only_shows_unread_chats() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        assert!(!app.unread_only);

        let _ = app.update(UiMessage::ToggleUnreadFilter);
        assert!(app.unread_only);

        let chats = app.controller.chats().unwrap();
        let unread: Vec<_> = chats
            .into_iter()
            .filter(|chat| chat.unread_count > 0)
            .collect();
        assert!(!unread.is_empty());

        let _ = app.update(UiMessage::ToggleUnreadFilter);
        assert!(!app.unread_only);
    }

    #[test]
    fn device_link_and_sync_actions_update_controller_and_status() {
        let (mut app, _) = SignalIcedApp::boot_demo();

        let _ = app.update(UiMessage::ToggleLinkPanel);
        assert!(app.show_link_panel);
        assert!(matches!(
            &app.controller.link_state,
            LinkState::PendingQr {
                device_name,
                qr_matrix,
                provisioning_uri,
                ..
            } if device_name == "signal-rs (Iced)"
                && !qr_matrix.is_empty()
                && provisioning_uri.starts_with("sgnl://linkdevice?")
        ));

        let _ = app.update(UiMessage::StartDeviceLinking);
        assert!(matches!(
            &app.controller.link_state,
            LinkState::PendingQr { device_name, .. } if device_name == "signal-rs (Iced)"
        ));

        let _ = app.update(UiMessage::CompleteLocalLink);
        assert!(matches!(
            app.controller.link_state,
            LinkState::Linked { device_id: 2, .. }
        ));
        assert_eq!(
            app.controller.status_banner.as_deref(),
            Some("Linked device #2")
        );

        let _ = app.update(UiMessage::SyncNow);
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

        let _ = app.update(UiMessage::UnlinkDevice);
        assert_eq!(app.controller.link_state, LinkState::Unlinked);
        assert_eq!(
            app.controller.status_banner.as_deref(),
            Some("Device unlinked")
        );
    }

    #[test]
    fn skin_tone_is_applied_on_insert_and_recorded_as_recent() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        let _ = app.update(UiMessage::ComposerChanged(String::new()));
        let _ = app.update(UiMessage::SelectSkinTone(SkinTone::Medium));
        assert_eq!(app.selected_skin_tone, SkinTone::Medium);

        let _ = app.update(UiMessage::InsertEmoji("👍".into()));

        let expected = app
            .controller
            .emojis
            .apply_skin_tone("👍", SkinTone::Medium);
        assert_ne!(expected, "👍");
        assert_eq!(app.controller.composer_text, expected);
        assert_eq!(app.controller.emojis.recent().first(), Some(&expected));
    }

    #[test]
    fn lightbox_opens_and_closes_for_picture_messages() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        let _ = app.update(UiMessage::AttachSamplePicture);
        let picture = app.controller.pending_picture.clone().unwrap();
        assert!(app.lightbox_picture.is_none());

        let _ = app.update(UiMessage::OpenLightbox(picture.clone()));
        assert_eq!(app.lightbox_picture.as_ref(), Some(&picture));

        let _ = app.update(UiMessage::CloseLightbox);
        assert!(app.lightbox_picture.is_none());
    }

    #[test]
    fn all_nine_emoji_categories_are_accessible_through_controller() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        assert_eq!(EmojiCategory::ALL.len(), 9);

        let mut total = 0;
        for category in EmojiCategory::ALL {
            let _ = app.update(UiMessage::SelectEmojiCategory(*category));
            assert_eq!(app.controller.emoji_category, *category);
            assert!(app.controller.emoji_query.is_empty());
            let entries = app.controller.emojis.by_category(*category);
            assert!(
                !entries.is_empty(),
                "category {:?} should have emojis",
                category
            );
            total += entries.len();
        }

        assert_eq!(total, app.controller.emojis.all().len());
        assert!(total >= 1900, "expected full emoji catalog, got {total}");
    }

    #[test]
    fn reply_quote_flow_sets_and_clears_target_and_attaches_quote() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        let target = app.controller.active_messages().unwrap()[0].clone();

        let _ = app.update(UiMessage::ReplyToMessage(target.id.clone()));
        let reply = app.controller.reply_target.clone().unwrap();
        assert_eq!(reply.message_id, target.id);
        assert_eq!(reply.sender_name, target.sender_name);
        assert_eq!(reply.preview_text, target.body.preview_text());

        let _ = app.update(UiMessage::ComposerChanged("Quoted reply".into()));
        let _ = app.update(UiMessage::SendMessage);
        let msgs = app.controller.active_messages().unwrap();
        let sent = msgs.last().unwrap();
        assert_eq!(sent.reply_to.as_ref().unwrap().message_id, target.id);
        assert!(app.controller.reply_target.is_none());

        let _ = app.update(UiMessage::ReplyToMessage(target.id.clone()));
        assert!(app.controller.reply_target.is_some());
        let _ = app.update(UiMessage::CancelReply);
        assert!(app.controller.reply_target.is_none());
    }

    #[test]
    fn edit_and_delete_outgoing_message_through_ui_messages() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        let _ = app.update(UiMessage::ComposerChanged("Original text".into()));
        let _ = app.update(UiMessage::SendMessage);
        let sent = app
            .controller
            .active_messages()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert!(sent.is_outgoing);
        assert!(matches!(&sent.body, MessageBody::Text(t) if t == "Original text"));

        let _ = app.update(UiMessage::StartEditMessage(sent.id.clone()));
        assert_eq!(app.editing_message_id.as_deref(), Some(sent.id.as_str()));
        assert_eq!(app.controller.composer_text, "Original text");

        let _ = app.update(UiMessage::ComposerChanged("Edited text".into()));
        let _ = app.update(UiMessage::SendMessage);
        assert!(app.editing_message_id.is_none());
        assert!(app.controller.composer_text.is_empty());
        let edited = app.controller.store.get_message(&sent.id).unwrap().unwrap();
        assert!(edited.edited_at_ms.is_some());
        assert!(matches!(&edited.body, MessageBody::Text(t) if t == "Edited text"));

        let _ = app.update(UiMessage::StartEditMessage(sent.id.clone()));
        assert!(app.editing_message_id.is_some());
        let _ = app.update(UiMessage::CancelEdit);
        assert!(app.editing_message_id.is_none());
        assert!(app.controller.composer_text.is_empty());

        let _ = app.update(UiMessage::DeleteMessage(sent.id.clone()));
        let deleted = app.controller.store.get_message(&sent.id).unwrap().unwrap();
        assert!(deleted.deleted);
        let _ = app.update(UiMessage::StartEditMessage(sent.id.clone()));
        assert!(app.editing_message_id.is_none());
    }

    #[test]
    fn disappearing_timer_header_pill_cycles_through_presets() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        let chat_id = app.controller.active_chat_id.clone().unwrap();
        assert_eq!(
            app.controller
                .active_chat()
                .unwrap()
                .unwrap()
                .disappearing_timer_secs,
            None
        );
        for expected in [Some(30u64), Some(300), Some(3600), None] {
            let _ = app.update(UiMessage::CycleDisappearingTimer);
            assert_eq!(
                app.controller
                    .active_chat()
                    .unwrap()
                    .unwrap()
                    .disappearing_timer_secs,
                expected
            );
        }

        let _ = app.update(UiMessage::CycleDisappearingTimer);
        let _ = app.update(UiMessage::ComposerChanged("burn after reading".into()));
        let _ = app.update(UiMessage::SendMessage);
        let sent = app
            .controller
            .active_messages()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert!(sent.expires_at_ms.is_some());
        let _ = app.controller.set_disappearing_timer(&chat_id, 0);
    }

    #[test]
    fn read_receipts_header_toggle_flips_controller_flag() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        assert!(app.controller.read_receipts_enabled);

        let _ = app.update(UiMessage::ToggleReadReceipts);
        assert!(!app.controller.read_receipts_enabled);
        let _ = app.update(UiMessage::ToggleReadReceipts);
        assert!(app.controller.read_receipts_enabled);
    }

    #[test]
    fn quick_voice_note_button_sends_voice_note() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        let _ = app.update(UiMessage::SendQuickVoiceNote);
        let msgs = app.controller.active_messages().unwrap();
        let sent = msgs.last().unwrap();
        assert!(sent.is_outgoing);
        match &sent.body {
            MessageBody::VoiceNote(voice) => {
                assert_eq!(voice.duration_secs, 3);
                assert!(voice.size_bytes > 0);
            }
            other => panic!("expected voice note, got {other:?}"),
        }
    }

    #[test]
    fn background_sync_tick_updates_sync_status_without_panicking() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        let _ = app.update(UiMessage::BackgroundSyncTick);
        assert!(matches!(
            app.controller.sync_status,
            SyncStatus::Synced { .. }
        ));
    }

    #[test]
    fn typing_indicator_subtitle_reflects_active_typers() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        let chat_id = app.controller.active_chat_id.clone().unwrap();
        app.controller
            .typing_peers
            .insert(chat_id.clone(), vec!["Alice Chen".into()]);
        assert_eq!(
            app.typing_subtitle().as_deref(),
            Some("Alice Chen is typing...")
        );
        app.controller
            .typing_peers
            .insert(chat_id, vec!["Alice Chen".into(), "Bob".into()]);
        assert_eq!(
            app.typing_subtitle().as_deref(),
            Some("Alice Chen, Bob are typing...")
        );
    }

    #[test]
    fn attach_file_and_import_sticker_pack_from_disk() {
        let (mut app, _) = SignalIcedApp::boot_demo();
        let dir = tempfile::tempdir().unwrap();

        let file_path = dir.path().join("notes.txt");
        std::fs::write(&file_path, b"hello attachment").unwrap();
        let _ = app.update(UiMessage::AttachFileFromPath(file_path));
        let msgs = app.controller.active_messages().unwrap();
        match &msgs.last().unwrap().body {
            MessageBody::File(file) => {
                assert_eq!(file.filename, "notes.txt");
                assert_eq!(file.size_bytes, 16);
            }
            other => panic!("expected file attachment, got {other:?}"),
        }

        let json_path = dir.path().join("pack.json");
        let json = r##"{"id":"custom-owls","title":"Custom Owls","author":"tester","is_builtin":false,"stickers":[{"id":"owl-hoot","pack_id":"custom-owls","emoji":"🦉","label":"Hoot","accent_hex":"#2C6BED","image_hash":null}]}"##;
        std::fs::write(&json_path, json).unwrap();
        let _ = app.update(UiMessage::ImportStickerPackFromPath(json_path));
        assert_eq!(app.controller.selected_sticker_pack_id, "custom-owls");
        assert!(app.controller.stickers.get_pack("custom-owls").is_some());
    }
}
