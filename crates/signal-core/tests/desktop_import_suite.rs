use std::fs;
use std::path::Path;

use rusqlite::{Connection, params};
use signal_core::{
    AppController, ChatKind, CoreError, DesktopImportReport, import_signal_desktop_db,
    load_or_create_db_key, read_signal_desktop_plaintext_key,
};
use tempfile::TempDir;

const TEST_KEY_HEX: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const WRONG_KEY_HEX: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

fn create_mock_signal_desktop_db(path: &Path, key_hex: &str) {
    let conn = Connection::open(path).expect("open mock desktop db");
    conn.execute_batch(&format!(
        "
        PRAGMA key = \"x'{key_hex}'\";
        PRAGMA journal_mode = DELETE;

        CREATE TABLE conversations (
            id TEXT PRIMARY KEY,
            e164 TEXT,
            serviceId TEXT,
            groupId TEXT,
            type TEXT,
            name TEXT,
            profileName TEXT,
            profileFullName TEXT,
            profileFamilyName TEXT,
            unreadCount INTEGER,
            isArchived INTEGER,
            isPinned INTEGER,
            active_at INTEGER
        );

        CREATE TABLE messages (
            id TEXT PRIMARY KEY,
            conversationId TEXT,
            sent_at INTEGER,
            type TEXT,
            body TEXT,
            sourceServiceId TEXT,
            hasAttachments INTEGER
        );
        "
    ))
    .expect("create mock schema");

    // 1:1 direct chat with serviceId
    conn.execute(
        "INSERT INTO conversations
            (id, e164, serviceId, groupId, type, name, profileName, profileFullName, profileFamilyName, unreadCount, isArchived, isPinned, active_at)
         VALUES (?1, ?2, ?3, NULL, 'private', NULL, 'Alice', 'Alice Lovelace', 'Lovelace', 2, 0, 1, 1700000002000)",
        params!["conv-alice", "+15550001111", "svc-alice-uuid"],
    )
    .expect("insert alice");

    // 1:1 direct chat without serviceId (falls back to desktop:<id>)
    conn.execute(
        "INSERT INTO conversations
            (id, e164, serviceId, groupId, type, name, profileName, profileFullName, profileFamilyName, unreadCount, isArchived, isPinned, active_at)
         VALUES (?1, ?2, NULL, NULL, 'private', 'Bob Legacy', NULL, NULL, NULL, 0, 1, 0, 1700000000500)",
        params!["conv-bob-legacy", "+15550002222"],
    )
    .expect("insert bob legacy");

    // Group chat with groupId
    conn.execute(
        "INSERT INTO conversations
            (id, e164, serviceId, groupId, type, name, profileName, profileFullName, profileFamilyName, unreadCount, isArchived, isPinned, active_at)
         VALUES (?1, NULL, NULL, ?2, 'group', 'Rustaceans', NULL, NULL, NULL, 1, 0, 0, 1700000004000)",
        params!["conv-group-rust", "grp-rust-abc123"],
    )
    .expect("insert group");

    // Messages: incoming & outgoing with non-empty bodies
    conn.execute(
        "INSERT INTO messages (id, conversationId, sent_at, type, body, sourceServiceId, hasAttachments)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            "m-1",
            "conv-alice",
            1700000001000_i64,
            "incoming",
            "Hello from Signal Desktop encryption!",
            "svc-alice-uuid",
            0
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO messages (id, conversationId, sent_at, type, body, sourceServiceId, hasAttachments)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            "m-2",
            "conv-alice",
            1700000002000_i64,
            "outgoing",
            "Replying seamlessly in native signal-rs",
            Option::<String>::None,
            0
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO messages (id, conversationId, sent_at, type, body, sourceServiceId, hasAttachments)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            "m-3",
            "conv-group-rust",
            1700000003000_i64,
            "incoming",
            "Borrow checker approves this importer",
            "svc-alice-uuid",
            0
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO messages (id, conversationId, sent_at, type, body, sourceServiceId, hasAttachments)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            "m-4",
            "conv-bob-legacy",
            1700000000500_i64,
            "incoming",
            "Legacy thread ping",
            Option::<String>::None,
            0
        ],
    )
    .unwrap();

    // Should be skipped: empty body, whitespace body, non-message type, orphan conversation
    conn.execute(
        "INSERT INTO messages (id, conversationId, sent_at, type, body, sourceServiceId, hasAttachments)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params!["m-empty", "conv-alice", 1700000002500_i64, "incoming", "", "svc-alice-uuid", 1],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO messages (id, conversationId, sent_at, type, body, sourceServiceId, hasAttachments)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params!["m-ws", "conv-alice", 1700000002600_i64, "outgoing", "   \n\t ", Option::<String>::None, 0],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO messages (id, conversationId, sent_at, type, body, sourceServiceId, hasAttachments)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params!["m-sys", "conv-group-rust", 1700000003500_i64, "group-v2-change", "ignored event", Option::<String>::None, 0],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO messages (id, conversationId, sent_at, type, body, sourceServiceId, hasAttachments)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params!["m-orphan", "conv-does-not-exist", 1700000003600_i64, "incoming", "orphan msg", Option::<String>::None, 0],
    )
    .unwrap();
}

#[test]
fn imports_encrypted_signal_desktop_db_into_encrypted_controller() {
    let src_dir = TempDir::new().unwrap();
    let dst_dir = TempDir::new().unwrap();

    let src_db = src_dir.path().join("db.sqlite");
    create_mock_signal_desktop_db(&src_db, TEST_KEY_HEX);
    let bytes_before = fs::read(&src_db).unwrap();
    let mtime_before = fs::metadata(&src_db).unwrap().modified().unwrap();

    let target_key = load_or_create_db_key(dst_dir.path()).unwrap();
    let mut controller =
        AppController::open_encrypted_persistent(dst_dir.path(), &target_key).unwrap();

    let report = import_signal_desktop_db(&src_db, TEST_KEY_HEX, &mut controller).unwrap();
    assert_eq!(
        report,
        DesktopImportReport {
            contacts_imported: 2,
            chats_imported: 3,
            messages_imported: 4,
            avatars_imported: 0,
        }
    );

    // Source DB must remain completely untouched
    let bytes_after = fs::read(&src_db).unwrap();
    let mtime_after = fs::metadata(&src_db).unwrap().modified().unwrap();
    assert_eq!(bytes_before, bytes_after);
    assert_eq!(mtime_before, mtime_after);

    // Verify mapped chat IDs and metadata
    let chats = controller.chats().unwrap();
    let alice = chats
        .iter()
        .find(|c| c.id == "sig-dm:svc-alice-uuid")
        .expect("alice DM chat");
    assert_eq!(alice.title, "Alice Lovelace");
    assert!(alice.pinned);
    assert!(!alice.archived);
    assert!(matches!(
        &alice.kind,
        ChatKind::Direct { peer_id } if peer_id == "svc-alice-uuid"
    ));

    let bob_legacy = chats
        .iter()
        .find(|c| c.id == "desktop:conv-bob-legacy")
        .expect("fallback desktop chat");
    assert_eq!(bob_legacy.title, "Bob Legacy");
    assert!(bob_legacy.archived);

    let group = chats
        .iter()
        .find(|c| c.id == "sig-grp:grp-rust-abc123")
        .expect("group chat");
    assert_eq!(group.title, "Rustaceans");
    assert!(group.is_group());

    // Verify messages, timestamps, directions, and sender names
    let alice_msgs = controller
        .store
        .list_messages("sig-dm:svc-alice-uuid")
        .unwrap();
    assert_eq!(alice_msgs.len(), 2);
    assert_eq!(alice_msgs[0].timestamp_ms, 1700000001000);
    assert!(!alice_msgs[0].is_outgoing);
    assert_eq!(alice_msgs[0].sender_name, "Alice Lovelace");
    assert_eq!(alice_msgs[1].timestamp_ms, 1700000002000);
    assert!(alice_msgs[1].is_outgoing);
    assert_eq!(alice_msgs[1].sender_id, controller.self_contact.id);

    let group_msgs = controller
        .store
        .list_messages("sig-grp:grp-rust-abc123")
        .unwrap();
    assert_eq!(group_msgs.len(), 1);
    assert_eq!(group_msgs[0].sender_name, "Alice Lovelace");
    assert_eq!(group_msgs[0].sender_id, "svc-alice-uuid");
    assert!(!group_msgs[0].is_outgoing);

    // Verify FTS5 search finds imported messages across direct and group chats
    controller.set_search_query("encryption").unwrap();
    assert_eq!(controller.search_results.len(), 1);
    assert_eq!(
        controller.search_results[0].chat_id,
        "sig-dm:svc-alice-uuid"
    );

    controller.set_search_query("seamlessly").unwrap();
    assert_eq!(controller.search_results.len(), 1);
    assert_eq!(
        controller.search_results[0].chat_id,
        "sig-dm:svc-alice-uuid"
    );

    controller.set_search_query("Borrow checker").unwrap();
    assert_eq!(controller.search_results.len(), 1);
    assert_eq!(
        controller.search_results[0].chat_id,
        "sig-grp:grp-rust-abc123"
    );

    controller.set_search_query("Legacy thread").unwrap();
    assert_eq!(controller.search_results.len(), 1);
    assert_eq!(
        controller.search_results[0].chat_id,
        "desktop:conv-bob-legacy"
    );

    // Re-importing the same DB must not duplicate messages
    let second_report = import_signal_desktop_db(&src_db, TEST_KEY_HEX, &mut controller).unwrap();
    assert_eq!(second_report.messages_imported, 0);
}

#[test]
fn handles_missing_optional_columns_gracefully() {
    let src_dir = TempDir::new().unwrap();
    let dst_dir = TempDir::new().unwrap();
    let src_db = src_dir.path().join("minimal.sqlite");

    let conn = Connection::open(&src_db).unwrap();
    conn.execute_batch(&format!(
        "
        PRAGMA key = \"x'{TEST_KEY_HEX}'\";
        CREATE TABLE conversations (
            id TEXT PRIMARY KEY,
            type TEXT,
            name TEXT
        );
        CREATE TABLE messages (
            id TEXT PRIMARY KEY,
            conversationId TEXT,
            sent_at INTEGER,
            type TEXT,
            body TEXT
        );
        INSERT INTO conversations (id, type, name) VALUES ('c1', 'private', 'Minimal Peer');
        INSERT INTO messages (id, conversationId, sent_at, type, body) VALUES ('msg1', 'c1', 1700000000000, 'incoming', 'Works without optional columns');
        "
    ))
    .unwrap();
    drop(conn);

    let mut controller = AppController::new_in_memory(dst_dir.path().join("media")).unwrap();
    let report = import_signal_desktop_db(&src_db, TEST_KEY_HEX, &mut controller).unwrap();
    assert_eq!(report.contacts_imported, 1);
    assert_eq!(report.chats_imported, 1);
    assert_eq!(report.messages_imported, 1);

    controller.set_search_query("optional columns").unwrap();
    assert_eq!(controller.search_results.len(), 1);
    assert_eq!(controller.search_results[0].chat_id, "desktop:c1");
}

#[test]
fn handles_blob_group_id_as_hex() {
    let src_dir = TempDir::new().unwrap();
    let dst_dir = TempDir::new().unwrap();
    let src_db = src_dir.path().join("blob_group.sqlite");

    let conn = Connection::open(&src_db).unwrap();
    conn.execute_batch(&format!(
        "
        PRAGMA key = \"x'{TEST_KEY_HEX}'\";
        CREATE TABLE conversations (
            id TEXT PRIMARY KEY,
            groupId BLOB,
            type TEXT,
            name TEXT
        );
        CREATE TABLE messages (
            id TEXT PRIMARY KEY,
            conversationId TEXT,
            sent_at INTEGER,
            type TEXT,
            body TEXT
        );
        "
    ))
    .unwrap();
    conn.execute(
        "INSERT INTO conversations (id, groupId, type, name) VALUES (?1, ?2, 'group', 'Blob Group')",
        params!["cg1", &[0xde_u8, 0xad, 0xbe, 0xef][..]],
    )
    .unwrap();
    drop(conn);

    let mut controller = AppController::new_in_memory(dst_dir.path().join("media")).unwrap();
    let report = import_signal_desktop_db(&src_db, TEST_KEY_HEX, &mut controller).unwrap();
    assert_eq!(report.chats_imported, 1);
    assert_eq!(report.contacts_imported, 0);

    let chats = controller.chats().unwrap();
    assert!(chats.iter().any(|c| c.id == "sig-grp:deadbeef"));
}

#[test]
fn copies_wal_and_shm_sidecars_without_modifying_source() {
    let src_dir = TempDir::new().unwrap();
    let dst_dir = TempDir::new().unwrap();
    let src_db = src_dir.path().join("db.sqlite");

    let conn = Connection::open(&src_db).unwrap();
    conn.execute_batch(&format!(
        "
        PRAGMA key = \"x'{TEST_KEY_HEX}'\";
        PRAGMA journal_mode = WAL;
        CREATE TABLE conversations (
            id TEXT PRIMARY KEY,
            serviceId TEXT,
            type TEXT,
            name TEXT
        );
        CREATE TABLE messages (
            id TEXT PRIMARY KEY,
            conversationId TEXT,
            sent_at INTEGER,
            type TEXT,
            body TEXT
        );
        INSERT INTO conversations (id, serviceId, type, name) VALUES ('c-wal', 'svc-wal', 'private', 'WAL Peer');
        INSERT INTO messages (id, conversationId, sent_at, type, body) VALUES ('m-wal', 'c-wal', 1700000010000, 'incoming', 'Still living in the WAL frame');
        "
    ))
    .unwrap();

    // Keep `conn` open so the WAL sidecar remains present on disk
    let wal_path = src_dir.path().join("db.sqlite-wal");
    assert!(wal_path.exists(), "expected WAL sidecar to exist");
    let wal_before = fs::read(&wal_path).unwrap();

    let mut controller = AppController::new_in_memory(dst_dir.path().join("media")).unwrap();
    let report = import_signal_desktop_db(&src_db, TEST_KEY_HEX, &mut controller).unwrap();
    assert_eq!(report.chats_imported, 1);
    assert_eq!(report.messages_imported, 1);

    assert_eq!(wal_before, fs::read(&wal_path).unwrap());
    controller.set_search_query("WAL frame").unwrap();
    assert_eq!(controller.search_results.len(), 1);
    drop(conn);
}

#[test]
fn rejects_wrong_key_and_invalid_key_format() {
    let src_dir = TempDir::new().unwrap();
    let dst_dir = TempDir::new().unwrap();
    let src_db = src_dir.path().join("db.sqlite");
    create_mock_signal_desktop_db(&src_db, TEST_KEY_HEX);

    let mut controller = AppController::new_in_memory(dst_dir.path().join("media")).unwrap();

    // Too short
    let err = import_signal_desktop_db(&src_db, "deadbeef", &mut controller).unwrap_err();
    assert!(matches!(err, CoreError::Storage(_)));

    // 64 chars but non-hex
    let non_hex = format!("{}zz", &TEST_KEY_HEX[..62]);
    let err = import_signal_desktop_db(&src_db, &non_hex, &mut controller).unwrap_err();
    assert!(matches!(err, CoreError::Storage(_)));

    // Valid format, wrong key
    let err = import_signal_desktop_db(&src_db, WRONG_KEY_HEX, &mut controller).unwrap_err();
    assert!(matches!(err, CoreError::Storage(_)));
}

#[test]
fn reads_plaintext_key_and_returns_none_for_encrypted_key_config() {
    let plain_dir = TempDir::new().unwrap();
    fs::write(
        plain_dir.path().join("config.json"),
        format!(r#"{{"key": "{TEST_KEY_HEX}"}}"#),
    )
    .unwrap();
    assert_eq!(
        read_signal_desktop_plaintext_key(plain_dir.path()).unwrap(),
        Some(TEST_KEY_HEX.to_string())
    );

    let enc_dir = TempDir::new().unwrap();
    fs::write(
        enc_dir.path().join("config.json"),
        r#"{"encryptedKey": "763131abcdef..."}"#,
    )
    .unwrap();
    assert_eq!(
        read_signal_desktop_plaintext_key(enc_dir.path()).unwrap(),
        None
    );

    let bad_dir = TempDir::new().unwrap();
    fs::write(
        bad_dir.path().join("config.json"),
        r#"{"key": "not-a-valid-hex-key"}"#,
    )
    .unwrap();
    let err = read_signal_desktop_plaintext_key(bad_dir.path()).unwrap_err();
    assert!(matches!(err, CoreError::Storage(_)));
}
