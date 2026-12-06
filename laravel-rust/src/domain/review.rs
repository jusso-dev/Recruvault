//! Who in an organisation may see which applications and documents. Recruiters see their own
//! roles' applications; reviewers only what's shared with them; owners, admins, and compliance
//! see everything in the organisation. Cross-tenant misses are 404s so nothing leaks.

use laravel::db;
use laravel::str::Uuid;
use serde::Serialize;

use crate::access::guards::OrgContext;
use crate::access::rbac::Permission;
use crate::crypto::keys::{self, KeyMaterial};
use crate::models::{JobRequest, RequestField, Submission, SubmissionStatus};

/// Recruiters manage only the roles they created; org-wide roles manage every role.
pub fn can_manage_request(ctx: &OrgContext, created_by: &str) -> bool {
    ctx.can(Permission::SubmissionsViewAll) || created_by == ctx.user_id
}

async fn is_shared_with(submission_id: Uuid, user_id: &str) -> laravel::Result<bool> {
    Ok(
        db::query!("SELECT 1 FROM submission_shares WHERE submission_id = {submission_id} AND user_id = {user_id}")
            .select_one()
            .await?
            .is_some(),
    )
}

/// Tenant and ownership/share gate for one submission, shared by review, status changes and
/// sharing so they authorise the same way.
pub async fn assert_submission_access(
    ctx: &OrgContext,
    submission_id: Uuid,
) -> laravel::Result<(Submission, JobRequest)> {
    let not_found = || laravel::abort_with(404, "Submission not found.");
    let submission = Submission::find(submission_id).await?.ok_or_else(not_found)?;
    let request = JobRequest::find(submission.request_id)
        .await?
        .filter(|r| r.org_id == ctx.org_id)
        .ok_or_else(not_found)?;

    // A draft holds link-wrapped values only the responder can open; it isn't an application yet...
    if submission.status == SubmissionStatus::Started {
        return Err(laravel::abort_with(404, "This application is still in progress."));
    }

    let allowed = if ctx.can(Permission::SubmissionsViewAll) {
        true
    } else if ctx.can(Permission::SubmissionsViewOwn) && request.created_by == ctx.user_id {
        true
    } else {
        is_shared_with(submission_id, &ctx.user_id).await?
    };

    if !allowed {
        return Err(not_found());
    }
    Ok((submission, request))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecryptedValue {
    pub field_id: Uuid,
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: crate::models::FieldType,
    pub sensitive: bool,
    pub value: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentRef {
    pub field_id: Uuid,
    pub label: String,
    pub document_id: Uuid,
    pub file_name: String,
    pub scan_status: String,
}

pub struct Review {
    pub submission: Submission,
    pub request: JobRequest,
    pub values: Vec<DecryptedValue>,
    pub documents: Vec<DocumentRef>,
}

/// Loads an application for review, decrypting its answers with the caller's unlocked key.
pub async fn load_for_review(ctx: &OrgContext, submission_id: Uuid, crk: Vec<u8>) -> laravel::Result<Review> {
    let (submission, request) = assert_submission_access(ctx, submission_id).await?;
    let fields = RequestField::query()
        .filter(RequestField::request_id.eq(request.id))
        .order_by(RequestField::sort_order.asc())
        .get()
        .await?;
    let stored = db::query!(
        "SELECT field_id, value_encrypted, dek_id FROM submission_values WHERE submission_id = {submission_id}"
    )
    .select()
    .await?;

    let material = KeyMaterial::crk(crk);
    let mut cache: std::collections::HashMap<Uuid, Vec<u8>> = Default::default();
    let mut values = Vec::new();

    for field in fields
        .iter()
        .filter(|f| !matches!(f.kind, crate::models::FieldType::FileUpload))
    {
        let row = stored
            .iter()
            .find(|row| row.try_get::<Uuid>("field_id").ok() == Some(field.id));
        let value = match row {
            Some(row) => {
                let dek_id: Uuid = row.try_get("dek_id")?;
                if !cache.contains_key(&dek_id) {
                    cache.insert(dek_id, keys::data_key(dek_id, &material).await?);
                }
                Some(keys::decrypt_field_with_key(
                    &row.try_get::<String>("value_encrypted")?,
                    &cache[&dek_id],
                )?)
            }
            None => None,
        };
        values.push(DecryptedValue {
            field_id: field.id,
            key: field.name.clone(),
            label: field.label.clone(),
            kind: field.kind,
            sensitive: field.sensitive,
            value,
        });
    }

    let documents = db::query!(
        "SELECT sd.field_id, sd.document_id, d.file_name, d.scan_status FROM submission_documents sd
         JOIN documents d ON d.id = sd.document_id WHERE sd.submission_id = {submission_id}"
    )
    .select()
    .await?
    .iter()
    .map(|row| {
        let field_id: Uuid = row.try_get("field_id")?;
        Ok(DocumentRef {
            field_id,
            label: fields
                .iter()
                .find(|f| f.id == field_id)
                .map(|f| f.label.clone())
                .unwrap_or_else(|| "Upload".into()),
            document_id: row.try_get("document_id")?,
            file_name: row.try_get("file_name")?,
            scan_status: row.try_get("scan_status")?,
        })
    })
    .collect::<laravel::Result<_>>()?;

    Ok(Review {
        submission,
        request,
        values,
        documents,
    })
}

/// Organisation document gate, mirroring [`assert_submission_access`].
pub async fn can_view_org_document(
    ctx: &OrgContext,
    document_id: Uuid,
    document_org: Option<Uuid>,
) -> laravel::Result<bool> {
    if document_org != Some(ctx.org_id) {
        return Ok(false);
    }
    if ctx.can(Permission::SubmissionsViewAll) && ctx.can(Permission::DocumentsView) {
        return Ok(true);
    }

    let org_id = ctx.org_id;
    let on_submissions = db::query!(
        "SELECT sd.submission_id, r.created_by FROM submission_documents sd
         JOIN submissions s ON s.id = sd.submission_id JOIN requests r ON r.id = s.request_id
         WHERE sd.document_id = {document_id} AND r.org_id = {org_id}"
    )
    .select()
    .await?;
    for row in &on_submissions {
        let created_by: String = row.try_get("created_by")?;
        if ctx.can(Permission::SubmissionsViewOwn) && created_by == ctx.user_id {
            return Ok(true);
        }
        if is_shared_with(row.try_get("submission_id")?, &ctx.user_id).await? {
            return Ok(true);
        }
    }

    if !ctx.can(Permission::DocumentsView) {
        return Ok(false);
    }
    let user_id = &ctx.user_id;
    Ok(db::query!(
        "SELECT 1 FROM requests WHERE org_id = {org_id} AND created_by = {user_id}
           AND (jd_document_id = {document_id} OR nda_document_id = {document_id}) LIMIT 1"
    )
    .select_one()
    .await?
    .is_some())
}
