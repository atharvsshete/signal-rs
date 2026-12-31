//! Integration suite for Signal Desktop core helper features:
//! 1. Message requests (mark / check / accept / decline + encrypted DB persistence)
//! 2. Linkify URL extraction (`extract_urls`)
//! 3. Signal sticker pack URL parser (`parse_signal_sticker_pack_url`)

use signal_core::{
    AppController, Chat, ChatKind, CoreError, extract_urls, parse_signal_sticker_pack_url,
};
use tempfile::TempDir;

fn peer_of(chat: &Chat) -> String {
    match &chat.kind {
        ChatKind::Direct { peer_id } => peer_id.clone(),
        other => panic!("expected direct chat, got {other:?}"),
    }
}

// ============================================================================
// 1. Message Requests
// ============================================================================

#[test]
fn message_request_mark_accept_and_unknown_chat_errors() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    let chat = ctrl.create_direct_chat("Stranger", None).unwrap();
    let peer_id = peer_of(&chat);

    // Default state is not a message request.
    assert!(!ctrl.is_message_request(&chat.id).unwrap());

    // Mark as message request.
    ctrl.mark_message_request(&chat.id).unwrap();
    assert!(ctrl.is_message_request(&chat.id).unwrap());
    assert_eq!(
        ctrl.store
            .get_sync_meta(&format!("msg_request:{}", chat.id))
            .unwrap()
            .as_deref(),
        Some("true")
    );

    // Accept clears the flag without archiving or blocking.
    ctrl.accept_message_request(&chat.id).unwrap();
    assert!(!ctrl.is_message_request(&chat.id).unwrap());
    assert!(!ctrl.store.get_chat(&chat.id).unwrap().unwrap().archived);
    assert!(!ctrl.is_contact_blocked(&peer_id));

    // Accepting an already-accepted chat is idempotent.
    ctrl.accept_message_request(&chat.id).unwrap();
    assert!(!ctrl.is_message_request(&chat.id).unwrap());

    // Missing chats return ChatNotFound.
    assert!(matches!(
        ctrl.is_message_request("missing"),
        Err(CoreError::ChatNotFound(_))
    ));
    assert!(matches!(
        ctrl.mark_message_request("missing"),
        Err(CoreError::ChatNotFound(_))
    ));
    assert!(matches!(
        ctrl.accept_message_request("missing"),
        Err(CoreError::ChatNotFound(_))
    ));
    assert!(matches!(
        ctrl.decline_message_request("missing"),
        Err(CoreError::ChatNotFound(_))
    ));
}

#[test]
fn decline_message_request_archives_and_blocks_direct_peer() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    let direct = ctrl.create_direct_chat("Spammer", None).unwrap();
    let peer_id = peer_of(&direct);
    ctrl.mark_message_request(&direct.id).unwrap();
    assert!(ctrl.is_message_request(&direct.id).unwrap());

    ctrl.decline_message_request(&direct.id).unwrap();
    assert!(!ctrl.is_message_request(&direct.id).unwrap());
    assert!(ctrl.store.get_chat(&direct.id).unwrap().unwrap().archived);
    assert!(
        ctrl.active_chats()
            .unwrap()
            .iter()
            .all(|chat| chat.id != direct.id)
    );
    assert!(
        ctrl.archived_chats()
            .unwrap()
            .iter()
            .any(|chat| chat.id == direct.id)
    );
    assert!(ctrl.is_contact_blocked(&peer_id));

    // Sending to a declined direct chat fails because the peer is blocked.
    ctrl.set_composer_text("nope");
    let err = ctrl.send_current_composer().unwrap_err();
    assert!(matches!(err, CoreError::Service(msg) if msg == "contact is blocked"));
}

#[test]
fn decline_message_request_on_group_archives_without_blocking_members() {
    let tmp = TempDir::new().unwrap();
    let mut ctrl = AppController::new_in_memory(tmp.path()).unwrap();

    let group = ctrl
        .create_group_chat("Random Group", vec!["Bob".into(), "Carol".into()])
        .unwrap();
    let member_ids = match &group.kind {
        ChatKind::Group { member_ids } => member_ids.clone(),
        other => panic!("expected group chat, got {other:?}"),
    };

    ctrl.mark_message_request(&group.id).unwrap();
    assert!(ctrl.is_message_request(&group.id).unwrap());

    ctrl.decline_message_request(&group.id).unwrap();
    assert!(!ctrl.is_message_request(&group.id).unwrap());
    assert!(ctrl.store.get_chat(&group.id).unwrap().unwrap().archived);
    for member_id in member_ids {
        assert!(!ctrl.is_contact_blocked(&member_id));
    }
}

#[test]
fn message_requests_persist_across_encrypted_db_restart() {
    let tmp = TempDir::new().unwrap();
    let key = "desktop-extras-test-key";

    let (pending_id, accepted_id, declined_id, declined_peer_id) = {
        let mut ctrl = AppController::open_encrypted_persistent(tmp.path(), key).unwrap();

        let pending = ctrl.create_direct_chat("Pending Peer", None).unwrap();
        let accepted = ctrl.create_direct_chat("Accepted Peer", None).unwrap();
        let declined = ctrl.create_direct_chat("Declined Peer", None).unwrap();
        let declined_peer_id = peer_of(&declined);

        ctrl.mark_message_request(&pending.id).unwrap();
        ctrl.mark_message_request(&accepted.id).unwrap();
        ctrl.accept_message_request(&accepted.id).unwrap();
        ctrl.mark_message_request(&declined.id).unwrap();
        ctrl.decline_message_request(&declined.id).unwrap();

        (pending.id, accepted.id, declined.id, declined_peer_id)
    };

    // Reopen with the same encryption key and verify all states survived.
    let reopened = AppController::open_encrypted_persistent(tmp.path(), key).unwrap();
    assert!(reopened.is_message_request(&pending_id).unwrap());
    assert!(!reopened.is_message_request(&accepted_id).unwrap());
    assert!(!reopened.is_message_request(&declined_id).unwrap());
    assert!(
        reopened
            .store
            .get_chat(&declined_id)
            .unwrap()
            .unwrap()
            .archived
    );
    assert!(reopened.is_contact_blocked(&declined_peer_id));

    // Wrong key must still fail to reopen.
    assert!(AppController::open_encrypted_persistent(tmp.path(), "wrong-key").is_err());
}

// ============================================================================
// 2. Linkify URL Extraction
// ============================================================================

#[test]
fn extract_urls_handles_multiple_schemes_and_trailing_punctuation() {
    let text = "Check https://signal.org, http://example.com/path?a=1&b=2! \
                Also see (https://docs.rs/signal-core/latest); and https://rust-lang.org: \
                Wait—is https://foo.bar/baz? really done.";
    assert_eq!(
        extract_urls(text),
        vec![
            "https://signal.org",
            "http://example.com/path?a=1&b=2",
            "https://docs.rs/signal-core/latest",
            "https://rust-lang.org",
            "https://foo.bar/baz",
        ]
    );
}

#[test]
fn extract_urls_preserves_balanced_parens_and_strips_trailing_unbalanced() {
    let text = "Wiki: https://en.wikipedia.org/wiki/Signal_(software). \
                Wrapped (https://example.org/a(b)). Plain https://example.net/end)";
    assert_eq!(
        extract_urls(text),
        vec![
            "https://en.wikipedia.org/wiki/Signal_(software)",
            "https://example.org/a(b)",
            "https://example.net/end",
        ]
    );
}

#[test]
fn extract_urls_skips_empty_hosts_embedded_schemes_and_non_urls() {
    assert!(extract_urls("").is_empty());
    assert!(extract_urls("no links here, just ftp://files.example.com").is_empty());
    assert!(extract_urls("bare schemes https:// and http://.").is_empty());
    assert!(extract_urls("nothttp://ignored.example.com").is_empty());

    assert_eq!(
        extract_urls("Redirect https://a.example/?next=http://b.example/done."),
        vec!["https://a.example/?next=http://b.example/done"]
    );
}

#[test]
fn extract_urls_handles_delimiters_and_ports() {
    let text = r#"<https://one.example:8443/api> "https://two.example" 'http://three.example/x'"#;
    assert_eq!(
        extract_urls(text),
        vec![
            "https://one.example:8443/api",
            "https://two.example",
            "http://three.example/x",
        ]
    );
}

// ============================================================================
// 3. Signal Sticker Pack URL Parser
// ============================================================================

#[test]
fn parse_signal_sticker_pack_url_valid_inputs() {
    let pack_id = "9d35b1c5d87d3f5a7b9c1e2f3a4b5c6d";
    let pack_key = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    let canonical =
        format!("https://signal.art/addstickers/#pack_id={pack_id}&pack_key={pack_key}");
    assert_eq!(
        parse_signal_sticker_pack_url(&canonical),
        Some((pack_id.to_string(), pack_key.to_string()))
    );

    // Reversed parameter order and surrounding whitespace.
    let reversed =
        format!("  https://signal.art/addstickers/#pack_key={pack_key}&pack_id={pack_id}  ");
    assert_eq!(
        parse_signal_sticker_pack_url(&reversed),
        Some((pack_id.to_string(), pack_key.to_string()))
    );

    // Uppercase hex is valid hex.
    let upper = "https://signal.art/addstickers/#pack_id=DEADBEEF&pack_key=CAFEBABE";
    assert_eq!(
        parse_signal_sticker_pack_url(upper),
        Some(("DEADBEEF".to_string(), "CAFEBABE".to_string()))
    );
}

#[test]
fn parse_signal_sticker_pack_url_rejects_invalid_inputs() {
    let cases = [
        "",
        "https://signal.org",
        "http://signal.art/addstickers/#pack_id=deadbeef&pack_key=cafebabe",
        "https://signal.art/addstickers/",
        "https://signal.art/addstickers/#",
        "https://signal.art/addstickers/#pack_id=deadbeef",
        "https://signal.art/addstickers/#pack_key=cafebabe",
        "https://signal.art/addstickers/#pack_id=&pack_key=cafebabe",
        "https://signal.art/addstickers/#pack_id=deadbeef&pack_key=",
        "https://signal.art/addstickers/#pack_id=nothex!&pack_key=cafebabe",
        "https://signal.art/addstickers/#pack_id=deadbeef&pack_key=zzzz",
        "https://signal.art/addstickers/#pack_id=deadbeef&pack_key=cafebabe&extra",
        "https://signal.art/addstickers/#pack_id=aa&pack_id=bb&pack_key=cc",
        "https://signal.art/addstickers/#pack_id=aa&pack_key=bb&pack_key=cc",
        "https://evil.example/addstickers/#pack_id=deadbeef&pack_key=cafebabe",
    ];
    for url in cases {
        assert_eq!(
            parse_signal_sticker_pack_url(url),
            None,
            "expected None for {url:?}"
        );
    }
}
