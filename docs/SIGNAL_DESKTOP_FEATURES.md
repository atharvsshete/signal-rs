# Signal Desktop Feature Parity Checklist (`signal-rs`)

Complete feature matrix audited against `signalapp/Signal-Desktop` (`ts/components/`).

## 1. Protocol, Account & Security
- [x] Real Signal secondary device QR linking (`presage` + `SignalServers::Production`)
- [x] Persistent SQLCipher encrypted local database (`bundled-sqlcipher`, `0o600` key)
- [x] Real Signal contact & group sync (`presage-store-sqlite`)
- [x] Live background Signal receive loop (text, reactions, edits, typing, receipts, sync messages)
- [x] Live outgoing 1:1 & group messages, attachments, reactions, edits, typing & receipts
- [x] 60-digit Safety Numbers (12×5 grid) & verification toggle
- [x] Disappearing messages timer & automatic expiry purge
- [x] Read receipts toggle & typing indicators
- [x] Contact blocking & unblocking

## 2. Chats, Sidebar & Navigation
- [x] 3-pane AMOLED Signal Desktop layout (`#080808` rail/sidebar, `#000000` canvas, `#2C6BED` accent)
- [x] Collapsible sidebar (`≡` toggle between full `280px` and compact `88px` rail)
- [x] Pinned & Chats sections, Unread filter toggle, Archived Chats view
- [x] Note to Self, New Direct Chat & New Group Chat modals
- [x] Group management (rename, add/remove members, leave group)
- [x] Per-chat bubble color presets (WCAG AA verified)
- [x] Global FTS5 full-text search & in-chat search
- [x] Calls tab (call history, New Call Link generator, active Call Screen modal)
- [x] Stories tab (My Story composer + full-screen Story Viewer)
- [x] Welcome to Signal empty state screen

## 3. Composer, Media, Emojis, Stickers & GIFs
- [x] Full cursor-aware multiline composer (Left/Right, Home/End, Ctrl+Left/Right, Ctrl+Backspace, Delete, Shift+Enter, paste at cursor)
- [x] Per-chat auto-saved drafts
- [x] `@mentions` autocomplete in group chats
- [x] Interactive voice note recorder bar (record, cancel, send) & Play/Pause waveform playback
- [x] Unified floating `Emoji | Stickers | GIFs` popover with live search
- [x] Complete 1,900+ Unicode/Signal emoji catalog across all 9 categories + skin tones + recents (full-color `Noto Color Emoji`)
- [x] Built-in & custom JSON sticker packs (`+` import) rendered frameless
- [x] Animated `GIF89a` media bubbles + `+ Upload GIF`
- [x] Full-bleed photo bubbles, Lightbox viewer, generic file attachments, View-Once media

## 4. Timeline & Message Actions
- [x] `ConversationHero` top-of-thread profile header
- [x] Date separators (`Today`, etc.) & time-aware message grouping (`18px`/`4px` corners)
- [x] Floating `↓` Scroll-to-Bottom button
- [x] Hover action bar (`♡+` React, `↩` Reply, `⋯` More)
- [x] Compact full-color Quick Reaction bar + `⋯` full emoji reaction picker
- [x] `ReactionViewer` modal (inspect who reacted & remove own reaction)
- [x] `MessageDetail` modal (sent time, delivery status, encryption info)
- [x] Multi-select mode (`Select` → bulk Delete / Cancel)
- [x] Quoted replies, message editing, delete for everyone, forwarding, pinned message banner
- [x] Interactive in-chat Polls (single/multiple choice, proportional progress bars, View votes, End poll)
- [x] Link previews & clickable `Linkify` URLs (`xdg-open`)
- [x] All Media drawer (Photos, Files, Voice Notes, Links) & Chat Info drawer
- [x] Desktop notifications (`notify-rust`) & keyboard shortcuts (`Ctrl+N`, `Ctrl+F`, `Ctrl+Shift+F`, `Ctrl+Shift+M`, `Ctrl+,`, `Ctrl+/`, `Ctrl+Shift+A`, `Ctrl+1..9`)
