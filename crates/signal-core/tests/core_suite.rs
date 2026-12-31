use std::io::Cursor;

use image::{ImageFormat as RawImageFormat, Rgb as ImgRgb, RgbImage};
use signal_core::{
    ActivePicker, AmoledPalette, AppController, Chat, ChatKind, CoreError, DeliveryStatus,
    EmojiCatalog, EmojiCategory, ImageFormat, IncomingEvent, LocalSignalService, MediaLimits,
    MediaStore, Message, MessageBody, PresageConfig, PresageServiceHook, Rgb, SignalService,
    Sticker, StickerPack, generate_sample_png, validate_image_bytes,
};
use tempfile::TempDir;

fn encode_test_image(width: u32, height: u32, fmt: RawImageFormat) -> Vec<u8> {
    let mut img = RgbImage::new(width, height);
    for y in 0..height {
        for x in 0..width {
            img.put_pixel(x, y, ImgRgb([(x % 255) as u8, (y % 255) as u8, 200]));
        }
    }
    let mut cursor = Cursor::new(Vec::new());
    img.write_to(&mut cursor, fmt).expect("encode image");
    cursor.into_inner()
}

// ============================================================================
// 1. Basic Chat: 1:1 & Group, Send/Receive, Unread Counts, Ordering, FTS5
// ============================================================================

#[test]
fn chat_1on1_and_group_send_receive_unread_and_ordering() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    let direct = Chat {
        id: "dm-alice".into(),
        title: "Alice".into(),
        kind: ChatKind::Direct {
            peer_id: "alice".into(),
        },
        unread_count: 0,
        last_message_preview: None,
        last_message_at: None,
        avatar_hex: "#2C6BED".into(),
        pinned: false,
        muted: false,
    };
    let group = Chat {
        id: "grp-rust".into(),
        title: "Rust Core".into(),
        kind: ChatKind::Group {
            member_ids: vec!["self".into(), "alice".into(), "bob".into()],
        },
        unread_count: 0,
        last_message_preview: None,
        last_message_at: None,
        avatar_hex: "#EA580C".into(),
        pinned: false,
        muted: false,
    };

    ctrl.create_chat(direct).unwrap();
    ctrl.create_chat(group).unwrap();
    assert_eq!(ctrl.active_chat_id.as_deref(), Some("dm-alice"));
    assert!(ctrl.store.get_chat("grp-rust").unwrap().unwrap().is_group());

    // Send 2 outgoing messages in active 1:1 chat
    ctrl.set_composer_text("First message");
    let m1 = ctrl.send_current_composer().unwrap().unwrap();
    ctrl.set_composer_text("Second message");
    let m2 = ctrl.send_current_composer().unwrap().unwrap();
    assert!(m1.timestamp_ms < m2.timestamp_ms);
    assert!(m1.is_outgoing);
    assert_eq!(ctrl.composer_text, "");

    // Receive incoming messages into inactive group chat -> increments unread count
    for (i, body) in ["Group hello", "AMOLED rocks"].iter().enumerate() {
        let incoming = Message {
            id: format!("grp-in-{i}"),
            chat_id: "grp-rust".into(),
            sender_id: "bob".into(),
            sender_name: "Bob".into(),
            timestamp_ms: 1_700_000_000_000 + i as i64 * 1000,
            body: MessageBody::Text((*body).into()),
            reactions: Vec::new(),
            status: DeliveryStatus::Delivered,
            is_outgoing: false,
        };
        ctrl.receive_incoming_event(IncomingEvent::MessageReceived(incoming))
            .unwrap();
    }

    let grp = ctrl.store.get_chat("grp-rust").unwrap().unwrap();
    assert_eq!(grp.unread_count, 2);
    assert_eq!(ctrl.total_unread_count().unwrap(), 2);

    // Selecting the group chat clears its unread count
    ctrl.select_chat("grp-rust").unwrap();
    assert_eq!(
        ctrl.store
            .get_chat("grp-rust")
            .unwrap()
            .unwrap()
            .unread_count,
        0
    );
    assert_eq!(ctrl.total_unread_count().unwrap(), 0);

    // Verify chronological ordering even when an older message is inserted later
    let older = Message {
        id: "grp-in-older".into(),
        chat_id: "grp-rust".into(),
        sender_id: "alice".into(),
        sender_name: "Alice".into(),
        timestamp_ms: 1_699_999_999_000,
        body: MessageBody::Text("Earlier context".into()),
        reactions: Vec::new(),
        status: DeliveryStatus::Delivered,
        is_outgoing: false,
    };
    ctrl.receive_incoming_event(IncomingEvent::MessageReceived(older))
        .unwrap();

    let msgs = ctrl.active_messages().unwrap();
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[0].id, "grp-in-older");
    assert_eq!(msgs[1].id, "grp-in-0");
    assert_eq!(msgs[2].id, "grp-in-1");
}

#[test]
fn fts5_search_finds_messages_across_chats_and_captions() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::with_demo_data(tmp.path()).unwrap();

    // Global FTS5 search
    ctrl.set_search_query("AMOLED").unwrap();
    assert!(
        !ctrl.search_results.is_empty(),
        "expected FTS5 hit for AMOLED"
    );
    assert!(
        ctrl.search_results
            .iter()
            .any(|h| h.chat_id == "chat-alice" && h.snippet.contains("AMOLED"))
    );

    // Search scoped to a specific chat
    let group_hits = ctrl
        .store
        .search_messages("Electron", Some("chat-rust-devs"))
        .unwrap();
    assert_eq!(group_hits.len(), 1);
    assert_eq!(group_hits[0].sender_name, "Bob Rivera");

    let empty_in_alice = ctrl
        .store
        .search_messages("Electron", Some("chat-alice"))
        .unwrap();
    assert!(empty_in_alice.is_empty());

    // Clearing search query clears results
    ctrl.set_search_query("").unwrap();
    assert!(ctrl.search_results.is_empty());
}

// ============================================================================
// 2. Pictures: Validation (PNG/JPEG/WebP/GIF), Limits, Content-Addressed Store
// ============================================================================

#[test]
fn picture_validation_supports_png_jpeg_webp_gif_and_rejects_invalid() {
    let limits = MediaLimits::default();

    let png = encode_test_image(32, 24, RawImageFormat::Png);
    let jpeg = encode_test_image(40, 30, RawImageFormat::Jpeg);
    let webp = encode_test_image(28, 20, RawImageFormat::WebP);
    let gif = encode_test_image(16, 16, RawImageFormat::Gif);

    assert_eq!(
        validate_image_bytes(&png, &limits).unwrap(),
        (ImageFormat::Png, 32, 24)
    );
    assert_eq!(
        validate_image_bytes(&jpeg, &limits).unwrap(),
        (ImageFormat::Jpeg, 40, 30)
    );
    assert_eq!(
        validate_image_bytes(&webp, &limits).unwrap(),
        (ImageFormat::Webp, 28, 20)
    );
    assert_eq!(
        validate_image_bytes(&gif, &limits).unwrap(),
        (ImageFormat::Gif, 16, 16)
    );

    // Reject empty and corrupt bytes
    assert!(matches!(
        validate_image_bytes(&[], &limits),
        Err(CoreError::InvalidImage(_))
    ));
    assert!(matches!(
        validate_image_bytes(b"not an image at all", &limits),
        Err(CoreError::InvalidImage(_))
    ));

    // Reject oversized byte payload
    let tight_size = MediaLimits {
        max_bytes: 32,
        ..Default::default()
    };
    assert!(matches!(
        validate_image_bytes(&png, &tight_size),
        Err(CoreError::ImageTooLarge { .. })
    ));

    // Reject excessive dimensions
    let tight_dims = MediaLimits {
        max_width: 16,
        max_height: 16,
        ..Default::default()
    };
    assert!(matches!(
        validate_image_bytes(&png, &tight_dims),
        Err(CoreError::ImageDimensionsExceeded {
            width: 32,
            height: 24,
            ..
        })
    ));
}

#[test]
fn content_addressed_media_store_deduplicates_and_sends_picture_message() {
    let tmp = TempDir::new().unwrap();
    let store = MediaStore::new(tmp.path()).unwrap();
    let png = generate_sample_png(64, 48, (44, 107, 237)).unwrap();

    let att1 = store
        .store_picture(&png, "shot1.png", Some("Night sky".into()))
        .unwrap();
    let att2 = store.store_picture(&png, "shot2.png", None).unwrap();

    assert_eq!(att1.hash, att2.hash);
    assert_eq!(att1.hash.len(), 64); // SHA-256 hex
    assert!(store.exists(&att1.hash, ImageFormat::Png));
    assert_eq!(store.read_bytes(&att1.hash, ImageFormat::Png).unwrap(), png);

    // End-to-end send picture via AppController
    let mut ctrl = AppController::with_demo_data(tmp.path()).unwrap();
    ctrl.attach_picture_bytes(&png, "oled.png", None).unwrap();
    assert!(ctrl.pending_picture.is_some());
    ctrl.set_composer_text("Caption from composer");

    let sent = ctrl.send_current_composer().unwrap().unwrap();
    assert!(ctrl.pending_picture.is_none());
    match sent.body {
        MessageBody::Picture(pic) => {
            assert_eq!(pic.hash, att1.hash);
            assert_eq!(pic.width, 64);
            assert_eq!(pic.height, 48);
            assert_eq!(pic.caption.as_deref(), Some("Caption from composer"));
        }
        other => panic!("expected Picture message, got {other:?}"),
    }
}

// ============================================================================
// 3. Stickers: Built-in & Custom Packs, Picker, Sending & Rendering
// ============================================================================

#[test]
fn stickers_builtin_custom_packs_and_sending() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::with_demo_data(tmp.path()).unwrap();

    // Built-in packs exist
    assert!(ctrl.stickers.packs().len() >= 2);
    assert!(ctrl.stickers.get_pack("signal-midnight-cats").is_some());
    assert!(ctrl.stickers.get_pack("signal-privacy-vibes").is_some());

    // Install a custom sticker pack
    let custom_pack = StickerPack {
        id: "custom-ferris".into(),
        title: "Custom Ferris".into(),
        author: "community".into(),
        is_builtin: false,
        stickers: vec![Sticker {
            id: "ferris-happy".into(),
            pack_id: "custom-ferris".into(),
            emoji: "🦀".into(),
            label: "Happy Ferris".into(),
            accent_hex: "#F97316".into(),
            image_hash: None,
        }],
    };
    ctrl.install_custom_sticker_pack(custom_pack);
    assert_eq!(ctrl.selected_sticker_pack_id, "custom-ferris");

    // Search stickers
    let matches = ctrl.stickers.search("ferris");
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].id, "ferris-happy");

    // Send sticker message and verify persistence
    let msg = ctrl.send_sticker("custom-ferris", "ferris-happy").unwrap();
    match &msg.body {
        MessageBody::Sticker(s) => {
            assert_eq!(s.pack_id, "custom-ferris");
            assert_eq!(s.sticker_id, "ferris-happy");
            assert_eq!(s.label, "Happy Ferris");
        }
        other => panic!("expected Sticker message, got {other:?}"),
    }

    let persisted = ctrl.store.get_message(&msg.id).unwrap().unwrap();
    assert_eq!(persisted.body, msg.body);

    // Removing unknown pack fails cleanly
    assert!(matches!(
        ctrl.stickers.remove_pack("does-not-exist"),
        Err(CoreError::StickerPackNotFound(_))
    ));
}

// ============================================================================
// 4. Emojis: Categorized Picker, Shortcode/Keyword Search, Message Reactions
// ============================================================================

#[test]
fn emojis_categories_shortcodes_and_message_reactions() {
    let catalog = EmojiCatalog::new();
    for category in EmojiCategory::ALL {
        assert!(
            !catalog.by_category(*category).is_empty(),
            "category {category:?} should not be empty"
        );
    }

    // Shortcode and keyword lookup
    let lock = catalog.find_by_shortcode(":encrypted:").unwrap();
    assert_eq!(lock.glyph, "🔒");

    let rust_hits = catalog.search("rust");
    assert!(rust_hits.iter().any(|e| e.glyph == "🦀"));

    let heart_hits = catalog.search(":blue_heart:");
    assert!(heart_hits.iter().any(|e| e.glyph == "💙"));

    // Toggle reactions on a message
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::with_demo_data(tmp.path()).unwrap();
    let msgs = ctrl.active_messages().unwrap();
    let target_id = msgs[0].id.clone();

    let added = ctrl.toggle_reaction(&target_id, "🚀").unwrap();
    assert!(added);
    let after_add = ctrl.store.get_message(&target_id).unwrap().unwrap();
    assert!(
        after_add
            .reactions
            .iter()
            .any(|r| r.emoji == "🚀" && r.sender_id == "self")
    );

    // Toggling same emoji by same sender removes it
    let removed = ctrl.toggle_reaction(&target_id, "🚀").unwrap();
    assert!(!removed);
    let after_remove = ctrl.store.get_message(&target_id).unwrap().unwrap();
    assert!(
        !after_remove
            .reactions
            .iter()
            .any(|r| r.emoji == "🚀" && r.sender_id == "self")
    );

    // Appending emoji into composer
    ctrl.set_composer_text("Encrypted ");
    ctrl.append_emoji_to_composer("🔒");
    assert_eq!(ctrl.composer_text, "Encrypted 🔒");
}

// ============================================================================
// 5. AMOLED Theme: True #000000 Background & WCAG Contrast Checks
// ============================================================================

#[test]
fn amoled_theme_is_true_black_with_verified_contrast() {
    let palette = AmoledPalette::amoled();
    assert!(palette.is_true_black_canvas());
    assert_eq!(palette.canvas.to_hex(), "#000000");
    assert_eq!(palette.accent_signal_blue.to_hex(), "#2C6BED");
    assert_eq!(Rgb::from_hex("#2C6BED"), Some(palette.accent_signal_blue));

    // Elevated surfaces stay ultra-dark while remaining distinct from pure black
    assert!(palette.surface_1.relative_luminance() < 0.01);
    assert!(palette.surface_2.relative_luminance() < 0.015);
    assert!(palette.surface_2.relative_luminance() > palette.surface_1.relative_luminance());

    let report = palette.validate_contrast();
    assert!(
        report.passes_wcag_aa,
        "AMOLED palette contrast failed: {report:?}"
    );
    assert!(report.primary_on_canvas >= 15.0);
    assert!(report.text_on_accent >= 4.5);
}

// ============================================================================
// 6. Service Abstraction & UI Picker State Transitions
// ============================================================================

#[test]
fn service_abstraction_and_ui_state_transitions() {
    // Presage hook exposes provisioning hint and reports unlinked state cleanly
    let mut presage = PresageServiceHook::new(PresageConfig::default());
    assert_eq!(presage.backend_name(), "presage-hook");
    assert!(!presage.is_linked());
    assert!(
        presage
            .provisioning_uri_hint()
            .starts_with("sgnl://linkdevice")
    );
    assert!(matches!(
        presage.send_message("c1", "self", "You", MessageBody::Text("hi".into()), 1),
        Err(CoreError::Service(_))
    ));

    // LocalSignalService deterministic polling & delivery receipts
    let mut local = LocalSignalService::new();
    let msg = local.simulate_incoming_message(
        "chat-alice",
        "contact-alice",
        "Alice Chen",
        MessageBody::Text("Live incoming!".into()),
        9_999_999,
    );
    assert_eq!(local.drain_incoming().len(), 1);
    assert!(!msg.is_outgoing);

    // Picker toggling state transitions
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::with_demo_data(tmp.path()).unwrap();
    assert_eq!(ctrl.active_picker, ActivePicker::None);

    ctrl.set_active_picker(ActivePicker::Emoji);
    assert_eq!(ctrl.active_picker, ActivePicker::Emoji);

    // Toggling the same picker closes it
    ctrl.set_active_picker(ActivePicker::Emoji);
    assert_eq!(ctrl.active_picker, ActivePicker::None);

    // Switching from Sticker to Reaction picker
    ctrl.set_active_picker(ActivePicker::Sticker);
    assert_eq!(ctrl.active_picker, ActivePicker::Sticker);
    ctrl.set_active_picker(ActivePicker::Reaction {
        message_id: "demo-1".into(),
    });
    assert_eq!(
        ctrl.active_picker,
        ActivePicker::Reaction {
            message_id: "demo-1".into()
        }
    );
}
