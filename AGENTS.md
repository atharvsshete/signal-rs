# signal-rs Agent Guide

- Follow test-driven development (TDD): write failing tests in `crates/signal-core/tests/` or the frontend crate's `#[cfg(test)]` module before implementing features.
- Keep `signal-core` UI-agnostic; `signal-ui-gpui` (`gpui 0.3`) is the native desktop frontend built on `AppController`.
- Preserve the pure `#000000` AMOLED canvas, `#2C6BED` Signal Blue accent, WCAG contrast checks, and familiar Signal Desktop layout.
- Always verify with:
  ```bash
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  ```
- See `.agents/skills/signal-rs-tdd/SKILL.md` for full project conventions.
