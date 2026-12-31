---
name: signal-rs-tdd
description: Test-driven development, AMOLED Signal Desktop UI conventions, and Rust workspace verification workflow for signal-rs.
---

# signal-rs Engineering & TDD Skill

## 1. Test-Driven Development (TDD) Loop
1. **Red**: Before implementing any new behavior in `signal-core`, `signal-ui-iced`, or `signal-ui-gpui`, write a failing unit or integration test covering the contract and edge cases.
2. **Green**: Implement the minimal, clean Rust code to make the test pass.
3. **Refactor & Verify**: Run the full quality gate before committing:
   ```bash
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```

## 2. Architecture & Crate Boundaries
- `crates/signal-core`: UI-agnostic domain models, SQLCipher + FTS5 local persistence, SHA-256 content-addressed media store, complete Unicode/Signal emoji catalog (`emojis`), stickers, AMOLED palette, Signal service trait (`LocalSignalService` + `PresageServiceHook`), sync engine, and `AppController`.
- `crates/signal-ui-iced`: Native `iced 0.14` frontend. Never duplicate domain logic; delegate all state mutations to `AppController`.
- `crates/signal-ui-gpui`: Native `gpui 0.3` frontend. Never duplicate domain logic; delegate all state mutations to `AppController`.

## 3. Signal Desktop AMOLED Visual Standard
- Canvas MUST remain pure `#000000` (`AmoledPalette::amoled().canvas`).
- Primary accent MUST remain Signal Blue `#2C6BED`.
- Keep the layout faithful to Signal Desktop: left sidebar (search + All/Unread + chat list), clean chat header (contact/group title + subtle timer/receipt/sync icons), `#000000` message feed, and clean bottom composer.
- Avoid visual clutter: tuck secondary controls (QR linking, emoji picker, sticker picker, lightbox) into toggles/overlays.
- Every UI button must be wired to a real `AppController` action and covered by a headless state-transition test.
