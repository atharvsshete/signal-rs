use std::collections::VecDeque;

use uuid::Uuid;

use crate::error::{CoreError, CoreResult};
use crate::models::{DeliveryStatus, Message, MessageBody};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IncomingEvent {
    MessageReceived(Message),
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
}

/// Deterministic local/in-memory Signal transport.
#[derive(Debug, Default)]
pub struct LocalSignalService {
    next_seq: u64,
    incoming: VecDeque<IncomingEvent>,
    sent_log: Vec<Message>,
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
        };
        self.incoming
            .push_back(IncomingEvent::MessageReceived(msg.clone()));
        msg
    }

    pub fn sent_messages(&self) -> &[Message] {
        &self.sent_log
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
}

impl PresageServiceHook {
    pub fn new(config: PresageConfig) -> Self {
        Self {
            config,
            linked: false,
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
}
