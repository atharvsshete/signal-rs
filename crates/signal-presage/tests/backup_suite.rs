use signal_presage::backup::{derive_transfer_backup_key, import_encrypted_transfer_archive};
use signal_presage::{PresageBridge, PresageEvent};
use std::time::Duration;

const VALID_ACI: &str = "659aa5f4-a28d-fcc1-1ea1-b997537a3d95";

#[test]
fn derive_transfer_backup_key_succeeds_for_valid_key_and_aci() {
    let key_bytes = [0x42u8; 32];
    let derived = derive_transfer_backup_key(key_bytes, VALID_ACI).expect("valid key and ACI");
    assert_eq!(derived.hmac_key.len(), 32);
    assert_eq!(derived.aes_key.len(), 32);
    assert_ne!(derived.hmac_key, derived.aes_key);

    // Deterministic for the same inputs, case-insensitive ACI UUID.
    let derived_upper =
        derive_transfer_backup_key(key_bytes, &VALID_ACI.to_ascii_uppercase()).expect("upper ACI");
    assert_eq!(derived.hmac_key, derived_upper.hmac_key);
    assert_eq!(derived.aes_key, derived_upper.aes_key);

    // Different key yields different derived keys.
    let other = derive_transfer_backup_key([0x99u8; 32], VALID_ACI).expect("other valid key");
    assert_ne!(derived.hmac_key, other.hmac_key);
    assert_ne!(derived.aes_key, other.aes_key);
}

#[test]
fn derive_transfer_backup_key_rejects_invalid_aci() {
    let key_bytes = [0x42u8; 32];

    for bad_aci in [
        "",
        "not-a-uuid",
        "PNI:659aa5f4-a28d-fcc1-1ea1-b997537a3d95",
        "659aa5f4a28dfcc11ea1b997537a3d95",
    ] {
        let err = derive_transfer_backup_key(key_bytes, bad_aci)
            .expect_err("invalid ACI should be rejected");
        assert!(
            err.to_ascii_lowercase().contains("aci"),
            "unexpected error for {bad_aci:?}: {err}"
        );
    }
}

#[tokio::test]
async fn import_encrypted_transfer_archive_rejects_empty_and_truncated_bytes() {
    let key_bytes = [0x11u8; 32];

    for (label, bytes) in [
        ("empty", Vec::new()),
        ("short", vec![1u8, 2, 3, 4]),
        ("short_magic", b"SBACKUP\x01".to_vec()),
        ("truncated_payload", vec![0xABu8; 40]),
    ] {
        let err = import_encrypted_transfer_archive(bytes, key_bytes, VALID_ACI, 1)
            .await
            .expect_err("truncated archive should fail");
        assert!(
            !err.is_empty() && err != "not implemented",
            "{label}: expected real decode error, got: {err}"
        );
    }
}

#[tokio::test]
async fn import_encrypted_transfer_archive_rejects_corrupt_or_wrong_key_bytes() {
    let key_bytes = [0x22u8; 32];
    let corrupt_archive = vec![0xDEu8; 128];

    let err = import_encrypted_transfer_archive(corrupt_archive, key_bytes, VALID_ACI, 1)
        .await
        .expect_err("corrupt archive should fail HMAC/decrypt");
    assert!(
        err.to_ascii_lowercase().contains("hmac")
            || err.to_ascii_lowercase().contains("archive")
            || err.to_ascii_lowercase().contains("open"),
        "expected decrypt/HMAC error, got: {err}"
    );
}

#[test]
fn bridge_import_backup_archive_rejects_invalid_hex_key() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bridge = PresageBridge::spawn(dir.path().join("presage.db"), None);

    bridge.import_backup_archive(dir.path().join("missing.bin"), "not-hex".into());

    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let mut got_error = false;
    while std::time::Instant::now() < deadline {
        for ev in bridge.drain_events() {
            if let PresageEvent::Error(msg) = ev
                && msg.to_ascii_lowercase().contains("key")
            {
                got_error = true;
                break;
            }
        }
        if got_error {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(got_error, "expected invalid backup key error from bridge");
}
