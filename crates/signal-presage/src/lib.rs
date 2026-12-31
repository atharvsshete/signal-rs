use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, UNIX_EPOCH};

use chrono::Utc;
use futures::{StreamExt, channel::oneshot, future, pin_mut};
use presage::Manager;
use presage::libsignal_service::configuration::SignalServers;
use presage::libsignal_service::content::{
    AttachmentPointer, AttachmentPointerFlags, Content, ContentBody, DataMessage, GroupContextV2,
    Reaction, SyncMessage,
};
use presage::libsignal_service::prelude::ProfileKey;
use presage::libsignal_service::proto::sync_message::Content as SyncContent;
use presage::libsignal_service::protocol::ServiceId;
use presage::libsignal_service::sender::AttachmentSpec;
use presage::manager::Registered;
use presage::model::identity::OnNewIdentity;
use presage::model::messages::Received;
use presage::proto::data_message::Quote;
use presage::proto::{EditMessage, ReceiptMessage, TypingMessage, receipt_message, typing_message};
use presage::store::{ContentsStore, Thread};
use presage_store_sqlite::SqliteStore;
use qrcode::{Color, QrCode};
use signal_core::{
    Chat, ChatKind, Contact, DeliveryStatus, IncomingEvent, MediaStore, Message, MessageBody,
    ReplyQuote, SyncDelta, VoiceNoteAttachment,
};
use uuid::Uuid;

pub mod backup;

pub const DM_CHAT_PREFIX: &str = "sig-dm:";
pub const GROUP_CHAT_PREFIX: &str = "sig-grp:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatTarget {
    Direct(String),
    Group([u8; 32]),
}

pub fn chat_id_for_contact(service_id: &str) -> String {
    format!("{DM_CHAT_PREFIX}{service_id}")
}

pub fn chat_id_for_group(master_key: &[u8; 32]) -> String {
    format!("{GROUP_CHAT_PREFIX}{}", hex::encode(master_key))
}

pub fn parse_chat_target(chat_id: &str) -> Option<ChatTarget> {
    if let Some(sid) = chat_id.strip_prefix(DM_CHAT_PREFIX) {
        if !sid.is_empty() {
            return Some(ChatTarget::Direct(sid.to_string()));
        }
    } else if let Some(hex_key) = chat_id.strip_prefix(GROUP_CHAT_PREFIX) {
        let bytes = hex::decode(hex_key).ok()?;
        let arr: [u8; 32] = bytes.try_into().ok()?;
        return Some(ChatTarget::Group(arr));
    }
    None
}

pub fn encode_qr_matrix(data: &str) -> Vec<Vec<bool>> {
    let Ok(code) = QrCode::new(data.as_bytes()) else {
        return Vec::new();
    };
    let width = code.width();
    code.to_colors()
        .chunks(width)
        .map(|row| row.iter().map(|c| *c == Color::Dark).collect())
        .collect()
}

#[derive(Debug, Clone)]
pub enum PresageEvent {
    ProvisioningUrl {
        url: String,
        qr_matrix: Vec<Vec<bool>>,
    },
    Linked {
        aci: String,
        phone: Option<String>,
    },
    Delta(SyncDelta),
    Status(String),
    Error(String),
}

#[derive(Debug, Clone)]
pub enum PresageCommand {
    StartLinking {
        device_name: String,
    },
    ConnectIfRegistered,
    SendText {
        chat_id: String,
        text: String,
    },
    SendAttachment {
        chat_id: String,
        file_path: PathBuf,
        content_type: String,
        caption: Option<String>,
        voice_note: bool,
    },
    SendReaction {
        chat_id: String,
        target_author_aci: String,
        target_sent_timestamp: u64,
        emoji: String,
        remove: bool,
    },
    SendEdit {
        chat_id: String,
        target_sent_timestamp: u64,
        new_text: String,
    },
    SendTyping {
        chat_id: String,
        is_typing: bool,
    },
    SendReceipt {
        chat_id: String,
        timestamps: Vec<u64>,
        is_read: bool,
    },
    RefreshContactsAndGroups,
    ImportBackupArchive {
        archive_path: PathBuf,
        backup_key_hex: String,
    },
    Shutdown,
}

#[derive(Debug, Clone, Default)]
pub struct PresageStatus {
    pub is_linked: bool,
    pub aci: Option<String>,
    pub phone: Option<String>,
    pub provisioning_url: Option<String>,
    pub qr_matrix: Vec<Vec<bool>>,
    pub last_status: Option<String>,
}

pub struct PresageBridge {
    cmd_tx: tokio::sync::mpsc::UnboundedSender<PresageCommand>,
    event_rx: Mutex<mpsc::Receiver<PresageEvent>>,
    status: Arc<Mutex<PresageStatus>>,
}

impl PresageBridge {
    pub fn spawn(db_path: PathBuf, passphrase: Option<String>) -> Self {
        Self::spawn_with_media(db_path, None, passphrase)
    }

    pub fn spawn_with_media(
        db_path: PathBuf,
        media_dir: Option<PathBuf>,
        passphrase: Option<String>,
    ) -> Self {
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (event_tx, event_rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(PresageStatus::default()));
        let status_bg = Arc::clone(&status);

        std::thread::Builder::new()
            .name("signal-presage-worker".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(err) => {
                        let _ = event_tx.send(PresageEvent::Error(format!(
                            "failed to start tokio runtime: {err}"
                        )));
                        return;
                    }
                };
                let local = tokio::task::LocalSet::new();
                rt.block_on(local.run_until(Box::pin(worker_loop(
                    db_path, media_dir, passphrase, cmd_rx, event_tx, status_bg,
                ))));
            })
            .expect("spawn signal-presage worker thread");

        Self {
            cmd_tx,
            event_rx: Mutex::new(event_rx),
            status,
        }
    }

    pub fn start_linking(&self, device_name: impl Into<String>) {
        let _ = self.cmd_tx.send(PresageCommand::StartLinking {
            device_name: device_name.into(),
        });
    }

    pub fn connect_if_registered(&self) {
        let _ = self.cmd_tx.send(PresageCommand::ConnectIfRegistered);
    }

    pub fn send_text(&self, chat_id: impl Into<String>, text: impl Into<String>) {
        let _ = self.cmd_tx.send(PresageCommand::SendText {
            chat_id: chat_id.into(),
            text: text.into(),
        });
    }

    pub fn send_attachment(
        &self,
        chat_id: impl Into<String>,
        file_path: PathBuf,
        content_type: impl Into<String>,
        caption: Option<String>,
        voice_note: bool,
    ) {
        let _ = self.cmd_tx.send(PresageCommand::SendAttachment {
            chat_id: chat_id.into(),
            file_path,
            content_type: content_type.into(),
            caption,
            voice_note,
        });
    }

    pub fn send_reaction(
        &self,
        chat_id: impl Into<String>,
        target_author_aci: impl Into<String>,
        target_sent_timestamp: u64,
        emoji: impl Into<String>,
        remove: bool,
    ) {
        let _ = self.cmd_tx.send(PresageCommand::SendReaction {
            chat_id: chat_id.into(),
            target_author_aci: target_author_aci.into(),
            target_sent_timestamp,
            emoji: emoji.into(),
            remove,
        });
    }

    pub fn send_edit(
        &self,
        chat_id: impl Into<String>,
        target_sent_timestamp: u64,
        new_text: impl Into<String>,
    ) {
        let _ = self.cmd_tx.send(PresageCommand::SendEdit {
            chat_id: chat_id.into(),
            target_sent_timestamp,
            new_text: new_text.into(),
        });
    }

    pub fn send_typing(&self, chat_id: impl Into<String>, is_typing: bool) {
        let _ = self.cmd_tx.send(PresageCommand::SendTyping {
            chat_id: chat_id.into(),
            is_typing,
        });
    }

    pub fn send_receipt(&self, chat_id: impl Into<String>, timestamps: Vec<u64>, is_read: bool) {
        let _ = self.cmd_tx.send(PresageCommand::SendReceipt {
            chat_id: chat_id.into(),
            timestamps,
            is_read,
        });
    }

    pub fn refresh_contacts_and_groups(&self) {
        let _ = self.cmd_tx.send(PresageCommand::RefreshContactsAndGroups);
    }

    pub fn import_backup_archive(&self, archive_path: PathBuf, backup_key_hex: String) {
        let _ = self.cmd_tx.send(PresageCommand::ImportBackupArchive {
            archive_path,
            backup_key_hex,
        });
    }

    pub fn drain_events(&self) -> Vec<PresageEvent> {
        let mut events = Vec::new();
        if let Ok(rx) = self.event_rx.lock() {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }
        events
    }

    pub fn status(&self) -> PresageStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }
}

impl Drop for PresageBridge {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(PresageCommand::Shutdown);
    }
}

fn now_millis_u64() -> u64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

async fn open_store(db_path: &Path, passphrase: Option<&str>) -> Result<SqliteStore, String> {
    if let Some(parent) = db_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let path_str = db_path.to_string_lossy().to_string();
    SqliteStore::open_with_passphrase(&path_str, passphrase, OnNewIdentity::Trust)
        .await
        .map_err(|err| format!("failed to open presage store: {err}"))
}

async fn dispatch_content(
    mgr: &mut Manager<SqliteStore, Registered>,
    chat_id: &str,
    body: ContentBody,
    timestamp: u64,
) -> Result<(), String> {
    let Some(target) = parse_chat_target(chat_id) else {
        return Ok(());
    };
    match target {
        ChatTarget::Direct(sid_str) => match ServiceId::parse_from_service_id_string(&sid_str) {
            Some(sid) => mgr
                .send_message(sid, body, timestamp)
                .await
                .map(|_| ())
                .map_err(|e| format!("send_message failed: {e}")),
            None => Err(format!("invalid Signal service id: {sid_str}")),
        },
        ChatTarget::Group(master_key) => mgr
            .send_message_to_group(&master_key, body, timestamp)
            .await
            .map(|_| ())
            .map_err(|e| format!("send_message_to_group failed: {e}")),
    }
}

async fn worker_loop(
    db_path: PathBuf,
    media_dir: Option<PathBuf>,
    passphrase: Option<String>,
    mut cmd_rx: tokio::sync::mpsc::UnboundedReceiver<PresageCommand>,
    event_tx: mpsc::Sender<PresageEvent>,
    status: Arc<Mutex<PresageStatus>>,
) {
    let mut manager: Option<Manager<SqliteStore, Registered>> = None;
    let mut cursor: u64 = 1;
    let mut live_poll = tokio::time::interval(Duration::from_secs(4));

    loop {
        tokio::select! {
            _ = live_poll.tick(), if manager.is_some() => {
                if let Some(mgr) = manager.as_mut() {
                    let aci = mgr.registration_data().service_ids.aci.to_string();
                    drain_pending_queue(mgr, &aci, media_dir.as_deref(), &mut cursor, &event_tx).await;
                }
            }
            maybe_cmd = cmd_rx.recv() => {
                let Some(cmd) = maybe_cmd else { break; };
                match cmd {
                    PresageCommand::Shutdown => break,
                    PresageCommand::ConnectIfRegistered => {
                        if manager.is_some() {
                            continue;
                        }
                        match open_store(&db_path, passphrase.as_deref()).await {
                            Ok(store) => match Manager::load_registered(store).await {
                                Ok(mut mgr) => {
                                    let reg = mgr.registration_data();
                                    let aci = reg.service_ids.aci.to_string();
                                    let phone = Some(reg.phone_number.to_string());
                                    if let Ok(mut s) = status.lock() {
                                        s.is_linked = true;
                                        s.aci = Some(aci.clone());
                                        s.phone = phone.clone();
                                        s.provisioning_url = None;
                                        s.qr_matrix.clear();
                                        s.last_status = Some("Connected to Signal".into());
                                    }
                                    let _ = event_tx.send(PresageEvent::Linked {
                                        aci: aci.clone(),
                                        phone,
                                    });
                                    let _ = mgr.sync_from_storage_service().await;
                                    drain_pending_queue(
                                        &mut mgr,
                                        &aci,
                                        media_dir.as_deref(),
                                        &mut cursor,
                                        &event_tx,
                                    )
                                    .await;
                                    if let Some(delta) = export_contacts_and_groups(
                                        &mut mgr,
                                        &aci,
                                        media_dir.as_deref(),
                                        &mut cursor,
                                    )
                                    .await
                                    {
                                        let _ = event_tx.send(PresageEvent::Delta(delta));
                                    }
                                    manager = Some(mgr);
                                }
                                Err(_) => {
                                    let _ = event_tx.send(PresageEvent::Status(
                                        "Not linked yet — open ⋯ → Link Device to scan QR".into(),
                                    ));
                                }
                            },
                            Err(err) => {
                                let _ = event_tx.send(PresageEvent::Error(err));
                            }
                        }
                    }
                    PresageCommand::StartLinking { device_name } => {
                        let store = match open_store(&db_path, passphrase.as_deref()).await {
                            Ok(store) => store,
                            Err(err) => {
                                let _ = event_tx.send(PresageEvent::Error(err));
                                continue;
                            }
                        };
                        let (provisioning_tx, provisioning_rx) = oneshot::channel();
                        let ev_tx = event_tx.clone();
                        let status_clone = Arc::clone(&status);

                        let (link_res, _) = future::join(
                            Manager::link_secondary_device(
                                store,
                                SignalServers::Production,
                                device_name,
                                provisioning_tx,
                            ),
                            async move {
                                if let Ok(url) = provisioning_rx.await {
                                    let url_str = url.to_string();
                                    let qr_matrix = encode_qr_matrix(&url_str);
                                    if let Ok(mut s) = status_clone.lock() {
                                        s.provisioning_url = Some(url_str.clone());
                                        s.qr_matrix = qr_matrix.clone();
                                        s.last_status = Some("Scan QR code in Signal on your phone".into());
                                    }
                                    let _ = ev_tx.send(PresageEvent::ProvisioningUrl {
                                        url: url_str,
                                        qr_matrix,
                                    });
                                }
                            },
                        )
                        .await;

                        match link_res {
                            Ok(mut mgr) => {
                                let reg = mgr.registration_data();
                                let aci = reg.service_ids.aci.to_string();
                                let phone = Some(reg.phone_number.to_string());
                                if let Ok(mut s) = status.lock() {
                                    s.is_linked = true;
                                    s.aci = Some(aci.clone());
                                    s.phone = phone.clone();
                                    s.provisioning_url = None;
                                    s.qr_matrix.clear();
                                    s.last_status = Some("Linked with Signal!".into());
                                }
                                let _ = event_tx.send(PresageEvent::Linked {
                                    aci: aci.clone(),
                                    phone,
                                });
                                let _ = mgr.sync_from_storage_service().await;
                                drain_pending_queue(
                                    &mut mgr,
                                    &aci,
                                    media_dir.as_deref(),
                                    &mut cursor,
                                    &event_tx,
                                )
                                .await;
                                if let Some(delta) = export_contacts_and_groups(
                                    &mut mgr,
                                    &aci,
                                    media_dir.as_deref(),
                                    &mut cursor,
                                )
                                .await
                                {
                                    let _ = event_tx.send(PresageEvent::Delta(delta));
                                }
                                manager = Some(mgr);
                            }
                            Err(err) => {
                                let _ = event_tx.send(PresageEvent::Error(format!(
                                    "Signal linking failed: {err}"
                                )));
                            }
                        }
                    }
                    PresageCommand::RefreshContactsAndGroups => {
                        if let Some(mgr) = manager.as_mut() {
                            let aci = mgr.registration_data().service_ids.aci.to_string();
                            let _ = mgr.sync_from_storage_service().await;
                            drain_pending_queue(
                                mgr,
                                &aci,
                                media_dir.as_deref(),
                                &mut cursor,
                                &event_tx,
                            )
                            .await;
                            if let Some(delta) = export_contacts_and_groups(
                                mgr,
                                &aci,
                                media_dir.as_deref(),
                                &mut cursor,
                            )
                            .await
                            {
                                let _ = event_tx.send(PresageEvent::Delta(delta));
                            }
                        }
                    }
                    PresageCommand::ImportBackupArchive {
                        archive_path,
                        backup_key_hex,
                    } => {
                        let key_hex = backup_key_hex.trim();
                        let key_bytes: [u8; 32] = match hex::decode(key_hex)
                            .ok()
                            .and_then(|bytes| bytes.try_into().ok())
                        {
                            Some(arr) => arr,
                            None => {
                                let _ = event_tx.send(PresageEvent::Error(
                                    "Invalid backup key hex: expected 64 hex characters (32 bytes)"
                                        .into(),
                                ));
                                continue;
                            }
                        };
                        let archive_bytes = match std::fs::read(&archive_path) {
                            Ok(bytes) => bytes,
                            Err(err) => {
                                let _ = event_tx.send(PresageEvent::Error(format!(
                                    "Failed to read backup archive '{}': {err}",
                                    archive_path.display()
                                )));
                                continue;
                            }
                        };
                        let aci_str = manager
                            .as_ref()
                            .map(|m| m.registration_data().service_ids.aci.to_string())
                            .or_else(|| status.lock().ok().and_then(|s| s.aci.clone()));
                        let Some(aci_str) = aci_str else {
                            let _ = event_tx.send(PresageEvent::Error(
                                "Cannot import backup archive before linking a Signal account"
                                    .into(),
                            ));
                            continue;
                        };
                        match backup::import_encrypted_transfer_archive(
                            archive_bytes,
                            key_bytes,
                            &aci_str,
                            cursor,
                        )
                        .await
                        {
                            Ok(delta) => {
                                cursor = delta.next_cursor;
                                let msg_count = delta.events.len();
                                let chat_count = delta.chats.len();
                                let _ = event_tx.send(PresageEvent::Delta(delta));
                                let _ = event_tx.send(PresageEvent::Status(format!(
                                    "Imported {msg_count} messages across {chat_count} chats from backup"
                                )));
                            }
                            Err(err) => {
                                let _ = event_tx.send(PresageEvent::Error(err));
                            }
                        }
                    }
                    PresageCommand::SendText { chat_id, text } => {
                        let Some(mgr) = manager.as_mut() else { continue; };
                        let timestamp = now_millis_u64();
                        let data_msg = DataMessage {
                            body: Some(text),
                            timestamp: Some(timestamp),
                            ..Default::default()
                        };
                        match dispatch_content(mgr, &chat_id, ContentBody::DataMessage(data_msg), timestamp).await {
                            Ok(()) => { let _ = event_tx.send(PresageEvent::Status("Sent via Signal".into())); }
                            Err(err) => { let _ = event_tx.send(PresageEvent::Error(err)); }
                        }
                    }
                    PresageCommand::SendAttachment { chat_id, file_path, content_type, caption, voice_note } => {
                        let Some(mgr) = manager.as_mut() else { continue; };
                        let Ok(data) = std::fs::read(&file_path) else {
                            let _ = event_tx.send(PresageEvent::Error("Failed to read attachment file".into()));
                            continue;
                        };
                        let spec = AttachmentSpec {
                            content_type,
                            length: data.len(),
                            file_name: file_path.file_name().map(|s| s.to_string_lossy().to_string()),
                            preview: None,
                            voice_note: if voice_note { Some(true) } else { None },
                            borderless: None,
                            width: None,
                            height: None,
                            caption: caption.clone(),
                            blur_hash: None,
                        };
                        let uploaded = match mgr.upload_attachments(vec![(spec, data)]).await {
                            Ok(results) => results.into_iter().collect::<Result<Vec<_>, _>>(),
                            Err(err) => {
                                let _ = event_tx.send(PresageEvent::Error(format!("Attachment upload failed: {err}")));
                                continue;
                            }
                        };
                        match uploaded {
                            Ok(attachments) => {
                                let timestamp = now_millis_u64();
                                let data_msg = DataMessage {
                                    body: caption,
                                    attachments,
                                    timestamp: Some(timestamp),
                                    ..Default::default()
                                };
                                match dispatch_content(mgr, &chat_id, ContentBody::DataMessage(data_msg), timestamp).await {
                                    Ok(()) => { let _ = event_tx.send(PresageEvent::Status("Attachment sent via Signal".into())); }
                                    Err(err) => { let _ = event_tx.send(PresageEvent::Error(err)); }
                                }
                            }
                            Err(err) => {
                                let _ = event_tx.send(PresageEvent::Error(format!("Attachment upload failed: {err}")));
                            }
                        }
                    }
                    PresageCommand::SendReaction { chat_id, target_author_aci, target_sent_timestamp, emoji, remove } => {
                        let Some(mgr) = manager.as_mut() else { continue; };
                        let timestamp = now_millis_u64();
                        let data_msg = DataMessage {
                            timestamp: Some(timestamp),
                            reaction: Some(Reaction {
                                emoji: Some(emoji),
                                remove: Some(remove),
                                target_author_aci: Some(target_author_aci),
                                target_sent_timestamp: Some(target_sent_timestamp),
                                ..Default::default()
                            }),
                            ..Default::default()
                        };
                        if let Err(err) = dispatch_content(mgr, &chat_id, ContentBody::DataMessage(data_msg), timestamp).await {
                            let _ = event_tx.send(PresageEvent::Error(err));
                        }
                    }
                    PresageCommand::SendEdit { chat_id, target_sent_timestamp, new_text } => {
                        let Some(mgr) = manager.as_mut() else { continue; };
                        let timestamp = now_millis_u64();
                        let edit = EditMessage {
                            target_sent_timestamp: Some(target_sent_timestamp),
                            data_message: Some(DataMessage {
                                body: Some(new_text),
                                timestamp: Some(timestamp),
                                ..Default::default()
                            }),
                        };
                        if let Err(err) = dispatch_content(mgr, &chat_id, ContentBody::EditMessage(edit), timestamp).await {
                            let _ = event_tx.send(PresageEvent::Error(err));
                        }
                    }
                    PresageCommand::SendTyping { chat_id, is_typing } => {
                        let Some(mgr) = manager.as_mut() else { continue; };
                        let timestamp = now_millis_u64();
                        let typing = TypingMessage {
                            timestamp: Some(timestamp),
                            action: Some(if is_typing {
                                typing_message::Action::Started as i32
                            } else {
                                typing_message::Action::Stopped as i32
                            }),
                            group_id: None,
                        };
                        let _ = dispatch_content(mgr, &chat_id, ContentBody::TypingMessage(typing), timestamp).await;
                    }
                    PresageCommand::SendReceipt { chat_id, timestamps, is_read } => {
                        let Some(mgr) = manager.as_mut() else { continue; };
                        let timestamp = now_millis_u64();
                        let receipt = ReceiptMessage {
                            r#type: Some(if is_read {
                                receipt_message::Type::Read as i32
                            } else {
                                receipt_message::Type::Delivery as i32
                            }),
                            timestamp: timestamps,
                        };
                        let _ = dispatch_content(mgr, &chat_id, ContentBody::ReceiptMessage(receipt), timestamp).await;
                    }
                }
            }
        }
    }
}

async fn export_contacts_and_groups(
    manager: &mut Manager<SqliteStore, Registered>,
    self_aci: &str,
    media_dir: Option<&Path>,
    cursor: &mut u64,
) -> Option<SyncDelta> {
    let mut delta = SyncDelta {
        next_cursor: *cursor,
        ..Default::default()
    };
    let mut threads: Vec<Thread> = Vec::new();
    let avatars_dir = media_dir.map(|d| d.join("avatars"));
    if let Some(ref dir) = avatars_dir {
        let _ = std::fs::create_dir_all(dir);
    }

    let contacts: Vec<_> = match manager.store().contacts().await {
        Ok(iter) => iter.flatten().collect(),
        Err(_) => Vec::new(),
    };
    for contact in contacts {
        let service_id = ServiceId::Aci(contact.uuid.into());
        let sid = service_id.service_id_string();
        threads.push(Thread::Contact(service_id));
        let display_name = if !contact.name.trim().is_empty() {
            contact.name.clone()
        } else if let Some(phone) = &contact.phone_number {
            phone.to_string()
        } else {
            sid.clone()
        };
        let contact_id = format!("sig-user:{sid}");
        let chat_id = chat_id_for_contact(&sid);

        if let Some(ref dir) = avatars_dir {
            let avatar_file = dir.join(format!("dm-{sid}.img"));
            if !avatar_file.is_file()
                && let Ok(key_bytes) = <[u8; 32]>::try_from(contact.profile_key.as_slice())
                && let Ok(Some(bytes)) = manager
                    .retrieve_profile_avatar_by_uuid(contact.uuid, ProfileKey::create(key_bytes))
                    .await
                && !bytes.is_empty()
            {
                let _ = std::fs::write(&avatar_file, bytes);
            }
            if avatar_file.is_file() {
                delta
                    .avatar_paths
                    .push((chat_id.clone(), avatar_file.to_string_lossy().into_owned()));
            }
        }

        delta.contacts.push(Contact {
            id: contact_id.clone(),
            name: display_name.clone(),
            phone_number: contact.phone_number.map(|p| p.to_string()),
            avatar_hex: "#2C6BED".into(),
            is_self: false,
            blocked: false,
        });
        delta.chats.push(Chat {
            id: chat_id,
            title: display_name,
            kind: ChatKind::Direct {
                peer_id: contact_id,
            },
            unread_count: 0,
            last_message_preview: None,
            last_message_at: Some(Utc::now().timestamp_millis()),
            avatar_hex: "#2C6BED".into(),
            pinned: false,
            muted: false,
            archived: false,
            disappearing_timer_secs: None,
        });
    }

    let groups: Vec<_> = match manager.store().groups().await {
        Ok(iter) => iter.flatten().collect(),
        Err(_) => Vec::new(),
    };
    for (master_key, group) in groups {
        threads.push(Thread::Group(master_key));
        let title = if group.title.trim().is_empty() {
            "Signal Group".into()
        } else {
            group.title.clone()
        };
        let chat_id = chat_id_for_group(&master_key);

        if let Some(ref dir) = avatars_dir {
            let avatar_file = dir.join(format!("grp-{}.img", hex::encode(master_key)));
            if !avatar_file.is_file()
                && !group.avatar.is_empty()
                && let Ok(Some(bytes)) = manager
                    .retrieve_group_avatar(GroupContextV2 {
                        master_key: Some(master_key.to_vec()),
                        revision: Some(group.revision),
                        ..Default::default()
                    })
                    .await
                && !bytes.is_empty()
            {
                let _ = std::fs::write(&avatar_file, bytes);
            }
            if avatar_file.is_file() {
                delta
                    .avatar_paths
                    .push((chat_id.clone(), avatar_file.to_string_lossy().into_owned()));
            }
        }

        let member_ids: Vec<String> = group
            .members
            .iter()
            .map(|m| format!("sig-user:{}", ServiceId::Aci(m.aci).service_id_string()))
            .collect();
        delta.chats.push(Chat {
            id: chat_id,
            title,
            kind: ChatKind::Group { member_ids },
            unread_count: 0,
            last_message_preview: None,
            last_message_at: Some(Utc::now().timestamp_millis()),
            avatar_hex: "#5856D6".into(),
            pinned: false,
            muted: false,
            archived: false,
            disappearing_timer_secs: None,
        });
    }

    for thread in threads {
        if let Ok(msgs_iter) = manager.store().messages(&thread, ..).await {
            for content in msgs_iter.flatten() {
                for ev in content_to_incoming_events(&content, self_aci) {
                    delta.events.push(ev);
                }
            }
        }
    }

    if delta.contacts.is_empty() && delta.chats.is_empty() && delta.events.is_empty() {
        return None;
    }
    *cursor += 1;
    delta.next_cursor = *cursor;
    Some(delta)
}

pub fn is_voice_note_pointer(ptr: &AttachmentPointer) -> bool {
    ptr.flags.unwrap_or(0) & (AttachmentPointerFlags::VoiceMessage as u32) != 0
}

pub fn quote_to_reply_quote(quote: &Quote, self_aci: &str) -> Option<ReplyQuote> {
    let target_ts = quote.id?;
    let author_sid = quote
        .author_aci
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            quote
                .author_aci_binary
                .as_deref()
                .and_then(|bytes| Uuid::from_slice(bytes).ok())
                .map(|uuid| uuid.to_string())
        });

    let message_id = match author_sid.as_deref() {
        Some(sid) => format!("sig-{sid}-{target_ts}"),
        None => format!("sig-unknown-{target_ts}"),
    };
    let sender_name = match author_sid.as_deref() {
        Some(sid) if sid == self_aci => "You".to_string(),
        Some(sid) => sid.to_string(),
        None => "Unknown".to_string(),
    };
    let preview_text = quote
        .text
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            quote.attachments.first().map(|att| {
                if let Some(name) = att
                    .file_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    format!("📎 {name}")
                } else if let Some(ct) = att.content_type.as_deref() {
                    let ct = ct.to_ascii_lowercase();
                    if ct.starts_with("image/") {
                        "📷 Photo".to_string()
                    } else if ct.starts_with("audio/") {
                        "🎤 Voice note".to_string()
                    } else {
                        "📎 Attachment".to_string()
                    }
                } else {
                    "📎 Attachment".to_string()
                }
            })
        })
        .unwrap_or_else(|| "(quoted message)".to_string());

    Some(ReplyQuote {
        message_id,
        sender_name,
        preview_text,
    })
}

fn sanitized_attachment_filename(
    ptr: &AttachmentPointer,
    is_voice_note: bool,
    mime_type: &str,
) -> String {
    if let Some(name) = ptr
        .file_name
        .as_deref()
        .and_then(|raw| Path::new(raw.trim()).file_name())
        .and_then(|base| base.to_str())
        .filter(|s| !s.is_empty())
    {
        return name.to_string();
    }
    if is_voice_note {
        return "voice-note.ogg".to_string();
    }
    match mime_type.to_ascii_lowercase().as_str() {
        "image/png" => "image.png",
        "image/jpeg" | "image/jpg" => "image.jpg",
        "image/webp" => "image.webp",
        "image/gif" => "image.gif",
        "application/pdf" => "document.pdf",
        "audio/ogg" | "audio/opus" => "audio.ogg",
        "audio/mpeg" => "audio.mp3",
        "audio/mp4" | "audio/aac" | "audio/x-m4a" => "audio.m4a",
        _ => "attachment",
    }
    .to_string()
}

pub fn store_incoming_attachment(
    media_store: &MediaStore,
    ptr: &AttachmentPointer,
    bytes: &[u8],
    fallback_caption: Option<String>,
) -> Result<MessageBody, String> {
    let is_voice_note = is_voice_note_pointer(ptr);
    let mime_type = ptr
        .content_type
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(if is_voice_note {
            "audio/ogg"
        } else {
            "application/octet-stream"
        });
    let filename = sanitized_attachment_filename(ptr, is_voice_note, mime_type);

    if is_voice_note {
        let file = media_store
            .store_generic_file(bytes, filename, mime_type)
            .map_err(|err| format!("failed to store voice note: {err}"))?;
        return Ok(MessageBody::VoiceNote(VoiceNoteAttachment {
            hash: file.hash,
            filename: file.filename,
            duration_secs: 0,
            size_bytes: file.size_bytes,
            waveform: Vec::new(),
        }));
    }

    let try_image = {
        let lower = mime_type.to_ascii_lowercase();
        lower.starts_with("image/") || lower == "application/octet-stream"
    };
    if try_image {
        let caption = ptr
            .caption
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                fallback_caption
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            });
        if let Ok(mut pic) = media_store.store_picture(bytes, filename.clone(), caption) {
            if ptr.file_name.is_none() && pic.filename == "attachment" {
                pic.filename = format!("image.{}", pic.format.extension());
            }
            return Ok(MessageBody::Picture(pic));
        }
    }

    let file = media_store
        .store_generic_file(bytes, filename, mime_type)
        .map_err(|err| format!("failed to store attachment file: {err}"))?;
    Ok(MessageBody::File(file))
}

async fn download_data_message_attachments(
    manager: &Manager<SqliteStore, Registered>,
    media_store: &MediaStore,
    dm: &DataMessage,
    event_tx: &mpsc::Sender<PresageEvent>,
) -> Vec<(MessageBody, bool)> {
    let mut downloaded = Vec::new();
    let body_text = dm.body.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let mut body_consumed = false;

    for ptr in &dm.attachments {
        let bytes = match manager.get_attachment(ptr).await {
            Ok(bytes) => bytes,
            Err(err) => {
                let _ = event_tx.send(PresageEvent::Error(format!(
                    "Attachment download failed: {err}"
                )));
                continue;
            }
        };
        let has_ptr_caption = ptr.caption.as_deref().is_some_and(|c| !c.trim().is_empty());
        let fallback_caption = if !body_consumed && !has_ptr_caption {
            body_text.map(str::to_string)
        } else {
            None
        };
        match store_incoming_attachment(media_store, ptr, &bytes, fallback_caption.clone()) {
            Ok(body) => {
                let consumed = fallback_caption.is_some()
                    && matches!(&body, MessageBody::Picture(pic) if pic.caption.is_some());
                if consumed {
                    body_consumed = true;
                }
                downloaded.push((body, consumed));
            }
            Err(err) => {
                let _ = event_tx.send(PresageEvent::Error(err));
            }
        }
    }

    downloaded
}

async fn drain_pending_queue(
    manager: &mut Manager<SqliteStore, Registered>,
    self_aci: &str,
    media_dir: Option<&Path>,
    cursor: &mut u64,
    event_tx: &mpsc::Sender<PresageEvent>,
) {
    let mut media_store: Option<MediaStore> = None;
    let mut pending_contents: Vec<Box<Content>> = Vec::new();

    {
        let Ok(messages) = manager.receive_messages().await else {
            return;
        };
        pin_mut!(messages);

        while let Some(item) = messages.next().await {
            match item {
                Received::QueueEmpty => break,
                Received::Content(content) => pending_contents.push(content),
                Received::DecryptionError(_) => {}
            }
        }
    }

    let mut delta = SyncDelta {
        next_cursor: *cursor,
        ..Default::default()
    };

    for content in pending_contents {
        let attachments = match (&content.body, media_dir) {
            (ContentBody::DataMessage(dm), Some(dir))
                if !dm.attachments.is_empty() && dm.reaction.is_none() =>
            {
                if media_store.is_none() {
                    match MediaStore::new(dir) {
                        Ok(store) => media_store = Some(store),
                        Err(err) => {
                            let _ = event_tx.send(PresageEvent::Error(format!(
                                "Failed to open media store: {err}"
                            )));
                        }
                    }
                }
                if let Some(store) = media_store.as_ref() {
                    download_data_message_attachments(manager, store, dm, event_tx).await
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        };
        for ev in content_to_incoming_events_with_attachments(&content, self_aci, &attachments) {
            delta.events.push(ev);
        }
    }

    if !delta.events.is_empty() {
        *cursor += 1;
        delta.next_cursor = *cursor;
        let _ = event_tx.send(PresageEvent::Delta(delta));
    }
}

pub fn content_to_incoming_events(content: &Content, self_aci: &str) -> Vec<IncomingEvent> {
    content_to_incoming_events_with_attachments(content, self_aci, &[])
}

pub fn content_to_incoming_events_with_attachments(
    content: &Content,
    self_aci: &str,
    attachments: &[(MessageBody, bool)],
) -> Vec<IncomingEvent> {
    let Ok(thread) = Thread::try_from(content) else {
        return Vec::new();
    };
    let chat_id = match thread {
        Thread::Contact(sid) => chat_id_for_contact(&sid.service_id_string()),
        Thread::Group(master_key) => chat_id_for_group(&master_key),
    };
    let sender_sid = content.metadata.sender.service_id_string();
    let timestamp = content.metadata.client_timestamp.timestamp_millis();

    match &content.body {
        ContentBody::DataMessage(dm) => {
            if let Some(Reaction {
                emoji: Some(emoji),
                target_sent_timestamp: Some(target_ts),
                remove,
                ..
            }) = &dm.reaction
            {
                return vec![IncomingEvent::ReactionReceived {
                    chat_id,
                    message_id: format!("sig-{sender_sid}-{target_ts}"),
                    emoji: emoji.clone(),
                    sender_id: format!("sig-user:{sender_sid}"),
                    remove: remove.unwrap_or(false),
                    timestamp_ms: timestamp,
                }];
            }

            let is_outgoing = sender_sid == self_aci;
            let sender_id = if is_outgoing {
                "me".into()
            } else {
                format!("sig-user:{sender_sid}")
            };
            let sender_name = if is_outgoing {
                "You".into()
            } else {
                sender_sid.clone()
            };
            let status = if is_outgoing {
                DeliveryStatus::Delivered
            } else {
                DeliveryStatus::Read
            };
            let reply_to = dm
                .quote
                .as_ref()
                .and_then(|q| quote_to_reply_quote(q, self_aci));
            let body_text = dm.body.as_deref().map(str::trim).filter(|s| !s.is_empty());
            let body_consumed = attachments.iter().any(|(_, consumed)| *consumed);

            let mut events = Vec::new();
            for (idx, (body, _)) in attachments.iter().enumerate() {
                let id = if idx == 0 {
                    format!("sig-{sender_sid}-{timestamp}")
                } else {
                    format!("sig-{sender_sid}-{timestamp}-att-{idx}")
                };
                events.push(IncomingEvent::MessageReceived(Message {
                    id,
                    chat_id: chat_id.clone(),
                    sender_id: sender_id.clone(),
                    sender_name: sender_name.clone(),
                    is_outgoing,
                    body: body.clone(),
                    reactions: Vec::new(),
                    status,
                    timestamp_ms: timestamp,
                    reply_to: if idx == 0 { reply_to.clone() } else { None },
                    edited_at_ms: None,
                    deleted: false,
                    expires_at_ms: None,
                    forwarded: false,
                    link_preview: None,
                }));
            }

            if let Some(text) = body_text
                && !body_consumed
            {
                let id = if events.is_empty() {
                    format!("sig-{sender_sid}-{timestamp}")
                } else {
                    format!("sig-{sender_sid}-{timestamp}-text")
                };
                events.push(IncomingEvent::MessageReceived(Message {
                    id,
                    chat_id,
                    sender_id,
                    sender_name,
                    is_outgoing,
                    body: MessageBody::Text(text.to_string()),
                    reactions: Vec::new(),
                    status,
                    timestamp_ms: timestamp,
                    reply_to: if events.is_empty() { reply_to } else { None },
                    edited_at_ms: None,
                    deleted: false,
                    expires_at_ms: None,
                    forwarded: false,
                    link_preview: None,
                }));
            }

            events
        }
        ContentBody::EditMessage(EditMessage {
            data_message: Some(dm),
            ..
        }) => {
            let Some(text) = dm.body.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) else {
                return Vec::new();
            };
            let is_outgoing = sender_sid == self_aci;
            vec![IncomingEvent::MessageReceived(Message {
                id: format!("sig-edit-{sender_sid}-{timestamp}"),
                chat_id,
                sender_id: if is_outgoing {
                    "me".into()
                } else {
                    format!("sig-user:{sender_sid}")
                },
                sender_name: if is_outgoing {
                    "You".into()
                } else {
                    sender_sid
                },
                is_outgoing,
                body: MessageBody::Text(text.to_string()),
                reactions: Vec::new(),
                status: DeliveryStatus::Delivered,
                timestamp_ms: timestamp,
                reply_to: dm
                    .quote
                    .as_ref()
                    .and_then(|q| quote_to_reply_quote(q, self_aci)),
                edited_at_ms: Some(timestamp),
                deleted: false,
                expires_at_ms: None,
                forwarded: false,
                link_preview: None,
            })]
        }
        ContentBody::TypingMessage(tm) => {
            let is_typing = tm.action == Some(typing_message::Action::Started as i32);
            vec![IncomingEvent::TypingIndicator {
                chat_id,
                sender_name: sender_sid,
                is_typing,
            }]
        }
        ContentBody::ReceiptMessage(rm) => {
            let status = if rm.r#type == Some(receipt_message::Type::Read as i32) {
                DeliveryStatus::Read
            } else {
                DeliveryStatus::Delivered
            };
            rm.timestamp
                .iter()
                .map(|ts| IncomingEvent::DeliveryReceipt {
                    message_id: format!("sig-{self_aci}-{ts}"),
                    status,
                })
                .collect()
        }
        ContentBody::SynchronizeMessage(SyncMessage {
            content: Some(SyncContent::Sent(sent)),
            ..
        }) => {
            let Some(dm) = sent.message.as_ref() else {
                return Vec::new();
            };
            let Some(text) = dm.body.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) else {
                return Vec::new();
            };
            let sent_ts = sent
                .timestamp
                .map(|t| t as i64)
                .unwrap_or_else(|| content.metadata.client_timestamp.timestamp_millis());
            vec![IncomingEvent::MessageReceived(Message {
                id: format!("sig-sync-{sent_ts}"),
                chat_id,
                sender_id: "me".into(),
                sender_name: "You".into(),
                is_outgoing: true,
                body: MessageBody::Text(text.to_string()),
                reactions: Vec::new(),
                status: DeliveryStatus::Delivered,
                timestamp_ms: sent_ts,
                reply_to: dm
                    .quote
                    .as_ref()
                    .and_then(|q| quote_to_reply_quote(q, self_aci)),
                edited_at_ms: None,
                deleted: false,
                expires_at_ms: None,
                forwarded: false,
                link_preview: None,
            })]
        }
        _ => Vec::new(),
    }
}
