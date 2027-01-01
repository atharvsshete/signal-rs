use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use tempfile::TempDir;

use crate::controller::AppController;
use crate::error::{CoreError, CoreResult};
use crate::models::{
    Chat, ChatKind, Contact, DeliveryStatus, Message, MessageBody, extract_link_preview,
};
use crate::service::IncomingEvent;
use crate::sync::SyncDelta;
use crate::theme::ChatColorPreset;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesktopImportReport {
    pub contacts_imported: usize,
    pub chats_imported: usize,
    pub messages_imported: usize,
    pub avatars_imported: usize,
}

#[derive(Debug, Clone)]
struct MappedConversation {
    chat_id: String,
    title: String,
    is_group: bool,
    peer_id: Option<String>,
}

/// Validates that `sqlcipher_key_hex` is exactly 64 ASCII hexadecimal
/// characters and returns its normalized lowercase form.
fn validate_sqlcipher_key_hex(sqlcipher_key_hex: &str) -> CoreResult<String> {
    let clean = sqlcipher_key_hex.trim();
    if clean.len() != 64 || !clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(CoreError::Storage(
            "SQLCipher key must be exactly 64 hexadecimal characters".into(),
        ));
    }
    Ok(clean.to_ascii_lowercase())
}

/// Reads `<signal_config_dir>/config.json` and returns `Ok(Some(key))` if a
/// plaintext 64-hex `"key"` field is present, or `Ok(None)` if only
/// `"encryptedKey"` (Electron safeStorage) or no plaintext key is present.
pub fn read_signal_desktop_plaintext_key(signal_config_dir: &Path) -> CoreResult<Option<String>> {
    let config_path = signal_config_dir.join("config.json");
    let raw = fs::read_to_string(&config_path)?;
    let value: serde_json::Value = serde_json::from_str(&raw)?;
    if let Some(key) = value.get("key").and_then(serde_json::Value::as_str) {
        let trimmed = key.trim();
        if !trimmed.is_empty() {
            return validate_sqlcipher_key_hex(trimmed).map(Some);
        }
    }
    Ok(None)
}

/// Imports conversations and text messages from a Signal Desktop SQLCipher
/// database without ever opening `source_db_path` read-write.
///
/// The source database (plus optional `-wal` and `-shm` sidecars) is copied
/// into a temporary directory, opened with `SQLITE_OPEN_READ_ONLY`, decrypted
/// via `PRAGMA key = "x'<clean_hex>'"`, mapped into a [`SyncDelta`], and
/// applied to `target` via [`AppController::apply_external_delta`].
pub fn import_signal_desktop_db(
    source_db_path: &Path,
    sqlcipher_key_hex: &str,
    target: &mut AppController,
) -> CoreResult<DesktopImportReport> {
    let clean_hex = validate_sqlcipher_key_hex(sqlcipher_key_hex)?;
    if !source_db_path.is_file() {
        return Err(CoreError::Storage(format!(
            "Signal Desktop database not found: {}",
            source_db_path.display()
        )));
    }

    let tmp_dir = TempDir::new()?;
    let tmp_db_path = copy_db_with_sidecars(source_db_path, tmp_dir.path())?;

    let conn = Connection::open_with_flags(&tmp_db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    conn.execute_batch(&format!("PRAGMA key = \"x'{clean_hex}'\";"))?;
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |row| {
        row.get::<_, i64>(0)
    })
    .map_err(|e| {
        CoreError::Storage(format!(
            "failed to unlock Signal Desktop SQLCipher database: {e}"
        ))
    })?;

    let mut delta = SyncDelta {
        next_cursor: 0,
        ..Default::default()
    };

    let (conv_map, service_id_map) = load_conversations(&conn, &mut delta)?;
    load_messages(&conn, &conv_map, &service_id_map, target, &mut delta)?;

    let sync_report = target.apply_external_delta(delta)?;
    Ok(DesktopImportReport {
        contacts_imported: sync_report.contacts_synced,
        chats_imported: sync_report.chats_synced,
        messages_imported: sync_report.messages_synced,
        avatars_imported: 0,
    })
}

fn copy_db_with_sidecars(source_db_path: &Path, dest_dir: &Path) -> CoreResult<std::path::PathBuf> {
    let dest_db = dest_dir.join("db.sqlite");
    fs::copy(source_db_path, &dest_db)?;

    for suffix in ["-wal", "-shm"] {
        let mut sidecar_os = OsString::from(source_db_path.as_os_str());
        sidecar_os.push(suffix);
        let sidecar_src = Path::new(&sidecar_os);
        if sidecar_src.is_file() {
            let mut dest_os = OsString::from(dest_db.as_os_str());
            dest_os.push(suffix);
            fs::copy(sidecar_src, Path::new(&dest_os))?;
        }
    }

    Ok(dest_db)
}

fn table_columns(conn: &Connection, table: &str) -> CoreResult<HashSet<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info(\"{table}\")"))?;
    let mut rows = stmt.query([])?;
    let mut cols = HashSet::new();
    while let Some(row) = rows.next()? {
        cols.insert(row.get::<_, String>(1)?);
    }
    Ok(cols)
}

fn col_expr(cols: &HashSet<String>, col: &str) -> String {
    if cols.contains(col) {
        format!("\"{col}\"")
    } else {
        "NULL".to_string()
    }
}

fn value_to_nonempty_string(val: ValueRef<'_>) -> Option<String> {
    match val {
        ValueRef::Text(bytes) => {
            let s = std::str::from_utf8(bytes).ok()?.trim();
            if s.is_empty() {
                None
            } else {
                Some(s.to_string())
            }
        }
        ValueRef::Integer(n) => Some(n.to_string()),
        _ => None,
    }
}

fn value_to_raw_string(val: ValueRef<'_>) -> Option<String> {
    match val {
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok().map(str::to_string),
        _ => None,
    }
}

fn value_to_string_or_hex(val: ValueRef<'_>) -> Option<String> {
    match val {
        ValueRef::Text(bytes) => {
            let s = std::str::from_utf8(bytes).ok()?.trim();
            if s.is_empty() {
                None
            } else {
                Some(s.to_string())
            }
        }
        ValueRef::Blob(bytes) if !bytes.is_empty() => {
            let mut hex = String::with_capacity(bytes.len() * 2);
            for b in bytes {
                let _ = write!(&mut hex, "{b:02x}");
            }
            Some(hex)
        }
        _ => None,
    }
}

fn value_to_opt_i64(val: ValueRef<'_>) -> Option<i64> {
    match val {
        ValueRef::Integer(n) => Some(n),
        ValueRef::Real(f) if f.is_finite() => Some(f as i64),
        ValueRef::Text(bytes) => std::str::from_utf8(bytes).ok()?.trim().parse().ok(),
        _ => None,
    }
}

fn avatar_hex_for_id(id: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in id.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let presets = ChatColorPreset::ALL;
    presets[(hash as usize) % presets.len()].hex().to_string()
}

fn pick_direct_display_name(
    profile_full_name: Option<&str>,
    profile_name: Option<&str>,
    profile_family_name: Option<&str>,
    name: Option<&str>,
    e164: Option<&str>,
    service_id: Option<&str>,
    fallback_id: &str,
) -> String {
    if let Some(full) = profile_full_name {
        return full.to_string();
    }
    match (profile_name, profile_family_name) {
        (Some(first), Some(last)) => return format!("{first} {last}"),
        (Some(first), None) => return first.to_string(),
        _ => {}
    }
    name.or(e164)
        .or(service_id)
        .unwrap_or(fallback_id)
        .to_string()
}

#[allow(clippy::type_complexity)]
fn load_conversations(
    conn: &Connection,
    delta: &mut SyncDelta,
) -> CoreResult<(
    HashMap<String, MappedConversation>,
    HashMap<String, (String, String)>,
)> {
    let cols = table_columns(conn, "conversations")?;
    if !cols.contains("id") {
        return Ok((HashMap::new(), HashMap::new()));
    }

    let sql = format!(
        "SELECT {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {} FROM conversations",
        col_expr(&cols, "id"),
        col_expr(&cols, "e164"),
        col_expr(&cols, "serviceId"),
        col_expr(&cols, "groupId"),
        col_expr(&cols, "type"),
        col_expr(&cols, "name"),
        col_expr(&cols, "profileName"),
        col_expr(&cols, "profileFullName"),
        col_expr(&cols, "profileFamilyName"),
        col_expr(&cols, "unreadCount"),
        col_expr(&cols, "isArchived"),
        col_expr(&cols, "isPinned"),
        col_expr(&cols, "active_at"),
    );

    let mut conv_map = HashMap::new();
    let mut service_id_map = HashMap::new();
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query([])?;

    while let Some(row) = rows.next()? {
        let Some(desktop_id) = value_to_nonempty_string(row.get_ref(0)?) else {
            continue;
        };
        let e164 = value_to_nonempty_string(row.get_ref(1)?);
        let service_id = value_to_nonempty_string(row.get_ref(2)?);
        let group_id = value_to_string_or_hex(row.get_ref(3)?);
        let conv_type = value_to_nonempty_string(row.get_ref(4)?);
        let name = value_to_nonempty_string(row.get_ref(5)?);
        let profile_name = value_to_nonempty_string(row.get_ref(6)?);
        let profile_full_name = value_to_nonempty_string(row.get_ref(7)?);
        let profile_family_name = value_to_nonempty_string(row.get_ref(8)?);
        let unread_count = value_to_opt_i64(row.get_ref(9)?)
            .unwrap_or(0)
            .clamp(0, i64::from(u32::MAX)) as u32;
        let archived = value_to_opt_i64(row.get_ref(10)?).unwrap_or(0) != 0;
        let pinned = value_to_opt_i64(row.get_ref(11)?).unwrap_or(0) != 0;
        let active_at = value_to_opt_i64(row.get_ref(12)?);

        let is_group = match conv_type.as_deref() {
            Some("group") => true,
            Some("private") => false,
            _ => group_id.is_some(),
        };

        let chat_id = if is_group {
            match &group_id {
                Some(gid) => format!("sig-grp:{gid}"),
                None => format!("desktop:{desktop_id}"),
            }
        } else {
            match &service_id {
                Some(sid) => format!("sig-dm:{sid}"),
                None => format!("desktop:{desktop_id}"),
            }
        };

        let avatar_hex = avatar_hex_for_id(&chat_id);

        let (title, kind, peer_id) = if is_group {
            let title = name
                .clone()
                .or(profile_full_name.clone())
                .or(profile_name.clone())
                .or(group_id.clone())
                .unwrap_or_else(|| desktop_id.clone());
            (
                title,
                ChatKind::Group {
                    member_ids: Vec::new(),
                },
                None,
            )
        } else {
            let title = pick_direct_display_name(
                profile_full_name.as_deref(),
                profile_name.as_deref(),
                profile_family_name.as_deref(),
                name.as_deref(),
                e164.as_deref(),
                service_id.as_deref(),
                &desktop_id,
            );
            let peer_id = service_id
                .clone()
                .or_else(|| e164.clone())
                .unwrap_or_else(|| desktop_id.clone());
            if let Some(sid) = &service_id {
                service_id_map.insert(sid.clone(), (peer_id.clone(), title.clone()));
            }
            delta.contacts.push(Contact {
                id: peer_id.clone(),
                name: title.clone(),
                phone_number: e164,
                avatar_hex: avatar_hex.clone(),
                is_self: false,
                blocked: false,
            });
            (
                title,
                ChatKind::Direct {
                    peer_id: peer_id.clone(),
                },
                Some(peer_id),
            )
        };

        delta.chats.push(Chat {
            id: chat_id.clone(),
            title: title.clone(),
            kind,
            unread_count,
            last_message_preview: None,
            last_message_at: active_at,
            avatar_hex,
            pinned,
            muted: false,
            archived,
            disappearing_timer_secs: None,
        });

        conv_map.insert(
            desktop_id,
            MappedConversation {
                chat_id,
                title,
                is_group,
                peer_id,
            },
        );
    }

    Ok((conv_map, service_id_map))
}

fn load_messages(
    conn: &Connection,
    conv_map: &HashMap<String, MappedConversation>,
    service_id_map: &HashMap<String, (String, String)>,
    target: &AppController,
    delta: &mut SyncDelta,
) -> CoreResult<()> {
    let cols = table_columns(conn, "messages")?;
    if !cols.contains("id")
        || !cols.contains("conversationId")
        || !cols.contains("type")
        || !cols.contains("body")
    {
        return Ok(());
    }

    let order_clause = if cols.contains("sent_at") {
        " ORDER BY \"sent_at\" ASC, \"id\" ASC"
    } else {
        " ORDER BY \"id\" ASC"
    };

    let sql = format!(
        "SELECT {}, {}, {}, {}, {}, {}, {} FROM messages{order_clause}",
        col_expr(&cols, "id"),
        col_expr(&cols, "conversationId"),
        col_expr(&cols, "sent_at"),
        col_expr(&cols, "type"),
        col_expr(&cols, "body"),
        col_expr(&cols, "sourceServiceId"),
        col_expr(&cols, "hasAttachments"),
    );

    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query([])?;

    while let Some(row) = rows.next()? {
        let Some(msg_id) = value_to_nonempty_string(row.get_ref(0)?) else {
            continue;
        };
        let Some(conv_id) = value_to_nonempty_string(row.get_ref(1)?) else {
            continue;
        };
        let Some(conv) = conv_map.get(&conv_id) else {
            continue;
        };
        let timestamp_ms = value_to_opt_i64(row.get_ref(2)?).unwrap_or(0);
        let Some(msg_type) = value_to_nonempty_string(row.get_ref(3)?) else {
            continue;
        };
        let is_outgoing = match msg_type.as_str() {
            "outgoing" => true,
            "incoming" => false,
            _ => continue,
        };
        let Some(body_text) = value_to_raw_string(row.get_ref(4)?) else {
            continue;
        };
        if body_text.trim().is_empty() {
            continue;
        }
        let source_service_id = value_to_nonempty_string(row.get_ref(5)?);
        let _has_attachments = value_to_opt_i64(row.get_ref(6)?).unwrap_or(0) != 0;

        let (sender_id, sender_name, status) = if is_outgoing {
            (
                target.self_contact.id.clone(),
                target.self_contact.name.clone(),
                DeliveryStatus::Sent,
            )
        } else if let Some(sid) = &source_service_id
            && let Some((id, name)) = service_id_map.get(sid)
        {
            (id.clone(), name.clone(), DeliveryStatus::Delivered)
        } else if !conv.is_group {
            (
                conv.peer_id.clone().unwrap_or_else(|| conv.chat_id.clone()),
                conv.title.clone(),
                DeliveryStatus::Delivered,
            )
        } else {
            let sid = source_service_id.unwrap_or_else(|| "unknown".to_string());
            (sid.clone(), sid, DeliveryStatus::Delivered)
        };

        let body = MessageBody::Text(body_text);
        let link_preview = extract_link_preview(&body);
        delta.events.push(IncomingEvent::MessageReceived(Message {
            id: format!("desktop:{msg_id}"),
            chat_id: conv.chat_id.clone(),
            sender_id,
            sender_name,
            timestamp_ms,
            body,
            reactions: Vec::new(),
            status,
            is_outgoing,
            reply_to: None,
            edited_at_ms: None,
            deleted: false,
            expires_at_ms: None,
            forwarded: false,
            link_preview,
        }));
    }

    Ok(())
}

/// Decrypts an Electron `safeStorage` hex-encoded `encryptedKey` using
/// Chromium's Linux `os_crypt` format (`v10` = `"peanuts"`, `v11` = OS keyring
/// password; PBKDF2-HMAC-SHA1 1 iteration, salt `"saltysalt"`, AES-128-CBC with
/// 16-byte ASCII space IV and PKCS#7 padding).
pub fn decrypt_electron_safe_storage(
    encrypted_hex: &str,
    keyring_password: Option<&str>,
) -> CoreResult<String> {
    use aes::Aes128;
    use aes::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
    use pbkdf2::pbkdf2_hmac;
    use sha1::Sha1;

    let raw = hex::decode(encrypted_hex.trim())
        .map_err(|e| CoreError::Storage(format!("invalid encryptedKey hex: {e}")))?;
    if raw.len() <= 3 {
        return Err(CoreError::Storage(
            "encryptedKey payload is too short".into(),
        ));
    }
    let password_bytes: &[u8] = match &raw[..3] {
        b"v10" => b"peanuts",
        b"v11" => keyring_password
            .map(str::as_bytes)
            .ok_or_else(|| CoreError::Storage("OS keyring password required for v11 key".into()))?,
        prefix => {
            return Err(CoreError::Storage(format!(
                "unsupported Electron safeStorage prefix: {:?}",
                String::from_utf8_lossy(prefix)
            )));
        }
    };

    let mut aes_key = [0u8; 16];
    pbkdf2_hmac::<Sha1>(password_bytes, b"saltysalt", 1, &mut aes_key);
    let iv = [0x20u8; 16];
    let mut buf = raw[3..].to_vec();
    let plaintext = cbc::Decryptor::<Aes128>::new(&aes_key.into(), &iv.into())
        .decrypt_padded::<Pkcs7>(&mut buf)
        .map_err(|_| {
            CoreError::Storage(
                "failed to decrypt Signal Desktop encryptedKey (wrong keyring password)".into(),
            )
        })?;
    let key_str = std::str::from_utf8(plaintext)
        .map_err(|e| CoreError::Storage(format!("decrypted key is not valid UTF-8: {e}")))?;
    validate_sqlcipher_key_hex(key_str)
}

/// Automatically resolves the 64-hex SQLCipher key from a Signal Desktop config
/// directory (`~/.config/Signal`), supporting plaintext `"key"`, `v10`
/// safeStorage, and Linux Secret Service (`v11` via `secret-tool`).
pub fn resolve_signal_desktop_key(signal_config_dir: &Path) -> CoreResult<String> {
    if let Some(plain) = read_signal_desktop_plaintext_key(signal_config_dir)? {
        return Ok(plain);
    }
    let config_path = signal_config_dir.join("config.json");
    let raw = fs::read_to_string(&config_path)?;
    let parsed: serde_json::Value = serde_json::from_str(&raw)
        .map_err(|e| CoreError::Storage(format!("invalid Signal Desktop config.json: {e}")))?;
    let encrypted_hex = parsed
        .get("encryptedKey")
        .and_then(|v| v.as_str())
        .ok_or_else(|| {
            CoreError::Storage(
                "Signal Desktop config.json has neither 'key' nor 'encryptedKey'".into(),
            )
        })?;

    if encrypted_hex.starts_with("763130") {
        // Hex for "v10"
        return decrypt_electron_safe_storage(encrypted_hex, None);
    }

    let password = lookup_linux_keyring_password().ok_or_else(|| {
        CoreError::Storage(
            "Could not retrieve Signal Safe Storage password from OS keyring (secret-tool)".into(),
        )
    })?;
    decrypt_electron_safe_storage(encrypted_hex, Some(&password))
}

fn lookup_linux_keyring_password() -> Option<String> {
    let queries: &[&[&str]] = &[
        &["lookup", "application", "Signal"],
        &[
            "lookup",
            "xdg:schema",
            "chrome_libsecret_os_crypt_password_v2",
            "application",
            "Signal",
        ],
        &["lookup", "application", "signal-desktop"],
    ];
    for args in queries {
        if let Ok(out) = std::process::Command::new("secret-tool")
            .args(*args)
            .output()
            && out.status.success()
        {
            let secret = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !secret.is_empty() {
                return Some(secret);
            }
        }
    }
    None
}

#[cfg(test)]
mod safe_storage_tests {
    use super::*;
    use aes::Aes128;
    use aes::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
    use pbkdf2::pbkdf2_hmac;
    use sha1::Sha1;

    fn encrypt_test_key(key_hex: &str, prefix: &[u8; 3], password: &[u8]) -> String {
        let mut aes_key = [0u8; 16];
        pbkdf2_hmac::<Sha1>(password, b"saltysalt", 1, &mut aes_key);
        let iv = [0x20u8; 16];
        let pt = key_hex.as_bytes();
        let mut buf = vec![0u8; pt.len() + 16];
        buf[..pt.len()].copy_from_slice(pt);
        let ct = cbc::Encryptor::<Aes128>::new(&aes_key.into(), &iv.into())
            .encrypt_padded::<Pkcs7>(&mut buf, pt.len())
            .expect("encrypt");
        let mut full = prefix.to_vec();
        full.extend_from_slice(ct);
        hex::encode(full)
    }

    #[test]
    fn decrypts_v10_and_v11_electron_safe_storage_keys() {
        let expected = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

        let v10_hex = encrypt_test_key(expected, b"v10", b"peanuts");
        assert_eq!(
            decrypt_electron_safe_storage(&v10_hex, None).unwrap(),
            expected
        );

        let v11_hex = encrypt_test_key(expected, b"v11", b"my-gnome-keyring-secret");
        assert_eq!(
            decrypt_electron_safe_storage(&v11_hex, Some("my-gnome-keyring-secret")).unwrap(),
            expected
        );
        assert!(decrypt_electron_safe_storage(&v11_hex, Some("wrong-secret")).is_err());
    }
}
