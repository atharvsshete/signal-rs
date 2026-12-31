use std::fs;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::{CoreError, CoreResult};
use crate::models::{
    Chat, ChatKind, Contact, DeliveryStatus, LinkPreview, Message, MessageBody, Reaction,
    ReplyQuote, SearchHit, extract_link_preview,
};

/// Platform-aware application data paths with a safe local fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    data_dir: PathBuf,
}

impl AppPaths {
    pub fn new() -> Self {
        let data_dir = ProjectDirs::from("org", "signal-rs", "signal-rs")
            .map(|dirs| dirs.data_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".signal-rs"));
        Self { data_dir }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("signal.db")
    }

    pub fn media_dir(&self) -> PathBuf {
        self.data_dir.join("media")
    }
}

impl Default for AppPaths {
    fn default() -> Self {
        Self::new()
    }
}

pub struct LocalStore {
    conn: Connection,
}

pub fn load_or_create_db_key(data_dir: impl AsRef<Path>) -> CoreResult<String> {
    let data_dir = data_dir.as_ref();
    fs::create_dir_all(data_dir)?;
    let key_path = data_dir.join(".db_key");
    if key_path.is_file() {
        let key = fs::read_to_string(&key_path)?.trim().to_string();
        if key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(key);
        }
    }
    let mut hasher = Sha256::new();
    hasher.update(Uuid::new_v4().as_bytes());
    let key = format!("{:x}", hasher.finalize());
    fs::write(&key_path, &key)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(key)
}

impl LocalStore {
    pub fn open(path: impl AsRef<Path>) -> CoreResult<Self> {
        let conn = Connection::open(path)?;
        let store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_encrypted(path: impl AsRef<Path>, key: &str) -> CoreResult<Self> {
        let conn = Connection::open(path)?;
        let escaped = key.replace('\'', "''");
        conn.execute_batch(&format!("PRAGMA key = '{escaped}';"))?;
        let _: i64 = conn.query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0))?;
        let store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    pub fn open_in_memory() -> CoreResult<Self> {
        let conn = Connection::open_in_memory()?;
        let store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    fn init_schema(&self) -> CoreResult<()> {
        self.conn.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            PRAGMA journal_mode = WAL;

            CREATE TABLE IF NOT EXISTS contacts (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                phone_number TEXT,
                avatar_hex TEXT NOT NULL,
                is_self INTEGER NOT NULL DEFAULT 0,
                blocked INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS chats (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                kind_json TEXT NOT NULL,
                unread_count INTEGER NOT NULL DEFAULT 0,
                last_message_preview TEXT,
                last_message_at INTEGER,
                avatar_hex TEXT NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0,
                muted INTEGER NOT NULL DEFAULT 0,
                archived INTEGER NOT NULL DEFAULT 0,
                disappearing_timer_secs INTEGER
            );

            CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
                sender_id TEXT NOT NULL,
                sender_name TEXT NOT NULL,
                timestamp_ms INTEGER NOT NULL,
                body_kind TEXT NOT NULL,
                body_json TEXT NOT NULL,
                searchable_text TEXT NOT NULL,
                status TEXT NOT NULL,
                is_outgoing INTEGER NOT NULL DEFAULT 0,
                reply_json TEXT,
                edited_at_ms INTEGER,
                deleted INTEGER NOT NULL DEFAULT 0,
                expires_at_ms INTEGER,
                forwarded INTEGER NOT NULL DEFAULT 0,
                link_preview_json TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_messages_chat_time
                ON messages(chat_id, timestamp_ms ASC, id ASC);

            CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
                message_id UNINDEXED,
                chat_id UNINDEXED,
                sender_name,
                content
            );

            CREATE TABLE IF NOT EXISTS reactions (
                message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                emoji TEXT NOT NULL,
                sender_id TEXT NOT NULL,
                timestamp_ms INTEGER NOT NULL,
                PRIMARY KEY (message_id, emoji, sender_id)
            );

            CREATE TABLE IF NOT EXISTS sync_state (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )?;
        self.ensure_column("contacts", "blocked", "INTEGER NOT NULL DEFAULT 0")?;
        self.ensure_column("chats", "archived", "INTEGER NOT NULL DEFAULT 0")?;
        self.ensure_column("chats", "disappearing_timer_secs", "INTEGER")?;
        self.ensure_column("messages", "reply_json", "TEXT")?;
        self.ensure_column("messages", "edited_at_ms", "INTEGER")?;
        self.ensure_column("messages", "deleted", "INTEGER NOT NULL DEFAULT 0")?;
        self.ensure_column("messages", "expires_at_ms", "INTEGER")?;
        self.ensure_column("messages", "forwarded", "INTEGER NOT NULL DEFAULT 0")?;
        self.ensure_column("messages", "link_preview_json", "TEXT")?;
        Ok(())
    }

    fn ensure_column(&self, table: &str, column: &str, definition: &str) -> CoreResult<()> {
        let mut stmt = self.conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let mut rows = stmt.query([])?;
        let mut found = false;
        while let Some(row) = rows.next()? {
            if row.get::<_, String>(1)? == column {
                found = true;
                break;
            }
        }
        drop(rows);
        drop(stmt);
        if !found {
            self.conn.execute_batch(&format!(
                "ALTER TABLE {table} ADD COLUMN {column} {definition}"
            ))?;
        }
        Ok(())
    }

    pub fn get_sync_meta(&self, key: &str) -> CoreResult<Option<String>> {
        let value = self
            .conn
            .query_row(
                "SELECT value FROM sync_state WHERE key = ?1",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        Ok(value)
    }

    pub fn set_sync_meta(&self, key: &str, value: &str) -> CoreResult<()> {
        self.conn.execute(
            "INSERT INTO sync_state (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn delete_sync_meta(&self, key: &str) -> CoreResult<()> {
        self.conn
            .execute("DELETE FROM sync_state WHERE key = ?1", params![key])?;
        Ok(())
    }

    pub fn upsert_contact(&self, contact: &Contact) -> CoreResult<()> {
        self.conn.execute(
            "INSERT INTO contacts (id, name, phone_number, avatar_hex, is_self, blocked)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                phone_number = excluded.phone_number,
                avatar_hex = excluded.avatar_hex,
                is_self = excluded.is_self,
                blocked = excluded.blocked",
            params![
                contact.id,
                contact.name,
                contact.phone_number,
                contact.avatar_hex,
                i32::from(contact.is_self),
                i32::from(contact.blocked),
            ],
        )?;
        Ok(())
    }

    pub fn get_contact(&self, contact_id: &str) -> CoreResult<Option<Contact>> {
        let contact = self
            .conn
            .query_row(
                "SELECT id, name, phone_number, avatar_hex, is_self, blocked
                 FROM contacts WHERE id = ?1",
                params![contact_id],
                |row| {
                    Ok(Contact {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        phone_number: row.get(2)?,
                        avatar_hex: row.get(3)?,
                        is_self: row.get::<_, i32>(4)? != 0,
                        blocked: row.get::<_, i32>(5)? != 0,
                    })
                },
            )
            .optional()?;
        Ok(contact)
    }

    pub fn list_contacts(&self) -> CoreResult<Vec<Contact>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, phone_number, avatar_hex, is_self, blocked
             FROM contacts ORDER BY name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Contact {
                id: row.get(0)?,
                name: row.get(1)?,
                phone_number: row.get(2)?,
                avatar_hex: row.get(3)?,
                is_self: row.get::<_, i32>(4)? != 0,
                blocked: row.get::<_, i32>(5)? != 0,
            })
        })?;
        let mut contacts = Vec::new();
        for row in rows {
            contacts.push(row?);
        }
        Ok(contacts)
    }

    pub fn upsert_chat(&self, chat: &Chat) -> CoreResult<()> {
        let kind_json = serde_json::to_string(&chat.kind)?;
        self.conn.execute(
            "INSERT INTO chats (id, title, kind_json, unread_count, last_message_preview, last_message_at, avatar_hex, pinned, muted, archived, disappearing_timer_secs)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                kind_json = excluded.kind_json,
                unread_count = excluded.unread_count,
                last_message_preview = excluded.last_message_preview,
                last_message_at = excluded.last_message_at,
                avatar_hex = excluded.avatar_hex,
                pinned = excluded.pinned,
                muted = excluded.muted,
                archived = excluded.archived,
                disappearing_timer_secs = excluded.disappearing_timer_secs",
            params![
                chat.id,
                chat.title,
                kind_json,
                chat.unread_count,
                chat.last_message_preview,
                chat.last_message_at,
                chat.avatar_hex,
                i32::from(chat.pinned),
                i32::from(chat.muted),
                i32::from(chat.archived),
                chat.disappearing_timer_secs.map(|v| v as i64),
            ],
        )?;
        Ok(())
    }

    pub fn get_chat(&self, chat_id: &str) -> CoreResult<Option<Chat>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, kind_json, unread_count, last_message_preview, last_message_at, avatar_hex, pinned, muted, archived, disappearing_timer_secs
             FROM chats WHERE id = ?1",
        )?;
        let row = stmt
            .query_row(params![chat_id], |row| {
                let kind_json: String = row.get(2)?;
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    kind_json,
                    row.get::<_, u32>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<i64>>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, i32>(7)? != 0,
                    row.get::<_, i32>(8)? != 0,
                    row.get::<_, i32>(9)? != 0,
                    row.get::<_, Option<i64>>(10)?.map(|v| v as u64),
                ))
            })
            .optional()?;

        match row {
            Some((
                id,
                title,
                kind_json,
                unread_count,
                last_message_preview,
                last_message_at,
                avatar_hex,
                pinned,
                muted,
                archived,
                disappearing_timer_secs,
            )) => {
                let kind: ChatKind = serde_json::from_str(&kind_json)?;
                Ok(Some(Chat {
                    id,
                    title,
                    kind,
                    unread_count,
                    last_message_preview,
                    last_message_at,
                    avatar_hex,
                    pinned,
                    muted,
                    archived,
                    disappearing_timer_secs,
                }))
            }
            None => Ok(None),
        }
    }

    pub fn list_chats(&self) -> CoreResult<Vec<Chat>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, title, kind_json, unread_count, last_message_preview, last_message_at, avatar_hex, pinned, muted, archived, disappearing_timer_secs
             FROM chats
             ORDER BY pinned DESC, COALESCE(last_message_at, 0) DESC, title ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, u32>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<i64>>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, i32>(7)? != 0,
                row.get::<_, i32>(8)? != 0,
                row.get::<_, i32>(9)? != 0,
                row.get::<_, Option<i64>>(10)?.map(|v| v as u64),
            ))
        })?;

        let mut chats = Vec::new();
        for row in rows {
            let (
                id,
                title,
                kind_json,
                unread_count,
                last_message_preview,
                last_message_at,
                avatar_hex,
                pinned,
                muted,
                archived,
                disappearing_timer_secs,
            ) = row?;
            let kind: ChatKind = serde_json::from_str(&kind_json)?;
            chats.push(Chat {
                id,
                title,
                kind,
                unread_count,
                last_message_preview,
                last_message_at,
                avatar_hex,
                pinned,
                muted,
                archived,
                disappearing_timer_secs,
            });
        }
        Ok(chats)
    }

    pub fn set_chat_pinned(&self, chat_id: &str, pinned: bool) -> CoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE chats SET pinned = ?1 WHERE id = ?2",
            params![i32::from(pinned), chat_id],
        )?;
        if changed == 0 {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        Ok(())
    }

    pub fn set_chat_muted(&self, chat_id: &str, muted: bool) -> CoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE chats SET muted = ?1 WHERE id = ?2",
            params![i32::from(muted), chat_id],
        )?;
        if changed == 0 {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        Ok(())
    }

    pub fn set_chat_archived(&self, chat_id: &str, archived: bool) -> CoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE chats SET archived = ?1 WHERE id = ?2",
            params![i32::from(archived), chat_id],
        )?;
        if changed == 0 {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        Ok(())
    }

    pub fn mark_chat_unread(&self, chat_id: &str) -> CoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE chats SET unread_count = MAX(unread_count, 1) WHERE id = ?1",
            params![chat_id],
        )?;
        if changed == 0 {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        Ok(())
    }

    pub fn mark_chat_read(&self, chat_id: &str) -> CoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE chats SET unread_count = 0 WHERE id = ?1",
            params![chat_id],
        )?;
        if changed == 0 {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        Ok(())
    }

    pub fn increment_unread(&self, chat_id: &str) -> CoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE chats SET unread_count = unread_count + 1 WHERE id = ?1",
            params![chat_id],
        )?;
        if changed == 0 {
            return Err(CoreError::ChatNotFound(chat_id.to_string()));
        }
        Ok(())
    }

    pub fn insert_message(&self, message: &Message, increment_unread: bool) -> CoreResult<()> {
        if self.get_chat(&message.chat_id)?.is_none() {
            return Err(CoreError::ChatNotFound(message.chat_id.clone()));
        }

        let body_json = serde_json::to_string(&message.body)?;
        let searchable = if message.deleted {
            String::new()
        } else {
            message.body.searchable_text()
        };
        let preview = message.body.preview_text();
        let reply_json = message
            .reply_to
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        let link_preview: Option<LinkPreview> = if message.deleted {
            None
        } else {
            message
                .link_preview
                .clone()
                .or_else(|| extract_link_preview(&message.body))
        };
        let link_preview_json = link_preview
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;

        self.conn.execute(
            "INSERT OR REPLACE INTO messages
                (id, chat_id, sender_id, sender_name, timestamp_ms, body_kind, body_json, searchable_text, status, is_outgoing, reply_json, edited_at_ms, deleted, expires_at_ms, forwarded, link_preview_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
            params![
                message.id,
                message.chat_id,
                message.sender_id,
                message.sender_name,
                message.timestamp_ms,
                message.body.kind_str(),
                body_json,
                searchable,
                message.status.as_str(),
                i32::from(message.is_outgoing),
                reply_json,
                message.edited_at_ms,
                i32::from(message.deleted),
                message.expires_at_ms,
                i32::from(message.forwarded),
                link_preview_json,
            ],
        )?;

        self.conn.execute(
            "DELETE FROM messages_fts WHERE message_id = ?1",
            params![message.id],
        )?;
        self.conn.execute(
            "INSERT INTO messages_fts (message_id, chat_id, sender_name, content)
             VALUES (?1, ?2, ?3, ?4)",
            params![message.id, message.chat_id, message.sender_name, searchable],
        )?;

        for reaction in &message.reactions {
            self.conn.execute(
                "INSERT OR REPLACE INTO reactions (message_id, emoji, sender_id, timestamp_ms)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    message.id,
                    reaction.emoji,
                    reaction.sender_id,
                    reaction.timestamp_ms
                ],
            )?;
        }

        let unread_delta: u32 = if increment_unread { 1 } else { 0 };
        self.conn.execute(
            "UPDATE chats
             SET last_message_preview = CASE
                    WHEN last_message_at IS NULL OR ?2 >= last_message_at THEN ?1
                    ELSE last_message_preview
                 END,
                 last_message_at = CASE
                    WHEN last_message_at IS NULL OR ?2 >= last_message_at THEN ?2
                    ELSE last_message_at
                 END,
                 unread_count = unread_count + ?3
             WHERE id = ?4",
            params![preview, message.timestamp_ms, unread_delta, message.chat_id],
        )?;

        Ok(())
    }

    pub fn list_messages(&self, chat_id: &str) -> CoreResult<Vec<Message>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, chat_id, sender_id, sender_name, timestamp_ms, body_json, status, is_outgoing, reply_json, edited_at_ms, deleted, expires_at_ms, forwarded, link_preview_json
             FROM messages
             WHERE chat_id = ?1
             ORDER BY timestamp_ms ASC, id ASC",
        )?;
        let rows = stmt.query_map(params![chat_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, i32>(7)? != 0,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, Option<i64>>(9)?,
                row.get::<_, i32>(10)? != 0,
                row.get::<_, Option<i64>>(11)?,
                row.get::<_, i32>(12)? != 0,
                row.get::<_, Option<String>>(13)?,
            ))
        })?;

        let mut messages = Vec::new();
        for row in rows {
            let (
                id,
                chat_id,
                sender_id,
                sender_name,
                timestamp_ms,
                body_json,
                status,
                is_outgoing,
                reply_json,
                edited_at_ms,
                deleted,
                expires_at_ms,
                forwarded,
                link_preview_json,
            ) = row?;
            let body: MessageBody = serde_json::from_str(&body_json)?;
            let reply_to = reply_json
                .as_deref()
                .map(serde_json::from_str::<ReplyQuote>)
                .transpose()?;
            let link_preview = link_preview_json
                .as_deref()
                .map(serde_json::from_str::<LinkPreview>)
                .transpose()?;
            let reactions = self.list_reactions(&id)?;
            messages.push(Message {
                id,
                chat_id,
                sender_id,
                sender_name,
                timestamp_ms,
                body,
                reactions,
                status: DeliveryStatus::parse(&status),
                is_outgoing,
                reply_to,
                edited_at_ms,
                deleted,
                expires_at_ms,
                forwarded,
                link_preview,
            });
        }
        Ok(messages)
    }

    pub fn get_message(&self, message_id: &str) -> CoreResult<Option<Message>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, chat_id, sender_id, sender_name, timestamp_ms, body_json, status, is_outgoing, reply_json, edited_at_ms, deleted, expires_at_ms, forwarded, link_preview_json
             FROM messages WHERE id = ?1",
        )?;
        let row = stmt
            .query_row(params![message_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, i32>(7)? != 0,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, Option<i64>>(9)?,
                    row.get::<_, i32>(10)? != 0,
                    row.get::<_, Option<i64>>(11)?,
                    row.get::<_, i32>(12)? != 0,
                    row.get::<_, Option<String>>(13)?,
                ))
            })
            .optional()?;

        match row {
            Some((
                id,
                chat_id,
                sender_id,
                sender_name,
                timestamp_ms,
                body_json,
                status,
                is_outgoing,
                reply_json,
                edited_at_ms,
                deleted,
                expires_at_ms,
                forwarded,
                link_preview_json,
            )) => {
                let body: MessageBody = serde_json::from_str(&body_json)?;
                let reply_to = reply_json
                    .as_deref()
                    .map(serde_json::from_str::<ReplyQuote>)
                    .transpose()?;
                let link_preview = link_preview_json
                    .as_deref()
                    .map(serde_json::from_str::<LinkPreview>)
                    .transpose()?;
                let reactions = self.list_reactions(&id)?;
                Ok(Some(Message {
                    id,
                    chat_id,
                    sender_id,
                    sender_name,
                    timestamp_ms,
                    body,
                    reactions,
                    status: DeliveryStatus::parse(&status),
                    is_outgoing,
                    reply_to,
                    edited_at_ms,
                    deleted,
                    expires_at_ms,
                    forwarded,
                    link_preview,
                }))
            }
            None => Ok(None),
        }
    }

    pub fn edit_message(
        &self,
        message_id: &str,
        new_text: &str,
        edited_at_ms: i64,
    ) -> CoreResult<()> {
        let mut message = self
            .get_message(message_id)?
            .ok_or_else(|| CoreError::MessageNotFound(message_id.to_string()))?;
        if message.deleted {
            return Err(CoreError::MessageNotFound(message_id.to_string()));
        }
        message.body = MessageBody::Text(new_text.to_string());
        message.link_preview = extract_link_preview(&message.body);
        message.edited_at_ms = Some(edited_at_ms);
        self.insert_message(&message, false)
    }

    pub fn delete_message(&self, message_id: &str) -> CoreResult<()> {
        let mut message = self
            .get_message(message_id)?
            .ok_or_else(|| CoreError::MessageNotFound(message_id.to_string()))?;
        message.body = MessageBody::Text("This message was deleted".to_string());
        message.deleted = true;
        self.insert_message(&message, false)
    }

    pub fn purge_expired_messages(&self, now_ms: i64) -> CoreResult<usize> {
        let changed = self.conn.execute(
            "DELETE FROM messages WHERE expires_at_ms IS NOT NULL AND expires_at_ms <= ?1",
            params![now_ms],
        )?;
        self.conn.execute(
            "DELETE FROM messages_fts WHERE message_id NOT IN (SELECT id FROM messages)",
            [],
        )?;
        Ok(changed)
    }

    fn list_reactions(&self, message_id: &str) -> CoreResult<Vec<Reaction>> {
        let mut stmt = self.conn.prepare(
            "SELECT emoji, sender_id, timestamp_ms
             FROM reactions
             WHERE message_id = ?1
             ORDER BY timestamp_ms ASC, emoji ASC",
        )?;
        let rows = stmt.query_map(params![message_id], |row| {
            Ok(Reaction {
                emoji: row.get(0)?,
                sender_id: row.get(1)?,
                timestamp_ms: row.get(2)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Toggles a reaction on a message. Returns `true` if added, `false` if removed.
    pub fn toggle_reaction(
        &self,
        message_id: &str,
        emoji: &str,
        sender_id: &str,
        timestamp_ms: i64,
    ) -> CoreResult<bool> {
        if self.get_message(message_id)?.is_none() {
            return Err(CoreError::MessageNotFound(message_id.to_string()));
        }

        let deleted = self.conn.execute(
            "DELETE FROM reactions WHERE message_id = ?1 AND emoji = ?2 AND sender_id = ?3",
            params![message_id, emoji, sender_id],
        )?;
        if deleted > 0 {
            return Ok(false);
        }

        self.conn.execute(
            "INSERT INTO reactions (message_id, emoji, sender_id, timestamp_ms)
             VALUES (?1, ?2, ?3, ?4)",
            params![message_id, emoji, sender_id, timestamp_ms],
        )?;
        Ok(true)
    }

    /// Inserts or replaces a reaction without toggling it.
    pub fn set_reaction(
        &self,
        message_id: &str,
        emoji: &str,
        sender_id: &str,
        timestamp_ms: i64,
    ) -> CoreResult<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO reactions (message_id, emoji, sender_id, timestamp_ms)
             VALUES (?1, ?2, ?3, ?4)",
            params![message_id, emoji, sender_id, timestamp_ms],
        )?;
        Ok(())
    }

    /// Removes a reaction if present.
    pub fn remove_reaction(
        &self,
        message_id: &str,
        emoji: &str,
        sender_id: &str,
    ) -> CoreResult<()> {
        self.conn.execute(
            "DELETE FROM reactions WHERE message_id = ?1 AND emoji = ?2 AND sender_id = ?3",
            params![message_id, emoji, sender_id],
        )?;
        Ok(())
    }

    pub fn update_delivery_status(
        &self,
        message_id: &str,
        status: DeliveryStatus,
    ) -> CoreResult<()> {
        let changed = self.conn.execute(
            "UPDATE messages SET status = ?1 WHERE id = ?2",
            params![status.as_str(), message_id],
        )?;
        if changed == 0 {
            return Err(CoreError::MessageNotFound(message_id.to_string()));
        }
        Ok(())
    }

    /// Full-text search over messages using SQLite FTS5.
    pub fn search_messages(
        &self,
        query: &str,
        chat_id: Option<&str>,
    ) -> CoreResult<Vec<SearchHit>> {
        let cleaned = sanitize_fts_query(query);
        if cleaned.is_empty() {
            return Ok(Vec::new());
        }

        let mut hits = Vec::new();
        if let Some(cid) = chat_id {
            let mut stmt = self.conn.prepare(
                "SELECT m.id, m.chat_id, c.title, m.sender_name,
                        snippet(messages_fts, 3, '[', ']', '…', 12),
                        m.timestamp_ms
                 FROM messages_fts
                 JOIN messages m ON m.id = messages_fts.message_id
                 JOIN chats c ON c.id = m.chat_id
                 WHERE messages_fts MATCH ?1 AND m.chat_id = ?2
                 ORDER BY m.timestamp_ms DESC
                 LIMIT 50",
            )?;
            let rows = stmt.query_map(params![cleaned, cid], |row| {
                Ok(SearchHit {
                    message_id: row.get(0)?,
                    chat_id: row.get(1)?,
                    chat_title: row.get(2)?,
                    sender_name: row.get(3)?,
                    snippet: row.get(4)?,
                    timestamp_ms: row.get(5)?,
                })
            })?;
            for r in rows {
                hits.push(r?);
            }
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT m.id, m.chat_id, c.title, m.sender_name,
                        snippet(messages_fts, 3, '[', ']', '…', 12),
                        m.timestamp_ms
                 FROM messages_fts
                 JOIN messages m ON m.id = messages_fts.message_id
                 JOIN chats c ON c.id = m.chat_id
                 WHERE messages_fts MATCH ?1
                 ORDER BY m.timestamp_ms DESC
                 LIMIT 50",
            )?;
            let rows = stmt.query_map(params![cleaned], |row| {
                Ok(SearchHit {
                    message_id: row.get(0)?,
                    chat_id: row.get(1)?,
                    chat_title: row.get(2)?,
                    sender_name: row.get(3)?,
                    snippet: row.get(4)?,
                    timestamp_ms: row.get(5)?,
                })
            })?;
            for r in rows {
                hits.push(r?);
            }
        }
        Ok(hits)
    }
}

fn sanitize_fts_query(raw: &str) -> String {
    raw.split_whitespace()
        .filter_map(|token| {
            let stripped: String = token
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if stripped.is_empty() {
                None
            } else {
                Some(format!("\"{stripped}\"*"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
