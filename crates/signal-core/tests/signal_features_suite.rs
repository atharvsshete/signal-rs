use signal_core::{
    AppController, Chat, ChatColorPreset, ChatKind, Contact, DeliveryStatus, IncomingEvent,
    LocalSignalService, LocalStore, MediaStore, Message, MessageBody, Rgb, SafetyNumber,
};
use tempfile::TempDir;

fn direct_chat(id: &str, title: &str, last_message_at: Option<i64>) -> Chat {
    Chat {
        id: id.into(),
        title: title.into(),
        kind: ChatKind::Direct {
            peer_id: format!("peer-{id}"),
        },
        unread_count: 0,
        last_message_preview: None,
        last_message_at,
        avatar_hex: "#2C6BED".into(),
        pinned: false,
        muted: false,
        archived: false,

        disappearing_timer_secs: None,
    }
}

fn incoming(id: &str, chat_id: &str, text: &str) -> Message {
    Message {
        id: id.into(),
        chat_id: chat_id.into(),
        sender_id: "peer".into(),
        sender_name: "Peer".into(),
        timestamp_ms: 1_800_000_000_000,
        body: MessageBody::Text(text.into()),
        reactions: Vec::new(),
        status: DeliveryStatus::Delivered,
        is_outgoing: false,
        reply_to: None,
        edited_at_ms: None,
        deleted: false,
        expires_at_ms: None,
        forwarded: false,
        link_preview: None,
    }
}

fn self_contact() -> Contact {
    Contact {
        id: "self".into(),
        name: "You".into(),
        phone_number: Some("+1-555-0100".into()),
        avatar_hex: "#2C6BED".into(),
        is_self: true,
        blocked: false,
    }
}

// ============================================================================
// 1. Pin & Mute Chat Toggles
// ============================================================================

#[test]
fn pin_toggle_persists_and_sorts_pinned_chats_first() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    ctrl.create_chat(direct_chat("chat-old", "Old Chat", Some(1_000)))
        .unwrap();
    ctrl.create_chat(direct_chat("chat-new", "New Chat", Some(2_000)))
        .unwrap();

    // Newest unpinned chat is listed first initially.
    let before = ctrl.chats().unwrap();
    assert_eq!(before[0].id, "chat-new");

    // Pin the older chat.
    assert!(ctrl.toggle_pin_chat("chat-old").unwrap());
    let pinned = ctrl.store.get_chat("chat-old").unwrap().unwrap();
    assert!(pinned.pinned);

    let after_pin = ctrl.chats().unwrap();
    assert_eq!(after_pin[0].id, "chat-old");
    assert!(after_pin[0].pinned);
    assert!(!after_pin[1].pinned);

    // Toggle back off: sorting returns to last_message_at order.
    assert!(!ctrl.toggle_pin_chat("chat-old").unwrap());
    assert!(!ctrl.store.get_chat("chat-old").unwrap().unwrap().pinned);
    assert_eq!(ctrl.chats().unwrap()[0].id, "chat-new");

    // Unknown chat surfaces a clean error.
    assert!(ctrl.toggle_pin_chat("missing").is_err());
}

#[test]
fn mute_toggle_persists_and_suppresses_notifications_in_background_sync() {
    let tmp = TempDir::new().unwrap();
    let store = LocalStore::open(tmp.path().join("signal.db")).unwrap();
    let media = MediaStore::new(tmp.path().join("media")).unwrap();

    // Pre-create chats so we can toggle mute before the first sync tick.
    store
        .upsert_chat(&direct_chat("muted-chat", "Quiet Chat", None))
        .unwrap();
    store
        .upsert_chat(&direct_chat("loud-chat", "Loud Chat", None))
        .unwrap();

    let mut svc = LocalSignalService::new();
    svc.enqueue_sync_batch(
        Vec::new(),
        Vec::new(),
        vec![
            IncomingEvent::MessageReceived(incoming("m1", "muted-chat", "shh")),
            IncomingEvent::MessageReceived(incoming("m2", "loud-chat", "hello")),
        ],
    );

    let mut ctrl = AppController::new(store, media, Box::new(svc), self_contact()).unwrap();

    assert!(ctrl.toggle_mute_chat("muted-chat").unwrap());
    assert!(ctrl.store.get_chat("muted-chat").unwrap().unwrap().muted);
    assert!(!ctrl.store.get_chat("loud-chat").unwrap().unwrap().muted);
    assert!(ctrl.toggle_mute_chat("missing").is_err());

    let (report, notes) = ctrl.background_sync_tick().unwrap();
    assert_eq!(report.messages_synced, 2);
    assert_eq!(notes.len(), 1, "only unmuted chat should notify");
    assert_eq!(notes[0].chat_id, "loud-chat");
    assert_eq!(notes[0].preview, "hello");

    // Unmuting flips the persisted flag back off.
    assert!(!ctrl.toggle_mute_chat("muted-chat").unwrap());
    assert!(!ctrl.store.get_chat("muted-chat").unwrap().unwrap().muted);
}

// ============================================================================
// 2. Safety Number Verification
// ============================================================================

#[test]
fn safety_number_is_deterministic_60_digits_in_12_groups_of_5() {
    let tmp = TempDir::new().unwrap();
    let ctrl = AppController::open_persistent(tmp.path()).unwrap();

    let sn = ctrl.safety_number_for_chat("chat-alice").unwrap();
    assert_eq!(sn.digits.len(), 60);
    assert!(sn.digits.chars().all(|c| c.is_ascii_digit()));
    assert_eq!(sn.groups.len(), 12);
    for group in &sn.groups {
        assert_eq!(group.len(), 5);
        assert!(group.chars().all(|c| c.is_ascii_digit()));
    }
    let joined: String = sn.groups.concat();
    assert_eq!(joined, sn.digits);
    assert!(!sn.verified);

    // Deterministic across calls.
    let again = ctrl.safety_number_for_chat("chat-alice").unwrap();
    assert_eq!(sn, again);

    // Different chat yields a different safety number.
    let other = ctrl.safety_number_for_chat("chat-bob").unwrap();
    assert_ne!(sn.digits, other.digits);

    // Unknown chat errors.
    assert!(ctrl.safety_number_for_chat("missing").is_err());
}

#[test]
fn safety_number_verified_state_persists_across_restart() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::open_persistent(tmp.path()).unwrap();
    let base: SafetyNumber = ctrl.safety_number_for_chat("chat-alice").unwrap();

    let verified = ctrl.set_chat_verified("chat-alice", true).unwrap();
    assert!(verified.verified);
    assert_eq!(verified.digits, base.digits);
    assert_eq!(
        ctrl.store
            .get_sync_meta("verified:chat-alice")
            .unwrap()
            .as_deref(),
        Some("true")
    );

    drop(ctrl);
    let mut reopened = AppController::open_persistent(tmp.path()).unwrap();
    let restored = reopened.safety_number_for_chat("chat-alice").unwrap();
    assert!(restored.verified);
    assert_eq!(restored.digits, base.digits);

    // Unverify persists too.
    let unverified = reopened.set_chat_verified("chat-alice", false).unwrap();
    assert!(!unverified.verified);
    drop(reopened);
    let reopened_again = AppController::open_persistent(tmp.path()).unwrap();
    assert!(
        !reopened_again
            .safety_number_for_chat("chat-alice")
            .unwrap()
            .verified
    );
}

// ============================================================================
// 3. Per-Chat Bubble Accent Colors
// ============================================================================

#[test]
fn chat_color_presets_all_pass_wcag_aa_contrast_against_white_text() {
    let white = Rgb::new(0xFF, 0xFF, 0xFF);
    assert!(ChatColorPreset::ALL.len() >= 7);
    for preset in ChatColorPreset::ALL {
        let rgb = preset.rgb();
        assert_eq!(rgb.to_hex(), preset.hex().to_uppercase());
        assert_eq!(Rgb::from_hex(preset.hex()), Some(rgb));
        assert!(!preset.label().is_empty());
        let ratio = white.contrast_ratio(rgb);
        assert!(
            ratio >= 4.5,
            "preset {:?} ({}) contrast {ratio:.2} < 4.5",
            preset,
            preset.hex()
        );
    }

    assert_eq!(ChatColorPreset::SignalBlue.hex(), "#2C6BED");
    assert_eq!(
        ChatColorPreset::SignalBlue.rgb(),
        Rgb::new(0x2C, 0x6B, 0xED)
    );
    assert_eq!(ChatColorPreset::SignalBlue.label(), "Signal Blue");
}

#[test]
fn chat_bubble_color_defaults_and_persists_across_restart() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::open_persistent(tmp.path()).unwrap();

    // Default is Signal Blue.
    assert_eq!(
        ctrl.chat_bubble_color("chat-alice"),
        ChatColorPreset::SignalBlue.rgb()
    );

    ctrl.set_chat_bubble_color("chat-alice", ChatColorPreset::Forest)
        .unwrap();
    assert_eq!(
        ctrl.chat_bubble_color("chat-alice"),
        ChatColorPreset::Forest.rgb()
    );
    // Other chats keep their own default.
    assert_eq!(
        ctrl.chat_bubble_color("chat-bob"),
        ChatColorPreset::SignalBlue.rgb()
    );
    assert_eq!(
        ctrl.store
            .get_sync_meta("chat_color:chat-alice")
            .unwrap()
            .as_deref(),
        Some(ChatColorPreset::Forest.hex())
    );
    assert!(
        ctrl.set_chat_bubble_color("missing", ChatColorPreset::Teal)
            .is_err()
    );

    drop(ctrl);
    let reopened = AppController::open_persistent(tmp.path()).unwrap();
    assert_eq!(
        reopened.chat_bubble_color("chat-alice"),
        ChatColorPreset::Forest.rgb()
    );
}

// ============================================================================
// 4. Create Direct Chat & Group Chat Helpers
// ============================================================================

#[test]
fn create_direct_chat_persists_contact_and_chat_and_selects_it() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    let chat = ctrl
        .create_direct_chat("Dana Scully", Some("+1-555-0111".into()))
        .unwrap();
    assert_eq!(chat.title, "Dana Scully");
    assert!(matches!(chat.kind, ChatKind::Direct { .. }));
    assert!(!chat.pinned);
    assert!(!chat.muted);
    assert_eq!(ctrl.active_chat_id.as_deref(), Some(chat.id.as_str()));

    let persisted = ctrl.store.get_chat(&chat.id).unwrap().unwrap();
    assert_eq!(persisted, chat);

    let contacts = ctrl.store.list_contacts().unwrap();
    let peer_id = match &chat.kind {
        ChatKind::Direct { peer_id } => peer_id.clone(),
        other => panic!("expected direct chat, got {other:?}"),
    };
    let contact = contacts
        .iter()
        .find(|c| c.id == peer_id)
        .expect("direct peer contact persisted");
    assert_eq!(contact.name, "Dana Scully");
    assert_eq!(contact.phone_number.as_deref(), Some("+1-555-0111"));
    assert!(!contact.is_self);
}

#[test]
fn create_group_chat_persists_members_and_selects_it() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    let chat = ctrl
        .create_group_chat("X-Files", vec!["Fox Mulder".into(), "Dana Scully".into()])
        .unwrap();
    assert_eq!(chat.title, "X-Files");
    assert!(chat.is_group());
    assert_eq!(ctrl.active_chat_id.as_deref(), Some(chat.id.as_str()));

    let persisted = ctrl.store.get_chat(&chat.id).unwrap().unwrap();
    assert_eq!(persisted, chat);

    let member_ids = match &chat.kind {
        ChatKind::Group { member_ids } => member_ids.clone(),
        other => panic!("expected group chat, got {other:?}"),
    };
    assert_eq!(member_ids.len(), 3);
    assert!(member_ids.contains(&"self".to_string()));

    let contacts = ctrl.store.list_contacts().unwrap();
    for name in ["Fox Mulder", "Dana Scully"] {
        assert!(
            contacts.iter().any(|c| c.name == name && !c.is_self),
            "expected contact {name} persisted"
        );
    }
}
