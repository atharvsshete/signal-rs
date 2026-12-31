//! Stress & invariant integration suite for `signal-core`.
//!
//! Covers multi-batch sync with out-of-order receipts, contact blocking,
//! view-once media, poll choice/closed invariants, drafts and pinned
//! messages across an encrypted restart, and the group lifecycle
//! (rename / add / remove / leave) across an encrypted restart.

use signal_core::{
    AppController, Chat, ChatKind, Contact, CoreError, DeliveryStatus, IncomingEvent,
    LocalSignalService, LocalStore, MediaStore, Message, MessageBody, generate_sample_png,
};
use tempfile::TempDir;

fn contact(id: &str, name: &str, is_self: bool) -> Contact {
    Contact {
        id: id.to_string(),
        name: name.to_string(),
        phone_number: Some("+1-555-0100".to_string()),
        avatar_hex: "#2C6BED".to_string(),
        is_self,
        blocked: false,
    }
}

fn chat(id: &str, peer_id: &str) -> Chat {
    Chat {
        id: id.to_string(),
        title: format!("Chat {id}"),
        kind: ChatKind::Direct {
            peer_id: peer_id.to_string(),
        },
        unread_count: 0,
        last_message_preview: None,
        last_message_at: None,
        avatar_hex: "#2C6BED".to_string(),
        pinned: false,
        muted: false,
        archived: false,
        disappearing_timer_secs: None,
    }
}

fn msg(id: &str, chat_id: &str, sender_id: &str, sender_name: &str, text: &str) -> Message {
    Message {
        id: id.to_string(),
        chat_id: chat_id.to_string(),
        sender_id: sender_id.to_string(),
        sender_name: sender_name.to_string(),
        timestamp_ms: 1_800_000_000_000,
        body: MessageBody::Text(text.to_string()),
        reactions: Vec::new(),
        status: DeliveryStatus::Sent,
        is_outgoing: false,
        reply_to: None,
        edited_at_ms: None,
        deleted: false,
        expires_at_ms: None,
        forwarded: false,
        link_preview: None,
    }
}

fn group_member_ids(chat: &Chat) -> Vec<String> {
    match &chat.kind {
        ChatKind::Group { member_ids } => member_ids.clone(),
        other => panic!("expected group chat, got {other:?}"),
    }
}

fn direct_peer_id(chat: &Chat) -> String {
    match &chat.kind {
        ChatKind::Direct { peer_id } => peer_id.clone(),
        other => panic!("expected direct chat, got {other:?}"),
    }
}

// ============================================================================
// 1. Multi-batch sync with out-of-order receipts, dedup, and monotonic cursor
// ============================================================================

#[test]
fn multi_batch_sync_and_out_of_order_receipts() {
    let tmp = TempDir::new().unwrap();
    let store = LocalStore::open_in_memory().unwrap();
    let media = MediaStore::new(tmp.path().join("media")).unwrap();
    let mut svc = LocalSignalService::new();

    let alice = contact("contact-alice", "Alice", false);
    let bob = contact("contact-bob", "Bob", false);
    let chat_a = chat("stress-a", &alice.id);
    let chat_b = chat("stress-b", &bob.id);

    // m1 lands in batch 1; its receipt arrives in batch 2 (after the
    // message). m2 lands in batch 2; its receipt arrives in batch 3.
    let m1 = msg("m1", "stress-a", &alice.id, "Alice", "hello from alice");
    let m2 = msg("m2", "stress-b", &bob.id, "Bob", "hello from bob");
    let m3 = msg("m3", "stress-a", &bob.id, "Bob", "hello from bob in a");

    let batch1_cursor = svc.enqueue_sync_batch(
        vec![alice.clone()],
        vec![chat_a.clone()],
        vec![
            IncomingEvent::MessageReceived(m1.clone()),
            IncomingEvent::TypingIndicator {
                chat_id: "stress-a".into(),
                sender_name: "Bob".into(),
                is_typing: true,
            },
        ],
    );
    assert_eq!(batch1_cursor, 1);

    let batch2_cursor = svc.enqueue_sync_batch(
        vec![bob.clone()],
        vec![chat_b.clone()],
        vec![
            IncomingEvent::MessageReceived(m2.clone()),
            IncomingEvent::DeliveryReceipt {
                message_id: m1.id.clone(),
                status: DeliveryStatus::Delivered,
            },
            IncomingEvent::ReactionReceived {
                chat_id: "stress-a".into(),
                message_id: m1.id.clone(),
                emoji: "🔥".into(),
                sender_id: alice.id.clone(),
                remove: false,
                timestamp_ms: 1_800_000_100,
            },
            // Duplicate of m1 inside the same batch must be deduplicated.
            IncomingEvent::MessageReceived(m1.clone()),
        ],
    );
    assert_eq!(batch2_cursor, 2);

    let batch3_cursor = svc.enqueue_sync_batch(
        vec![],
        vec![],
        vec![
            IncomingEvent::MessageReceived(m3.clone()),
            IncomingEvent::DeliveryReceipt {
                message_id: m2.id.clone(),
                status: DeliveryStatus::Read,
            },
            IncomingEvent::TypingIndicator {
                chat_id: "stress-b".into(),
                sender_name: "Alice".into(),
                is_typing: false,
            },
        ],
    );
    assert_eq!(batch3_cursor, 3);

    // A repeated batch re-sends all three messages; dedup must drop them.
    let dup_cursor = svc.enqueue_sync_batch(
        vec![],
        vec![],
        vec![
            IncomingEvent::MessageReceived(m1.clone()),
            IncomingEvent::MessageReceived(m2.clone()),
            IncomingEvent::MessageReceived(m3.clone()),
        ],
    );
    assert_eq!(dup_cursor, 4);

    // Batch cursors must advance monotonically.
    assert!(batch1_cursor < batch2_cursor);
    assert!(batch2_cursor < batch3_cursor);
    assert!(batch3_cursor < dup_cursor);

    let self_contact = contact("self", "You", true);
    let mut ctrl = AppController::new(store, media, Box::new(svc), self_contact).unwrap();

    let report = ctrl.sync_now().unwrap();
    assert_eq!(report.new_cursor, 4);
    assert_eq!(report.contacts_synced, 2);
    assert_eq!(report.chats_synced, 2);
    assert_eq!(report.messages_synced, 3);
    assert_eq!(report.reactions_synced, 1);
    assert_eq!(report.receipts_applied, 2);

    // A repeated sync must not re-apply anything.
    let again = ctrl.sync_now().unwrap();
    assert_eq!(again.new_cursor, 4);
    assert_eq!(again.messages_synced, 0);
    assert_eq!(again.receipts_applied, 0);
    assert_eq!(again.reactions_synced, 0);

    // Only the three distinct messages were stored (duplicates dropped).
    let a_msgs = ctrl.store.list_messages("stress-a").unwrap();
    assert_eq!(a_msgs.len(), 2);
    assert!(a_msgs.iter().any(|m| m.id == "m1"));
    assert!(a_msgs.iter().any(|m| m.id == "m3"));
    let b_msgs = ctrl.store.list_messages("stress-b").unwrap();
    assert_eq!(b_msgs.len(), 1);
    assert!(b_msgs.iter().any(|m| m.id == "m2"));

    // Receipts that arrived after their messages updated DeliveryStatus.
    let m1_stored = ctrl.store.get_message("m1").unwrap().unwrap();
    assert_eq!(m1_stored.status, DeliveryStatus::Delivered);
    let m2_stored = ctrl.store.get_message("m2").unwrap().unwrap();
    assert_eq!(m2_stored.status, DeliveryStatus::Read);
    let m3_stored = ctrl.store.get_message("m3").unwrap().unwrap();
    assert_eq!(m3_stored.status, DeliveryStatus::Sent);

    // The reaction on m1 exists exactly once.
    let m1_final = ctrl.store.get_message("m1").unwrap().unwrap();
    assert_eq!(m1_final.reactions.len(), 1);
    assert_eq!(m1_final.reactions[0].emoji, "🔥");
    assert_eq!(m1_final.reactions[0].sender_id, alice.id);

    // Typing indicator on stress-a; the is_typing=false event for stress-b
    // removes nothing but must not add "Alice".
    assert!(
        ctrl.typing_peers
            .get("stress-a")
            .map(|peers| peers.contains(&"Bob".to_string()))
            .unwrap_or(false)
    );
    assert!(
        !ctrl
            .typing_peers
            .get("stress-b")
            .map(|peers| peers.contains(&"Alice".to_string()))
            .unwrap_or(false)
    );

    // Cursor advanced to the max batch cursor and was persisted.
    assert_eq!(
        ctrl.store.get_sync_meta("sync_cursor").unwrap().as_deref(),
        Some("4")
    );
}

// ============================================================================
// 2. Blocking a direct peer prevents sends until unblocked
// ============================================================================

#[test]
fn blocked_contact_prevents_send_and_unblock_restores() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    let target = ctrl.create_direct_chat("Eve", None).unwrap();
    let peer_id = direct_peer_id(&target);
    assert!(!ctrl.is_contact_blocked(&peer_id));

    assert!(ctrl.toggle_block_contact(&peer_id).unwrap());
    assert!(ctrl.is_contact_blocked(&peer_id));

    ctrl.set_composer_text("blocked hello".to_string());
    match ctrl.send_current_composer() {
        Err(CoreError::Service(_)) => {}
        other => panic!("expected CoreError::Service, got {other:?}"),
    }
    assert!(ctrl.active_messages().unwrap().is_empty());
    assert_eq!(ctrl.composer_text, "blocked hello");

    assert!(!ctrl.toggle_block_contact(&peer_id).unwrap());
    assert!(!ctrl.is_contact_blocked(&peer_id));

    let sent = ctrl.send_current_composer().unwrap().unwrap();
    assert_eq!(sent.chat_id, target.id);
    assert!(matches!(&sent.body, MessageBody::Text(text) if text == "blocked hello"));
    assert_eq!(ctrl.active_messages().unwrap().len(), 1);
}

// ============================================================================
// 3. View-once media cannot be forwarded and reveals exactly once
// ============================================================================

#[test]
fn view_once_cannot_be_forwarded_and_reveals_exactly_once() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path();
    let key = "stress-suite-key";
    let mut ctrl = AppController::open_encrypted_persistent(dir, key).unwrap();

    let source = ctrl.create_direct_chat("Snap", None).unwrap();
    let target = ctrl.create_direct_chat("Target", None).unwrap();
    ctrl.select_chat(&source.id).unwrap();

    let png = generate_sample_png(64, 48, (44, 107, 237)).unwrap();
    let pic = ctrl
        .attach_view_once_picture_bytes(&png, "once.png")
        .unwrap();
    assert!(pic.view_once);
    assert!(ctrl.pending_picture.is_some());

    let sent = ctrl.send_current_composer().unwrap().unwrap();
    let MessageBody::Picture(sent_pic) = &sent.body else {
        panic!("expected picture message, got {:?}", sent.body);
    };
    assert!(sent_pic.view_once);
    assert!(sent_pic.viewed_at_ms.is_none());

    // Forwarding a view-once message must be rejected.
    match ctrl.forward_message(&sent.id, &target.id) {
        Err(CoreError::Service(_)) => {}
        other => panic!("expected CoreError::Service, got {other:?}"),
    }
    // The target chat must not contain a forwarded copy.
    assert!(ctrl.store.list_messages(&target.id).unwrap().is_empty());

    // The media reveals exactly once.
    assert_eq!(ctrl.open_view_once_media(&sent.id).unwrap(), Some(png));
    assert_eq!(ctrl.open_view_once_media(&sent.id).unwrap(), None);

    let stored = ctrl.store.get_message(&sent.id).unwrap().unwrap();
    let MessageBody::Picture(stored_pic) = &stored.body else {
        panic!("expected picture message, got {:?}", stored.body);
    };
    assert!(stored_pic.viewed_at_ms.is_some());

    drop(ctrl);

    // After an encrypted DB restart the media stays viewed.
    let mut reopened = AppController::open_encrypted_persistent(dir, key).unwrap();
    assert_eq!(reopened.open_view_once_media(&sent.id).unwrap(), None);
    let stored = reopened.store.get_message(&sent.id).unwrap().unwrap();
    let MessageBody::Picture(stored_pic) = &stored.body else {
        panic!("expected picture message, got {:?}", stored.body);
    };
    assert!(stored_pic.viewed_at_ms.is_some());
}

// ============================================================================
// 4. Poll invariants: single-choice replacement, multi-choice toggle, closed
// ============================================================================

#[test]
fn poll_single_vs_multiple_choice_and_closed_invariants() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();
    ctrl.create_direct_chat("Polls", None).unwrap();

    // Single-choice poll: voting for another option replaces the prior vote.
    let single = ctrl
        .send_poll("Lunch?", vec!["Pizza".into(), "Tacos".into()], false)
        .unwrap();
    ctrl.vote_poll(&single.id, 0).unwrap();
    let single_after = ctrl.vote_poll(&single.id, 1).unwrap();
    let MessageBody::Poll(poll) = &single_after.body else {
        panic!("expected poll message, got {:?}", single_after.body);
    };
    assert!(poll.options[0].voter_ids.is_empty());
    assert!(poll.options[1].voter_ids.contains(&ctrl.self_contact.id));

    // Invalid option index is rejected.
    assert!(matches!(
        ctrl.vote_poll(&single.id, 5),
        Err(CoreError::Service(_))
    ));

    // Multi-choice poll: toggling option 0 off must not remove option 1.
    let multi = ctrl
        .send_poll("Pick", vec!["A".into(), "B".into(), "C".into()], true)
        .unwrap();
    ctrl.vote_poll(&multi.id, 0).unwrap();
    ctrl.vote_poll(&multi.id, 1).unwrap();
    // Toggling option 0 again removes it.
    ctrl.vote_poll(&multi.id, 0).unwrap();

    let multi_stored = ctrl.store.get_message(&multi.id).unwrap().unwrap();
    let MessageBody::Poll(multi_poll) = &multi_stored.body else {
        panic!("expected poll message, got {:?}", multi_stored.body);
    };
    assert!(multi_poll.options[0].voter_ids.is_empty());
    assert!(
        multi_poll.options[1]
            .voter_ids
            .contains(&ctrl.self_contact.id)
    );
    assert!(multi_poll.options[2].voter_ids.is_empty());

    // Closing a poll rejects further votes.
    ctrl.close_poll(&multi.id).unwrap();
    assert!(matches!(
        ctrl.vote_poll(&multi.id, 1),
        Err(CoreError::Service(_))
    ));
    ctrl.close_poll(&single.id).unwrap();
    assert!(matches!(
        ctrl.vote_poll(&single.id, 1),
        Err(CoreError::Service(_))
    ));

    // Votes and closes on a non-poll message are rejected.
    ctrl.set_composer_text("plain".to_string());
    let plain = ctrl.send_current_composer().unwrap().unwrap();
    assert!(matches!(
        ctrl.vote_poll(&plain.id, 0),
        Err(CoreError::Service(_))
    ));
    assert!(matches!(
        ctrl.close_poll(&plain.id),
        Err(CoreError::Service(_))
    ));
}

// ============================================================================
// 5. Drafts and pinned messages persist across an encrypted restart
// ============================================================================

#[test]
fn drafts_and_pinned_messages_persist_across_encrypted_restart() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path();
    let key = "stress-suite-key";

    let mut ctrl = AppController::open_encrypted_persistent(dir, key).unwrap();
    let chat_a = ctrl.create_direct_chat("Chat A", None).unwrap();
    let chat_b = ctrl.create_direct_chat("Chat B", None).unwrap();

    // Set a draft on chat A, then switch to chat B.
    ctrl.select_chat(&chat_a.id).unwrap();
    ctrl.set_composer_text("draft in A".to_string());
    ctrl.select_chat(&chat_b.id).unwrap();

    // Send a message in chat B and pin it.
    ctrl.set_composer_text("pin target".to_string());
    let pinned_msg = ctrl.send_current_composer().unwrap().unwrap();
    assert_eq!(pinned_msg.chat_id, chat_b.id);
    ctrl.pin_message_in_chat(&chat_b.id, &pinned_msg.id)
        .unwrap();

    drop(ctrl);

    // Reopen the encrypted DB with the same key.
    let mut reopened = AppController::open_encrypted_persistent(dir, key).unwrap();

    // Chat A's draft persisted.
    assert_eq!(
        reopened.draft_for_chat(&chat_a.id).as_deref(),
        Some("draft in A")
    );
    // The draft restores on select.
    reopened.select_chat(&chat_a.id).unwrap();
    assert_eq!(reopened.composer_text, "draft in A");

    // Chat B's pinned message persisted.
    let pinned = reopened.pinned_message(&chat_b.id).unwrap().unwrap();
    assert_eq!(pinned.id, pinned_msg.id);
    assert!(matches!(&pinned.body, MessageBody::Text(text) if text == "pin target"));
}

// ============================================================================
// 6. Group lifecycle: create, rename, add member, remove member, leave
// ============================================================================

#[test]
fn group_lifecycle_rename_members_and_leave() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path();
    let key = "stress-suite-key";

    let mut ctrl = AppController::open_encrypted_persistent(dir, key).unwrap();
    let group = ctrl
        .create_group_chat("Core Devs", vec!["Alice".into(), "Bob".into()])
        .unwrap();

    let chat = ctrl
        .chats()
        .unwrap()
        .into_iter()
        .find(|c| c.id == group.id)
        .unwrap();
    let initial_members = group_member_ids(&chat);
    assert!(initial_members.contains(&ctrl.self_contact.id));
    let alice_id = initial_members
        .iter()
        .find(|id| *id != &ctrl.self_contact.id)
        .cloned()
        .expect("group must have a non-self member");

    // Rename.
    let renamed = ctrl.rename_group(&group.id, "Renamed Devs").unwrap();
    assert_eq!(renamed.title, "Renamed Devs");

    // Add a member.
    ctrl.add_group_member(&group.id, "Carol").unwrap();
    let added_chat = ctrl
        .chats()
        .unwrap()
        .into_iter()
        .find(|c| c.id == group.id)
        .unwrap();
    let added_member_id = group_member_ids(&added_chat)
        .into_iter()
        .find(|id| !initial_members.contains(id))
        .expect("added member must be new");

    // Remove a member.
    let removed = ctrl.remove_group_member(&group.id, &alice_id).unwrap();
    let removed_members = group_member_ids(&removed);
    assert!(!removed_members.contains(&alice_id));
    assert!(removed_members.contains(&ctrl.self_contact.id));

    // Leave the group (self is removed).
    let left = ctrl.leave_group(&group.id).unwrap();
    let left_members = group_member_ids(&left);
    assert!(!left_members.contains(&ctrl.self_contact.id));
    assert!(!left_members.contains(&alice_id));
    assert!(left_members.contains(&added_member_id));

    let self_id = ctrl.self_contact.id.clone();
    drop(ctrl);

    // Reopen the encrypted DB; all changes persist.
    let reopened = AppController::open_encrypted_persistent(dir, key).unwrap();
    let chat = reopened
        .chats()
        .unwrap()
        .into_iter()
        .find(|c| c.id == group.id)
        .unwrap();
    assert_eq!(chat.title, "Renamed Devs");
    let members = group_member_ids(&chat);
    assert!(!members.contains(&self_id));
    assert!(!members.contains(&alice_id));
    assert!(members.contains(&added_member_id));
}
