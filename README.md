<img src="assets/icon.svg" width="64" height="64" alt="signal-rs">

# signal-rs

A fast, native, **AMOLED-first** Signal Desktop client written in Rust, featuring a GPU-accelerated **GPUI 0.3** frontend backed by a UI-agnostic core.

## Highlights

- **Pure AMOLED Signal Desktop layout** — True `#000000` black canvas, ultra-dark elevated surfaces, Signal Blue (`#2C6BED`) accents, and WCAG 2.1 contrast verification.
- **Encrypted local persistence** — SQLCipher encrypted SQLite database at rest, WAL journaling, and FTS5 full-text message search with highlighted snippets.
- **Complete emoji experience** — Unicode/Signal emoji catalog (~1,900+ emojis across all 9 categories), skin-tone swatches, recent emojis, shortcode and keyword search, and emoji reactions.
- **Rich media messaging** — Pictures (PNG/JPEG/WebP/GIF validation, SHA-256 content-addressed store, native OS file picker, click-to-zoom lightbox), generic file attachments, and voice notes.
- **Stickers** — Built-in sticker packs plus custom JSON pack import.
- **Rich messaging** — Quoted replies, message edit and delete, disappearing messages timer, typing indicators, and read receipts toggle.
- **Sync and linking** — Sync engine with incremental cursor, QR device linking (`sgnl://linkdevice?...`), background sync loop with desktop notifications (`notify-rust`), and a `PresageServiceHook` transport seam for `presage` / `libsignal`.
- **Native GPU frontend** — `signal-ui-gpui`, built on [`gpui`](https://gpui.rs) `0.3`.

## Workspace Layout

```text
signal-rs/
├── crates/
│   ├── signal-core/     # Models, SQLCipher+FTS5 store, media, stickers, emojis, AMOLED theme, AppController
│   └── signal-ui-gpui/  # Native AMOLED desktop frontend (gpui 0.3)
├── assets/
├── docs/ARCHITECTURE.md
└── .github/workflows/ci.yml
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the crate boundaries, database schema, media store, and `presage` transport mapping.

## Getting Started

Run the full test suite:

```bash
cargo test --workspace
```

Launch the AMOLED client:

```bash
cargo run -p signal-ui-gpui
```

## Keyboard Shortcuts

| Action | Shortcut |
|---|---|
| Send message / save edit | `Enter` |
| Toggle search vs. composer focus | `Tab` |
| Clear focused search or composer text | `Ctrl+U` / `Cmd+U` |
| Clear search / unfocus search | `Esc` |
| Close active picker (emoji, sticker, reactions) | `Esc` |

Standard text-editing keys (arrow keys, `Backspace`, selection) work in the text fields. The client runs a background sync tick every 15 seconds and emits `notify-rust` desktop notifications for muted-aware incoming messages.

## License

Licensed under **AGPL-3.0-or-later** (see [LICENSE](LICENSE)), compatible with `libsignal` and `presage`.
