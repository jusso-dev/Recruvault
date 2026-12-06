//! Customer-root cryptography. Pure functions only: no database and no logging.
//!
//! This is envelope encryption under a key the customer holds. It is not zero-knowledge: while a
//! session or API key is unlocked, the server can unwrap that key to render and process data. A
//! database copy alone cannot. Every format here is byte-compatible with the TypeScript app.

use aes_gcm::aead::{AeadInOut, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce, Tag};
use base64::Engine;
use base64::engine::general_purpose::{URL_SAFE_NO_PAD, URL_SAFE_NO_PAD_INDIFFERENT};
use hkdf::Hkdf;
use hmac::{Hmac, KeyInit as MacKeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use x25519_dalek::{PublicKey, StaticSecret};

pub const CRK_BYTES: usize = 32;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{0}")]
pub struct VaultCryptoError(pub &'static str);

pub type Result<T> = std::result::Result<T, VaultCryptoError>;

const MALFORMED: VaultCryptoError = VaultCryptoError("Malformed ciphertext.");
const DECRYPT_FAILED: VaultCryptoError = VaultCryptoError("Unsupported state or unable to authenticate data");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct KdfParams {
    #[serde(rename = "N")]
    pub n: u32,
    #[serde(rename = "r")]
    pub r: u32,
    #[serde(rename = "p")]
    pub p: u32,
    #[serde(rename = "version")]
    pub version: u32,
}

/// Version 2 is used for new passphrase enrolments. Version 1 (N=2^14) is accepted only when an
/// existing vault row stores it.
pub const SCRYPT_PARAMS: KdfParams = KdfParams {
    n: 131_072,
    r: 8,
    p: 1,
    version: 2,
};
const SCRYPT_V1: KdfParams = KdfParams {
    n: 16_384,
    r: 8,
    p: 1,
    version: 1,
};

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the operating system's random source is available");
    bytes
}

pub fn b64url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Node's `base64url` decoder tolerates padding, so this does too.
pub fn from_b64url(value: &str) -> Result<Vec<u8>> {
    URL_SAFE_NO_PAD_INDIFFERENT.decode(value).map_err(|_| MALFORMED)
}

pub fn generate_customer_key() -> String {
    b64url(&random_bytes::<CRK_BYTES>())
}

pub fn parse_customer_key(value: &str) -> Result<[u8; CRK_BYTES]> {
    let invalid = VaultCryptoError("Encryption key must be a 256-bit key.");
    let trimmed = value.trim();
    let well_formed = (43..=44).contains(&trimmed.len())
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');

    if !well_formed {
        return Err(invalid);
    }

    from_b64url(trimmed)
        .ok()
        .and_then(|bytes| <[u8; CRK_BYTES]>::try_from(bytes).ok())
        .ok_or(invalid)
}

/// Rejects imported keys that are obviously not random: few distinct bytes, a short repeating
/// pattern, or a constant step. A uniformly random key fails with negligible probability.
pub fn assert_strong_customer_key(key: &[u8; CRK_BYTES]) -> Result<()> {
    let weak = VaultCryptoError("That key is not random enough. Generate a new key instead.");

    let mut seen = [false; 256];
    key.iter().for_each(|&b| seen[b as usize] = true);
    if seen.iter().filter(|&&s| s).count() < 16 {
        return Err(weak);
    }

    for period in 1..=key.len() / 2 {
        if (period..key.len()).all(|i| key[i] == key[i - period]) {
            return Err(weak);
        }
    }

    let step = key[1].wrapping_sub(key[0]);
    if (1..key.len()).all(|i| key[i].wrapping_sub(key[i - 1]) == step) {
        return Err(weak);
    }

    Ok(())
}

pub fn customer_key_verifier(crk: &[u8], owner_type: &str, owner_id: &str) -> String {
    let mut mac = <Hmac<Sha256> as MacKeyInit>::new_from_slice(crk).expect("HMAC accepts any key length");
    mac.update(format!("recruvault.verifier.v1|{owner_type}|{owner_id}").as_bytes());
    hex::encode(mac.finalize().into_bytes())
}

pub fn verifier_matches(crk: &[u8], owner_type: &str, owner_id: &str, verifier: &str) -> bool {
    let Ok(expected) = hex::decode(verifier) else {
        return false;
    };
    let actual = hex::decode(customer_key_verifier(crk, owner_type, owner_id)).expect("hex we encoded");

    actual.len() == expected.len() && bool::from(actual.ct_eq(&expected))
}

/// Bounds stop a tampered `kdf_params` row from forcing a weak or abusive derivation.
fn scrypt_params(params: Option<KdfParams>) -> Result<scrypt::Params> {
    let invalid = VaultCryptoError("Passphrase parameters are invalid.");
    let KdfParams { n, r, p, .. } = params.unwrap_or(SCRYPT_V1);

    if !n.is_power_of_two() || !(SCRYPT_V1.n..=1 << 20).contains(&n) || !(8..=16).contains(&r) || !(1..=4).contains(&p)
    {
        return Err(invalid);
    }

    scrypt::Params::new(n.trailing_zeros() as u8, r, p).map_err(|_| invalid)
}

pub fn derive_passphrase_key(passphrase: &str, salt: &[u8], params: Option<KdfParams>) -> Result<[u8; CRK_BYTES]> {
    if passphrase.chars().map(char::len_utf16).sum::<usize>() < 12 {
        return Err(VaultCryptoError("Passphrase must be at least 12 characters."));
    }
    if salt.len() < 16 {
        return Err(VaultCryptoError("Passphrase salt is invalid."));
    }

    let mut key = [0u8; CRK_BYTES];
    scrypt::scrypt(passphrase.as_bytes(), salt, &scrypt_params(params)?, &mut key)
        .map_err(|_| VaultCryptoError("Passphrase parameters are invalid."))?;

    Ok(key)
}

pub fn generate_kdf_salt() -> String {
    b64url(&random_bytes::<16>())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipientKeyPair {
    pub public_key: String,
    pub private_key: String,
}

/// Keys are the JWK `x` and `d` members: raw 32-byte X25519 keys in base64url.
pub fn generate_recipient_key_pair() -> RecipientKeyPair {
    let secret = StaticSecret::from(random_bytes::<32>());
    let public = PublicKey::from(&secret);

    RecipientKeyPair {
        public_key: b64url(public.as_bytes()),
        private_key: b64url(secret.as_bytes()),
    }
}

fn key32(raw: &str) -> Result<[u8; 32]> {
    from_b64url(raw)?.try_into().map_err(|_| MALFORMED)
}

fn pack(iv: &[u8], tag: &[u8], ct: &[u8]) -> String {
    format!("{}.{}.{}", b64url(iv), b64url(tag), b64url(ct))
}

fn unpack(payload: &str) -> Result<(Vec<u8>, Vec<u8>, Vec<u8>)> {
    let mut parts = payload.split('.');
    let (Some(iv), Some(tag), Some(ct)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(MALFORMED);
    };
    if iv.is_empty() || tag.is_empty() || ct.is_empty() {
        return Err(MALFORMED);
    }

    Ok((from_b64url(iv)?, from_b64url(tag)?, from_b64url(ct)?))
}

fn cipher(key: &[u8]) -> Result<Aes256Gcm> {
    if key.len() != 32 {
        return Err(VaultCryptoError("Wrapping key must be 256 bits."));
    }

    Ok(Aes256Gcm::new_from_slice(key).expect("32-byte key"))
}

fn seal_gcm(key: &[u8], plaintext: &[u8], aad: &[u8]) -> Result<([u8; 12], Vec<u8>, Vec<u8>)> {
    let iv = random_bytes::<12>();
    let mut buffer = plaintext.to_vec();
    let tag = cipher(key)?
        .encrypt_inout_detached(&Nonce::from(iv), aad, buffer.as_mut_slice().into())
        .map_err(|_| VaultCryptoError("Encryption failed."))?;

    Ok((iv, tag.to_vec(), buffer))
}

fn open_gcm(key: &[u8], iv: &[u8], tag: &[u8], ct: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    let iv: [u8; 12] = iv.try_into().map_err(|_| MALFORMED)?;
    let tag: [u8; 16] = tag.try_into().map_err(|_| DECRYPT_FAILED)?;
    let mut buffer = ct.to_vec();

    cipher(key)?
        .decrypt_inout_detached(&Nonce::from(iv), aad, buffer.as_mut_slice().into(), &Tag::from(tag))
        .map_err(|_| DECRYPT_FAILED)?;

    Ok(buffer)
}

pub fn aes_gcm_encrypt(key: &[u8], plaintext: &[u8], aad: &str) -> Result<String> {
    let (iv, tag, ct) = seal_gcm(key, plaintext, aad.as_bytes())?;

    Ok(pack(&iv, &tag, &ct))
}

pub fn aes_gcm_decrypt(key: &[u8], payload: &str, aad: &str) -> Result<Vec<u8>> {
    cipher(key)?;
    let (iv, tag, ct) = unpack(payload)?;

    open_gcm(key, &iv, &tag, &ct, aad.as_bytes())
}

pub fn field_aad(owner_type: &str, owner_id: &str, dek_id: &str, purpose: &str, version: i32) -> String {
    format!("field|{owner_type}|{owner_id}|{dek_id}|{purpose}|v{version}")
}

pub fn document_aad(owner_type: &str, owner_id: &str, document_id: &str, purpose: &str, version: i32) -> String {
    format!("document|{owner_type}|{owner_id}|{document_id}|{purpose}|v{version}")
}

pub fn private_key_aad(owner_type: &str, owner_id: &str, version: i32) -> String {
    format!("vault-private|{owner_type}|{owner_id}|v{version}")
}

pub fn wrap_with_crk(crk: &[u8], dek: &[u8], aad: &str) -> Result<String> {
    Ok(format!("crk.v1.{}", aes_gcm_encrypt(crk, dek, aad)?))
}

pub fn open_crk_wrap(crk: &[u8], wrapped: &str, aad: &str) -> Result<Vec<u8>> {
    let body = wrapped.strip_prefix("crk.v1.").ok_or(MALFORMED)?;

    aes_gcm_decrypt(crk, body, aad)
}

fn hkdf32(ikm: &[u8], info: &str) -> [u8; 32] {
    let mut okm = [0u8; 32];
    Hkdf::<Sha256>::new(Some(&[]), ikm)
        .expand(info.as_bytes(), &mut okm)
        .expect("32 bytes is a valid HKDF-SHA256 length");
    okm
}

pub fn seal_to_public_key(recipient_public: &str, plaintext: &[u8], aad: &str) -> Result<String> {
    let ephemeral = StaticSecret::from(random_bytes::<32>());
    let ephemeral_public = PublicKey::from(&ephemeral);
    let shared = ephemeral.diffie_hellman(&PublicKey::from(key32(recipient_public)?));
    let key = hkdf32(shared.as_bytes(), "recruvault.seal.v1");

    Ok(format!(
        "seal.v1.{}.{}",
        b64url(ephemeral_public.as_bytes()),
        aes_gcm_encrypt(&key, plaintext, aad)?
    ))
}

pub fn open_seal(recipient_private: &str, _recipient_public: &str, sealed: &str, aad: &str) -> Result<Vec<u8>> {
    let rest = sealed.strip_prefix("seal.v1.").ok_or(MALFORMED)?;
    let split_at = rest.find('.').filter(|&at| at > 0).ok_or(MALFORMED)?;
    let (ephemeral_public, body) = (&rest[..split_at], &rest[split_at + 1..]);

    let secret = StaticSecret::from(key32(recipient_private)?);
    let shared = secret.diffie_hellman(&PublicKey::from(key32(ephemeral_public)?));
    let key = hkdf32(shared.as_bytes(), "recruvault.seal.v1");

    aes_gcm_decrypt(&key, body, aad)
}

pub fn wrap_with_link_secret(link_secret: &str, dek: &[u8], aad: &str) -> Result<String> {
    let key = hkdf32(link_secret.as_bytes(), "recruvault.link-wrap.v1");

    Ok(format!("link.v1.{}", aes_gcm_encrypt(&key, dek, aad)?))
}

pub fn open_link_wrap(link_secret: &str, wrapped: &str, aad: &str) -> Result<Vec<u8>> {
    let body = wrapped.strip_prefix("link.v1.").ok_or(MALFORMED)?;

    aes_gcm_decrypt(&hkdf32(link_secret.as_bytes(), "recruvault.link-wrap.v1"), body, aad)
}

pub fn wrap_for_credential(secret: &str, crk: &[u8]) -> Result<String> {
    aes_gcm_encrypt(
        &hkdf32(secret.as_bytes(), "recruvault.api-key-wrap.v1"),
        crk,
        "api-key-delegation",
    )
}

pub fn open_credential_wrap(secret: &str, wrapped: &str) -> Result<Vec<u8>> {
    aes_gcm_decrypt(
        &hkdf32(secret.as_bytes(), "recruvault.api-key-wrap.v1"),
        wrapped,
        "api-key-delegation",
    )
}

fn unlock_cookie_key(cookie_secret: &str) -> Result<Vec<u8>> {
    from_b64url(cookie_secret)
        .ok()
        .filter(|key| key.len() == 32)
        .ok_or(VaultCryptoError("Unlock cookie is invalid."))
}

pub fn wrap_unlock_cookie(cookie_secret: &str, crk: &[u8]) -> Result<String> {
    aes_gcm_encrypt(&unlock_cookie_key(cookie_secret)?, crk, "vault-unlock")
}

pub fn open_unlock_cookie(cookie_secret: &str, wrapped: &str) -> Result<Vec<u8>> {
    aes_gcm_decrypt(&unlock_cookie_key(cookie_secret)?, wrapped, "vault-unlock")
}

pub fn new_unlock_cookie_secret() -> String {
    b64url(&random_bytes::<32>())
}

/// Documents are stored as the UTF-8 bytes of a packed `iv.tag.ct` string.
pub fn encrypt_document_bytes(dek: &[u8], plaintext: &[u8], aad: &str) -> Result<Vec<u8>> {
    Ok(aes_gcm_encrypt(dek, plaintext, aad)?.into_bytes())
}

pub fn decrypt_document_bytes(dek: &[u8], ciphertext: &[u8], aad: &str) -> Result<Vec<u8>> {
    let packed = std::str::from_utf8(ciphertext).map_err(|_| MALFORMED)?;

    aes_gcm_decrypt(dek, packed, aad)
}
