use signal_core::{
    AppController, Chat, ChatKind, DeliveryStatus, IncomingEvent, LocalSignalService, LocalStore,
    Message, MessageBody,
};
use tempfile::TempDir;

fn chat(id: &str) -> Chat {
    Chat {
        id: id.into(),
        title: format!("Chat {id}"),
        kind: ChatKind::Direct {
            peer_id: "peer".into(),
        },
        unread_count: 0,
        last_message_preview: None,
        last_message_at: None,
        avatar_hex: "#2C6BED".into(),
        pinned: false,
        muted: false,
        archived: false,

        disappearing_timer_secs: None,
    }
}

fn message(id: &str, chat_id: &str, text: &str) -> Message {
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

#[test]
fn encrypted_database_reopens_with_key_and_rejects_wrong_key() {
    let tmp = TempDir::new().unwrap();
    let db = tmp.path().join("signal.db");
    let store = LocalStore::open_encrypted(&db, "correct-key").unwrap();
    drop(store);
    assert!(LocalStore::open_encrypted(&db, "correct-key").is_ok());
    assert!(LocalStore::open_encrypted(&db, "wrong-key").is_err());
}

#[test]
fn reply_edit_delete_disappear_and_fts_work() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();
    ctrl.create_chat(chat("rich")).unwrap();
    ctrl.select_chat("rich").unwrap();

    let original = message("reply-source", "rich", "original searchable");
    ctrl.receive_incoming_event(IncomingEvent::MessageReceived(original))
        .unwrap();
    ctrl.set_reply_target("reply-source").unwrap();
    ctrl.set_composer_text("quoted reply");
    let sent = ctrl.send_current_composer().unwrap().unwrap();
    assert!(sent.reply_to.is_some());
    assert!(ctrl.reply_target.is_none());

    ctrl.edit_message("reply-source", "edited needle").unwrap();
    assert_eq!(
        ctrl.store
            .search_messages("needle", Some("rich"))
            .unwrap()
            .len(),
        1
    );
    ctrl.delete_message("reply-source").unwrap();
    let deleted = ctrl.store.get_message("reply-source").unwrap().unwrap();
    assert!(deleted.deleted);
    assert_eq!(deleted.body.preview_text(), "This message was deleted");

    ctrl.set_disappearing_timer("rich", 1).unwrap();
    let mut expiring = message("expiring", "rich", "soon gone");
    expiring.timestamp_ms = 100;
    expiring.expires_at_ms = Some(150);
    ctrl.store.insert_message(&expiring, false).unwrap();
    assert_eq!(ctrl.purge_expired_messages(151).unwrap(), 1);
    assert!(ctrl.store.get_message("expiring").unwrap().is_none());
}

#[test]
fn typing_receipts_files_voice_stickers_and_sync_notifications() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();
    ctrl.create_chat(chat("rich")).unwrap();

    ctrl.receive_incoming_event(IncomingEvent::TypingIndicator {
        chat_id: "rich".into(),
        sender_name: "Alice".into(),
        is_typing: true,
    })
    .unwrap();
    assert_eq!(ctrl.typing_peers["rich"], vec!["Alice"]);
    let persist_dir = tmp.path().join("receipt-store");
    let mut persistent = AppController::open_persistent(&persist_dir).unwrap();
    persistent.set_read_receipts_enabled(false).unwrap();
    drop(persistent);
    let reopened = AppController::open_persistent(&persist_dir).unwrap();
    assert!(!reopened.read_receipts_enabled);

    let file_path = tmp.path().join("document.bin");
    std::fs::write(&file_path, b"payload").unwrap();
    let file_msg = ctrl.send_file_attachment(&file_path).unwrap();
    assert!(matches!(file_msg.body, MessageBody::File(_)));
    let voice_msg = ctrl.send_voice_note(3, b"ogg-data").unwrap();
    assert!(matches!(voice_msg.body, MessageBody::VoiceNote(_)));

    let pack_json = r##"{"id":"custom-pack","title":"Custom","author":"Me","is_builtin":false,"stickers":[{"id":"wave","pack_id":"","emoji":"👋","label":"Wave","accent_hex":"#123456","image_hash":null}]}"##;
    let pack = ctrl.import_sticker_pack_json(pack_json).unwrap();
    assert_eq!(pack.id, "custom-pack");

    let mut service = LocalSignalService::new();
    let incoming_chat = chat("notify");
    let incoming = message("notify-msg", "notify", "hello from sync");
    let cursor = service.enqueue_sync_batch(
        Vec::new(),
        vec![incoming_chat],
        vec![IncomingEvent::MessageReceived(incoming)],
    );
    ctrl.service = Box::new(service);
    let (report, notifications) = ctrl.background_sync_tick().unwrap();
    assert_eq!(report.new_cursor, cursor);
    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].chat_id, "notify");
}
