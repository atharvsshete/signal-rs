//! Integration suite for Signal Desktop core parity features:
//! Note to Self, archive/unread, blocking, drafts, forwarding, view-once media,
//! polls, link previews, pinned messages, and group management.

use signal_core::{
    AppController, Chat, ChatKind, CoreError, DeliveryStatus, IncomingEvent, Message, MessageBody,
    generate_sample_png,
};
use tempfile::TempDir;

fn text_of(message: &Message) -> &str {
    match &message.body {
        MessageBody::Text(text) => text,
        other => panic!("expected text message, got {other:?}"),
    }
}

fn peer_of(chat: &Chat) -> String {
    match &chat.kind {
        ChatKind::Direct { peer_id } => peer_id.clone(),
        other => panic!("expected direct chat, got {other:?}"),
    }
}

fn group_members(chat: &Chat) -> Vec<String> {
    match &chat.kind {
        ChatKind::Group { member_ids } => member_ids.clone(),
        other => panic!("expected group chat, got {other:?}"),
    }
}

// ============================================================================
// 1. Note to Self
// ============================================================================

#[test]
fn note_to_self_is_created_pinned_selected_and_idempotent() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    let note = ctrl.open_or_create_note_to_self().unwrap();
    assert_eq!(note.id, "chat-note-to-self");
    assert_eq!(note.title, "Note to Self");
    assert_eq!(note.avatar_hex, "#2C6BED");
    assert!(note.pinned);
    assert!(!note.archived);
    assert!(matches!(
        &note.kind,
        ChatKind::Direct { peer_id } if peer_id == &ctrl.self_contact.id
    ));
    assert_eq!(ctrl.active_chat_id.as_deref(), Some("chat-note-to-self"));

    let again = ctrl.open_or_create_note_to_self().unwrap();
    assert_eq!(again.id, note.id);
    assert_eq!(
        ctrl.chats()
            .unwrap()
            .iter()
            .filter(|chat| chat.id == "chat-note-to-self")
            .count(),
        1
    );

    ctrl.set_composer_text("remember the milk");
    let sent = ctrl.send_current_composer().unwrap().unwrap();
    assert_eq!(sent.chat_id, "chat-note-to-self");
    assert_eq!(text_of(&sent), "remember the milk");
}

// ============================================================================
// 2. Archive / Unarchive Chats & Mark as Unread
// ============================================================================

#[test]
fn archive_toggle_and_mark_unread_filter_chats_and_persist() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    let alpha = ctrl.create_direct_chat("Alpha", None).unwrap();
    let beta = ctrl.create_direct_chat("Beta", None).unwrap();

    assert!(ctrl.toggle_archive_chat(&beta.id).unwrap());
    assert!(ctrl.store.get_chat(&beta.id).unwrap().unwrap().archived);
    assert!(
        ctrl.active_chats()
            .unwrap()
            .iter()
            .all(|chat| chat.id != beta.id)
    );
    assert!(
        ctrl.archived_chats()
            .unwrap()
            .iter()
            .any(|chat| chat.id == beta.id)
    );
    assert_eq!(ctrl.chats().unwrap().len(), 2);

    assert!(!ctrl.toggle_archive_chat(&beta.id).unwrap());
    assert!(!ctrl.store.get_chat(&beta.id).unwrap().unwrap().archived);
    assert!(ctrl.archived_chats().unwrap().is_empty());

    ctrl.store.set_chat_archived(&alpha.id, true).unwrap();
    assert!(ctrl.store.get_chat(&alpha.id).unwrap().unwrap().archived);

    ctrl.mark_chat_unread(&alpha.id).unwrap();
    assert_eq!(
        ctrl.store
            .get_chat(&alpha.id)
            .unwrap()
            .unwrap()
            .unread_count,
        1
    );
    ctrl.mark_chat_unread(&alpha.id).unwrap();
    assert_eq!(
        ctrl.store
            .get_chat(&alpha.id)
            .unwrap()
            .unwrap()
            .unread_count,
        1,
        "mark unread must keep MAX(unread_count, 1)"
    );

    assert!(ctrl.toggle_archive_chat("missing").is_err());
    assert!(ctrl.mark_chat_unread("missing").is_err());
    assert!(ctrl.store.set_chat_archived("missing", true).is_err());
}

// ============================================================================
// 3. Block / Unblock Contacts
// ============================================================================

#[test]
fn blocking_contact_persists_and_blocks_direct_sends_until_unblocked() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    let target = ctrl.create_direct_chat("Eve", None).unwrap();
    let peer_id = peer_of(&target);
    assert!(!ctrl.is_contact_blocked(&peer_id));

    assert!(ctrl.toggle_block_contact(&peer_id).unwrap());
    assert!(ctrl.is_contact_blocked(&peer_id));
    assert!(ctrl.store.get_contact(&peer_id).unwrap().unwrap().blocked);

    ctrl.set_composer_text("blocked hello");
    let err = ctrl.send_current_composer().unwrap_err();
    match err {
        CoreError::Service(message) => assert_eq!(message, "contact is blocked"),
        other => panic!("expected service error, got {other:?}"),
    }
    assert_eq!(ctrl.composer_text, "blocked hello");
    assert!(ctrl.active_messages().unwrap().is_empty());

    assert!(!ctrl.toggle_block_contact(&peer_id).unwrap());
    assert!(!ctrl.is_contact_blocked(&peer_id));
    let sent = ctrl.send_current_composer().unwrap().unwrap();
    assert_eq!(text_of(&sent), "blocked hello");

    assert!(ctrl.toggle_block_contact("missing-contact").is_err());
}

// ============================================================================
// 4. Per-Chat Saved Drafts
// ============================================================================

#[test]
fn drafts_save_on_switch_restore_and_clear_after_send() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    let first = ctrl.create_direct_chat("First", None).unwrap();
    let second = ctrl.create_direct_chat("Second", None).unwrap();

    ctrl.select_chat(&first.id).unwrap();
    ctrl.set_composer_text("unfinished draft");
    ctrl.select_chat(&second.id).unwrap();
    assert_eq!(ctrl.composer_text, "");
    assert_eq!(
        ctrl.draft_for_chat(&first.id).as_deref(),
        Some("unfinished draft")
    );
    assert_eq!(
        ctrl.store
            .get_sync_meta(&format!("draft:{}", first.id))
            .unwrap()
            .as_deref(),
        Some("unfinished draft")
    );

    ctrl.set_composer_text("second draft");
    ctrl.select_chat(&first.id).unwrap();
    assert_eq!(ctrl.composer_text, "unfinished draft");
    assert_eq!(
        ctrl.draft_for_chat(&second.id).as_deref(),
        Some("second draft")
    );

    let sent = ctrl.send_current_composer().unwrap().unwrap();
    assert_eq!(text_of(&sent), "unfinished draft");
    assert_eq!(ctrl.draft_for_chat(&first.id), None);
    assert!(
        ctrl.store
            .get_sync_meta(&format!("draft:{}", first.id))
            .unwrap()
            .is_none()
    );

    ctrl.select_chat(&second.id).unwrap();
    assert_eq!(ctrl.composer_text, "second draft");
}

// ============================================================================
// 5. Message Forwarding
// ============================================================================

#[test]
fn forwarding_clones_body_and_rejects_deleted_or_view_once_messages() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    let source = ctrl.create_direct_chat("Source", None).unwrap();
    let target = ctrl.create_direct_chat("Target", None).unwrap();

    ctrl.select_chat(&source.id).unwrap();
    ctrl.set_composer_text("forward me");
    let original = ctrl.send_current_composer().unwrap().unwrap();

    let forwarded = ctrl.forward_message(&original.id, &target.id).unwrap();
    assert_ne!(forwarded.id, original.id);
    assert_eq!(forwarded.chat_id, target.id);
    assert!(forwarded.forwarded);
    assert!(forwarded.is_outgoing);
    assert_eq!(forwarded.sender_id, ctrl.self_contact.id);
    assert_eq!(text_of(&forwarded), "forward me");
    assert_eq!(ctrl.store.list_messages(&target.id).unwrap().len(), 1);

    ctrl.set_composer_text("delete me");
    let deleted = ctrl.send_current_composer().unwrap().unwrap();
    ctrl.delete_message(&deleted.id).unwrap();
    assert!(matches!(
        ctrl.forward_message(&deleted.id, &target.id),
        Err(CoreError::Service(_))
    ));

    let png = generate_sample_png(64, 64, (44, 107, 237)).unwrap();
    assert!(
        ctrl.attach_view_once_picture_bytes(&png, "secret.png")
            .is_ok()
    );
    let secret = ctrl.send_current_composer().unwrap().unwrap();
    assert!(matches!(
        ctrl.forward_message(&secret.id, &target.id),
        Err(CoreError::Service(_))
    ));

    ctrl.attach_picture_bytes(&png, "normal.png", None).unwrap();
    let normal_picture = ctrl.send_current_composer().unwrap().unwrap();
    let forwarded_picture = ctrl
        .forward_message(&normal_picture.id, &target.id)
        .unwrap();
    assert!(forwarded_picture.forwarded);
    assert!(matches!(forwarded_picture.body, MessageBody::Picture(_)));

    assert!(ctrl.forward_message(&forwarded.id, "missing-chat").is_err());
    assert!(ctrl.forward_message("missing-message", &target.id).is_err());
}

// ============================================================================
// 6. View-Once Media
// ============================================================================

#[test]
fn view_once_media_opens_once_marks_viewed_and_returns_none_afterwards() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();
    ctrl.create_direct_chat("Snap", None).unwrap();

    let bytes = generate_sample_png(80, 60, (44, 107, 237)).unwrap();
    let pic = ctrl
        .attach_view_once_picture_bytes(&bytes, "once.png")
        .unwrap();
    assert!(pic.view_once);
    assert_eq!(pic.viewed_at_ms, None);
    assert!(ctrl.pending_picture.as_ref().unwrap().view_once);

    let sent = ctrl.send_current_composer().unwrap().unwrap();
    let MessageBody::Picture(sent_pic) = &sent.body else {
        panic!("expected picture message");
    };
    assert!(sent_pic.view_once);
    assert_eq!(sent_pic.viewed_at_ms, None);

    assert_eq!(
        ctrl.open_view_once_media(&sent.id).unwrap(),
        Some(bytes.clone())
    );
    let stored = ctrl.store.get_message(&sent.id).unwrap().unwrap();
    let MessageBody::Picture(stored_pic) = &stored.body else {
        panic!("expected picture message");
    };
    assert!(stored_pic.viewed_at_ms.is_some());

    assert_eq!(ctrl.open_view_once_media(&sent.id).unwrap(), None);
    assert!(ctrl.open_view_once_media("missing").is_err());
}

// ============================================================================
// 7. In-Chat Polls
// ============================================================================

#[test]
fn polls_send_vote_single_and_multiple_close_and_search() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();
    ctrl.create_direct_chat("Pollster", None).unwrap();

    let msg = ctrl
        .send_poll("Lunch?", vec!["Pizza".into(), "Tacos".into()], false)
        .unwrap();
    let MessageBody::Poll(poll) = &msg.body else {
        panic!("expected poll body");
    };
    assert_eq!(poll.question, "Lunch?");
    assert_eq!(poll.options.len(), 2);
    assert!(!poll.allow_multiple);
    assert!(!poll.closed);
    assert!(
        poll.options
            .iter()
            .all(|option| option.voter_ids.is_empty())
    );
    assert!(msg.body.preview_text().contains("Lunch?"));
    assert!(msg.body.searchable_text().contains("Pizza"));
    assert_eq!(msg.body.kind_str(), "poll");

    let voted_zero = ctrl.vote_poll(&msg.id, 0).unwrap();
    let MessageBody::Poll(poll) = &voted_zero.body else {
        panic!("expected poll body");
    };
    assert_eq!(
        poll.options[0].voter_ids,
        vec![ctrl.self_contact.id.clone()]
    );
    assert!(poll.options[1].voter_ids.is_empty());

    let voted_one = ctrl.vote_poll(&msg.id, 1).unwrap();
    let MessageBody::Poll(poll) = &voted_one.body else {
        panic!("expected poll body");
    };
    assert!(poll.options[0].voter_ids.is_empty());
    assert_eq!(
        poll.options[1].voter_ids,
        vec![ctrl.self_contact.id.clone()]
    );
    assert!(ctrl.vote_poll(&msg.id, 99).is_err());

    let closed = ctrl.close_poll(&msg.id).unwrap();
    let MessageBody::Poll(poll) = &closed.body else {
        panic!("expected poll body");
    };
    assert!(poll.closed);
    assert!(ctrl.vote_poll(&msg.id, 0).is_err());

    let multi = ctrl
        .send_poll("Snacks", vec!["Chips".into(), "Fruit".into()], true)
        .unwrap();
    ctrl.vote_poll(&multi.id, 0).unwrap();
    let multi_twice = ctrl.vote_poll(&multi.id, 1).unwrap();
    let MessageBody::Poll(poll) = &multi_twice.body else {
        panic!("expected poll body");
    };
    assert!(
        poll.options
            .iter()
            .all(|option| option.voter_ids.contains(&ctrl.self_contact.id))
    );

    ctrl.set_composer_text("plain text");
    let text_msg = ctrl.send_current_composer().unwrap().unwrap();
    assert!(ctrl.vote_poll(&text_msg.id, 0).is_err());
    assert!(ctrl.close_poll(&text_msg.id).is_err());
    assert!(ctrl.send_poll("Empty", vec![], false).is_err());
}

// ============================================================================
// 8. Link Previews
// ============================================================================

#[test]
fn link_previews_extract_from_outgoing_and_incoming_text() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();
    let chat = ctrl.create_direct_chat("Links", None).unwrap();

    ctrl.set_composer_text("Check https://signal.org/blog/secure-messaging. please");
    let sent = ctrl.send_current_composer().unwrap().unwrap();
    let preview = sent.link_preview.clone().expect("outgoing link preview");
    assert_eq!(preview.url, "https://signal.org/blog/secure-messaging");
    assert_eq!(preview.domain, "signal.org");
    assert!(!preview.title.is_empty());
    assert_eq!(
        ctrl.store
            .get_message(&sent.id)
            .unwrap()
            .unwrap()
            .link_preview,
        Some(preview)
    );

    let incoming = Message {
        id: "incoming-link".into(),
        chat_id: chat.id.clone(),
        sender_id: "peer".into(),
        sender_name: "Peer".into(),
        timestamp_ms: 1_800_000_000_000,
        body: MessageBody::Text(
            "Read http://example.com/docs/getting-started?x=1 right now".into(),
        ),
        reactions: Vec::new(),
        status: DeliveryStatus::Delivered,
        is_outgoing: false,
        reply_to: None,
        edited_at_ms: None,
        deleted: false,
        expires_at_ms: None,
        forwarded: false,
        link_preview: None,
    };
    ctrl.receive_incoming_event(IncomingEvent::MessageReceived(incoming))
        .unwrap();
    let stored = ctrl.store.get_message("incoming-link").unwrap().unwrap();
    let preview = stored.link_preview.expect("incoming link preview");
    assert_eq!(preview.url, "http://example.com/docs/getting-started?x=1");
    assert_eq!(preview.domain, "example.com");
    assert_eq!(preview.title, "Getting Started");

    ctrl.set_composer_text("no link here at all");
    let plain = ctrl.send_current_composer().unwrap().unwrap();
    assert!(plain.link_preview.is_none());
}

// ============================================================================
// 9. Pinned Message Banner inside a Chat
// ============================================================================

#[test]
fn pinned_message_persists_per_chat_and_validates_membership() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();
    let chat = ctrl.create_direct_chat("Pins", None).unwrap();
    let other = ctrl.create_direct_chat("Other", None).unwrap();
    ctrl.select_chat(&chat.id).unwrap();

    assert_eq!(ctrl.pinned_message(&chat.id).unwrap(), None);
    ctrl.set_composer_text("pin me");
    let msg = ctrl.send_current_composer().unwrap().unwrap();

    ctrl.pin_message_in_chat(&chat.id, &msg.id).unwrap();
    assert_eq!(
        ctrl.store
            .get_sync_meta(&format!("pinned_msg:{}", chat.id))
            .unwrap()
            .as_deref(),
        Some(msg.id.as_str())
    );
    assert_eq!(
        ctrl.pinned_message(&chat.id).unwrap().map(|m| m.id),
        Some(msg.id.clone())
    );

    ctrl.unpin_message_in_chat(&chat.id).unwrap();
    assert_eq!(ctrl.pinned_message(&chat.id).unwrap(), None);

    assert!(ctrl.pin_message_in_chat(&other.id, &msg.id).is_err());
    assert!(ctrl.pin_message_in_chat(&chat.id, "missing").is_err());
    assert!(ctrl.pin_message_in_chat("missing", &msg.id).is_err());
    assert!(ctrl.unpin_message_in_chat("missing").is_err());
    assert!(ctrl.pinned_message("missing").is_err());
}

// ============================================================================
// 10. Group Management
// ============================================================================

#[test]
fn group_rename_add_remove_and_leave_persist_cleanly() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    let group = ctrl
        .create_group_chat("Original", vec!["Alice".into(), "Bob".into()])
        .unwrap();
    let alice_id = ctrl
        .store
        .list_contacts()
        .unwrap()
        .into_iter()
        .find(|contact| contact.name == "Alice")
        .unwrap()
        .id;
    assert_eq!(group_members(&group).len(), 3);

    let renamed = ctrl.rename_group(&group.id, "Renamed").unwrap();
    assert_eq!(renamed.title, "Renamed");
    assert_eq!(
        ctrl.store.get_chat(&group.id).unwrap().unwrap().title,
        "Renamed"
    );

    let added = ctrl.add_group_member(&group.id, "Carol").unwrap();
    let carol_id = ctrl
        .store
        .list_contacts()
        .unwrap()
        .into_iter()
        .find(|contact| contact.name == "Carol")
        .unwrap()
        .id;
    assert_eq!(group_members(&added).len(), 4);
    assert!(group_members(&added).contains(&carol_id));

    let removed = ctrl.remove_group_member(&group.id, &alice_id).unwrap();
    assert!(!group_members(&removed).contains(&alice_id));
    assert_eq!(group_members(&removed).len(), 3);

    let left = ctrl.leave_group(&group.id).unwrap();
    assert!(!group_members(&left).contains(&ctrl.self_contact.id));
    assert_eq!(group_members(&left).len(), 2);
    assert!(
        !group_members(&ctrl.store.get_chat(&group.id).unwrap().unwrap())
            .contains(&ctrl.self_contact.id)
    );

    let direct = ctrl.create_direct_chat("Solo", None).unwrap();
    assert!(ctrl.rename_group(&direct.id, "Nope").is_err());
    assert!(ctrl.add_group_member(&direct.id, "X").is_err());
    assert!(ctrl.remove_group_member(&direct.id, "x").is_err());
    assert!(ctrl.leave_group(&direct.id).is_err());
    assert!(ctrl.rename_group(&group.id, "   ").is_err());
    assert!(ctrl.rename_group("missing", "X").is_err());
}

// ============================================================================
// Persistence across encrypted database restart
// ============================================================================

#[test]
fn all_desktop_parity_features_persist_across_encrypted_db_restart() {
    let tmp = TempDir::new().unwrap();
    let key = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    let mut ctrl = AppController::open_encrypted_persistent(tmp.path(), key).unwrap();

    // Note to Self + outgoing link preview
    let note = ctrl.open_or_create_note_to_self().unwrap();
    ctrl.set_composer_text("note persisted https://example.com/note");
    let link_msg = ctrl.send_current_composer().unwrap().unwrap();

    // View-once picture
    let png = generate_sample_png(32, 32, (44, 107, 237)).unwrap();
    ctrl.attach_view_once_picture_bytes(&png, "once.png")
        .unwrap();
    let once_msg = ctrl.send_current_composer().unwrap().unwrap();

    // Group lifecycle + poll + pin + archive + forward
    let group = ctrl
        .create_group_chat("Persist Group", vec!["Dana".into()])
        .unwrap();
    let dana_id = ctrl
        .store
        .list_contacts()
        .unwrap()
        .into_iter()
        .find(|contact| contact.name == "Dana")
        .unwrap()
        .id;
    ctrl.rename_group(&group.id, "Persist Renamed").unwrap();
    let added = ctrl.add_group_member(&group.id, "Fox").unwrap();
    let fox_id = ctrl
        .store
        .list_contacts()
        .unwrap()
        .into_iter()
        .find(|contact| contact.name == "Fox")
        .unwrap()
        .id;
    assert!(group_members(&added).contains(&fox_id));

    let forwarded = ctrl.forward_message(&link_msg.id, &group.id).unwrap();
    let poll = ctrl
        .send_poll("Ready?", vec!["Yes".into(), "No".into()], false)
        .unwrap();
    ctrl.vote_poll(&poll.id, 0).unwrap();
    ctrl.close_poll(&poll.id).unwrap();
    ctrl.pin_message_in_chat(&group.id, &poll.id).unwrap();
    assert!(ctrl.toggle_archive_chat(&group.id).unwrap());
    ctrl.remove_group_member(&group.id, &dana_id).unwrap();
    ctrl.leave_group(&group.id).unwrap();

    // Blocked contact + saved draft + unread
    let direct = ctrl.create_direct_chat("Blocked Persist", None).unwrap();
    let peer_id = peer_of(&direct);
    assert!(ctrl.toggle_block_contact(&peer_id).unwrap());

    ctrl.select_chat(&note.id).unwrap();
    ctrl.set_composer_text("draft survives");
    ctrl.select_chat(&direct.id).unwrap();
    ctrl.mark_chat_unread(&note.id).unwrap();

    drop(ctrl);

    let mut reopened = AppController::open_encrypted_persistent(tmp.path(), key).unwrap();

    let note = reopened.store.get_chat(&note.id).unwrap().unwrap();
    assert_eq!(note.title, "Note to Self");
    assert!(note.pinned);
    assert_eq!(note.unread_count, 1);
    assert_eq!(
        reopened.draft_for_chat(&note.id).as_deref(),
        Some("draft survives")
    );
    reopened.select_chat(&note.id).unwrap();
    assert_eq!(reopened.composer_text, "draft survives");

    let link_msg = reopened.store.get_message(&link_msg.id).unwrap().unwrap();
    let preview = link_msg.link_preview.expect("persisted link preview");
    assert_eq!(preview.url, "https://example.com/note");
    assert_eq!(preview.domain, "example.com");

    let once_msg = reopened.store.get_message(&once_msg.id).unwrap().unwrap();
    assert!(matches!(
        &once_msg.body,
        MessageBody::Picture(pic) if pic.view_once && pic.viewed_at_ms.is_none()
    ));
    assert_eq!(
        reopened.open_view_once_media(&once_msg.id).unwrap(),
        Some(png.clone())
    );
    assert_eq!(reopened.open_view_once_media(&once_msg.id).unwrap(), None);

    let forwarded = reopened.store.get_message(&forwarded.id).unwrap().unwrap();
    assert!(forwarded.forwarded);
    assert_eq!(forwarded.chat_id, group.id);

    let group = reopened.store.get_chat(&group.id).unwrap().unwrap();
    assert_eq!(group.title, "Persist Renamed");
    assert!(group.archived);
    let members = group_members(&group);
    assert!(members.contains(&fox_id));
    assert!(!members.contains(&dana_id));
    assert!(!members.contains(&reopened.self_contact.id));

    let poll = reopened.store.get_message(&poll.id).unwrap().unwrap();
    let MessageBody::Poll(stored_poll) = &poll.body else {
        panic!("expected persisted poll");
    };
    assert!(stored_poll.closed);
    assert_eq!(
        stored_poll.options[0].voter_ids,
        vec![reopened.self_contact.id.clone()]
    );
    assert_eq!(
        reopened.pinned_message(&group.id).unwrap().map(|m| m.id),
        Some(poll.id)
    );

    assert!(reopened.is_contact_blocked(&peer_id));
    assert!(
        reopened
            .archived_chats()
            .unwrap()
            .iter()
            .any(|chat| chat.id == group.id)
    );

    // Ensure encryption still rejects the wrong key.
    assert!(AppController::open_encrypted_persistent(tmp.path(), "wrong-key").is_err());
}
