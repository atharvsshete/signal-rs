<img src="assets/icon.svg" width="64" height="64" alt="signal-rs">

# signal-rs

A fast, native, **AMOLED-first** Signal Desktop client written in Rust, featuring both **Iced** and **GPUI** frontends sharing a common core.

## Highlights

- **Pure AMOLED palette** — True `#000000` black canvas, ultra-dark elevated surfaces (`#0A0A0A` / `#121212` / `#1A1A1A`), Signal Blue (`#2C6BED`) accents, and WCAG-verified contrast ratios.
- **Shared Rust core (`signal-core`)** — Domain models, SQLite + FTS5 local persistence, content-addressed local media storage, Signal service abstraction (with deterministic local/in-memory backend and `presage` integration hook), built-in & custom sticker packs, categorized emoji catalog with shortcode search, reactions, and a UI-agnostic `AppController`.
- **Two native GPU frontends**:
  - `signal-ui-iced` — Cross-platform native client built on [`iced`](https://iced.rs) `0.14`.
  - `signal-ui-gpui` — GPU-accelerated native client built on [`gpui`](https://gpui.rs) `0.3`.

## Workspace Layout

```text
signal-rs/
├── crates/
│   ├── signal-core/     # Models, SQLite+FTS5 store, media, stickers, emojis, AMOLED theme, AppController
│   ├── signal-ui-iced/  # Native AMOLED desktop frontend (iced 0.14)
│   └── signal-ui-gpui/  # Native AMOLED desktop frontend (gpui 0.3)
├── assets/
└── .github/workflows/ci.yml
```

## Getting Started

Run the full test suite:

```bash
cargo test --workspace
```

Launch the **Iced** AMOLED client:

```bash
cargo run -p signal-ui-iced
```

Launch the **GPUI** AMOLED client:

```bash
cargo run -p signal-ui-gpui
```

## License

Licensed under **AGPL-3.0-or-later** (see [LICENSE](LICENSE)), compatible with `libsignal` and `presage`.
