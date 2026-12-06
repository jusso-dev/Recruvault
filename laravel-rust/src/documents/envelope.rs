//! Document envelopes. Bytes are scanned in memory, encrypted under a fresh per-document data
//! key, and only ciphertext reaches the object store. Version 1 bound the literal purpose
//! "bytes"; version 2 binds the document kind and the version. Version 1 objects stay readable.

use laravel::db;
use laravel::str::Uuid;

use crate::crypto::keys::{self, KeyMaterial, WrapSpec};
use crate::crypto::{unlock, vault};
use crate::documents::deletion;
use crate::documents::scan::{self, Verdict};
use crate::documents::storage::{self, Scope};

pub const ENVELOPE_VERSION: i32 = 2;

/// Organisation documents a secure-link responder must open get an extra `LOCAL_KEK` wrap.
/// Candidate evidence and wallet files never do.
const RENDER_DELEGATED: [&str; 2] = ["jd", "nda"];

pub fn aad(owner_type: &str, owner_id: Uuid, document_id: Uuid, purpose: &str, version: i32) -> String {
    let (owner, document) = (owner_id.to_string(), document_id.to_string());
    if version == 1 {
        vault::document_aad(owner_type, &owner, &document, "bytes", 1)
    } else {
        vault::document_aad(owner_type, &owner, &document, purpose, version)
    }
}

pub enum Wrap<'a> {
    Crk(&'a [u8]),
    Sealed(&'a str),
}

pub struct Protect<'a> {
    pub bytes: &'a [u8],
    pub owner_type: &'a str,
    pub owner_id: Uuid,
    pub purpose: &'a str,
    pub document_id: Option<Uuid>,
    pub key_version: i32,
    pub wrap: Wrap<'a>,
    pub scope: Scope,
}

pub struct Protected {
    pub document_id: Uuid,
    pub storage_key: String,
    pub ciphertext: Vec<u8>,
    pub dek_id: Uuid,
    pub envelope_version: i32,
}

/// Scans, then encrypts. A rejected or unscanned file is never stored; the error says why.
pub async fn protect(input: Protect<'_>) -> laravel::Result<Protected> {
    match scan::scan(input.bytes).await? {
        Verdict::Clean => {}
        Verdict::Infected => return Err(laravel::abort_with(422, "The file was rejected by the virus scanner.")),
        Verdict::Error => {
            return Err(laravel::abort_with(
                503,
                "Virus scanning is unavailable. The file was not stored.",
            ));
        }
    }

    let document_id = input.document_id.unwrap_or_else(laravel::str::uuid);
    let aad = aad(
        input.owner_type,
        input.owner_id,
        document_id,
        input.purpose,
        ENVELOPE_VERSION,
    );
    let spec = match input.wrap {
        Wrap::Crk(crk) => WrapSpec::Crk {
            crk: crk.to_vec(),
            owner_type: input.owner_type.into(),
            owner_id: input.owner_id,
            purpose: input.purpose.into(),
            key_version: input.key_version,
        },
        Wrap::Sealed(public_key) => WrapSpec::Sealed {
            recipient_public_key: public_key.into(),
            owner_type: input.owner_type.into(),
            owner_id: input.owner_id,
            purpose: input.purpose.into(),
            key_version: input.key_version,
        },
    };
    let (dek_id, dek) = keys::create_data_key(&spec).await?;

    if matches!(input.scope, Scope::Org) && RENDER_DELEGATED.contains(&input.purpose) {
        let render = keys::wrap_legacy_dek(&dek)?;
        db::query!("UPDATE data_keys SET render_wrapped = {render} WHERE id = {dek_id}")
            .update()
            .await?;
    }

    Ok(Protected {
        document_id,
        storage_key: storage::opaque_key(input.scope, input.owner_id),
        ciphertext: vault::encrypt_document_bytes(&dek, input.bytes, &aad).map_err(|e| laravel::Error::msg(e.0))?,
        dek_id,
        envelope_version: ENVELOPE_VERSION,
    })
}

pub async fn put(storage_key: &str, ciphertext: Vec<u8>) -> laravel::Result<()> {
    storage::put(storage_key, ciphertext, "application/octet-stream").await
}

/// Compensation for uploads whose database write didn't commit: shred their keys and queue the
/// objects for durable deletion in one transaction.
pub async fn discard(uploads: &[(String, Uuid)], owner_scope: Option<&str>) -> laravel::Result<()> {
    if uploads.is_empty() {
        return Ok(());
    }

    db::transaction(async |_| {
        for (storage_key, dek_id) in uploads {
            keys::shred_data_key(*dek_id).await?;
            deletion::enqueue(storage_key, owner_scope, None).await?;
        }
        Ok(())
    })
    .await
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum AccessError {
    #[error("Document unavailable: locked.")]
    Locked,
    #[error("Document unavailable: shredded.")]
    Shredded,
    #[error("Document unavailable: integrity.")]
    Integrity,
    #[error("Document unavailable: missing.")]
    Missing,
}

pub struct StoredDocument<'a> {
    pub id: Uuid,
    pub storage_key: &'a str,
    pub envelope_version: i32,
    pub dek_id: Option<Uuid>,
    pub content_type: &'a str,
    pub original_content_type: Option<&'a str>,
    pub owner_type: &'a str,
    pub owner_id: Uuid,
    pub kind: &'a str,
}

#[derive(Default)]
pub struct ReadOptions {
    pub render_delegation: bool,
    pub crk: Option<Vec<u8>>,
}

/// Decrypts a stored document. Call only after authorisation. Fails closed: a locked vault,
/// shredded key, missing object, or failed authentication is an error, never partial bytes.
pub async fn read(doc: StoredDocument<'_>, options: ReadOptions) -> Result<(Vec<u8>, String), AccessError> {
    let stored = match storage::get(doc.storage_key).await {
        Ok(bytes) => bytes,
        Err(error) if storage::is_missing(&error) => return Err(AccessError::Missing),
        Err(error) => {
            tracing::error!(document_id = %doc.id, %error, "document object could not be read");
            return Err(AccessError::Integrity);
        }
    };

    // A legacy plaintext object, readable until the migration moves it...
    let Some(dek_id) = doc.dek_id.filter(|_| doc.envelope_version > 0) else {
        return Ok((stored, doc.content_type.to_owned()));
    };

    let material = if options.render_delegation {
        KeyMaterial {
            allow_render: true,
            ..KeyMaterial::default()
        }
    } else {
        let crk = match options.crk {
            Some(crk) => crk,
            None => unlock::read_unlocked_customer_key(doc.owner_type, doc.owner_id)
                .await
                .ok()
                .flatten()
                .ok_or(AccessError::Locked)?,
        };
        KeyMaterial::crk(crk)
    };

    let dek = keys::data_key(dek_id, &material).await.map_err(|error| {
        let message = error.to_string();
        if message.contains("shredded") {
            AccessError::Shredded
        } else if message.contains("Vault is locked") {
            AccessError::Locked
        } else {
            tracing::error!(document_id = %doc.id, %error, "document key could not be opened");
            AccessError::Integrity
        }
    })?;

    let aad = aad(doc.owner_type, doc.owner_id, doc.id, doc.kind, doc.envelope_version);
    let bytes = vault::decrypt_document_bytes(&dek, &stored, &aad).map_err(|_| {
        tracing::error!(document_id = %doc.id, "document ciphertext failed authentication");
        AccessError::Integrity
    })?;
    let content_type = doc.original_content_type.unwrap_or(doc.content_type).to_owned();

    Ok((bytes, content_type))
}

impl AccessError {
    /// The HTTP error a handler returns for this failure.
    pub fn into_http(self) -> laravel::Error {
        match self {
            AccessError::Locked => laravel::abort_with(423, "Unlock the encryption key to open this document."),
            AccessError::Shredded | AccessError::Missing => laravel::abort_with(410, "This document has been deleted."),
            AccessError::Integrity => laravel::abort_with(500, "This document could not be verified."),
        }
    }
}
