//! Job description and NDA uploads, shared by the API and the role editor.

use laravel::db;
use laravel::http::UploadedFile;
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::access::guards::OrgContext;
use crate::access::rbac::Permission;
use crate::api::{self, ApiResult, IntoApi, ok};
use crate::audit::{self, Entry};
use crate::crypto::keys;
use crate::documents::deletion;
use crate::documents::envelope::{self, Protect, Wrap};
use crate::documents::scan;
use crate::documents::storage::Scope;
use crate::domain::fields::{DOCUMENT_ALLOWED_TYPES, UPLOAD_MAX_BYTES};
use crate::domain::review::can_manage_request;
use crate::http::RequestMeta;
use crate::models::{ActorType, JobRequest};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Jd,
    Nda,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Jd => "jd",
            Kind::Nda => "nda",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Kind::Jd => "JD",
            Kind::Nda => "NDA",
        }
    }
}

/// Uploads or replaces a role's JD or NDA. The new document, the pointer switch, and retiring the
/// replaced file (key shredded, object queued) commit together.
pub async fn store(
    ctx: &OrgContext,
    request_id: Uuid,
    kind: Kind,
    file_name: &str,
    bytes: Vec<u8>,
) -> laravel::Result<(Uuid, &'static str)> {
    let role = JobRequest::find(request_id)
        .await?
        .filter(|r| r.org_id == ctx.org_id && can_manage_request(ctx, &r.created_by))
        .ok_or_else(|| laravel::abort_with(404, "Request not found."))?;

    // Accepted NDAs are evidence for those applications; replacing one would shred what applicants agreed to...
    if kind == Kind::Nda {
        let accepted = db::query!(
            "SELECT 1 FROM consents c JOIN submissions s ON s.id = c.submission_id WHERE s.request_id = {request_id} AND c.type = 'nda' LIMIT 1"
        )
        .select_one()
        .await?;
        if accepted.is_some() {
            return Err(laravel::abort_with(
                409,
                "Applicants have already accepted this role's NDA, so it cannot be replaced.",
            ));
        }
    }

    let label = kind.label();
    if bytes.is_empty() {
        return Err(laravel::abort_with(400, format!("Missing '{}' file.", kind.name())));
    }
    if bytes.len() > UPLOAD_MAX_BYTES {
        return Err(laravel::abort_with(400, format!("{label} exceeds 15 MB.")));
    }
    let sniffed = scan::sniff(&bytes)
        .filter(|t| DOCUMENT_ALLOWED_TYPES.contains(t))
        .ok_or_else(|| laravel::abort_with(400, format!("The {label} must be a PDF or Word (.docx) document.")))?;

    let vault_key = keys::active_vault("organisation", ctx.org_id)
        .await?
        .ok_or_else(|| laravel::abort_with(403, "Encryption enrollment is required."))?;
    let protected = envelope::protect(Protect {
        bytes: &bytes,
        owner_type: "organisation",
        owner_id: ctx.org_id,
        purpose: kind.name(),
        document_id: None,
        key_version: vault_key.version,
        wrap: Wrap::Sealed(&vault_key.public_key),
        scope: Scope::Org,
    })
    .await?;

    let (document_id, storage_key, dek_id, version) = (
        protected.document_id,
        protected.storage_key.clone(),
        protected.dek_id,
        protected.envelope_version,
    );
    let (org_id, size, checksum, kind_name) = (
        ctx.org_id,
        bytes.len() as i32,
        hex::encode(Sha256::digest(&bytes)),
        kind.name(),
    );
    let committed = async {
        envelope::put(&storage_key, protected.ciphertext).await?;
        db::transaction(async |_| {
            db::query!("SELECT id FROM requests WHERE id = {request_id} FOR UPDATE").select().await?;
            db::query!(
                "INSERT INTO documents (id, org_id, kind, file_name, content_type, original_content_type, size_bytes, storage_key, checksum, dek_id, envelope_version, scan_status)
                 VALUES ({document_id}, {org_id}, {kind_name}, {file_name}, 'application/octet-stream', {sniffed}, {size}, {storage_key}, {checksum}, {dek_id}, {version}, 'clean')"
            )
            .insert()
            .await?;
            let previous = match kind {
                Kind::Jd => {
                    db::query!("UPDATE requests SET jd_document_id = {document_id} WHERE id = {request_id}").update().await?;
                    role.jd_document_id
                }
                Kind::Nda => {
                    db::query!("UPDATE requests SET nda_document_id = {document_id} WHERE id = {request_id}").update().await?;
                    role.nda_document_id
                }
            };
            if let Some(old) = previous
                && let Some(row) = db::query!("SELECT storage_key, dek_id FROM documents WHERE id = {old} AND org_id = {org_id}").select_one().await?
            {
                if let Some(old_dek) = row.try_get::<Option<Uuid>>("dek_id")? {
                    keys::shred_data_key(old_dek).await?;
                }
                deletion::enqueue(&row.try_get::<String>("storage_key")?, Some(&org_id.to_string()), None).await?;
                db::query!("DELETE FROM documents WHERE id = {old}").delete().await?;
            }
            Ok(())
        })
        .await
    }
    .await;

    if let Err(error) = committed {
        envelope::discard(&[(storage_key, dek_id)], Some(&ctx.org_id.to_string())).await?;
        return Err(error);
    }

    let action = if kind == Kind::Jd {
        "request.jd_uploaded"
    } else {
        "request.nda_uploaded"
    };
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            action,
            "request",
            Some(&request_id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await?;

    Ok((document_id, sniffed))
}

#[laravel::input]
#[validate(anyone)]
pub struct JdUpload {
    pub jd: Option<UploadedFile>,
}

#[laravel::input]
#[validate(anyone)]
pub struct NdaUpload {
    pub nda: Option<UploadedFile>,
}

async fn upload(id: String, request: Request, kind: Kind, file: Option<UploadedFile>) -> ApiResult {
    let caller = api::org_caller(&request, Some(Permission::RequestsCreate), "jd:write")
        .await
        .api()?;
    let id: Uuid = id
        .parse()
        .map_err(|_| api::error_response(laravel::abort_with(404, "Request not found.")))?;
    let file =
        file.ok_or_else(|| api::bad_request(&format!("Expected multipart/form-data with a '{}' file.", kind.name())))?;
    let bytes = file.bytes().await.map_err(laravel::Error::from).api()?;

    let (document_id, content_type) = store(&caller.ctx, id, kind, file.client_name(), bytes).await.api()?;
    ok(json!({ "documentId": document_id, "contentType": content_type }))
}

pub async fn upload_jd(Params(id): Params<String>, form: laravel::validation::ValidRequest<JdUpload>) -> ApiResult {
    let (input, request) = form.into_parts();
    upload(id, request, Kind::Jd, input.jd).await
}

pub async fn upload_nda(Params(id): Params<String>, form: laravel::validation::ValidRequest<NdaUpload>) -> ApiResult {
    let (input, request) = form.into_parts();
    upload(id, request, Kind::Nda, input.nda).await
}
