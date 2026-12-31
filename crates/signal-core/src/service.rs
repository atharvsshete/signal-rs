use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{CoreError, CoreResult};
use crate::models::{Chat, Contact, DeliveryStatus, Message, MessageBody, extract_link_preview};
use crate::sync::SyncDelta;

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum IncomingEvent {
    MessageReceived(Message),
    TypingIndicator {
        chat_id: String,
        sender_name: String,
        is_typing: bool,
    },
    ReactionReceived {
        chat_id: String,
        message_id: String,
        emoji: String,
        sender_id: String,
        remove: bool,
        timestamp_ms: i64,
    },
    DeliveryReceipt {
        message_id: String,
        status: DeliveryStatus,
    },
}

/// Transport abstraction for Signal messaging.
///
/// The workspace ships with [`LocalSignalService`] for deterministic testing
/// and offline demo mode, plus [`PresageServiceHook`] as the integration seam
/// for `presage` / `libsignal`.
pub trait SignalService: Send {
    fn backend_name(&self) -> &'static str;

    fn send_message(
        &mut self,
        chat_id: &str,
        sender_id: &str,
        sender_name: &str,
        body: MessageBody,
        timestamp_ms: i64,
    ) -> CoreResult<Message>;

    fn send_reaction(
        &mut self,
        chat_id: &str,
        message_id: &str,
        emoji: &str,
        sender_id: &str,
        remove: bool,
        timestamp_ms: i64,
    ) -> CoreResult<()>;

    fn drain_incoming(&mut self) -> Vec<IncomingEvent>;

    /// Pulls incremental sync data strictly after `since_cursor`.
    ///
    /// The default implementation drains pending incoming events and keeps the
    /// cursor unchanged.
    fn pull_sync_delta(&mut self, since_cursor: u64) -> CoreResult<SyncDelta> {
        Ok(SyncDelta {
            contacts: Vec::new(),
            chats: Vec::new(),
            events: self.drain_incoming(),
            next_cursor: since_cursor,
            avatar_paths: Vec::new(),
        })
    }
}

#[derive(Debug, Clone)]
struct SyncBatch {
    cursor: u64,
    contacts: Vec<Contact>,
    chats: Vec<Chat>,
    events: Vec<IncomingEvent>,
}

/// Deterministic local/in-memory Signal transport.
#[derive(Debug, Default)]
pub struct LocalSignalService {
    next_seq: u64,
    incoming: VecDeque<IncomingEvent>,
    sent_log: Vec<Message>,
    sync_batches: VecDeque<SyncBatch>,
    next_sync_cursor: u64,
}

impl LocalSignalService {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn enqueue_incoming(&mut self, event: IncomingEvent) {
        self.incoming.push_back(event);
    }

    pub fn simulate_incoming_message(
        &mut self,
        chat_id: impl Into<String>,
        sender_id: impl Into<String>,
        sender_name: impl Into<String>,
        body: MessageBody,
        timestamp_ms: i64,
    ) -> Message {
        self.next_seq += 1;
        let link_preview = extract_link_preview(&body);
        let msg = Message {
            id: format!("in-{:06}-{}", self.next_seq, Uuid::new_v4().simple()),
            chat_id: chat_id.into(),
            sender_id: sender_id.into(),
            sender_name: sender_name.into(),
            timestamp_ms,
            body,
            reactions: Vec::new(),
            status: DeliveryStatus::Delivered,
            is_outgoing: false,
            reply_to: None,
            edited_at_ms: None,
            deleted: false,
            expires_at_ms: None,
            forwarded: false,
            link_preview,
        };
        self.incoming
            .push_back(IncomingEvent::MessageReceived(msg.clone()));
        msg
    }

    pub fn sent_messages(&self) -> &[Message] {
        &self.sent_log
    }

    /// Queues a sync batch that will be returned by `pull_sync_delta` and
    /// advances the synthetic server cursor. Returns the batch cursor.
    pub fn enqueue_sync_batch(
        &mut self,
        contacts: Vec<Contact>,
        chats: Vec<Chat>,
        events: Vec<IncomingEvent>,
    ) -> u64 {
        self.next_sync_cursor += 1;
        let cursor = self.next_sync_cursor;
        self.sync_batches.push_back(SyncBatch {
            cursor,
            contacts,
            chats,
            events,
        });
        cursor
    }

    /// Queues a [`SyncDelta`] as the next sync batch, replacing its cursor with
    /// the next synthetic server cursor.
    pub fn enqueue_sync_delta(&mut self, delta: SyncDelta) -> u64 {
        self.enqueue_sync_batch(delta.contacts, delta.chats, delta.events)
    }

    pub fn latest_sync_cursor(&self) -> u64 {
        self.next_sync_cursor
    }
}

impl SignalService for LocalSignalService {
    fn backend_name(&self) -> &'static str {
        "local-in-memory"
    }

    fn send_message(
        &mut self,
        chat_id: &str,
        sender_id: &str,
        sender_name: &str,
        body: MessageBody,
        timestamp_ms: i64,
    ) -> CoreResult<Message> {
        self.next_seq += 1;
        let link_preview = extract_link_preview(&body);
        let msg = Message {
            id: format!("out-{:06}-{}", self.next_seq, Uuid::new_v4().simple()),
            chat_id: chat_id.to_string(),
            sender_id: sender_id.to_string(),
            sender_name: sender_name.to_string(),
            timestamp_ms,
            body,
            reactions: Vec::new(),
            status: DeliveryStatus::Sent,
            is_outgoing: true,
            reply_to: None,
            edited_at_ms: None,
            deleted: false,
            expires_at_ms: None,
            forwarded: false,
            link_preview,
        };
        self.sent_log.push(msg.clone());
        Ok(msg)
    }

    fn send_reaction(
        &mut self,
        _chat_id: &str,
        _message_id: &str,
        _emoji: &str,
        _sender_id: &str,
        _remove: bool,
        _timestamp_ms: i64,
    ) -> CoreResult<()> {
        Ok(())
    }

    fn drain_incoming(&mut self) -> Vec<IncomingEvent> {
        self.incoming.drain(..).collect()
    }

    fn pull_sync_delta(&mut self, since_cursor: u64) -> CoreResult<SyncDelta> {
        let mut delta = SyncDelta {
            next_cursor: since_cursor,
            ..Default::default()
        };

        while let Some(front) = self.sync_batches.front() {
            if front.cursor <= since_cursor {
                self.sync_batches.pop_front();
                continue;
            }
            let batch = self
                .sync_batches
                .pop_front()
                .expect("front checked immediately above");
            delta.contacts.extend(batch.contacts);
            delta.chats.extend(batch.chats);
            delta.events.extend(batch.events);
            delta.next_cursor = delta.next_cursor.max(batch.cursor);
        }

        delta.events.extend(self.drain_incoming());
        Ok(delta)
    }
}

/// Configuration for the `presage` / `libsignal` transport integration hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresageConfig {
    pub store_path: String,
    pub device_name: String,
    pub staging_server: bool,
}

impl Default for PresageConfig {
    fn default() -> Self {
        Self {
            store_path: "signal-presage.db".into(),
            device_name: "signal-rs desktop".into(),
            staging_server: false,
        }
    }
}

/// Integration hook for wiring `presage` + `libsignal` as a live Signal transport.
#[derive(Debug, Clone)]
pub struct PresageServiceHook {
    config: PresageConfig,
    linked: bool,
    queued_test_envelopes: Vec<String>,
    attachment_cdn_metadata: Vec<AttachmentCdnMetadata>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentCdnMetadata {
    pub hash: String,
    pub cdn_id: u64,
    pub key: Vec<u8>,
    pub digest: Vec<u8>,
}

impl PresageServiceHook {
    pub fn new(config: PresageConfig) -> Self {
        Self {
            config,
            linked: false,
            queued_test_envelopes: Vec::new(),
            attachment_cdn_metadata: Vec::new(),
        }
    }

    pub fn config(&self) -> &PresageConfig {
        &self.config
    }

    pub fn is_linked(&self) -> bool {
        self.linked
    }

    pub fn provisioning_uri_hint(&self) -> String {
        format!(
            "sgnl://linkdevice?device_name={}&staging={}",
            self.config.device_name.replace(' ', "%20"),
            self.config.staging_server
        )
    }

    pub fn set_linked(&mut self, linked: bool) {
        self.linked = linked;
    }

    pub fn complete_qr_handshake(&mut self, _device_id: u32) {
        self.linked = true;
    }

    pub fn queue_test_envelope(&mut self, chat_id: &str, text: &str) -> CoreResult<()> {
        self.queued_test_envelopes
            .push(format!("{chat_id}: {text}"));
        Ok(())
    }

    pub fn queue_attachment_cdn_metadata(&mut self, metadata: AttachmentCdnMetadata) {
        self.attachment_cdn_metadata.push(metadata);
    }

    pub fn attachment_cdn_metadata(&self) -> &[AttachmentCdnMetadata] {
        &self.attachment_cdn_metadata
    }

    pub fn queued_test_envelopes(&self) -> &[String] {
        &self.queued_test_envelopes
    }
}

impl SignalService for PresageServiceHook {
    fn backend_name(&self) -> &'static str {
        "presage-hook"
    }

    fn send_message(
        &mut self,
        _chat_id: &str,
        _sender_id: &str,
        _sender_name: &str,
        _body: MessageBody,
        _timestamp_ms: i64,
    ) -> CoreResult<Message> {
        Err(CoreError::Service(
            "presage device is not linked yet; link via QR provisioning to enable live Signal transport".into(),
        ))
    }

    fn send_reaction(
        &mut self,
        _chat_id: &str,
        _message_id: &str,
        _emoji: &str,
        _sender_id: &str,
        _remove: bool,
        _timestamp_ms: i64,
    ) -> CoreResult<()> {
        Err(CoreError::Service(
            "presage device is not linked yet; cannot send reaction".into(),
        ))
    }

    fn drain_incoming(&mut self) -> Vec<IncomingEvent> {
        Vec::new()
    }

    fn pull_sync_delta(&mut self, since_cursor: u64) -> CoreResult<SyncDelta> {
        if !self.linked {
            return Err(CoreError::Service(
                "presage device is not linked yet; complete QR device linking before syncing"
                    .into(),
            ));
        }
        Ok(SyncDelta {
            next_cursor: since_cursor,
            ..Default::default()
        })
    }
}
