# Contributing to signal-rs

Thanks for contributing! signal-rs is a fast, native, AMOLED-first Signal Desktop client written in Rust, with two GPU frontends sharing one core.

## License

signal-rs is licensed under **AGPL-3.0-or-later** (see [LICENSE](LICENSE)). By contributing, you agree that your contributions are licensed under the same terms.

## Workspace layout

```text
crates/
├── signal-core/     # UI-agnostic core: models, SQLCipher + FTS5 storage, media/sticker/emoji
│                    # catalogs, AMOLED theme, sync engine, and AppController
├── signal-ui-iced/  # Native desktop frontend built with iced 0.14
└── signal-ui-gpui/  # Native desktop frontend built with gpui 0.3
```

- Keep `signal-core` UI-agnostic; both frontends share `AppController`.
- Frontends only render state and delegate mutations to `AppController` — never duplicate domain logic.
- See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for crate boundaries, the database schema, and the media store.

## Development workflow (TDD)

1. **Red**: write a failing test first — integration tests in `crates/signal-core/tests/` or the frontend crate's `#[cfg(test)]` module.
2. **Green**: implement the minimal change that makes the test pass.
3. **Refactor & verify**: run the full quality gate below before committing.

Run the clients locally:

```bash
cargo run -p signal-ui-iced
cargo run -p signal-ui-gpui
```

## Quality gate

All three commands must pass before you commit:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## AMOLED design rules

- The canvas is pure `#000000` (`AmoledPalette::amoled().canvas`) — no near-black substitutes.
- The accent is Signal Blue `#2C6BED`.
- All text and UI colors must meet WCAG AA contrast.
- Keep the Signal Desktop layout: left sidebar (search + All/Unread + chat list), chat header, `#000000` message feed, and bottom composer. Tuck secondary controls (QR linking, emoji/sticker pickers, lightbox) into toggles and overlays.
- Every UI button must trigger a real `AppController` action covered by a headless state-transition test.

## Project conventions

Full engineering conventions live in [`.agents/skills/signal-rs-tdd/SKILL.md`](.agents/skills/signal-rs-tdd/SKILL.md). The keyboard shortcut reference is [docs/SHORTCUTS.md](docs/SHORTCUTS.md).
