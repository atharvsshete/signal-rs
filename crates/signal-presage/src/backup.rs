use std::collections::{HashMap, HashSet};

use libsignal_account_keys::BackupKey;
use libsignal_core::Aci;
use libsignal_message_backup::BackupReader;
use libsignal_message_backup::backup::{CompletedBackup, Purpose, Store, serialize};
use libsignal_message_backup::frame::CursorFactory;
use libsignal_message_backup::key::MessageBackupKey;
use serde_json::Value;
use signal_core::{
    Chat, ChatKind, Contact, DeliveryStatus, IncomingEvent, Message, MessageBody, SyncDelta,
};

use crate::{chat_id_for_contact, chat_id_for_group};

/// Derives the `MessageBackupKey` used to decrypt a Signal `DeviceTransfer` backup archive.
pub fn derive_transfer_backup_key(
    ephemeral_backup_key: [u8; 32],
    aci_str: &str,
) -> Result<MessageBackupKey, String> {
    let trimmed = aci_str.trim();
    let aci = Aci::parse_from_service_id_string(trimmed)
        .ok_or_else(|| format!("invalid ACI UUID: {aci_str}"))?;
    let backup_key: BackupKey = BackupKey(ephemeral_backup_key);
    let backup_id = backup_key.derive_backup_id(&aci);
    Ok(MessageBackupKey::derive(&backup_key, &backup_id, None))
}

/// Decrypts, verifies the HMAC of, decompresses, and parses a Signal `Backup.proto`
/// `DeviceTransfer` archive into a `signal_core::SyncDelta`.
pub async fn import_encrypted_transfer_archive(
    archive_bytes: Vec<u8>,
    ephemeral_backup_key: [u8; 32],
    aci_str: &str,
    starting_cursor: u64,
) -> Result<SyncDelta, String> {
    let key = derive_transfer_backup_key(ephemeral_backup_key, aci_str)?;
    let reader = BackupReader::new_encrypted_compressed(
        &key,
        CursorFactory::new(&archive_bytes),
        Purpose::DeviceTransfer,
    )
    .await
    .map_err(|err| format!("failed to open encrypted transfer archive: {err}"))?;

    let completed: CompletedBackup<Store> = reader
        .read_all()
        .await
        .result
        .map_err(|err| format!("failed to read encrypted transfer archive: {err}"))?;

    let serializable = serialize::Backup::from(completed);
    let value = serde_json::to_value(&serializable)
        .map_err(|err| format!("failed to convert backup archive: {err}"))?;

    Ok(extract_sync_delta_from_backup_json(
        &value,
        aci_str.trim(),
        starting_cursor,
    ))
}

fn non_empty_str(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn format_name_pair(given: Option<&str>, family: Option<&str>) -> Option<String> {
    let parts: Vec<&str> = [given, family]
        .into_iter()
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" "))
    }
}

fn contact_phone(contact: &Value) -> Option<String> {
    contact
        .get("e164")
        .and_then(Value::as_u64)
        .map(|num| format!("+{num}"))
}

fn contact_sid(contact: &Value) -> Option<String> {
    non_empty_str(contact.get("aci"))
        .or_else(|| non_empty_str(contact.get("pni")))
        .map(str::to_string)
        .or_else(|| contact_phone(contact))
}

fn contact_display_name(contact: &Value, fallback_sid: &str) -> String {
    if let Some(nick) = contact.get("nickname").and_then(|v| {
        format_name_pair(
            v.get("given_name").and_then(Value::as_str),
            v.get("family_name").and_then(Value::as_str),
        )
    }) {
        return nick;
    }
    if let Some(profile) = format_name_pair(
        contact.get("profile_given_name").and_then(Value::as_str),
        contact.get("profile_family_name").and_then(Value::as_str),
    ) {
        return profile;
    }
    if let Some(system) = format_name_pair(
        contact.get("system_given_name").and_then(Value::as_str),
        contact.get("system_family_name").and_then(Value::as_str),
    ) {
        return system;
    }
    if let Some(system_nick) = non_empty_str(contact.get("system_nickname")) {
        return system_nick.to_string();
    }
    if let Some(shared) = contact.get("shared_name").and_then(|v| {
        format_name_pair(
            v.get("given_name").and_then(Value::as_str),
            v.get("family_name").and_then(Value::as_str),
        )
    }) {
        return shared;
    }
    if let Some(username) = non_empty_str(contact.get("username")) {
        return username.to_string();
    }
    if let Some(phone) = contact_phone(contact) {
        return phone;
    }
    fallback_sid.to_string()
}

fn parse_group_master_key(group: &Value) -> Option<[u8; 32]> {
    let hex_key = non_empty_str(group.get("master_key"))?;
    hex::decode(hex_key).ok()?.try_into().ok()
}

fn group_title(group: &Value) -> String {
    non_empty_str(group.get("snapshot").and_then(|s| s.get("title")))
        .unwrap_or("Signal Group")
        .to_string()
}

fn group_member_ids(group: &Value) -> Vec<String> {
    group
        .get("snapshot")
        .and_then(|s| s.get("members"))
        .and_then(Value::as_array)
        .map(|members| {
            members
                .iter()
                .filter_map(|m| non_empty_str(m.get("user_id")))
                .map(|uid| format!("sig-user:{uid}"))
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn extract_sync_delta_from_backup_json(
    backup: &Value,
    self_aci: &str,
    starting_cursor: u64,
) -> SyncDelta {
    let mut delta = SyncDelta {
        next_cursor: starting_cursor,
        ..Default::default()
    };
    let mut contact_names: HashMap<String, String> = HashMap::new();
    let mut seen_contacts: HashSet<String> = HashSet::new();

    if let Some(recipients) = backup.get("recipients").and_then(Value::as_array) {
        for recipient in recipients {
            let Some(contact) = recipient.get("Contact") else {
                continue;
            };
            let Some(sid) = contact_sid(contact) else {
                continue;
            };
            if !seen_contacts.insert(sid.clone()) {
                continue;
            }
            let name = contact_display_name(contact, &sid);
            contact_names.insert(sid.clone(), name.clone());
            delta.contacts.push(Contact {
                id: format!("sig-user:{sid}"),
                name,
                phone_number: contact_phone(contact),
                avatar_hex: "#2C6BED".into(),
                is_self: false,
                blocked: contact
                    .get("blocked")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
        }
    }

    if let Some(chats) = backup.get("chats").and_then(Value::as_array) {
        for chat in chats {
            let Some(recipient) = chat.get("recipient") else {
                continue;
            };
            let (chat_id, title, kind, avatar_hex) = if let Some(contact) = recipient.get("Contact")
            {
                let Some(sid) = contact_sid(contact) else {
                    continue;
                };
                let display_name = contact_names
                    .get(&sid)
                    .cloned()
                    .unwrap_or_else(|| contact_display_name(contact, &sid));
                let contact_id = format!("sig-user:{sid}");
                (
                    chat_id_for_contact(&sid),
                    display_name,
                    ChatKind::Direct {
                        peer_id: contact_id,
                    },
                    "#2C6BED".to_string(),
                )
            } else if let Some(group) = recipient.get("Group") {
                let Some(master_key) = parse_group_master_key(group) else {
                    continue;
                };
                (
                    chat_id_for_group(&master_key),
                    group_title(group),
                    ChatKind::Group {
                        member_ids: group_member_ids(group),
                    },
                    "#5856D6".to_string(),
                )
            } else if recipient.get("Self_").is_some() {
                (
                    chat_id_for_contact(self_aci),
                    "Note to Self".to_string(),
                    ChatKind::Direct {
                        peer_id: "me".to_string(),
                    },
                    "#2C6BED".to_string(),
                )
            } else {
                continue;
            };

            let mut last_message_preview: Option<String> = None;
            let mut last_message_at: Option<i64> = None;

            if let Some(items) = chat.get("items").and_then(Value::as_array) {
                for item in items {
                    let Some(text) = item
                        .get("message")
                        .and_then(|m| m.get("Standard"))
                        .and_then(|s| s.get("text"))
                        .and_then(|t| non_empty_str(t.get("text")))
                    else {
                        continue;
                    };

                    let direction = item.get("direction");
                    let (is_outgoing, status) =
                        if let Some(incoming) = direction.and_then(|d| d.get("Incoming")) {
                            let read = incoming
                                .get("read")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                            (
                                false,
                                if read {
                                    DeliveryStatus::Read
                                } else {
                                    DeliveryStatus::Delivered
                                },
                            )
                        } else if direction.and_then(|d| d.get("Outgoing")).is_some() {
                            (true, DeliveryStatus::Delivered)
                        } else {
                            continue;
                        };

                    let timestamp_ms = item
                        .get("sent_at")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .min(i64::MAX as u64) as i64;
                    let order_index = item
                        .get("total_chat_item_order_index")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);

                    let (sender_id, sender_name, author_tag) = if is_outgoing {
                        ("me".to_string(), "You".to_string(), "me".to_string())
                    } else if let Some(author_contact) =
                        item.get("author").and_then(|a| a.get("Contact"))
                    {
                        let sid = contact_sid(author_contact).unwrap_or_else(|| "unknown".into());
                        let name = contact_names
                            .get(&sid)
                            .cloned()
                            .unwrap_or_else(|| contact_display_name(author_contact, &sid));
                        (format!("sig-user:{sid}"), name, sid)
                    } else {
                        (
                            "sig-user:unknown".to_string(),
                            "Unknown".to_string(),
                            "unknown".to_string(),
                        )
                    };

                    if last_message_at.is_none_or(|prev| timestamp_ms >= prev) {
                        last_message_at = Some(timestamp_ms);
                        last_message_preview = Some(text.to_string());
                    }

                    delta.events.push(IncomingEvent::MessageReceived(Message {
                        id: format!(
                            "sig-backup-{chat_id}-{author_tag}-{timestamp_ms}-{order_index}"
                        ),
                        chat_id: chat_id.clone(),
                        sender_id,
                        sender_name,
                        is_outgoing,
                        body: MessageBody::Text(text.to_string()),
                        reactions: Vec::new(),
                        status,
                        timestamp_ms,
                        reply_to: None,
                        edited_at_ms: None,
                        deleted: false,
                        expires_at_ms: None,
                        forwarded: false,
                        link_preview: None,
                    }));
                }
            }

            let disappearing_timer_secs = chat
                .get("expiration_timer")
                .and_then(Value::as_u64)
                .map(|ms| ms / 1000)
                .filter(|secs| *secs > 0);
            let pinned = chat.get("pinned_order").is_some_and(|v| !v.is_null());
            let muted = chat.get("mute_until").is_some_and(|v| !v.is_null());
            let archived = chat
                .get("archived")
                .and_then(Value::as_bool)
                .unwrap_or(false);

            delta.chats.push(Chat {
                id: chat_id,
                title,
                kind,
                unread_count: 0,
                last_message_preview,
                last_message_at,
                avatar_hex,
                pinned,
                muted,
                archived,
                disappearing_timer_secs,
            });
        }
    }

    if !delta.contacts.is_empty() || !delta.chats.is_empty() || !delta.events.is_empty() {
        delta.next_cursor = starting_cursor.saturating_add(1);
    }
    delta
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_contacts_groups_and_messages_from_serialized_backup_json() {
        let self_aci = "659aa5f4-a28d-fcc1-1ea1-b997537a3d95";
        let alice_aci = "11111111-2222-3333-4444-555555555555";
        let bob_aci = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
        let group_key_hex = "47".repeat(32);

        let backup = json!({
            "recipients": [
                { "Self_": {} },
                {
                    "Contact": {
                        "aci": alice_aci,
                        "e164": 14155550101u64,
                        "profile_given_name": "Alice",
                        "profile_family_name": "Smith",
                        "blocked": false
                    }
                },
                {
                    "Contact": {
                        "aci": bob_aci,
                        "nickname": { "given_name": "Bobby", "family_name": "" },
                        "blocked": true
                    }
                },
                {
                    "Group": {
                        "master_key": group_key_hex,
                        "snapshot": {
                            "title": "Rust Crew",
                            "members": [
                                { "user_id": self_aci },
                                { "user_id": alice_aci }
                            ]
                        }
                    }
                }
            ],
            "chats": [
                {
                    "recipient": { "Contact": { "aci": alice_aci } },
                    "expiration_timer": 60000,
                    "pinned_order": 1,
                    "mute_until": null,
                    "archived": false,
                    "items": [
                        {
                            "author": { "Contact": { "aci": alice_aci } },
                            "message": { "Standard": { "text": { "text": "Hello from Alice" } } },
                            "direction": { "Incoming": { "sent": 1700000001000u64, "received": 1700000001500u64, "read": true, "sealed_sender": false } },
                            "sent_at": 1700000001000u64,
                            "total_chat_item_order_index": 0
                        },
                        {
                            "author": { "Self_": {} },
                            "message": { "Standard": { "text": { "text": "Hey Alice!" } } },
                            "direction": { "Outgoing": { "recipients": [], "received": 1700000002000u64 } },
                            "sent_at": 1700000002000u64,
                            "total_chat_item_order_index": 1
                        },
                        {
                            "author": { "Self_": {} },
                            "message": { "Update": {} },
                            "direction": "Directionless",
                            "sent_at": 1700000003000u64,
                            "total_chat_item_order_index": 2
                        }
                    ]
                },
                {
                    "recipient": {
                        "Group": {
                            "master_key": group_key_hex,
                            "snapshot": {
                                "title": "Rust Crew",
                                "members": [{ "user_id": alice_aci }]
                            }
                        }
                    },
                    "expiration_timer": null,
                    "pinned_order": null,
                    "mute_until": "Forever",
                    "archived": true,
                    "items": [
                        {
                            "author": { "Contact": { "aci": bob_aci } },
                            "message": { "Standard": { "text": { "text": "Ship it" } } },
                            "direction": { "Incoming": { "sent": 1700000004000u64, "received": 1700000004000u64, "read": false, "sealed_sender": true } },
                            "sent_at": 1700000004000u64,
                            "total_chat_item_order_index": 3
                        }
                    ]
                }
            ]
        });

        let delta = extract_sync_delta_from_backup_json(&backup, self_aci, 5);
        assert_eq!(delta.next_cursor, 6);
        assert_eq!(delta.contacts.len(), 2);
        assert_eq!(delta.contacts[0].name, "Alice Smith");
        assert_eq!(
            delta.contacts[0].phone_number.as_deref(),
            Some("+14155550101")
        );
        assert_eq!(delta.contacts[1].name, "Bobby");
        assert!(delta.contacts[1].blocked);

        assert_eq!(delta.chats.len(), 2);
        let dm = &delta.chats[0];
        assert_eq!(dm.id, chat_id_for_contact(alice_aci));
        assert_eq!(dm.title, "Alice Smith");
        assert!(dm.pinned);
        assert!(!dm.muted);
        assert!(!dm.archived);
        assert_eq!(dm.disappearing_timer_secs, Some(60));
        assert_eq!(dm.last_message_preview.as_deref(), Some("Hey Alice!"));
        assert_eq!(dm.last_message_at, Some(1_700_000_002_000));

        let grp = &delta.chats[1];
        assert_eq!(grp.id, chat_id_for_group(&[0x47u8; 32]));
        assert_eq!(grp.title, "Rust Crew");
        assert!(grp.muted);
        assert!(grp.archived);

        assert_eq!(delta.events.len(), 3);
        match &delta.events[0] {
            IncomingEvent::MessageReceived(msg) => {
                assert!(!msg.is_outgoing);
                assert_eq!(msg.sender_name, "Alice Smith");
                assert_eq!(msg.body, MessageBody::Text("Hello from Alice".into()));
                assert_eq!(msg.status, DeliveryStatus::Read);
                assert_eq!(msg.timestamp_ms, 1_700_000_001_000);
            }
            other => panic!("expected MessageReceived, got {other:?}"),
        }
        match &delta.events[1] {
            IncomingEvent::MessageReceived(msg) => {
                assert!(msg.is_outgoing);
                assert_eq!(msg.sender_id, "me");
                assert_eq!(msg.sender_name, "You");
                assert_eq!(msg.body, MessageBody::Text("Hey Alice!".into()));
                assert_eq!(msg.status, DeliveryStatus::Delivered);
            }
            other => panic!("expected MessageReceived, got {other:?}"),
        }
        match &delta.events[2] {
            IncomingEvent::MessageReceived(msg) => {
                assert!(!msg.is_outgoing);
                assert_eq!(msg.sender_name, "Bobby");
                assert_eq!(msg.body, MessageBody::Text("Ship it".into()));
                assert_eq!(msg.status, DeliveryStatus::Delivered);
            }
            other => panic!("expected MessageReceived, got {other:?}"),
        }
    }
}
