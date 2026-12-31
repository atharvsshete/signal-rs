use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::UNIX_EPOCH;

use chrono::Utc;
use futures::{StreamExt, channel::oneshot, future, pin_mut};
use presage::Manager;
use presage::libsignal_service::configuration::SignalServers;
use presage::libsignal_service::content::{Content, ContentBody, DataMessage, SyncMessage};
use presage::libsignal_service::proto::sync_message::Content as SyncContent;
use presage::libsignal_service::protocol::ServiceId;
use presage::manager::Registered;
use presage::model::identity::OnNewIdentity;
use presage::model::messages::Received;
use presage::store::{ContentsStore, Thread};
use presage_store_sqlite::SqliteStore;
use qrcode::{Color, QrCode};
use signal_core::{
    Chat, ChatKind, Contact, DeliveryStatus, IncomingEvent, Message, MessageBody, SyncDelta,
};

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
    StartLinking { device_name: String },
    ConnectIfRegistered,
    SendText { chat_id: String, text: String },
    RefreshContactsAndGroups,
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
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (event_tx, event_rx) = mpsc::channel();
        let status = Arc::new(Mutex::new(PresageStatus::default()));
        let status_bg = Arc::clone(&status);

        std::thread::Builder::new()
            .name("signal-presage-worker".into())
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
                rt.block_on(local.run_until(worker_loop(
                    db_path, passphrase, cmd_rx, event_tx, status_bg,
                )));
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

    pub fn refresh_contacts_and_groups(&self) {
        let _ = self.cmd_tx.send(PresageCommand::RefreshContactsAndGroups);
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

async fn open_store(db_path: &Path, passphrase: Option<&str>) -> Result<SqliteStore, String> {
    if let Some(parent) = db_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let path_str = db_path.to_string_lossy().to_string();
    SqliteStore::open_with_passphrase(&path_str, passphrase, OnNewIdentity::Trust)
        .await
        .map_err(|err| format!("failed to open presage store: {err}"))
}

async fn worker_loop(
    db_path: PathBuf,
    passphrase: Option<String>,
    mut cmd_rx: tokio::sync::mpsc::UnboundedReceiver<PresageCommand>,
    event_tx: mpsc::Sender<PresageEvent>,
    status: Arc<Mutex<PresageStatus>>,
) {
    let mut manager: Option<Manager<SqliteStore, Registered>> = None;
    let mut cursor: u64 = 1;

    while let Some(cmd) = cmd_rx.recv().await {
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
                            if let Some(delta) = export_contacts_and_groups(&mgr, &mut cursor).await
                            {
                                let _ = event_tx.send(PresageEvent::Delta(delta));
                            }
                            drain_pending_queue(&mut mgr, &aci, &mut cursor, &event_tx).await;
                            manager = Some(mgr);
                        }
                        Err(_) => {
                            let _ = event_tx.send(PresageEvent::Status(
                                "Not linked yet — click Link Device to scan QR".into(),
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
                        if let Some(delta) = export_contacts_and_groups(&mgr, &mut cursor).await {
                            let _ = event_tx.send(PresageEvent::Delta(delta));
                        }
                        drain_pending_queue(&mut mgr, &aci, &mut cursor, &event_tx).await;
                        manager = Some(mgr);
                    }
                    Err(err) => {
                        let _ = event_tx
                            .send(PresageEvent::Error(format!("Signal linking failed: {err}")));
                    }
                }
            }
            PresageCommand::RefreshContactsAndGroups => {
                if let Some(mgr) = manager.as_mut() {
                    let aci = mgr.registration_data().service_ids.aci.to_string();
                    if let Some(delta) = export_contacts_and_groups(mgr, &mut cursor).await {
                        let _ = event_tx.send(PresageEvent::Delta(delta));
                    }
                    drain_pending_queue(mgr, &aci, &mut cursor, &event_tx).await;
                }
            }
            PresageCommand::SendText { chat_id, text } => {
                let Some(mgr) = manager.as_mut() else {
                    let _ = event_tx.send(PresageEvent::Error(
                        "Cannot send over Signal: device is not linked".into(),
                    ));
                    continue;
                };
                let Some(target) = parse_chat_target(&chat_id) else {
                    continue;
                };
                let timestamp = std::time::SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                let data_msg = DataMessage {
                    body: Some(text),
                    timestamp: Some(timestamp),
                    ..Default::default()
                };
                let res = match target {
                    ChatTarget::Direct(sid_str) => {
                        match ServiceId::parse_from_service_id_string(&sid_str) {
                            Some(sid) => mgr
                                .send_message(sid, ContentBody::DataMessage(data_msg), timestamp)
                                .await
                                .map_err(|e| format!("send_message failed: {e}")),
                            None => Err(format!("invalid Signal service id: {sid_str}")),
                        }
                    }
                    ChatTarget::Group(master_key) => mgr
                        .send_message_to_group(
                            &master_key,
                            ContentBody::DataMessage(data_msg),
                            timestamp,
                        )
                        .await
                        .map_err(|e| format!("send_message_to_group failed: {e}")),
                };
                match res {
                    Ok(_) => {
                        let _ = event_tx.send(PresageEvent::Status("Sent via Signal".into()));
                    }
                    Err(err) => {
                        let _ = event_tx.send(PresageEvent::Error(err));
                    }
                }
            }
        }
    }
}

async fn export_contacts_and_groups(
    manager: &Manager<SqliteStore, Registered>,
    cursor: &mut u64,
) -> Option<SyncDelta> {
    let mut delta = SyncDelta {
        next_cursor: *cursor,
        ..Default::default()
    };

    if let Ok(contacts_iter) = manager.store().contacts().await {
        for contact in contacts_iter.flatten() {
            let sid = ServiceId::Aci(contact.uuid.into()).service_id_string();
            let display_name = if !contact.name.trim().is_empty() {
                contact.name.clone()
            } else if let Some(phone) = &contact.phone_number {
                phone.to_string()
            } else {
                sid.clone()
            };
            let contact_id = format!("sig-user:{sid}");
            delta.contacts.push(Contact {
                id: contact_id.clone(),
                name: display_name.clone(),
                phone_number: contact.phone_number.map(|p| p.to_string()),
                avatar_hex: "#2C6BED".into(),
                is_self: false,
                blocked: false,
            });
            delta.chats.push(Chat {
                id: chat_id_for_contact(&sid),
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
    }

    if let Ok(groups_iter) = manager.store().groups().await {
        for (master_key, group) in groups_iter.flatten() {
            let title = if group.title.trim().is_empty() {
                "Signal Group".into()
            } else {
                group.title.clone()
            };
            let member_ids: Vec<String> = group
                .members
                .iter()
                .map(|m| format!("sig-user:{}", ServiceId::Aci(m.aci).service_id_string()))
                .collect();
            delta.chats.push(Chat {
                id: chat_id_for_group(&master_key),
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
    }

    if delta.contacts.is_empty() && delta.chats.is_empty() {
        return None;
    }
    *cursor += 1;
    delta.next_cursor = *cursor;
    Some(delta)
}

async fn drain_pending_queue(
    manager: &mut Manager<SqliteStore, Registered>,
    self_aci: &str,
    cursor: &mut u64,
    event_tx: &mpsc::Sender<PresageEvent>,
) {
    let Ok(messages) = manager.receive_messages().await else {
        return;
    };
    pin_mut!(messages);

    let mut delta = SyncDelta {
        next_cursor: *cursor,
        ..Default::default()
    };

    while let Some(item) = messages.next().await {
        match item {
            Received::QueueEmpty => break,
            Received::Content(content) => {
                if let Some(msg) = content_to_core_message(&content, self_aci) {
                    delta.events.push(IncomingEvent::MessageReceived(msg));
                }
            }
            Received::DecryptionError(_) => {}
        }
    }

    if !delta.events.is_empty() {
        *cursor += 1;
        delta.next_cursor = *cursor;
        let _ = event_tx.send(PresageEvent::Delta(delta));
    }
}

fn content_to_core_message(content: &Content, self_aci: &str) -> Option<Message> {
    let thread = Thread::try_from(content).ok()?;
    let chat_id = match thread {
        Thread::Contact(sid) => chat_id_for_contact(&sid.service_id_string()),
        Thread::Group(master_key) => chat_id_for_group(&master_key),
    };
    let sender_sid = content.metadata.sender.service_id_string();
    let timestamp = content.metadata.client_timestamp.timestamp_millis();

    match &content.body {
        ContentBody::DataMessage(dm) => {
            let text = dm.body.as_ref()?.trim();
            if text.is_empty() {
                return None;
            }
            let is_outgoing = sender_sid == self_aci;
            Some(Message {
                id: format!("sig-{sender_sid}-{timestamp}"),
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
                status: if is_outgoing {
                    DeliveryStatus::Delivered
                } else {
                    DeliveryStatus::Read
                },
                timestamp_ms: timestamp,
                reply_to: None,
                edited_at_ms: None,
                deleted: false,
                expires_at_ms: None,
                forwarded: false,
                link_preview: None,
            })
        }
        ContentBody::SynchronizeMessage(SyncMessage {
            content: Some(SyncContent::Sent(sent)),
            ..
        }) => {
            let dm = sent.message.as_ref()?;
            let text = dm.body.as_ref()?.trim();
            if text.is_empty() {
                return None;
            }
            let sent_ts = sent
                .timestamp
                .map(|t| t as i64)
                .unwrap_or_else(|| content.metadata.client_timestamp.timestamp_millis());
            Some(Message {
                id: format!("sig-sync-{sent_ts}"),
                chat_id,
                sender_id: "me".into(),
                sender_name: "You".into(),
                is_outgoing: true,
                body: MessageBody::Text(text.to_string()),
                reactions: Vec::new(),
                status: DeliveryStatus::Delivered,
                timestamp_ms: sent_ts,
                reply_to: None,
                edited_at_ms: None,
                deleted: false,
                expires_at_ms: None,
                forwarded: false,
                link_preview: None,
            })
        }
        _ => None,
    }
}
