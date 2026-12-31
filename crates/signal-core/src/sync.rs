use qrcode::{Color, QrCode};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::{CoreError, CoreResult};
use crate::models::{Chat, Contact};
use crate::service::IncomingEvent;

/// Device linking state persisted in the local SQLite `sync_state` table.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkState {
    #[default]
    Unlinked,
    PendingQr {
        provisioning_uri: String,
        qr_matrix: Vec<Vec<bool>>,
        qr_ascii: String,
        device_name: String,
    },
    Linked {
        device_id: u32,
        device_name: String,
        linked_at_ms: i64,
    },
}

impl LinkState {
    pub fn is_linked(&self) -> bool {
        matches!(self, Self::Linked { .. })
    }

    pub fn device_name(&self) -> Option<&str> {
        match self {
            Self::Unlinked => None,
            Self::PendingQr { device_name, .. } | Self::Linked { device_name, .. } => {
                Some(device_name)
            }
        }
    }
}

/// Current synchronization lifecycle status.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncStatus {
    #[default]
    Idle,
    Syncing,
    Synced {
        last_sync_ms: i64,
        cursor: u64,
    },
    Error(String),
}

/// Summary of one synchronization pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncReport {
    pub contacts_synced: usize,
    pub chats_synced: usize,
    pub messages_synced: usize,
    pub reactions_synced: usize,
    pub receipts_applied: usize,
    pub new_cursor: u64,
    pub synced_at_ms: i64,
}

/// Delta of server-side state returned by a pull from `since_cursor`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncDelta {
    pub contacts: Vec<Contact>,
    pub chats: Vec<Chat>,
    pub events: Vec<IncomingEvent>,
    pub next_cursor: u64,
    #[serde(default)]
    pub avatar_paths: Vec<(String, String)>,
}

/// Builds a Signal-style device linking provisioning URI.
pub fn provisioning_uri(device_name: &str) -> String {
    let device_id = Uuid::new_v4().simple();
    format!(
        "sgnl://linkdevice?device_name={}&device_id={}&capabilities=text,media,reactions,receipts",
        percent_encode(device_name),
        device_id
    )
}

/// Builds a [`LinkState::PendingQr`] with a real scannable QR matrix and
/// compact Unicode half-block ASCII rendering.
pub fn start_link_state(device_name: impl Into<String>) -> CoreResult<LinkState> {
    let device_name = device_name.into();
    let provisioning_uri = provisioning_uri(&device_name);
    let code = QrCode::new(provisioning_uri.as_bytes())
        .map_err(|e| CoreError::Service(format!("failed to encode device link QR: {e}")))?;
    let width = code.width();
    let colors = code.to_colors();
    let qr_matrix: Vec<Vec<bool>> = colors
        .chunks(width)
        .map(|row| row.iter().map(|c| *c == Color::Dark).collect())
        .collect();
    let qr_ascii = render_qr_ascii(&qr_matrix);

    Ok(LinkState::PendingQr {
        provisioning_uri,
        qr_matrix,
        qr_ascii,
        device_name,
    })
}

/// Renders a boolean QR matrix with two vertical modules per character using
/// Unicode half-block glyphs for a compact terminal/UI preview.
pub fn render_qr_ascii(matrix: &[Vec<bool>]) -> String {
    let mut out = String::new();
    let height = matrix.len();
    let width = matrix.iter().map(Vec::len).max().unwrap_or(0);
    for y in (0..height).step_by(2) {
        if !out.is_empty() {
            out.push('\n');
        }
        for x in 0..width {
            let top = matrix
                .get(y)
                .and_then(|row| row.get(x))
                .copied()
                .unwrap_or(false);
            let bottom = matrix
                .get(y + 1)
                .and_then(|row| row.get(x))
                .copied()
                .unwrap_or(false);
            out.push(match (top, bottom) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
    }
    out
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}
