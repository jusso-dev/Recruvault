//! Authorised document streaming. There are no public URLs: every render checks tenant and role
//! (organisation side) or the verified link session (responder side), refuses unscanned files,
//! and audits every view and download.

use laravel::db;
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::json;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::documents::envelope::{self, AccessError, ReadOptions, StoredDocument};
use crate::documents::watermark;
use crate::domain::links;
use crate::domain::review::can_view_org_document;
use crate::http::RequestMeta;
use crate::models::{
    AccessToken, ActorType, Document, JobRequest, ScanStatus, TokenPurpose, User, ViewMode, WalletDocument,
};

#[laravel::query]
pub struct ViewQuery {
    pub download: Option<String>,
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

fn failure(error: AccessError) -> Response {
    match error {
        AccessError::Locked => error_status(StatusCode::CONFLICT, "Unlock the encryption key to view this document."),
        AccessError::Shredded | AccessError::Missing => {
            error_status(StatusCode::GONE, "This document has been deleted.")
        }
        AccessError::Integrity => error_status(StatusCode::INTERNAL_SERVER_ERROR, "The document could not be opened."),
    }
}

fn error_status(status: StatusCode, message: &str) -> Response {
    error(status, message)
}

fn safe_name(name: &str) -> String {
    name.chars().filter(|c| !matches!(c, '\r' | '\n' | '"')).collect()
}

/// Same-origin embedding for the responder and review pages; no active content in the file.
fn file_response(bytes: Vec<u8>, content_type: &str, disposition: String) -> Response {
    let mut response = bytes.into_response();
    let headers = response.headers_mut();
    for (name, value) in [
        ("content-type", content_type.to_owned()),
        ("content-disposition", disposition),
        ("cache-control", "private, no-store".to_owned()),
        ("x-content-type-options", "nosniff".to_owned()),
        (
            "content-security-policy",
            "default-src 'none'; object-src 'none'; frame-ancestors 'self'".to_owned(),
        ),
    ] {
        if let Ok(value) = value.parse() {
            headers.insert(name, value);
        }
    }
    response
}

struct Access {
    viewer: String,
    allow_download: bool,
    render_delegation: bool,
}

async fn org_access(user: Option<&User>, doc: &Document, download: bool) -> laravel::Result<Option<Access>> {
    let Ok(ctx) = guards::require_org(user, None).await else {
        return Ok(None);
    };
    if !can_view_org_document(&ctx, doc.id, doc.org_id).await? {
        return Ok(None);
    }

    let action = if download {
        "document.downloaded"
    } else {
        "document.rendered"
    };
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            action,
            "document",
            Some(&doc.id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await?;
    Ok(Some(Access {
        viewer: ctx.user_email.clone(),
        allow_download: ctx.can(Permission::ExportDocuments),
        render_delegation: false,
    }))
}

/// A verified responder sees the role's JD and NDA, and their own uploads before submitting.
async fn responder_access(cookie: Option<String>, doc: &Document, download: bool) -> laravel::Result<Option<Access>> {
    let Some(token_id) = links::read_session(cookie.as_deref()) else {
        return Ok(None);
    };
    let Some(token) = AccessToken::find(token_id)
        .await?
        .filter(|t| t.verified_at.is_some() && t.revoked_at.is_none() && t.purpose == TokenPurpose::RequestLink)
    else {
        return Ok(None);
    };
    let now: laravel::time::Timestamp = laravel::now().into();
    if token.expires_at <= now {
        return Ok(None);
    }

    if let Some(role) = JobRequest::find(token.request_id).await? {
        let (is_jd, is_nda) = (
            role.jd_document_id == Some(doc.id),
            role.nda_document_id == Some(doc.id),
        );
        if is_jd || is_nda {
            let mode = if is_nda { role.nda_view_mode } else { role.jd_view_mode };
            let action = if download { "jd.downloaded" } else { "jd.viewed" };
            let actor = token.id.to_string();
            audit::record(
                Entry::new(
                    ActorType::LinkResponder,
                    Some(&actor),
                    action,
                    "document",
                    Some(&doc.id.to_string()),
                )
                .org(role.org_id)
                .meta(&RequestMeta::current()),
            )
            .await?;
            return Ok(Some(Access {
                viewer: token.recipient_email,
                allow_download: mode == ViewMode::AllowDownload,
                render_delegation: true,
            }));
        }
    }

    let (document_id, token_id) = (doc.id, token.id);
    let own = db::query!(
        "SELECT 1 FROM submission_documents sd JOIN submissions s ON s.id = sd.submission_id
         WHERE sd.document_id = {document_id} AND s.access_token_id = {token_id}"
    )
    .select_one()
    .await?;
    Ok(own.map(|_| Access {
        viewer: token.recipient_email,
        allow_download: false,
        render_delegation: true,
    }))
}

pub async fn show(
    Params(id): Params<Uuid>,
    Query(query): Query<ViewQuery>,
    request: Request,
) -> laravel::Result<Response> {
    let download = query.download.as_deref() == Some("1");
    let Some(doc) = Document::find(id).await? else {
        return Ok(error(StatusCode::NOT_FOUND, "Not found"));
    };
    if doc.scan_status != ScanStatus::Clean {
        return Ok(error(
            StatusCode::CONFLICT,
            "Document is not available (pending scan or quarantined).",
        ));
    }

    let user: Option<User> = request.user().await?;
    let access = match org_access(user.as_ref(), &doc, download).await? {
        Some(access) => Some(access),
        None => responder_access(request.cookie(links::SESSION_COOKIE), &doc, download).await?,
    };
    let Some(access) = access else {
        return Ok(error(StatusCode::FORBIDDEN, "Not authorised"));
    };
    if download && !access.allow_download {
        return Ok(error(StatusCode::FORBIDDEN, "Download is not permitted"));
    }

    let owner = doc.org_id.unwrap_or_default();
    let read = envelope::read(
        StoredDocument {
            id: doc.id,
            storage_key: &doc.storage_key,
            envelope_version: doc.envelope_version,
            dek_id: doc.dek_id,
            content_type: &doc.content_type,
            original_content_type: doc.original_content_type.as_deref(),
            owner_type: "organisation",
            owner_id: owner,
            kind: serde_json::to_value(doc.kind)?.as_str().unwrap_or_default(),
        },
        ReadOptions {
            render_delegation: access.render_delegation,
            crk: None,
        },
    )
    .await;
    let (bytes, media_type) = match read {
        Ok(read) => read,
        Err(error) => return Ok(failure(error)),
    };

    // View-only renders burn in a per-viewer watermark so the served bytes aren't a clean copy...
    let name = safe_name(&doc.file_name);
    let is_pdf = media_type == "application/pdf";
    if !download && doc.watermark_required && is_pdf {
        let label = format!(
            "Recruvault · {} · {} · Confidential",
            access.viewer,
            crate::audit::iso_now()
        );
        // A file the watermarker can't parse is never served unmarked: view-only stays view-only.
        let Ok(stamped) = watermark::stamp(&bytes, &label) else {
            tracing::warn!(document_id = %doc.id, "view-only PDF could not be watermarked");
            return Ok(error(
                StatusCode::UNPROCESSABLE_ENTITY,
                "This PDF can't be shown in the browser. Ask for download access.",
            ));
        };
        return Ok(file_response(
            stamped,
            "application/pdf",
            format!("inline; filename=\"{name}\""),
        ));
    }

    let disposition = if download || !is_pdf { "attachment" } else { "inline" };
    Ok(file_response(
        bytes,
        &media_type,
        format!("{disposition}; filename=\"{name}\""),
    ))
}

/// Wallet documents are visible only to their owner.
pub async fn show_wallet(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
) -> laravel::Result<Response> {
    let Ok(ctx) = guards::require_candidate(Some(&user)).await else {
        return Ok(error(StatusCode::FORBIDDEN, "Not authorised"));
    };
    let Some(doc) = WalletDocument::find(id)
        .await?
        .filter(|d| d.candidate_account_id == ctx.candidate_account_id)
    else {
        return Ok(error(StatusCode::NOT_FOUND, "Not found"));
    };
    if !matches!(doc.kind.as_str(), "resume" | "cover_letter") {
        return Ok(error(StatusCode::GONE, "That document type is no longer supported."));
    }
    if doc.scan_status != ScanStatus::Clean {
        return Ok(error(StatusCode::CONFLICT, "Document is not available."));
    }

    let actor = ctx.candidate_account_id.to_string();
    audit::record(
        Entry::new(
            ActorType::Candidate,
            Some(&actor),
            "wallet_document.rendered",
            "wallet_document",
            Some(&doc.id.to_string()),
        )
        .meta(&RequestMeta::current()),
    )
    .await?;

    let read = envelope::read(
        StoredDocument {
            id: doc.id,
            storage_key: &doc.storage_key,
            envelope_version: doc.envelope_version,
            dek_id: doc.dek_id,
            content_type: &doc.content_type,
            original_content_type: doc.original_content_type.as_deref(),
            owner_type: "candidate",
            owner_id: doc.candidate_account_id,
            kind: &doc.kind,
        },
        ReadOptions::default(),
    )
    .await;
    let (bytes, media_type) = match read {
        Ok(read) => read,
        Err(error) => return Ok(failure(error)),
    };

    let disposition = if media_type == "application/pdf" {
        "inline"
    } else {
        "attachment"
    };
    Ok(file_response(
        bytes,
        &media_type,
        format!("{disposition}; filename=\"{}\"", safe_name(&doc.file_name)),
    ))
}
