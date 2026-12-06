//! Envelope encryption against the database: data keys, customer vault keys, and the rotation
//! bridge. Legacy rows wrap their data key with the deployment `LOCAL_KEK`; new rows wrap it with
//! the owner's customer key, or seal it to the owner's public key when the writer doesn't hold
//! that key. `LOCAL_KEK` is never a fallback for customer envelopes.

use aes_gcm::aead::{AeadInOut, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce, Tag};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use laravel::db;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::config::recruvault::Recruvault;
use crate::crypto::vault::{self, VaultCryptoError, field_aad, random_bytes};
use crate::models::{DataKey, VaultKey};

/// Purpose of the data-key row that carries the pending key during a rotation.
pub const ROTATION_BRIDGE_PURPOSE: &str = "vault-rotation-bridge";

pub type Dek = [u8; 32];

#[derive(Clone)]
pub enum WrapSpec {
    Legacy,
    Crk {
        crk: Vec<u8>,
        owner_type: String,
        owner_id: Uuid,
        purpose: String,
        key_version: i32,
    },
    Sealed {
        recipient_public_key: String,
        owner_type: String,
        owner_id: Uuid,
        purpose: String,
        key_version: i32,
    },
    Link {
        link_secret: String,
        purpose: String,
        link_id: Option<Uuid>,
    },
}

#[derive(Clone, Default)]
pub struct KeyMaterial {
    pub crk: Option<Vec<u8>>,
    pub link_secret: Option<String>,
    /// Authorised secure-link rendering of a document that opted into delegation.
    pub allow_render: bool,
}

impl KeyMaterial {
    pub fn crk(crk: Vec<u8>) -> Self {
        Self {
            crk: Some(crk),
            ..Self::default()
        }
    }
}

fn locked() -> laravel::Error {
    laravel::Error::msg("Vault is locked.")
}

fn crypto_error(error: VaultCryptoError) -> laravel::Error {
    laravel::Error::msg(error.0)
}

// --- Legacy field ciphertext: standard base64 `iv.tag.ct` with no AAD -----------------------

fn local_kek() -> laravel::Result<Vec<u8>> {
    hex::decode(Recruvault::current().local_kek)
        .ok()
        .filter(|key| key.len() == 32)
        .ok_or_else(|| laravel::Error::msg("LOCAL_KEK must be 32 bytes of hex."))
}

pub fn aes_encrypt(key: &[u8], plaintext: &[u8]) -> laravel::Result<String> {
    let iv = random_bytes::<12>();
    let mut buffer = plaintext.to_vec();
    let tag = Aes256Gcm::new_from_slice(key)
        .map_err(|_| laravel::Error::msg("Key must be 256 bits."))?
        .encrypt_inout_detached(&Nonce::from(iv), b"", buffer.as_mut_slice().into())
        .map_err(|_| laravel::Error::msg("Encryption failed."))?;

    Ok(format!(
        "{}.{}.{}",
        STANDARD.encode(iv),
        STANDARD.encode(tag),
        STANDARD.encode(buffer)
    ))
}

pub fn aes_decrypt(key: &[u8], payload: &str) -> laravel::Result<Vec<u8>> {
    let malformed = || laravel::Error::msg("Malformed ciphertext.");
    let mut parts = payload.split('.');
    let (Some(iv), Some(tag), Some(ct)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(malformed());
    };

    let iv: [u8; 12] = STANDARD
        .decode(iv)
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(malformed)?;
    let tag: [u8; 16] = STANDARD
        .decode(tag)
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(malformed)?;
    let mut buffer = STANDARD.decode(ct).map_err(|_| malformed())?;

    Aes256Gcm::new_from_slice(key)
        .map_err(|_| laravel::Error::msg("Key must be 256 bits."))?
        .decrypt_inout_detached(&Nonce::from(iv), b"", buffer.as_mut_slice().into(), &Tag::from(tag))
        .map_err(|_| laravel::Error::msg("Unsupported state or unable to authenticate data"))?;

    Ok(buffer)
}

pub fn wrap_legacy_dek(dek: &[u8]) -> laravel::Result<String> {
    aes_encrypt(&local_kek()?, dek)
}

pub fn unwrap_legacy_dek(wrapped: &str) -> laravel::Result<Vec<u8>> {
    aes_decrypt(&local_kek()?, wrapped)
}

// --- Vault keys ---------------------------------------------------------------------------

pub struct NewVault<'a> {
    pub owner_type: &'a str,
    pub owner_id: Uuid,
    pub crk: &'a [u8],
    pub version: i32,
    pub status: &'a str,
    pub kdf: Option<&'a str>,
    pub kdf_salt: Option<&'a str>,
    pub kdf_params: Option<vault::KdfParams>,
    pub key_pair: Option<vault::RecipientKeyPair>,
}

impl<'a> NewVault<'a> {
    pub fn active(owner_type: &'a str, owner_id: Uuid, crk: &'a [u8]) -> Self {
        Self {
            owner_type,
            owner_id,
            crk,
            version: 1,
            status: "active",
            kdf: None,
            kdf_salt: None,
            kdf_params: None,
            key_pair: None,
        }
    }
}

/// Serialises enrolment, rotation, and cancellation for one vault owner. Call inside a transaction.
pub async fn lock_vault_owner(owner_type: &str, owner_id: Uuid) -> laravel::Result<()> {
    let key = format!("vault:{owner_type}:{owner_id}");
    db::query!("SELECT pg_advisory_xact_lock(hashtextextended({key}, 0))")
        .statement()
        .await?;
    Ok(())
}

pub async fn insert_vault_key(input: NewVault<'_>) -> laravel::Result<VaultKey> {
    let pair = input.key_pair.unwrap_or_else(vault::generate_recipient_key_pair);
    let aad = vault::private_key_aad(input.owner_type, &input.owner_id.to_string(), input.version);
    let verifier = vault::customer_key_verifier(input.crk, input.owner_type, &input.owner_id.to_string());
    let private_key_wrapped =
        vault::wrap_with_crk(input.crk, pair.private_key.as_bytes(), &aad).map_err(crypto_error)?;
    let kdf_params = input
        .kdf_params
        .map(|params| serde_json::to_value(params).expect("serialisable"));

    let (owner_type, owner_id, version, status) = (input.owner_type, input.owner_id, input.version, input.status);
    let (kdf, kdf_salt, public_key) = (input.kdf, input.kdf_salt, pair.public_key);

    let id = db::query!(
        "INSERT INTO vault_keys (owner_type, owner_id, version, status, verifier, public_key, private_key_wrapped, kdf, kdf_salt, kdf_params)
         VALUES ({owner_type}, {owner_id}, {version}, {status}, {verifier}, {public_key}, {private_key_wrapped}, {kdf}, {kdf_salt}, {kdf_params})
         RETURNING id"
    )
    .scalar::<Uuid>()
    .await?
    .expect("inserted vault key");

    VaultKey::find(id)
        .await?
        .ok_or_else(|| laravel::Error::msg("Vault key vanished after insert."))
}

pub async fn active_vault(owner_type: &str, owner_id: Uuid) -> laravel::Result<Option<VaultKey>> {
    VaultKey::query()
        .filter(VaultKey::owner_type.eq(owner_type) & VaultKey::owner_id.eq(owner_id) & VaultKey::status.eq("active"))
        .first()
        .await
}

/// The AAD a data key must carry, recomputed from its columns rather than read back.
pub fn expected_data_key_aad(row: &DataKey) -> laravel::Result<String> {
    let id = row.id.to_string();
    let purpose = row.purpose.clone().unwrap_or_default();

    if row.wrap_mode == "link" {
        let owner_type = row.owner_type.clone().unwrap_or_else(|| "link".into());
        let owner_id = row.owner_id.map(|id| id.to_string()).unwrap_or_else(|| "link".into());
        return Ok(field_aad(&owner_type, &owner_id, &id, &purpose, row.key_version));
    }

    match (&row.owner_type, row.owner_id, &row.purpose) {
        (Some(owner_type), Some(owner_id), Some(purpose)) => Ok(field_aad(
            owner_type,
            &owner_id.to_string(),
            &id,
            purpose,
            row.key_version,
        )),
        _ => Err(laravel::Error::msg("Key metadata is incomplete.")),
    }
}

pub fn bridge_aad(owner_type: &str, owner_id: Uuid, bridge_id: Uuid, from_version: i32) -> String {
    field_aad(
        owner_type,
        &owner_id.to_string(),
        &bridge_id.to_string(),
        ROTATION_BRIDGE_PURPOSE,
        from_version,
    )
}

/// The pending key wrapped under the active key. It exists only while a rotation is pending, so
/// holders of the active key can read records already rewrapped.
async fn open_rotation_bridge(
    owner_type: &str,
    owner_id: Uuid,
    from_version: i32,
    crk: &[u8],
) -> laravel::Result<Option<Vec<u8>>> {
    let bridge = DataKey::query()
        .filter(
            DataKey::owner_type.eq(owner_type)
                & DataKey::owner_id.eq(owner_id)
                & DataKey::purpose.eq(ROTATION_BRIDGE_PURPOSE)
                & DataKey::key_version.eq(from_version)
                & DataKey::shredded_at.is_null(),
        )
        .first()
        .await?;

    let Some(bridge) = bridge else { return Ok(None) };
    let Some(wrapped) = &bridge.wrapped_key else {
        return Ok(None);
    };

    Ok(vault::open_crk_wrap(crk, wrapped, &bridge_aad(owner_type, owner_id, bridge.id, from_version)).ok())
}

/// Resolves the customer key that opens `version`, following a pending-rotation bridge.
pub async fn key_for_version(
    owner_type: &str,
    owner_id: Uuid,
    version: i32,
    crk: &[u8],
) -> laravel::Result<(Vec<u8>, VaultKey)> {
    let owner = owner_id.to_string();
    let rows = VaultKey::query()
        .filter(VaultKey::owner_type.eq(owner_type) & VaultKey::owner_id.eq(owner_id))
        .get()
        .await?;

    let target = rows
        .iter()
        .find(|row| row.version == version)
        .filter(|row| row.status != "retired")
        .ok_or_else(locked)?;
    if vault::verifier_matches(crk, owner_type, &owner, &target.verifier) {
        return Ok((crk.to_vec(), target.clone()));
    }

    let holder = rows.iter().find(|row| {
        row.version < version
            && row.status == "active"
            && vault::verifier_matches(crk, owner_type, &owner, &row.verifier)
    });
    let Some(holder) = holder.filter(|_| target.status == "pending") else {
        return Err(locked());
    };

    let bridged = open_rotation_bridge(owner_type, owner_id, holder.version, crk).await?;
    match bridged {
        Some(bridged) if vault::verifier_matches(&bridged, owner_type, &owner, &target.verifier) => {
            Ok((bridged, target.clone()))
        }
        _ => Err(locked()),
    }
}

fn open_private_key(vault_key: &VaultKey, crk: &[u8]) -> laravel::Result<String> {
    let wrapped = vault_key.private_key_wrapped.as_deref().ok_or_else(locked)?;
    let aad = vault::private_key_aad(
        &vault_key.owner_type,
        &vault_key.owner_id.to_string(),
        vault_key.version,
    );
    let raw = vault::open_crk_wrap(crk, wrapped, &aad).map_err(crypto_error)?;

    String::from_utf8(raw).map_err(|_| locked())
}

/// Opens a crk or sealed wrap with a key already resolved for the row's version.
pub fn open_owner_wrap(row: &DataKey, vault_key: &VaultKey, crk: &[u8]) -> laravel::Result<Vec<u8>> {
    let wrapped = row
        .wrapped_key
        .as_deref()
        .ok_or_else(|| laravel::Error::msg("Data key has been shredded."))?;
    let aad = expected_data_key_aad(row)?;

    match row.wrap_mode.as_str() {
        "crk" => vault::open_crk_wrap(crk, wrapped, &aad).map_err(crypto_error),
        "sealed" => vault::open_seal(&open_private_key(vault_key, crk)?, &vault_key.public_key, wrapped, &aad)
            .map_err(crypto_error),
        _ => Err(laravel::Error::msg("Unknown key wrap.")),
    }
}

pub async fn unwrap_data_key_row(row: &DataKey, material: &KeyMaterial) -> laravel::Result<Vec<u8>> {
    let wrapped = match (&row.shredded_at, &row.wrapped_key) {
        (None, Some(wrapped)) => wrapped,
        _ => return Err(laravel::Error::msg("Data key has been shredded.")),
    };

    if material.allow_render
        && let Some(render) = &row.render_wrapped
    {
        return unwrap_legacy_dek(render);
    }
    if row.wrap_mode == "legacy" || row.key_source == "local" {
        return unwrap_legacy_dek(wrapped);
    }
    if row.wrap_mode == "link" {
        let secret = material.link_secret.as_deref().ok_or_else(locked)?;
        return vault::open_link_wrap(secret, wrapped, &expected_data_key_aad(row)?).map_err(crypto_error);
    }

    let (Some(owner_type), Some(owner_id)) = (&row.owner_type, row.owner_id) else {
        return Err(locked());
    };
    let held = match &material.crk {
        Some(crk) => crk.clone(),
        None => crate::crypto::unlock::read_unlocked_customer_key(owner_type, owner_id)
            .await?
            .ok_or_else(locked)?,
    };
    let (crk, vault_key) = key_for_version(owner_type, owner_id, row.key_version, &held).await?;

    open_owner_wrap(row, &vault_key, &crk)
}

// --- Data keys ----------------------------------------------------------------------------

/// The key version as a locking subquery: the insert takes a share lock on the owner's active
/// vault row, so it either commits before a rotation switch or sees the switch and fails with a
/// null version...
pub async fn insert_wrapped_data_key(dek_id: Uuid, dek: &[u8], wrap: &WrapSpec) -> laravel::Result<()> {
    match wrap {
        WrapSpec::Legacy => {
            let wrapped = wrap_legacy_dek(dek)?;
            db::query!(
                "INSERT INTO data_keys (id, wrapped_key, key_source, wrap_mode) VALUES ({dek_id}, {wrapped}, 'local', 'legacy')"
            )
            .insert()
            .await?;
        }
        WrapSpec::Crk {
            owner_type,
            owner_id,
            purpose,
            key_version,
            ..
        }
        | WrapSpec::Sealed {
            owner_type,
            owner_id,
            purpose,
            key_version,
            ..
        } => {
            let aad = field_aad(
                owner_type,
                &owner_id.to_string(),
                &dek_id.to_string(),
                purpose,
                *key_version,
            );
            let (wrapped, mode) = match wrap {
                WrapSpec::Crk { crk, .. } => (vault::wrap_with_crk(crk, dek, &aad), "crk"),
                WrapSpec::Sealed {
                    recipient_public_key, ..
                } => (vault::seal_to_public_key(recipient_public_key, dek, &aad), "sealed"),
                _ => unreachable!(),
            };
            let wrapped = wrapped.map_err(crypto_error)?;

            let inserted = db::query!(
                "INSERT INTO data_keys (id, wrapped_key, key_source, wrap_mode, owner_type, owner_id, purpose, key_version, aad)
                 VALUES ({dek_id}, {wrapped}, 'customer', {mode}, {owner_type}, {owner_id}, {purpose},
                   (SELECT version FROM vault_keys WHERE owner_type = {owner_type} AND owner_id = {owner_id}
                      AND version = {key_version} AND status = 'active' FOR SHARE),
                   {aad})"
            )
            .insert()
            .await;

            if let Err(error) = inserted {
                if is_not_null_violation(&error) {
                    return Err(laravel::Error::msg(
                        "The encryption key changed while saving. Try again.",
                    ));
                }
                return Err(error);
            }
        }
        WrapSpec::Link {
            link_secret,
            purpose,
            link_id,
        } => {
            let owner = link_id.map(|id| id.to_string()).unwrap_or_else(|| "link".into());
            let aad = field_aad("link", &owner, &dek_id.to_string(), purpose, 0);
            let wrapped = vault::wrap_with_link_secret(link_secret, dek, &aad).map_err(crypto_error)?;
            let owner_type = link_id.map(|_| "link");

            db::query!(
                "INSERT INTO data_keys (id, wrapped_key, key_source, wrap_mode, owner_type, owner_id, purpose, key_version, aad)
                 VALUES ({dek_id}, {wrapped}, 'customer', 'link', {owner_type}, {link_id}, {purpose}, 0, {aad})"
            )
            .insert()
            .await?;
        }
    }

    Ok(())
}

fn is_not_null_violation(error: &laravel::Error) -> bool {
    let message = error.to_string();
    message.contains("23502") || message.contains("violates not-null constraint")
}

/// The wrap is always explicit, so no caller silently falls back to `LOCAL_KEK`.
pub async fn create_data_key(wrap: &WrapSpec) -> laravel::Result<(Uuid, Dek)> {
    let dek = random_bytes::<32>();
    let dek_id = laravel::str::uuid();

    insert_wrapped_data_key(dek_id, &dek, wrap).await?;

    Ok((dek_id, dek))
}

pub async fn data_key(dek_id: Uuid, material: &KeyMaterial) -> laravel::Result<Vec<u8>> {
    let row = DataKey::find(dek_id)
        .await?
        .ok_or_else(|| laravel::Error::msg("Data key not found."))?;

    unwrap_data_key_row(&row, material).await
}

/// Destroys every wrap of a data key, including the `LOCAL_KEK` render delegation.
pub async fn shred_data_key(dek_id: Uuid) -> laravel::Result<()> {
    let now: Timestamp = laravel::now().into();
    db::query!(
        "UPDATE data_keys SET wrapped_key = NULL, render_wrapped = NULL, shredded_at = {now} WHERE id = {dek_id}"
    )
    .update()
    .await?;
    Ok(())
}

pub async fn encrypt_field(plaintext: &str, wrap: &WrapSpec) -> laravel::Result<(String, Uuid)> {
    let (dek_id, dek) = create_data_key(wrap).await?;

    Ok((aes_encrypt(&dek, plaintext.as_bytes())?, dek_id))
}

pub fn encrypt_field_with_key(plaintext: &str, dek: &[u8]) -> laravel::Result<String> {
    aes_encrypt(dek, plaintext.as_bytes())
}

pub async fn decrypt_field(value_encrypted: &str, dek_id: Uuid, material: &KeyMaterial) -> laravel::Result<String> {
    decrypt_field_with_key(value_encrypted, &data_key(dek_id, material).await?)
}

pub fn decrypt_field_with_key(value_encrypted: &str, dek: &[u8]) -> laravel::Result<String> {
    String::from_utf8(aes_decrypt(dek, value_encrypted)?).map_err(|_| laravel::Error::msg("Field is not UTF-8."))
}

// --- Tokens -------------------------------------------------------------------------------

pub fn sha256_hex(input: &str) -> String {
    hex::encode(Sha256::digest(input.as_bytes()))
}

pub fn generate_opaque_token() -> (String, String) {
    let token = vault::b64url(&random_bytes::<32>());
    let hash = sha256_hex(&token);
    (token, hash)
}

pub fn generate_otp() -> (String, String) {
    let n = u32::from_be_bytes(random_bytes::<4>()) % 1_000_000;
    let code = format!("{n:06}");
    let hash = sha256_hex(&code);
    (code, hash)
}

pub fn constant_time_eq_hex(a: &str, b: &str) -> bool {
    match (hex::decode(a), hex::decode(b)) {
        (Ok(a), Ok(b)) => a.len() == b.len() && bool::from(a.ct_eq(&b)),
        _ => false,
    }
}

pub fn token_matches(presented: &str, expected: &str) -> bool {
    bool::from(Sha256::digest(presented.as_bytes()).ct_eq(&Sha256::digest(expected.as_bytes())))
}
