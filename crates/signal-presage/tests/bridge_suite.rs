use signal_presage::{
    ChatTarget, PresageBridge, chat_id_for_contact, chat_id_for_group, parse_chat_target,
};

#[test]
fn chat_id_roundtrip_for_direct_and_group_targets() {
    let dm = chat_id_for_contact("11111111-2222-3333-4444-555555555555");
    assert_eq!(
        parse_chat_target(&dm),
        Some(ChatTarget::Direct(
            "11111111-2222-3333-4444-555555555555".into()
        ))
    );

    let key = [0xABu8; 32];
    let grp = chat_id_for_group(&key);
    assert_eq!(parse_chat_target(&grp), Some(ChatTarget::Group(key)));

    assert_eq!(parse_chat_target("demo-chat-1"), None);
    assert_eq!(parse_chat_target("sig-grp:not-hex"), None);
}

#[test]
fn bridge_spawns_cleanly_and_reports_unlinked_status_initially() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bridge = PresageBridge::spawn(dir.path().join("presage.db"), None);
    let status = bridge.status();
    assert!(!status.is_linked);
    assert!(status.provisioning_url.is_none());
}
