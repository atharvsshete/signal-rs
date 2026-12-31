use chrono::{TimeZone, Utc};
use presage::libsignal_service::content::{Content, ContentBody, DataMessage, Metadata};
use presage::libsignal_service::protocol::{DeviceId, ServiceId};
use presage::proto::AttachmentPointer;
use presage::proto::attachment_pointer::Flags as AttachmentPointerFlags;
use presage::proto::data_message::Quote;
use presage::proto::data_message::quote::QuotedAttachment;
use signal_core::{
    ImageFormat, IncomingEvent, MediaStore, MessageBody, ReplyQuote, generate_sample_png,
};
use signal_presage::{
    ChatTarget, PresageBridge, chat_id_for_contact, chat_id_for_group,
    content_to_incoming_events_with_attachments, is_voice_note_pointer, parse_chat_target,
    quote_to_reply_quote, store_incoming_attachment,
};
use uuid::Uuid;

fn make_metadata(sender_uuid: &str, dest_uuid: &str, timestamp_ms: i64) -> Metadata {
    let sender = ServiceId::parse_from_service_id_string(sender_uuid).expect("valid sender uuid");
    let destination = ServiceId::parse_from_service_id_string(dest_uuid).expect("valid dest uuid");
    let ts = Utc
        .timestamp_millis_opt(timestamp_ms)
        .single()
        .expect("valid timestamp");
    Metadata {
        sender,
        destination,
        sender_device: DeviceId::new(1).expect("device id"),
        pni_verified: None,
        client_timestamp: ts,
        server_timestamp: ts,
        needs_receipt: false,
        unidentified_sender: false,
        was_plaintext: false,
        server_guid: None,
    }
}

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

#[test]
fn bridge_spawn_with_media_accepts_some_and_none_media_dirs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let media_dir = dir.path().join("media");
    let bridge_with_media =
        PresageBridge::spawn_with_media(dir.path().join("a.db"), Some(media_dir), None);
    assert!(!bridge_with_media.status().is_linked);

    let bridge_without_media = PresageBridge::spawn_with_media(dir.path().join("b.db"), None, None);
    assert!(!bridge_without_media.status().is_linked);
}

#[test]
fn voice_note_flag_detection_handles_bitmask_flags() {
    let mut ptr = AttachmentPointer::default();
    assert!(!is_voice_note_pointer(&ptr));

    ptr.flags = Some(AttachmentPointerFlags::Borderless as u32);
    assert!(!is_voice_note_pointer(&ptr));

    ptr.flags = Some(AttachmentPointerFlags::VoiceMessage as u32);
    assert!(is_voice_note_pointer(&ptr));

    ptr.flags = Some(
        (AttachmentPointerFlags::VoiceMessage as u32) | (AttachmentPointerFlags::Borderless as u32),
    );
    assert!(is_voice_note_pointer(&ptr));
}

#[test]
fn quote_maps_text_binary_aci_self_author_and_attachments() {
    let self_aci = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    let peer_aci = "11111111-2222-3333-4444-555555555555";

    let text_quote = Quote {
        id: Some(1_700_000_000_123),
        author_aci: Some(peer_aci.into()),
        text: Some("  Original message  ".into()),
        ..Default::default()
    };
    assert_eq!(
        quote_to_reply_quote(&text_quote, self_aci),
        Some(ReplyQuote {
            message_id: format!("sig-{peer_aci}-1700000000123"),
            sender_name: peer_aci.into(),
            preview_text: "Original message".into(),
        })
    );

    let peer_uuid = Uuid::parse_str(peer_aci).expect("uuid");
    let binary_aci_quote = Quote {
        id: Some(42),
        author_aci_binary: Some(peer_uuid.as_bytes().to_vec()),
        attachments: vec![QuotedAttachment {
            content_type: Some("image/jpeg".into()),
            file_name: None,
            thumbnail: None,
        }],
        ..Default::default()
    };
    assert_eq!(
        quote_to_reply_quote(&binary_aci_quote, self_aci),
        Some(ReplyQuote {
            message_id: format!("sig-{peer_aci}-42"),
            sender_name: peer_aci.into(),
            preview_text: "📷 Photo".into(),
        })
    );

    let self_audio_quote = Quote {
        id: Some(99),
        author_aci: Some(self_aci.into()),
        attachments: vec![QuotedAttachment {
            content_type: Some("audio/ogg".into()),
            file_name: None,
            thumbnail: None,
        }],
        ..Default::default()
    };
    assert_eq!(
        quote_to_reply_quote(&self_audio_quote, self_aci),
        Some(ReplyQuote {
            message_id: format!("sig-{self_aci}-99"),
            sender_name: "You".into(),
            preview_text: "🎤 Voice note".into(),
        })
    );

    let file_quote = Quote {
        id: Some(100),
        author_aci: Some(peer_aci.into()),
        attachments: vec![QuotedAttachment {
            content_type: Some("application/pdf".into()),
            file_name: Some("report.pdf".into()),
            thumbnail: None,
        }],
        ..Default::default()
    };
    assert_eq!(
        quote_to_reply_quote(&file_quote, self_aci),
        Some(ReplyQuote {
            message_id: format!("sig-{peer_aci}-100"),
            sender_name: peer_aci.into(),
            preview_text: "📎 report.pdf".into(),
        })
    );

    let empty_quote = Quote {
        id: Some(101),
        ..Default::default()
    };
    assert_eq!(
        quote_to_reply_quote(&empty_quote, self_aci),
        Some(ReplyQuote {
            message_id: "sig-unknown-101".into(),
            sender_name: "Unknown".into(),
            preview_text: "(quoted message)".into(),
        })
    );

    let missing_id = Quote {
        author_aci: Some(peer_aci.into()),
        text: Some("ignored".into()),
        ..Default::default()
    };
    assert_eq!(quote_to_reply_quote(&missing_id, self_aci), None);
}

#[test]
fn store_incoming_attachment_saves_pictures_voice_notes_and_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = MediaStore::new(dir.path().join("media")).expect("media store");

    let png_bytes = generate_sample_png(16, 12, (44, 107, 237)).expect("png bytes");
    let pic_ptr = AttachmentPointer {
        content_type: Some("image/png".into()),
        file_name: Some("sunset.png".into()),
        caption: Some("Nice sky".into()),
        ..Default::default()
    };
    let pic_body =
        store_incoming_attachment(&store, &pic_ptr, &png_bytes, None).expect("store picture");
    match pic_body {
        MessageBody::Picture(pic) => {
            assert_eq!(pic.filename, "sunset.png");
            assert_eq!(pic.format, ImageFormat::Png);
            assert_eq!(pic.width, 16);
            assert_eq!(pic.height, 12);
            assert_eq!(pic.caption.as_deref(), Some("Nice sky"));
            assert!(store.exists(&pic.hash, ImageFormat::Png));
        }
        other => panic!("expected Picture, got {other:?}"),
    }

    let unlabeled_pic_ptr = AttachmentPointer::default();
    let unlabeled_body = store_incoming_attachment(
        &store,
        &unlabeled_pic_ptr,
        &png_bytes,
        Some("Fallback".into()),
    )
    .expect("store unlabeled picture");
    match unlabeled_body {
        MessageBody::Picture(pic) => {
            assert_eq!(pic.filename, "image.png");
            assert_eq!(pic.caption.as_deref(), Some("Fallback"));
        }
        other => panic!("expected Picture, got {other:?}"),
    }

    let corrupt_img_ptr = AttachmentPointer {
        content_type: Some("image/png".into()),
        file_name: Some("broken.png".into()),
        ..Default::default()
    };
    let corrupt_body = store_incoming_attachment(&store, &corrupt_img_ptr, b"not-a-png", None)
        .expect("fallback store file");
    match corrupt_body {
        MessageBody::File(file) => {
            assert_eq!(file.filename, "broken.png");
            assert_eq!(file.mime_type, "image/png");
            assert_eq!(file.size_bytes, 9);
            let shard = &file.hash[0..2];
            assert!(store.root().join(shard).join(&file.hash).is_file());
        }
        other => panic!("expected File fallback, got {other:?}"),
    }

    let voice_ptr = AttachmentPointer {
        flags: Some(AttachmentPointerFlags::VoiceMessage as u32),
        content_type: Some("audio/aac".into()),
        ..Default::default()
    };
    let voice_body = store_incoming_attachment(&store, &voice_ptr, b"fake-audio", None)
        .expect("store voice note");
    match voice_body {
        MessageBody::VoiceNote(voice) => {
            assert_eq!(voice.filename, "voice-note.ogg");
            assert_eq!(voice.size_bytes, 10);
            let shard = &voice.hash[0..2];
            assert!(store.root().join(shard).join(&voice.hash).is_file());
        }
        other => panic!("expected VoiceNote, got {other:?}"),
    }

    let file_ptr = AttachmentPointer {
        content_type: Some("application/pdf".into()),
        file_name: Some("../../secret.pdf".into()),
        ..Default::default()
    };
    let file_body = store_incoming_attachment(&store, &file_ptr, b"%PDF-1.7", None)
        .expect("store generic file");
    match file_body {
        MessageBody::File(file) => {
            assert_eq!(file.filename, "secret.pdf");
            assert_eq!(file.mime_type, "application/pdf");
            assert_eq!(file.size_bytes, 8);
            let shard = &file.hash[0..2];
            assert!(store.root().join(shard).join(&file.hash).is_file());
        }
        other => panic!("expected File, got {other:?}"),
    }
}

#[test]
fn incoming_data_message_maps_quote_and_downloaded_attachments() {
    let self_aci = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
    let peer_aci = "11111111-2222-3333-4444-555555555555";
    let ts = 1_700_000_010_000i64;
    let dir = tempfile::tempdir().expect("tempdir");
    let store = MediaStore::new(dir.path().join("media")).expect("media store");

    let quote = Quote {
        id: Some(1_700_000_000_000),
        author_aci: Some(self_aci.into()),
        text: Some("See this?".into()),
        ..Default::default()
    };

    // 1. Text-only message with quote.
    let text_content = Content::from_body(
        ContentBody::DataMessage(DataMessage {
            body: Some("Yep, looks great!".into()),
            quote: Some(quote.clone()),
            ..Default::default()
        }),
        make_metadata(peer_aci, self_aci, ts),
    );
    let events = content_to_incoming_events_with_attachments(&text_content, self_aci, &[]);
    assert_eq!(events.len(), 1);
    match &events[0] {
        IncomingEvent::MessageReceived(msg) => {
            assert_eq!(msg.body, MessageBody::Text("Yep, looks great!".into()));
            assert_eq!(
                msg.reply_to,
                Some(ReplyQuote {
                    message_id: format!("sig-{self_aci}-1700000000000"),
                    sender_name: "You".into(),
                    preview_text: "See this?".into(),
                })
            );
        }
        other => panic!("expected MessageReceived, got {other:?}"),
    }

    // 2. Picture attachment + body text consumes body as caption without duplicate text message.
    let png_bytes = generate_sample_png(8, 8, (0, 200, 120)).expect("png");
    let pic_ptr = AttachmentPointer {
        content_type: Some("image/png".into()),
        file_name: Some("photo.png".into()),
        ..Default::default()
    };
    let pic_body = store_incoming_attachment(
        &store,
        &pic_ptr,
        &png_bytes,
        Some("Check this photo".into()),
    )
    .expect("store pic");
    let pic_content = Content::from_body(
        ContentBody::DataMessage(DataMessage {
            body: Some("Check this photo".into()),
            attachments: vec![pic_ptr],
            quote: Some(quote.clone()),
            ..Default::default()
        }),
        make_metadata(peer_aci, self_aci, ts + 1),
    );
    let events =
        content_to_incoming_events_with_attachments(&pic_content, self_aci, &[(pic_body, true)]);
    assert_eq!(events.len(), 1);
    match &events[0] {
        IncomingEvent::MessageReceived(msg) => {
            assert!(matches!(msg.body, MessageBody::Picture(_)));
            assert!(msg.reply_to.is_some());
        }
        other => panic!("expected MessageReceived, got {other:?}"),
    }

    // 3. Voice note + body text emits voice note (with quote) AND text message with unique IDs.
    let voice_ptr = AttachmentPointer {
        flags: Some(AttachmentPointerFlags::VoiceMessage as u32),
        content_type: Some("audio/ogg".into()),
        ..Default::default()
    };
    let voice_body =
        store_incoming_attachment(&store, &voice_ptr, b"ogg-bytes", None).expect("store voice");
    let voice_content = Content::from_body(
        ContentBody::DataMessage(DataMessage {
            body: Some("Listen to this".into()),
            attachments: vec![voice_ptr],
            quote: Some(quote),
            ..Default::default()
        }),
        make_metadata(peer_aci, self_aci, ts + 2),
    );
    let events = content_to_incoming_events_with_attachments(
        &voice_content,
        self_aci,
        &[(voice_body, false)],
    );
    assert_eq!(events.len(), 2);
    match (&events[0], &events[1]) {
        (IncomingEvent::MessageReceived(first), IncomingEvent::MessageReceived(second)) => {
            assert!(matches!(first.body, MessageBody::VoiceNote(_)));
            assert!(first.reply_to.is_some());
            assert_eq!(second.body, MessageBody::Text("Listen to this".into()));
            assert!(second.reply_to.is_none());
            assert_ne!(first.id, second.id);
        }
        other => panic!("expected two MessageReceived events, got {other:?}"),
    }
}
