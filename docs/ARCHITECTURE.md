# Architecture

`signal-rs` is a Cargo workspace with a UI-agnostic core and two native desktop frontends. Domain state, persistence, media handling, and all mutations live in `signal-core`; the frontends only render state and translate user input into `AppController` actions.

```text
┌─────────────────────────┐        ┌─────────────────────────┐
│   signal-ui-iced        │        │   signal-ui-gpui        │
│   iced 0.14             │        │   gpui 0.3              │
│   sidebar · chat ·      │        │   sidebar · chat ·      │
│   pickers · lightbox    │        │   pickers · panels      │
└────────────┬────────────┘        └────────────┬────────────┘
             │  UiMessage / AppController       │
             └───────────────┬──────────────────┘
                             ▼
┌──────────────────────────────────────────────────────────┐
│                     signal-core                          │
│  AppController · models · emojis · stickers · theme     │
│  LocalStore (SQLCipher + FTS5) · MediaStore (SHA-256)   │
│  Sync engine · SignalService trait                       │
│    ├── LocalSignalService   (deterministic/offline)      │
│    └── PresageServiceHook   (presage / libsignal seam)   │
└──────────────────────────────────────────────────────────┘
```

## Crates

| Crate | Responsibilities |
|---|---|
| `signal-core` | Domain models (`Chat`, `Message`, `MessageBody`, attachments, `ReplyQuote`), SQLCipher-backed `LocalStore` with FTS5 search, `MediaStore`, Unicode emoji catalog and skin tones, sticker registry, AMOLED `AmoledPalette` with WCAG contrast checks, sync/link state, and `AppController`. Also defines the `SignalService` transport trait plus `LocalSignalService` and `PresageServiceHook`. |
| `signal-ui-iced` | `iced 0.14` client. Boots encrypted persistent storage with `load_or_create_db_key` + `AppController::open_encrypted_persistent` (falling back to demo data), renders the AMOLED Signal Desktop layout, emoji/sticker/reaction pickers, picture lightbox, and runs a 15-second background sync tick with `notify-rust` desktop notifications. |
| `signal-ui-gpui` | `gpui 0.3` client. Renders the same layout and delegates all mutations to `AppController`, with keyboard-driven search/composer handling. |

Neither frontend talks to SQLite or the filesystem directly; both call `AppController` methods so behavior remains consistent and testable headlessly.

## Persistence: SQLCipher + FTS5

`LocalStore` opens `signal.db` from the platform data directory (`directories::ProjectDirs`, fallback `.signal-rs/`). The Iced client generates a 64-hex-character key in `.db_key` (mode `0600` on Unix) and applies `PRAGMA key = '...'` before any query, encrypting the database at rest through `rusqlite`'s `bundled-sqlcipher` feature. Connections enable `PRAGMA foreign_keys = ON` and `PRAGMA journal_mode = WAL`.

Schema:

- `contacts(id PK, name, phone_number, avatar_hex, is_self)`
- `chats(id PK, title, kind_json, unread_count, last_message_preview, last_message_at, avatar_hex, pinned, muted, disappearing_timer_secs)`
- `messages(id PK, chat_id → chats.id ON DELETE CASCADE, sender_id, sender_name, timestamp_ms, body_kind, body_json, searchable_text, status, is_outgoing, reply_json, edited_at_ms, deleted, expires_at_ms)` with index `idx_messages_chat_time(chat_id, timestamp_ms, id)`
- `messages_fts` — FTS5 virtual table `(message_id UNINDEXED, chat_id UNINDEXED, sender_name, content)`, kept in sync on insert/update/delete; `search_messages` joins it back to `messages` and returns `snippet()` highlights
- `reactions(message_id → messages.id ON DELETE CASCADE, emoji, sender_id, timestamp_ms, PK(message_id, emoji, sender_id))`
- `sync_state(key PK, value)` — sync cursor, link state JSON, read-receipt preference, and last-sync metadata

`ensure_column` performs lightweight in-place migrations for newer message/chat fields (`reply_json`, `edited_at_ms`, `deleted`, `expires_at_ms`, `disappearing_timer_secs`).

## Media Store: SHA-256 Content Addressing

`MediaStore` stores blobs under `<data_dir>/media`, sharded by the first two hex characters of the SHA-256 digest:

- Pictures: validate PNG/JPEG/WebP/GIF headers and dimensions (default 10 MiB, 4096×4096), hash the bytes, and write `<root>/<shard>/<hash>.<ext>`. Identical bytes deduplicate to one file; metadata (`PictureAttachment`) records hash, dimensions, format, size, and caption.
- Generic files and voice notes: write `<root>/<shard>/<hash>`, referenced by `FileAttachment` / `VoiceNoteAttachment`.

Messages persist only these small references; frontends resolve bytes through `MediaStore::read_bytes` or `path_for`.

## Transport: `SignalService` and `PresageServiceHook`

`SignalService` is the transport seam: `send_message`, `send_reaction`, `drain_incoming`, and cursor-based `pull_sync_delta`. `LocalSignalService` is deterministic and in-memory for tests and offline demo mode. `AppController::sync_now` pulls a `SyncDelta`, upserts contacts/chats, applies incoming messages/reactions/receipts, advances the cursor in `sync_state`, and queues notifications.

`PresageServiceHook` carries `PresageConfig { store_path, device_name, staging_server }`, link state, queued test envelopes, and attachment CDN metadata (`AttachmentCdnMetadata { hash, cdn_id, key, digest }`). It is the integration seam for a live transport:

| `signal-rs` seam | `presage` / `libsignal` counterpart |
|---|---|
| `PresageConfig.store_path` | Separate `presage` SQLite protocol store (`SqliteStore`), distinct from the app's SQLCipher `signal.db` |
| `start_link_state` / `provisioning_uri` (`sgnl://linkdevice?...`) | `presage` QR device linking (`link_device` / provisioning flow), backed by `libsignal-service-rs` provisioning and `libsignal-client` `ProvisioningManager` |
| `send_message` | `presage` `Manager::send_message` / `libsignal-service-rs` message sender, encrypting per-recipient envelopes via `libsignal-client` session/group ciphers |
| `send_reaction` | Signal `DataMessage` reaction via `libsignal-service-rs`, encrypted with the same session/group cipher stack |
| `pull_sync_delta` / `drain_incoming` | `presage` receive stream / `libsignal-service-rs` envelope receiver, decrypting with `libsignal-client` stores; decrypted messages/receipts map into `SyncDelta` and `IncomingEvent` |
| `MediaStore` hash + `AttachmentCdnMetadata` | Signal CDN attachment upload/download in `libsignal-service-rs` (encrypted attachment key/digest and CDN id) |

The hook currently enforces link gating (sends/sync fail with a clear error until linked) and records queued test envelopes and CDN metadata; wiring a real `presage::Manager` behind the trait is isolated to this module without touching persistence or UI code.
