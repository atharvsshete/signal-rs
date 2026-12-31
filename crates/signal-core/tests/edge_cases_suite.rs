//! Focused regression and edge-case integration suite for `signal-core`.
//!
//! These tests pin down cross-cutting contracts: database key handling and
//! file permissions, FTS5 index maintenance across edit/delete, persistence
//! of disappearing-message expiry, custom sticker pack import validation,
//! and media store rejection of corrupt images plus content-addressed
//! deduplication.

use std::fs;
use std::path::Path;

use signal_core::{
    AppController, Chat, ChatKind, CoreError, MediaStore, Message, MessageBody,
    generate_sample_png, load_or_create_db_key,
};
use tempfile::TempDir;

fn test_chat(id: &str) -> Chat {
    Chat {
        id: id.to_string(),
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

fn count_files_under(dir: &Path) -> usize {
    fn count(dir: &Path) -> usize {
        let mut total = 0;
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    total += count(&path);
                } else {
                    total += 1;
                }
            }
        }
        total
    }
    count(dir)
}

fn assert_picture_hash(msg: &Message, expected_hash: &str) {
    match &msg.body {
        MessageBody::Picture(p) => assert_eq!(p.hash, expected_hash),
        other => panic!("expected picture message, got {other:?}"),
    }
}

// ============================================================================
// 1. Database key: idempotent creation and private file mode (unix)
// ============================================================================

#[test]
fn db_key_creation_is_idempotent_and_private_on_unix() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path();

    let first = load_or_create_db_key(data_dir).unwrap();
    assert_eq!(first.len(), 64, "db key must be a 64-char hex digest");
    assert!(first.bytes().all(|b| b.is_ascii_hexdigit()));

    // A second call must return the exact same key (idempotent).
    let second = load_or_create_db_key(data_dir).unwrap();
    assert_eq!(first, second);

    // The persisted key file matches the in-memory key.
    let key_path = data_dir.join(".db_key");
    assert!(key_path.is_file());
    let stored = fs::read_to_string(&key_path).unwrap();
    assert_eq!(stored.trim(), first);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&key_path).unwrap().permissions().mode();
        assert_eq!(
            mode & 0o777,
            0o600,
            "db key file must be owner-only readable"
        );
    }
}

// ============================================================================
// 2. FTS5 index: edits replace indexed content, deletes clear it
// ============================================================================

#[test]
fn fts5_index_updates_on_edit_and_clears_on_delete() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();
    ctrl.create_chat(test_chat("fts-chat")).unwrap();
    ctrl.select_chat("fts-chat").unwrap();

    let original_keyword = "zzqoriginalalpha";
    let edited_keyword = "zzqeditedbeta";

    // Send a message containing a unique keyword.
    ctrl.set_composer_text(original_keyword);
    let msg = ctrl.send_current_composer().unwrap().unwrap();
    assert!(matches!(&msg.body, MessageBody::Text(t) if t == original_keyword));

    // The FTS index finds the original keyword.
    let hits = ctrl.store.search_messages(original_keyword, None).unwrap();
    assert!(
        hits.iter().any(|h| h.message_id == msg.id),
        "FTS should find {original_keyword}"
    );
    let scoped = ctrl
        .store
        .search_messages(original_keyword, Some("fts-chat"))
        .unwrap();
    assert!(scoped.iter().any(|h| h.message_id == msg.id));

    // A keyword that was never sent does not match.
    assert!(
        ctrl.store
            .search_messages("zzqneverseen", None)
            .unwrap()
            .is_empty()
    );

    // Editing the message replaces the indexed content.
    ctrl.edit_message(&msg.id, edited_keyword).unwrap();
    let after_edit_new = ctrl.store.search_messages(edited_keyword, None).unwrap();
    assert!(
        after_edit_new.iter().any(|h| h.message_id == msg.id),
        "FTS should find {edited_keyword} after edit"
    );
    let after_edit_old = ctrl.store.search_messages(original_keyword, None).unwrap();
    assert!(
        after_edit_old.is_empty(),
        "old keyword must no longer match after edit"
    );

    // Deleting the message clears the FTS entry for both keywords.
    ctrl.delete_message(&msg.id).unwrap();
    assert!(
        ctrl.store
            .search_messages(edited_keyword, None)
            .unwrap()
            .is_empty()
    );
    assert!(
        ctrl.store
            .search_messages(original_keyword, None)
            .unwrap()
            .is_empty()
    );

    // The message itself is retained but flagged deleted.
    let stored = ctrl.store.get_message(&msg.id).unwrap().unwrap();
    assert!(stored.deleted);
}

// ============================================================================
// 3. Disappearing messages: expiry persisted across restart, purged past expiry
// ============================================================================

#[test]
fn disappearing_messages_persist_across_restart_and_purge() {
    let tmp = TempDir::new().unwrap();
    let data_dir = tmp.path().join("encrypted-data");
    let key = "edge-case-encryption-key";

    let mut ctrl = AppController::open_encrypted_persistent(&data_dir, key).unwrap();
    let chat = ctrl.active_chat().unwrap().unwrap();
    let chat_id = chat.id.clone();
    ctrl.set_disappearing_timer(&chat_id, 300).unwrap();

    ctrl.set_composer_text("vanishing payload");
    let msg = ctrl.send_current_composer().unwrap().unwrap();
    let expires_at = msg
        .expires_at_ms
        .expect("message in a disappearing chat must carry an expiry");
    assert!(expires_at > msg.timestamp_ms);

    // The disappearing timer is persisted on the chat.
    let stored_chat = ctrl.store.get_chat(&chat_id).unwrap().unwrap();
    assert_eq!(stored_chat.disappearing_timer_secs, Some(300));

    drop(ctrl);

    // Reopen the encrypted database with the same key.
    let mut reopened = AppController::open_encrypted_persistent(&data_dir, key).unwrap();
    let persisted = reopened.store.get_message(&msg.id).unwrap().unwrap();
    assert_eq!(persisted.expires_at_ms, Some(expires_at));

    // The disappearing timer survived the restart too.
    let persisted_chat = reopened.store.get_chat(&chat_id).unwrap().unwrap();
    assert_eq!(persisted_chat.disappearing_timer_secs, Some(300));

    // Not yet expired: purge is a no-op for this message.
    assert_eq!(reopened.purge_expired_messages(expires_at - 1).unwrap(), 0);
    assert!(reopened.store.get_message(&msg.id).unwrap().is_some());

    // Once past expiry, purge removes the message.
    assert_eq!(reopened.purge_expired_messages(expires_at).unwrap(), 1);
    assert!(reopened.store.get_message(&msg.id).unwrap().is_none());
}

// ============================================================================
// 4. Custom sticker pack JSON: malformed rejected, valid installs and sends
// ============================================================================

#[test]
fn custom_sticker_json_import_validates_malformed_and_valid_packs() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();
    ctrl.create_chat(test_chat("sticker-chat")).unwrap();
    ctrl.select_chat("sticker-chat").unwrap();

    // Malformed JSON is rejected.
    assert!(ctrl.import_sticker_pack_json("{ not json").is_err());
    assert!(ctrl.import_sticker_pack_json("[]").is_err());
    assert!(
        ctrl.import_sticker_pack_json(r#"{"id": "broken"}"#)
            .is_err()
    );

    let json = r##"{"id":"custom-geo","title":"Geo Pack","author":"edge-tests","is_builtin":false,"stickers":[{"id":"pin","pack_id":"","emoji":"📍","label":"Pin","accent_hex":"#2C6BED","image_hash":null}]}"##;
    let pack = ctrl.import_sticker_pack_json(json).unwrap();
    assert_eq!(pack.id, "custom-geo");
    assert!(!pack.is_builtin);
    assert_eq!(pack.stickers.len(), 1);
    assert_eq!(pack.stickers[0].pack_id, "custom-geo");

    // The pack is installed in the registry with normalized sticker ids.
    assert!(ctrl.stickers.get_pack("custom-geo").is_some());
    let sticker = ctrl.stickers.find_sticker("custom-geo", "pin").unwrap();
    assert_eq!(sticker.label, "Pin");

    // A sticker from the custom pack can be sent.
    let msg = ctrl.send_sticker("custom-geo", "pin").unwrap();
    match &msg.body {
        MessageBody::Sticker(s) => {
            assert_eq!(s.pack_id, "custom-geo");
            assert_eq!(s.sticker_id, "pin");
        }
        other => panic!("expected sticker message, got {other:?}"),
    }
}

// ============================================================================
// 5. Media store: corrupt images rejected, identical pictures deduplicated
// ============================================================================

#[test]
fn media_store_rejects_corrupt_headers_and_deduplicates_across_chats() {
    let tmp = TempDir::new().unwrap();
    let store = MediaStore::new(tmp.path()).unwrap();

    // Corrupt PNG: valid magic signature followed by garbage.
    let corrupt_png: Vec<u8> = vec![
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, b'X', b'Y', b'Z',
    ];
    assert!(matches!(
        store.store_picture(&corrupt_png, "corrupt.png", None),
        Err(CoreError::InvalidImage(_))
    ));

    // Corrupt JPEG: SOI marker followed by garbage.
    let corrupt_jpeg: Vec<u8> = vec![0xFF, 0xD8, 0xFF, b'X', b'Y', b'Z'];
    assert!(matches!(
        store.store_picture(&corrupt_jpeg, "corrupt.jpg", None),
        Err(CoreError::InvalidImage(_))
    ));

    // Plain garbage bytes are rejected as well.
    assert!(matches!(
        store.store_picture(b"definitely not an image", "bad.bin", None),
        Err(CoreError::InvalidImage(_))
    ));

    // A valid PNG works, and attaching the same PNG in two chats stores it once.
    let png = generate_sample_png(32, 24, (44, 107, 237)).unwrap();

    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();
    ctrl.create_chat(test_chat("media-a")).unwrap();
    ctrl.create_chat(test_chat("media-b")).unwrap();
    ctrl.select_chat("media-a").unwrap();

    let pic_a = ctrl.attach_picture_bytes(&png, "a.png", None).unwrap();
    assert!(ctrl.pending_picture.is_some());
    let msg_a = ctrl.send_current_composer().unwrap().unwrap();
    assert_picture_hash(&msg_a, &pic_a.hash);

    // The same PNG attached in another chat yields the same hash...
    ctrl.select_chat("media-b").unwrap();
    let pic_b = ctrl.attach_picture_bytes(&png, "b.png", None).unwrap();
    assert_eq!(pic_a.hash, pic_b.hash);
    let msg_b = ctrl.send_current_composer().unwrap().unwrap();
    assert_picture_hash(&msg_b, &pic_a.hash);

    // ...and only one file exists on disk.
    let stored_files = count_files_under(ctrl.media.root());
    assert_eq!(
        stored_files, 1,
        "expected the shared PNG to be stored exactly once"
    );
}
