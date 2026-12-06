use app::crypto::vault::*;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;

fn vectors() -> Value {
    serde_json::from_str(include_str!("fixtures/crypto-vectors.json")).expect("vectors")
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().expect(key)
}

fn bytes(v: &Value, key: &str) -> Vec<u8> {
    from_b64url(s(v, key)).expect(key)
}

#[test]
fn opens_every_wrap_the_typescript_app_wrote() {
    let v = vectors();
    let (crk, dek, aad) = (bytes(&v, "crk"), bytes(&v, "dek"), s(&v, "aad"));

    assert!(verifier_matches(&crk, "candidate", "owner-1", s(&v, "verifier")));
    assert!(!verifier_matches(&crk, "candidate", "owner-2", s(&v, "verifier")));
    assert_eq!(customer_key_verifier(&crk, "candidate", "owner-1"), s(&v, "verifier"));

    assert_eq!(open_crk_wrap(&crk, s(&v, "crkWrap"), aad).unwrap(), dek);
    assert_eq!(
        open_seal(s(&v, "privateKey"), s(&v, "publicKey"), s(&v, "sealed"), aad).unwrap(),
        dek
    );
    assert_eq!(
        open_link_wrap(s(&v, "linkSecret"), s(&v, "linkWrap"), aad).unwrap(),
        dek
    );
    assert_eq!(
        open_credential_wrap(s(&v, "apiSecret"), s(&v, "credentialWrap")).unwrap(),
        crk
    );
    assert_eq!(
        open_unlock_cookie(s(&v, "cookieSecret"), s(&v, "unlockCookie")).unwrap(),
        crk
    );

    let document = STANDARD.decode(s(&v, "document")).unwrap();
    let ciphertext = STANDARD.decode(s(&v, "documentCiphertext")).unwrap();
    assert_eq!(
        decrypt_document_bytes(&dek, &ciphertext, s(&v, "docAad")).unwrap(),
        document
    );
}

#[test]
fn rejects_wrong_aad_and_wrong_keys() {
    let v = vectors();
    let (crk, aad) = (bytes(&v, "crk"), s(&v, "aad"));

    assert!(open_crk_wrap(&crk, s(&v, "crkWrap"), "field|other").is_err());
    assert!(open_crk_wrap(&[7u8; 32], s(&v, "crkWrap"), aad).is_err());
    assert!(open_link_wrap("wrong", s(&v, "linkWrap"), aad).is_err());
    assert!(open_crk_wrap(&crk, s(&v, "linkWrap"), aad).is_err());
}

#[test]
fn derives_the_same_passphrase_keys() {
    let v = vectors();
    let salt = bytes(&v, "kdfSalt");
    let v1 = KdfParams {
        n: 16_384,
        r: 8,
        p: 1,
        version: 1,
    };

    assert_eq!(
        derive_passphrase_key(s(&v, "passphrase"), &salt, Some(SCRYPT_PARAMS))
            .unwrap()
            .to_vec(),
        bytes(&v, "passphraseKeyV2")
    );
    assert_eq!(
        derive_passphrase_key(s(&v, "passphrase"), &salt, Some(v1))
            .unwrap()
            .to_vec(),
        bytes(&v, "passphraseKeyV1")
    );
    assert!(derive_passphrase_key("short", &salt, None).is_err());
    assert!(
        derive_passphrase_key(
            s(&v, "passphrase"),
            &salt,
            Some(KdfParams {
                n: 1024,
                r: 8,
                p: 1,
                version: 9
            })
        )
        .is_err()
    );
}

#[test]
fn round_trips_new_rust_wraps() {
    let crk = random_bytes::<32>();
    let dek = random_bytes::<32>();
    let pair = generate_recipient_key_pair();

    let sealed = seal_to_public_key(&pair.public_key, &dek, "aad").unwrap();
    assert_eq!(
        open_seal(&pair.private_key, &pair.public_key, &sealed, "aad").unwrap(),
        dek
    );
    assert_eq!(
        open_crk_wrap(&crk, &wrap_with_crk(&crk, &dek, "aad").unwrap(), "aad").unwrap(),
        dek
    );

    let key = generate_customer_key();
    assert_eq!(parse_customer_key(&key).unwrap().len(), 32);
    assert!(parse_customer_key("not-a-key").is_err());
}

#[test]
fn rejects_weak_customer_keys() {
    let ascending: [u8; 32] = std::array::from_fn(|i| i as u8);
    let repeating: [u8; 32] = std::array::from_fn(|i| [1, 2, 3, 4][i % 4]);

    assert!(assert_strong_customer_key(&[9u8; 32]).is_err());
    assert!(assert_strong_customer_key(&ascending).is_err());
    assert!(assert_strong_customer_key(&repeating).is_err());
    assert!(assert_strong_customer_key(&random_bytes::<32>()).is_ok());
}
