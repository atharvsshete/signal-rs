use std::io::Cursor;

use image::{ImageFormat as RawImageFormat, Rgb as ImgRgb, RgbImage};
use signal_core::{
    ActivePicker, AmoledPalette, AppController, AppPaths, Chat, ChatKind, Contact, CoreError,
    DeliveryStatus, EmojiCatalog, EmojiCategory, ImageFormat, IncomingEvent, LinkState,
    LocalSignalService, LocalStore, MediaLimits, MediaStore, Message, MessageBody, PresageConfig,
    PresageServiceHook, Reaction, Rgb, SignalService, Sticker, StickerPack, SyncStatus,
    generate_sample_png, validate_image_bytes,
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
        archived: false,

        disappearing_timer_secs: None,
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
        archived: false,

        disappearing_timer_secs: None,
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
            reply_to: None,
            edited_at_ms: None,
            deleted: false,
            expires_at_ms: None,
            forwarded: false,
            link_preview: None,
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
        reply_to: None,
        edited_at_ms: None,
        deleted: false,
        expires_at_ms: None,
        forwarded: false,
        link_preview: None,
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

// ============================================================================
// 7. Persistent Storage: open_persistent, AppPaths, Restart Preservation
// ============================================================================

#[test]
fn app_paths_provide_db_and_media_locations() {
    let paths = AppPaths::new();
    assert!(paths.db_path().ends_with("signal.db"));
    assert!(paths.media_dir().ends_with("media"));
}

#[test]
fn open_persistent_preserves_chats_messages_pictures_reactions_and_skips_reseed() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::open_persistent(tmp.path()).unwrap();
    assert!(tmp.path().join("signal.db").is_file());
    assert!(tmp.path().join("media").is_dir());

    let initial_chats = ctrl.chats().unwrap().len();
    assert_eq!(initial_chats, 3);

    // Send an outbound text message and a picture message, then react to both.
    ctrl.set_composer_text("persisted outbound message");
    let sent = ctrl.send_current_composer().unwrap().unwrap();
    let added = ctrl.toggle_reaction(&sent.id, "🚀").unwrap();
    assert!(added);

    let png = generate_sample_png(48, 32, (234, 88, 12)).unwrap();
    let pic = ctrl
        .attach_picture_bytes(&png, "persisted.png", Some("saved caption".into()))
        .unwrap();
    let pic_msg = ctrl.send_current_composer().unwrap().unwrap();
    match &pic_msg.body {
        MessageBody::Picture(p) => {
            assert_eq!(p.hash, pic.hash);
            assert_eq!(p.caption.as_deref(), Some("saved caption"));
        }
        other => panic!("expected persisted picture message, got {other:?}"),
    }
    let total_messages_before: usize = ctrl
        .chats()
        .unwrap()
        .iter()
        .map(|c| ctrl.store.list_messages(&c.id).unwrap().len())
        .sum();
    drop(ctrl);

    // Reopen the same data directory: everything must survive and demo data
    // must not be re-seeded.
    let ctrl2 = AppController::open_persistent(tmp.path()).unwrap();
    assert_eq!(ctrl2.chats().unwrap().len(), initial_chats);
    let total_messages_after: usize = ctrl2
        .chats()
        .unwrap()
        .iter()
        .map(|c| ctrl2.store.list_messages(&c.id).unwrap().len())
        .sum();
    assert_eq!(total_messages_after, total_messages_before);

    let restored_sent = ctrl2.store.get_message(&sent.id).unwrap().unwrap();
    assert_eq!(
        restored_sent.body,
        MessageBody::Text("persisted outbound message".into())
    );
    assert!(
        restored_sent
            .reactions
            .iter()
            .any(|r| r.emoji == "🚀" && r.sender_id == "self")
    );

    let restored_pic = ctrl2.store.get_message(&pic_msg.id).unwrap().unwrap();
    match restored_pic.body {
        MessageBody::Picture(p) => {
            assert_eq!(p.hash, pic.hash);
            assert_eq!(p.filename, "persisted.png");
            let bytes = ctrl2.media.read_bytes(&p.hash, p.format).unwrap();
            assert_eq!(bytes, png);
        }
        other => panic!("expected restored picture, got {other:?}"),
    }
}

// ============================================================================
// 8. QR Device Linking: QR Generation & Persistence
// ============================================================================

#[test]
fn qr_device_linking_generates_scannable_qr_and_persists_across_restart() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::open_persistent(tmp.path()).unwrap();
    assert_eq!(ctrl.link_state, LinkState::Unlinked);

    let pending = ctrl.start_device_linking("My Desktop").unwrap();
    match &pending {
        LinkState::PendingQr {
            provisioning_uri,
            qr_matrix,
            qr_ascii,
            device_name,
        } => {
            assert_eq!(device_name, "My Desktop");
            assert!(provisioning_uri.starts_with("sgnl://linkdevice?"));
            assert!(provisioning_uri.contains("device_name=My%20Desktop"));
            assert!(!qr_matrix.is_empty());
            let width = qr_matrix[0].len();
            assert!(width >= 21);
            assert!(qr_matrix.iter().all(|row| row.len() == width));
            assert!(
                qr_matrix.iter().flatten().any(|dark| *dark),
                "QR matrix must contain dark modules"
            );
            assert!(
                qr_matrix.iter().flatten().any(|dark| !*dark),
                "QR matrix must contain light modules"
            );
            assert!(!qr_ascii.is_empty());
            assert!(qr_ascii.contains('█') || qr_ascii.contains('▀') || qr_ascii.contains('▄'));
        }
        other => panic!("expected PendingQr, got {other:?}"),
    }
    assert_eq!(ctrl.link_state, pending);

    let linked = ctrl.complete_local_device_link(4242).unwrap();
    match &linked {
        LinkState::Linked {
            device_id,
            device_name,
            linked_at_ms,
        } => {
            assert_eq!(*device_id, 4242);
            assert_eq!(device_name, "My Desktop");
            assert!(*linked_at_ms > 0);
        }
        other => panic!("expected Linked, got {other:?}"),
    }
    drop(ctrl);

    // Linking persists across restart.
    let mut reopened = AppController::open_persistent(tmp.path()).unwrap();
    assert_eq!(reopened.link_state, linked);

    // Unlinking clears persisted state.
    reopened.unlink_device().unwrap();
    assert_eq!(reopened.link_state, LinkState::Unlinked);
    drop(reopened);
    let reopened_again = AppController::open_persistent(tmp.path()).unwrap();
    assert_eq!(reopened_again.link_state, LinkState::Unlinked);
}

// ============================================================================
// 9. Sync Engine: Pull Delta, Dedup, Unread Counts, Cursor Persistence
// ============================================================================

#[test]
fn sync_engine_applies_delta_deduplicates_and_persists_cursor() {
    let tmp = TempDir::new().unwrap();
    let store = LocalStore::open(tmp.path().join("signal.db")).unwrap();
    let media = MediaStore::new(tmp.path().join("media")).unwrap();
    let mut svc = LocalSignalService::new();

    let alice = Contact {
        id: "contact-alice".into(),
        name: "Alice Sync".into(),
        phone_number: Some("+1-555-0101".into()),
        avatar_hex: "#2C6BED".into(),
        is_self: false,
        blocked: false,
    };
    let bob = Contact {
        id: "contact-bob".into(),
        name: "Bob Sync".into(),
        phone_number: Some("+1-555-0102".into()),
        avatar_hex: "#7C3AED".into(),
        is_self: false,
        blocked: false,
    };
    let active_chat = Chat {
        id: "sync-active".into(),
        title: "Alice Sync".into(),
        kind: ChatKind::Direct {
            peer_id: alice.id.clone(),
        },
        unread_count: 0,
        last_message_preview: None,
        last_message_at: None,
        avatar_hex: "#2C6BED".into(),
        pinned: false,
        muted: false,
        archived: false,

        disappearing_timer_secs: None,
    };
    let inactive_chat = Chat {
        id: "sync-inactive".into(),
        title: "Bob Sync".into(),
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
    let msg_active = Message {
        id: "sync-msg-active".into(),
        chat_id: active_chat.id.clone(),
        sender_id: alice.id.clone(),
        sender_name: alice.name.clone(),
        timestamp_ms: 1_800_000_000_000,
        body: MessageBody::Text("active chat sync".into()),
        reactions: vec![Reaction {
            emoji: "👍".into(),
            sender_id: "self".into(),
            timestamp_ms: 1_800_000_000_500,
        }],
        status: DeliveryStatus::Sent,
        is_outgoing: false,
        reply_to: None,
        edited_at_ms: None,
        deleted: false,
        expires_at_ms: None,
        forwarded: false,
        link_preview: None,
    };
    let msg_inactive = Message {
        id: "sync-msg-inactive".into(),
        chat_id: inactive_chat.id.clone(),
        sender_id: bob.id.clone(),
        sender_name: bob.name.clone(),
        timestamp_ms: 1_800_000_001_000,
        body: MessageBody::Text("inactive chat sync".into()),
        reactions: Vec::new(),
        status: DeliveryStatus::Sent,
        is_outgoing: false,
        reply_to: None,
        edited_at_ms: None,
        deleted: false,
        expires_at_ms: None,
        forwarded: false,
        link_preview: None,
    };

    let cursor = svc.enqueue_sync_batch(
        vec![alice.clone(), bob.clone()],
        vec![active_chat.clone(), inactive_chat.clone()],
        vec![
            IncomingEvent::MessageReceived(msg_active.clone()),
            IncomingEvent::MessageReceived(msg_inactive.clone()),
            // Duplicate message ID must be ignored.
            IncomingEvent::MessageReceived(msg_inactive.clone()),
            IncomingEvent::ReactionReceived {
                chat_id: inactive_chat.id.clone(),
                message_id: msg_inactive.id.clone(),
                emoji: "🔥".into(),
                sender_id: alice.id.clone(),
                remove: false,
                timestamp_ms: 1_800_000_001_500,
            },
            IncomingEvent::DeliveryReceipt {
                message_id: msg_active.id.clone(),
                status: DeliveryStatus::Delivered,
            },
        ],
    );
    assert_eq!(cursor, 1);

    let self_contact = Contact {
        id: "self".into(),
        name: "You".into(),
        phone_number: Some("+1-555-0100".into()),
        avatar_hex: "#2C6BED".into(),
        is_self: true,
        blocked: false,
    };
    let mut ctrl = AppController::new(store, media, Box::new(svc), self_contact).unwrap();
    ctrl.active_chat_id = Some(active_chat.id.clone());

    let report = ctrl.sync_now().unwrap();
    assert_eq!(report.contacts_synced, 2);
    assert_eq!(report.chats_synced, 2);
    assert_eq!(report.messages_synced, 2);
    assert_eq!(report.reactions_synced, 1);
    assert_eq!(report.receipts_applied, 1);
    assert_eq!(report.new_cursor, 1);
    assert!(report.synced_at_ms > 0);
    assert_eq!(
        ctrl.sync_status,
        SyncStatus::Synced {
            last_sync_ms: report.synced_at_ms,
            cursor: 1,
        }
    );

    // Contacts and chats upserted.
    assert!(
        ctrl.store
            .list_contacts()
            .unwrap()
            .iter()
            .any(|c| c.id == alice.id)
    );
    assert!(ctrl.store.get_chat(&active_chat.id).unwrap().is_some());
    assert!(ctrl.store.get_chat(&inactive_chat.id).unwrap().is_some());

    // Active chat does not gain unread; inactive chat gains exactly 1 despite duplicate.
    assert_eq!(
        ctrl.store
            .get_chat(&active_chat.id)
            .unwrap()
            .unwrap()
            .unread_count,
        0
    );
    assert_eq!(
        ctrl.store
            .get_chat(&inactive_chat.id)
            .unwrap()
            .unwrap()
            .unread_count,
        1
    );
    assert_eq!(
        ctrl.store.list_messages(&inactive_chat.id).unwrap().len(),
        1
    );

    // Message bodies/reactions and delivery receipt applied.
    let stored_active = ctrl.store.get_message(&msg_active.id).unwrap().unwrap();
    assert_eq!(stored_active.status, DeliveryStatus::Delivered);
    assert!(
        stored_active
            .reactions
            .iter()
            .any(|r| r.emoji == "👍" && r.sender_id == "self")
    );
    let stored_inactive = ctrl.store.get_message(&msg_inactive.id).unwrap().unwrap();
    assert!(
        stored_inactive
            .reactions
            .iter()
            .any(|r| r.emoji == "🔥" && r.sender_id == alice.id)
    );

    // Cursor and last sync time persisted in SQLite sync_state.
    assert_eq!(
        ctrl.store.get_sync_meta("sync_cursor").unwrap().as_deref(),
        Some("1")
    );
    assert_eq!(
        ctrl.store.get_sync_meta("last_sync_ms").unwrap(),
        Some(report.synced_at_ms.to_string())
    );
    drop(ctrl);

    // Restart restores sync status/cursor and preserves synced data.
    let mut reopened = AppController::open_persistent(tmp.path()).unwrap();
    assert_eq!(
        reopened.sync_status,
        SyncStatus::Synced {
            last_sync_ms: report.synced_at_ms,
            cursor: 1,
        }
    );
    assert_eq!(
        reopened
            .store
            .get_chat(&inactive_chat.id)
            .unwrap()
            .unwrap()
            .unread_count,
        1
    );
    // A subsequent sync with the persisted cursor does not re-apply old data.
    let next_report = reopened.sync_now().unwrap();
    assert_eq!(next_report.new_cursor, 1);
    assert_eq!(next_report.messages_synced, 0);
    assert_eq!(
        reopened
            .store
            .get_chat(&inactive_chat.id)
            .unwrap()
            .unwrap()
            .unread_count,
        1
    );
}

#[test]
fn presage_sync_requires_linking() {
    let mut hook = PresageServiceHook::new(PresageConfig::default());
    let err = hook.pull_sync_delta(0).unwrap_err();
    assert!(matches!(err, CoreError::Service(_)));
    assert!(err.to_string().contains("not linked"));

    hook.set_linked(true);
    let delta = hook.pull_sync_delta(7).unwrap();
    assert_eq!(delta.next_cursor, 7);
    assert!(delta.contacts.is_empty());
    assert!(delta.chats.is_empty());
    assert!(delta.events.is_empty());
}

// ============================================================================
// 10. attach_picture_file: Read Real PNG From Disk
// ============================================================================

#[test]
fn attach_picture_file_reads_png_from_disk() {
    let tmp = TempDir::new().unwrap();
    let png = generate_sample_png(40, 30, (8, 145, 178)).unwrap();
    let src_path = tmp.path().join("from-disk.png");
    std::fs::write(&src_path, &png).unwrap();

    let mut ctrl = AppController::new_in_memory(tmp.path().join("media")).unwrap();
    let att = ctrl
        .attach_picture_file(&src_path, Some("Disk caption".into()))
        .unwrap();
    assert_eq!(att.filename, "from-disk.png");
    assert_eq!(att.format, ImageFormat::Png);
    assert_eq!(att.width, 40);
    assert_eq!(att.height, 30);
    assert_eq!(att.size_bytes, png.len() as u64);
    assert_eq!(att.caption.as_deref(), Some("Disk caption"));
    assert_eq!(ctrl.pending_picture.as_ref(), Some(&att));
    assert!(ctrl.media.exists(&att.hash, ImageFormat::Png));
    assert_eq!(
        ctrl.media.read_bytes(&att.hash, ImageFormat::Png).unwrap(),
        png
    );

    // Missing file surfaces a clean IO error.
    let missing = tmp.path().join("does-not-exist.png");
    assert!(matches!(
        ctrl.attach_picture_file(&missing, None),
        Err(CoreError::Io(_))
    ));
}
