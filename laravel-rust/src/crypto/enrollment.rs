//! Reads customer keys from forms: a generated or imported 256-bit key, or a passphrase that
//! derives one. The salt is chosen here, never by the client, so it is unique per vault.

use serde::Deserialize;

use crate::crypto::vault::{
    self, CRK_BYTES, KdfParams, SCRYPT_PARAMS, VaultCryptoError, assert_strong_customer_key, derive_passphrase_key,
    generate_kdf_salt, parse_customer_key,
};
use crate::models::VaultKey;

/// Form fields shared by enrolment, unlock, and rotation forms.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyForm {
    #[serde(default)]
    pub key_backup_ack: Option<String>,
    #[serde(default)]
    pub key_mode: Option<String>,
    #[serde(default)]
    pub passphrase: Option<String>,
    #[serde(default)]
    pub passphrase_confirm: Option<String>,
    #[serde(default)]
    pub encryption_key: Option<String>,
    #[serde(default)]
    pub encryption_key_confirm: Option<String>,
    #[serde(default)]
    pub current_passphrase: Option<String>,
    #[serde(default)]
    pub current_encryption_key: Option<String>,
}

#[derive(Clone)]
pub struct EnrolledKey {
    pub crk: [u8; CRK_BYTES],
    pub kdf: Option<&'static str>,
    pub kdf_salt: Option<String>,
    pub kdf_params: Option<KdfParams>,
}

fn text(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or_default()
}

pub fn read_enrollment_key(form: &KeyForm) -> Result<EnrolledKey, String> {
    if form.key_backup_ack.as_deref() != Some("yes") {
        return Err("Confirm that you have saved the encryption key. It cannot be reset with your password.".into());
    }

    if form.key_mode.as_deref() == Some("passphrase") {
        if text(&form.passphrase) != text(&form.passphrase_confirm) {
            return Err("The passphrases do not match.".into());
        }
        let salt = generate_kdf_salt();
        let salt_bytes = vault::from_b64url(&salt).map_err(|e| e.0.to_string())?;
        let crk = derive_passphrase_key(text(&form.passphrase), &salt_bytes, Some(SCRYPT_PARAMS))
            .map_err(|e| e.0.to_string())?;

        return Ok(EnrolledKey {
            crk,
            kdf: Some("scrypt"),
            kdf_salt: Some(salt),
            kdf_params: Some(SCRYPT_PARAMS),
        });
    }

    let key = text(&form.encryption_key);
    if key.is_empty() || key != text(&form.encryption_key_confirm) {
        return Err("Enter the encryption key twice, exactly.".into());
    }
    let crk = parse_customer_key(key).map_err(|VaultCryptoError(message)| message.to_string())?;
    assert_strong_customer_key(&crk).map_err(|VaultCryptoError(message)| message.to_string())?;

    Ok(EnrolledKey {
        crk,
        kdf: None,
        kdf_salt: None,
        kdf_params: None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum KeyFields {
    Unlock,
    Current,
}

/// Reads the key that opens an existing vault. `Current` reads only the `current*` fields, so a
/// rotation form can't mistake the new key for the old one.
pub fn read_unlock_key(form: &KeyForm, vault_key: &VaultKey, fields: KeyFields) -> Result<[u8; CRK_BYTES], String> {
    let pick = |current: &Option<String>, unlock: &Option<String>| -> String {
        match (current, fields) {
            (Some(value), _) => value.clone(),
            (None, KeyFields::Unlock) => unlock.clone().unwrap_or_default(),
            (None, KeyFields::Current) => String::new(),
        }
    };
    let mismatch = || "That encryption key does not match.".to_string();

    if vault_key.kdf.as_deref() == Some("scrypt") {
        let salt = vault_key
            .kdf_salt
            .as_deref()
            .ok_or("This vault is missing its passphrase salt.")?;
        let salt = vault::from_b64url(salt).map_err(|_| mismatch())?;
        let params = vault_key
            .kdf_params
            .clone()
            .and_then(|p| serde_json::from_value::<KdfParams>(p).ok());
        let passphrase = pick(&form.current_passphrase, &form.passphrase);

        return derive_passphrase_key(&passphrase, &salt, params).map_err(|_| mismatch());
    }

    parse_customer_key(&pick(&form.current_encryption_key, &form.encryption_key)).map_err(|_| mismatch())
}
