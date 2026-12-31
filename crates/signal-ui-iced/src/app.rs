use std::collections::BTreeMap;

use iced::widget::{
    Column, Row, Space, button, column, container, image, row, scrollable, text, text_input,
};
use iced::{Alignment, Element, Length, Task, Theme};
use signal_core::{
    ActivePicker, AppController, Chat, EmojiCategory, Message as CoreMessage, MessageBody,
    QUICK_REACTIONS, Rgb, generate_sample_png,
};
use tempfile::TempDir;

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
    ClearPendingPicture,
    ToggleEmojiPicker,
    SelectEmojiCategory(EmojiCategory),
    EmojiSearchChanged(String),
    InsertEmoji(String),
    ToggleStickerPicker,
    SelectStickerPack(String),
    SendSticker { pack_id: String, sticker_id: String },
    OpenReactionPicker(String),
    ToggleReaction { message_id: String, emoji: String },
}

pub struct SignalIcedApp {
    pub controller: AppController,
    _media_dir: TempDir,
}

impl SignalIcedApp {
    pub fn boot() -> (Self, Task<UiMessage>) {
        let media_dir = TempDir::new().expect("create temp media dir");
        let controller =
            AppController::with_demo_data(media_dir.path()).expect("init demo signal-core");
        (
            Self {
                controller,
                _media_dir: media_dir,
            },
            Task::none(),
        )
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
                if let Err(err) = self.controller.send_current_composer() {
                    self.controller.status_banner = Some(err.to_string());
                }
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
            UiMessage::ClearPendingPicture => {
                self.controller.clear_pending_picture();
            }
            UiMessage::ToggleEmojiPicker => {
                self.controller.set_active_picker(ActivePicker::Emoji);
            }
            UiMessage::SelectEmojiCategory(category) => {
                self.controller.emoji_category = category;
                self.controller.emoji_query.clear();
            }
            UiMessage::EmojiSearchChanged(query) => {
                self.controller.emoji_query = query;
            }
            UiMessage::InsertEmoji(glyph) => {
                self.controller.append_emoji_to_composer(&glyph);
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

        container(layout)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| surface_container(p.canvas, None, 0.0))
            .into()
    }

    fn view_sidebar(&self) -> Element<'_, UiMessage> {
        let p = self.controller.palette;
        let unread_total = self.controller.total_unread_count().unwrap_or(0);

        let header = row![
            text("signal-rs")
                .size(20)
                .color(to_iced_color(p.text_primary)),
            Space::new().width(Length::Fill),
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
        .align_y(Alignment::Center);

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
                    for hit in &self.controller.search_results {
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
                let chats = self.controller.chats().unwrap_or_default();
                let mut col = Column::new().spacing(6);
                for chat in chats {
                    col = col.push(self.view_chat_row(chat));
                }
                scrollable(col).height(Length::Fill).into()
            };

        container(
            column![header, search, list_content]
                .spacing(12)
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
                row![
                    column![
                        text(chat.title)
                            .size(16)
                            .color(to_iced_color(p.text_primary)),
                        text(format!(
                            "{kind_label} • {}",
                            self.controller.service.backend_name()
                        ))
                        .size(11)
                        .color(to_iced_color(p.text_secondary)),
                    ]
                    .spacing(2),
                    Space::new().width(Length::Fill),
                    text("🔒 E2EE")
                        .size(12)
                        .color(to_iced_color(p.accent_signal_blue)),
                ]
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

        let mut pane = Column::new().push(header).push(feed_scroll);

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

        let body_widget: Element<'_, UiMessage> = match &msg.body {
            MessageBody::Text(body) => text(body.clone())
                .size(14)
                .color(to_iced_color(if msg.is_outgoing {
                    p.text_on_accent
                } else {
                    p.text_primary
                }))
                .into(),
            MessageBody::Picture(pic) => {
                let mut col = Column::new().spacing(6);
                if let Ok(bytes) = self.controller.media.read_bytes(&pic.hash, pic.format) {
                    let handle = image::Handle::from_bytes(bytes);
                    col = col.push(
                        image(handle)
                            .width(Length::Fixed(240.0))
                            .height(Length::Fixed(135.0)),
                    );
                }
                if let Some(caption) = &pic.caption {
                    col = col.push(text(caption.clone()).size(13).color(to_iced_color(
                        if msg.is_outgoing {
                            p.text_on_accent
                        } else {
                            p.text_primary
                        },
                    )));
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
                    .color(to_iced_color(if msg.is_outgoing {
                        p.text_on_accent
                    } else {
                        p.text_secondary
                    })),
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
        };

        let mut bubble_col = Column::new().spacing(4);
        if !msg.is_outgoing {
            bubble_col = bubble_col.push(
                text(msg.sender_name.clone())
                    .size(11)
                    .color(to_iced_color(p.accent_signal_blue)),
            );
        }
        bubble_col = bubble_col.push(body_widget);
        bubble_col = bubble_col.push(text(msg.status.glyph()).size(10).color(to_iced_color(
            if msg.is_outgoing {
                p.text_on_accent
            } else {
                p.text_muted
            },
        )));

        let bubble_bg = if matches!(msg.body, MessageBody::Sticker(_)) {
            p.canvas
        } else if msg.is_outgoing {
            p.bubble_outgoing
        } else {
            p.bubble_incoming
        };
        let bubble_border = if msg.is_outgoing || matches!(msg.body, MessageBody::Sticker(_)) {
            None
        } else {
            Some(p.border_subtle)
        };

        let bubble = container(bubble_col)
            .max_width(440.0)
            .padding([10, 14])
            .style(move |_| surface_container(bubble_bg, bubble_border, 16.0));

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

        let mut stack = Column::new().spacing(4).push(bubble).push(reaction_row);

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

        if msg.is_outgoing {
            row![Space::new().width(Length::Fill), stack].into()
        } else {
            row![stack, Space::new().width(Length::Fill)].into()
        }
    }

    fn view_emoji_picker(&self) -> Element<'_, UiMessage> {
        let p = self.controller.palette;
        let mut tabs = Row::new().spacing(6);
        for cat in EmojiCategory::ALL {
            let active =
                self.controller.emoji_category == *cat && self.controller.emoji_query.is_empty();
            tabs = tabs.push(
                button(text(format!("{} {}", cat.icon(), cat.label())).size(12))
                    .padding([5, 9])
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
                    .on_press(UiMessage::SelectEmojiCategory(*cat)),
            );
        }

        let search = text_input(
            "Filter emojis by shortcode or keyword (e.g. :lock:, rust)...",
            &self.controller.emoji_query,
        )
        .on_input(UiMessage::EmojiSearchChanged)
        .padding(8)
        .size(12)
        .style(amoled_input_style(p));

        let entries = if self.controller.emoji_query.trim().is_empty() {
            self.controller
                .emojis
                .by_category(self.controller.emoji_category)
        } else {
            self.controller.emojis.search(&self.controller.emoji_query)
        };

        let mut grid_row = Row::new().spacing(6);
        for entry in entries.into_iter().take(12) {
            grid_row = grid_row.push(
                button(text(entry.glyph).size(20))
                    .padding([6, 10])
                    .style(pill_button_style(
                        p.surface_1,
                        p.surface_3,
                        p.text_primary,
                        Some(p.border_subtle),
                        8.0,
                    ))
                    .on_press(UiMessage::InsertEmoji(entry.glyph.to_string())),
            );
        }

        container(column![tabs, search, grid_row].spacing(8))
            .width(Length::Fill)
            .padding([10, 16])
            .style(move |_| surface_container(p.surface_2, Some(p.border_subtle), 0.0))
            .into()
    }

    fn view_sticker_picker(&self) -> Element<'_, UiMessage> {
        let p = self.controller.palette;
        let mut pack_tabs = Row::new().spacing(6);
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

        let pic_btn = button(text("📷").size(16))
            .padding([8, 10])
            .style(pill_button_style(
                p.surface_3,
                p.accent_signal_blue,
                p.text_primary,
                None,
                10.0,
            ))
            .on_press(UiMessage::AttachSamplePicture);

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

        let input = text_input("Signal message...", &self.controller.composer_text)
            .on_input(UiMessage::ComposerChanged)
            .on_submit(UiMessage::SendMessage)
            .padding(10)
            .size(14)
            .style(amoled_input_style(p));

        let send_btn = button(text("Send").size(14))
            .padding([9, 16])
            .style(pill_button_style(
                p.accent_signal_blue,
                p.accent_signal_blue_hover,
                p.text_on_accent,
                None,
                10.0,
            ))
            .on_press(UiMessage::SendMessage);

        container(
            row![pic_btn, emoji_btn, sticker_btn, input, send_btn]
                .spacing(8)
                .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([10, 14])
        .style(move |_| surface_container(p.surface_2, Some(p.border_subtle), 0.0))
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::Color;

    #[test]
    fn iced_app_amoled_theme_and_state_transitions() {
        let (mut app, _) = SignalIcedApp::boot();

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
}
