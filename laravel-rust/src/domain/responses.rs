//! Submitting and drafting responses to a secure link.

use std::collections::{HashMap, HashSet};

use laravel::db;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use sha2::{Digest, Sha256};

use crate::audit::{self, Entry};
use crate::crypto::keys::{self, KeyMaterial, WrapSpec};
use crate::documents::envelope::{self, Protect, Wrap};
use crate::documents::scan;
use crate::documents::storage::Scope;
use crate::domain::fields::{UPLOAD_MAX_BYTES, allowed_types_for_field};
use crate::domain::representation::{self, Candidate};
use crate::domain::signals;
use crate::http::RequestMeta;
use crate::jobs::{ComputeSubmissionSignals, NotifySubmissionReceived};
use crate::mail::{self, OrgSender};
use crate::models::{AccessToken, ActorType, FieldType, JobRequest, Organisation, RequestField, RequestStatus};

fn now() -> Timestamp {
    laravel::now().into()
}

fn reject(message: impl Into<String>) -> laravel::Error {
    laravel::abort_with(422, message)
}

pub struct Upload {
    pub file_name: String,
    pub bytes: Vec<u8>,
}

pub struct Response {
    pub answers: HashMap<Uuid, String>,
    pub files: HashMap<Uuid, Upload>,
    pub consent: bool,
    pub nda: bool,
    pub nda_document_id: Option<Uuid>,
    pub wallet_items_used: Vec<Uuid>,
    pub representation: Option<representation::Grant>,
}

pub async fn fields_for(request_id: Uuid) -> laravel::Result<Vec<RequestField>> {
    RequestField::query()
        .filter(RequestField::request_id.eq(request_id))
        .order_by(RequestField::sort_order.asc())
        .get()
        .await
}

struct PreparedUpload {
    field_id: Uuid,
    bytes: Vec<u8>,
    content_type: &'static str,
    file_name: String,
    size: i32,
    checksum: String,
}

/// Answers by field, and uploads ready to encrypt.
type Prepared = (Vec<(Uuid, String)>, Vec<PreparedUpload>);

/// Validates everything before any write: required answers, dates, and uploads by real type.
fn prepare(fields: &[RequestField], response: &mut Response) -> laravel::Result<Prepared> {
    let (mut values, mut uploads) = (Vec::new(), Vec::new());

    for field in fields {
        if matches!(field.kind, FieldType::FileUpload) {
            let Some(upload) = response.files.remove(&field.id).filter(|u| !u.bytes.is_empty()) else {
                if field.required {
                    return Err(reject(format!("\"{}\" requires an upload.", field.label)));
                }
                continue;
            };
            if upload.bytes.len() > UPLOAD_MAX_BYTES {
                return Err(reject(format!("\"{}\" exceeds the 15 MB limit.", field.label)));
            }
            let sniffed = scan::sniff(&upload.bytes).filter(|t| allowed_types_for_field(&field.name).contains(t));
            let Some(content_type) = sniffed else {
                let hint = if matches!(field.name.as_str(), "resume" | "cover_letter") {
                    "a PDF or Word document"
                } else {
                    "a PDF or an image"
                };
                return Err(reject(format!("\"{}\" must be {hint}.", field.label)));
            };
            uploads.push(PreparedUpload {
                field_id: field.id,
                size: upload.bytes.len() as i32,
                checksum: hex::encode(Sha256::digest(&upload.bytes)),
                bytes: upload.bytes,
                content_type,
                file_name: upload.file_name,
            });
        } else {
            let raw = response
                .answers
                .get(&field.id)
                .map(|v| v.trim().to_owned())
                .unwrap_or_default();
            if raw.is_empty() {
                if field.required {
                    return Err(reject(format!("\"{}\" is required.", field.label)));
                }
                continue;
            }
            if matches!(field.kind, FieldType::Date) && laravel::time::civil::Date::strptime("%Y-%m-%d", &raw).is_err()
            {
                return Err(reject(format!("\"{}\" must be a valid date.", field.label)));
            }
            values.push((field.id, raw));
        }
    }

    Ok((values, uploads))
}

/// Shreds every key wrapping a link's saved draft values.
async fn shred_draft_keys(access_token_id: Uuid) -> laravel::Result<()> {
    let keys: Vec<Uuid> = db::query!(
        "SELECT DISTINCT v.dek_id FROM submission_values v JOIN submissions s ON s.id = v.submission_id
         WHERE s.access_token_id = {access_token_id} AND s.status = 'started'"
    )
    .select()
    .await?
    .iter()
    .map(|row| row.try_get("dek_id"))
    .collect::<laravel::Result<_>>()?;

    for dek_id in keys {
        keys::shred_data_key(dek_id).await?;
    }
    Ok(())
}

/// Submits a response: one data key per submission sealed to the organisation, scanned and
/// encrypted uploads, consent and wallet-share records, all landing in one transaction. Uploads
/// made before a failed commit are shredded and queued for deletion.
pub async fn submit(
    token: &AccessToken,
    candidate_account_id: Option<Uuid>,
    mut response: Response,
) -> laravel::Result<Uuid> {
    let request = JobRequest::find(token.request_id)
        .await?
        .filter(|r| !matches!(r.status, RequestStatus::Closed | RequestStatus::Archived))
        .ok_or_else(|| reject("This role is closed."))?;

    if request.consent_required && !response.consent {
        return Err(reject("You must accept the collection notice to continue."));
    }
    if let Some(nda_id) = request.nda_document_id {
        if !response.nda {
            return Err(reject("You must accept the NDA to continue."));
        }
        // Acceptance covers the NDA the responder was shown, not one swapped in meanwhile...
        if response.nda_document_id != Some(nda_id) {
            return Err(reject(
                "The NDA for this role has changed. Reload the page, review it, and accept again.",
            ));
        }
    }

    let candidate = Candidate {
        account_id: candidate_account_id,
        email: Some(&token.recipient_email),
    };
    let representation = match (representation::is_required(&request), response.representation.take()) {
        (false, _) => None,
        (true, None) => {
            return Err(reject(
                "You must give this organisation the right to represent you for this role to continue.",
            ));
        }
        (true, Some(grant)) => {
            let duplicates = representation::prepare(&request, &candidate, &grant).await?;
            Some((grant, duplicates))
        }
    };
    let org = Organisation::find(request.org_id)
        .await?
        .ok_or_else(|| laravel::Error::msg("Organisation missing."))?;

    let fields = fields_for(request.id).await?;
    let (values, uploads) = prepare(&fields, &mut response)?;

    let shared_items: Vec<Uuid> = match candidate_account_id {
        Some(owner) if !response.wallet_items_used.is_empty() => {
            let used = response.wallet_items_used.clone();
            db::query!("SELECT id FROM wallet_items WHERE candidate_account_id = {owner} AND id IN ({...used})")
                .select()
                .await?
                .iter()
                .map(|row| row.try_get("id"))
                .collect::<laravel::Result<_>>()?
        }
        _ => Vec::new(),
    };

    let vault_key = keys::active_vault("organisation", request.org_id)
        .await?
        .ok_or_else(|| reject("This organisation has not finished encryption setup."))?;
    let meta = RequestMeta::current();

    // Keyed fingerprints for integrity signals, taken while the plaintext is in hand...
    let resume_field = fields.iter().find(|f| f.name == "resume").map(|f| f.id);
    let prints = signals::fingerprints(
        request.org_id,
        signals::Identity {
            candidate_account_id,
            link_email: &token.recipient_email,
            link_phone: token.recipient_phone.as_deref(),
            resume: uploads
                .iter()
                .find(|u| Some(u.field_id) == resume_field)
                .map(|u| u.bytes.as_slice()),
        },
    )
    .await?;

    let mut stored: Vec<(String, Uuid)> = Vec::new();
    let mut documents = Vec::new();
    let committed = async {
        for upload in &uploads {
            let protected = envelope::protect(Protect {
                bytes: &upload.bytes,
                owner_type: "organisation",
                owner_id: request.org_id,
                purpose: "evidence",
                document_id: None,
                key_version: vault_key.version,
                wrap: Wrap::Sealed(&vault_key.public_key),
                scope: Scope::Org,
            })
            .await?;
            stored.push((protected.storage_key.clone(), protected.dek_id));
            envelope::put(&protected.storage_key, protected.ciphertext).await?;
            documents.push((upload, protected.document_id, protected.storage_key, protected.dek_id, protected.envelope_version));
        }

        let mut representation = representation;
        db::transaction(async |_| {
            let (token_id, at) = (token.id, now());
            // Consume first, with a race guard, so a double submit can't create two...
            let consumed = db::query!("UPDATE access_tokens SET consumed_at = {at} WHERE id = {token_id} AND consumed_at IS NULL")
                .update()
                .await?;
            if consumed == 0 {
                return Ok(None);
            }

            // The submitted form is authoritative: the saved draft goes...
            shred_draft_keys(token_id).await?;
            db::query!("DELETE FROM submissions WHERE access_token_id = {token_id} AND status = 'started'").delete().await?;

            let (request_id, email) = (request.id, &token.recipient_email);
            let submission_id: Uuid = db::query!(
                "INSERT INTO submissions (request_id, candidate_account_id, access_token_id, responder_email, status, submitted_at)
                 VALUES ({request_id}, {candidate_account_id}, {token_id}, {email}, 'received', {at}) RETURNING id"
            )
            .scalar()
            .await?
            .expect("inserted submission");

            // One key per submission, sealed to the organisation; shredding it erases every answer...
            let (dek_id, dek) = keys::create_data_key(&WrapSpec::Sealed {
                recipient_public_key: vault_key.public_key.clone(),
                owner_type: "organisation".into(),
                owner_id: request.org_id,
                purpose: "submission".into(),
                key_version: vault_key.version,
            })
            .await?;
            for (field_id, raw) in &values {
                let encrypted = keys::encrypt_field_with_key(raw, &dek)?;
                db::query!(
                    "INSERT INTO submission_values (submission_id, field_id, value_encrypted, dek_id)
                     VALUES ({submission_id}, {field_id}, {encrypted}, {dek_id})"
                )
                .insert()
                .await?;
            }

            let org_id = request.org_id;
            for (upload, document_id, storage_key, doc_dek, version) in &documents {
                let (field_id, name, content_type, size, checksum) = (upload.field_id, &upload.file_name, upload.content_type, upload.size, &upload.checksum);
                db::query!(
                    "INSERT INTO documents (id, org_id, kind, file_name, content_type, original_content_type, size_bytes, storage_key, checksum, dek_id, envelope_version, scan_status)
                     VALUES ({document_id}, {org_id}, 'evidence', {name}, 'application/octet-stream', {content_type}, {size}, {storage_key}, {checksum}, {doc_dek}, {version}, 'clean')"
                )
                .insert()
                .await?;
                db::query!("INSERT INTO submission_documents (submission_id, field_id, document_id) VALUES ({submission_id}, {field_id}, {document_id})")
                    .insert()
                    .await?;
            }

            let (version, ip) = (&request.consent_notice_version, &meta.ip);
            if request.consent_required {
                db::query!("INSERT INTO consents (submission_id, type, notice_version, ip) VALUES ({submission_id}, 'collection', {version}, {ip})")
                    .insert()
                    .await?;
            }
            if request.nda_document_id.is_some() {
                db::query!("INSERT INTO consents (submission_id, type, notice_version, ip) VALUES ({submission_id}, 'nda', {version}, {ip})")
                    .insert()
                    .await?;
            }
            if let Some(owner) = candidate_account_id {
                for item in &shared_items {
                    db::query!(
                        "INSERT INTO wallet_shares (candidate_account_id, submission_id, wallet_item_id, org_id)
                         VALUES ({owner}, {submission_id}, {item}, {org_id})"
                    )
                    .insert()
                    .await?;
                }
            }

            let granted = match representation.take() {
                Some((grant, duplicates)) => {
                    Some(representation::insert(&request, &org.name, submission_id, &candidate, &grant, duplicates).await?)
                }
                None => None,
            };

            if let Some(owner) = candidate_account_id {
                crate::domain::clearance::snapshot_for_submission(owner, submission_id).await?;
            }
            db::query!("UPDATE deliveries SET status = 'submitted', updated_at = {at} WHERE access_token_id = {token_id}").update().await?;
            NotifySubmissionReceived { submission_id }.dispatch().await?;
            signals::store_fingerprints(submission_id, org_id, &prints).await?;
            ComputeSubmissionSignals { submission_id }.dispatch().await?;

            Ok(Some((submission_id, granted)))
        })
        .await
    }
    .await;

    let (submission_id, granted) = match committed {
        Ok(Some(committed)) => committed,
        Ok(None) => {
            envelope::discard(&stored, Some(&request.org_id.to_string())).await?;
            return Err(reject("This request has already been completed."));
        }
        Err(error) => {
            if let Err(cleanup) = envelope::discard(&stored, Some(&request.org_id.to_string())).await {
                tracing::error!(error = %cleanup, "upload compensation failed; the reconciler will collect");
            }
            return Err(error);
        }
    };

    let (actor, actor_id) = match candidate_account_id {
        Some(id) => (ActorType::Candidate, id.to_string()),
        None => (ActorType::LinkResponder, token.id.to_string()),
    };
    audit::record(
        Entry::new(
            actor,
            Some(&actor_id),
            "submission.created",
            "submission",
            Some(&submission_id.to_string()),
        )
        .org(request.org_id)
        .meta(&meta),
    )
    .await?;
    if let Some(granted) = granted {
        representation::after_grant(granted, &request, (actor, &actor_id), &meta).await?;
    }

    mail::send(mail::submission_received(
        &token.recipient_email,
        &OrgSender::of(&org),
        &request.title,
        org.retention_days,
    ))
    .await?;

    Ok(submission_id)
}

/// Saves structured answers (never files) under a "started" submission, wrapped with this
/// browser's draft secret. Doesn't consume the link or need consent; one draft per link.
pub async fn save_draft(
    token: &AccessToken,
    candidate_account_id: Option<Uuid>,
    draft_secret: &str,
    answers: &HashMap<Uuid, String>,
) -> laravel::Result<()> {
    let request = JobRequest::find(token.request_id)
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    if keys::active_vault("organisation", request.org_id).await?.is_none() {
        return Err(reject("This request is not accepting responses yet."));
    }

    let values: Vec<(Uuid, String)> = fields_for(request.id)
        .await?
        .iter()
        .filter(|f| !matches!(f.kind, FieldType::FileUpload))
        .filter_map(|f| {
            let raw = answers.get(&f.id)?.trim().to_owned();
            let valid_date =
                !matches!(f.kind, FieldType::Date) || laravel::time::civil::Date::strptime("%Y-%m-%d", &raw).is_ok();
            (!raw.is_empty() && valid_date).then_some((f.id, raw))
        })
        .collect();

    db::transaction(async |_| {
        let (token_id, request_id, email, at) = (token.id, request.id, &token.recipient_email, now());
        let existing: Option<Uuid> = db::query!("SELECT id FROM submissions WHERE access_token_id = {token_id} AND status = 'started'")
            .scalar()
            .await?;

        let submission_id = match existing {
            Some(id) => {
                // Replacing the draft shreds the old key, so the old answers are gone...
                shred_draft_keys(token_id).await?;
                db::query!("DELETE FROM submission_values WHERE submission_id = {id}").delete().await?;
                db::query!("UPDATE submissions SET updated_at = {at}, candidate_account_id = {candidate_account_id} WHERE id = {id}")
                    .update()
                    .await?;
                id
            }
            None => db::query!(
                "INSERT INTO submissions (request_id, candidate_account_id, access_token_id, responder_email, status)
                 VALUES ({request_id}, {candidate_account_id}, {token_id}, {email}, 'started') RETURNING id"
            )
            .scalar::<Uuid>()
            .await?
            .expect("inserted draft"),
        };

        // A key only when there's something to protect, so an empty draft leaves no key behind...
        if !values.is_empty() {
            let (dek_id, dek) = keys::create_data_key(&WrapSpec::Link {
                link_secret: draft_secret.to_owned(),
                purpose: "draft".into(),
                link_id: Some(token_id),
            })
            .await?;
            for (field_id, raw) in &values {
                let encrypted = keys::encrypt_field_with_key(raw, &dek)?;
                db::query!(
                    "INSERT INTO submission_values (submission_id, field_id, value_encrypted, dek_id)
                     VALUES ({submission_id}, {field_id}, {encrypted}, {dek_id})"
                )
                .insert()
                .await?;
            }
        }
        Ok(())
    })
    .await
}

pub struct Draft {
    pub values: HashMap<Uuid, String>,
    pub restore_failed: bool,
}

/// The saved draft's answers. Without this browser's secret the draft stays for the browser that
/// holds it; a secret that can't open a key means that draft is unrecoverable, so exactly those
/// keys are shredded. A key shredded mid-read (a concurrent save) never discards anything.
pub async fn load_draft(access_token_id: Uuid, draft_secret: Option<&str>) -> laravel::Result<Draft> {
    let empty = |restore_failed| {
        Ok(Draft {
            values: HashMap::new(),
            restore_failed,
        })
    };
    let Some(draft_id) =
        db::query!("SELECT id FROM submissions WHERE access_token_id = {access_token_id} AND status = 'started'")
            .scalar::<Uuid>()
            .await?
    else {
        return empty(false);
    };

    let rows =
        db::query!("SELECT field_id, value_encrypted, dek_id FROM submission_values WHERE submission_id = {draft_id}")
            .select()
            .await?;
    if rows.is_empty() {
        return empty(false);
    }

    let material = KeyMaterial {
        link_secret: draft_secret.map(str::to_owned),
        ..KeyMaterial::default()
    };
    let (mut values, mut failed) = (HashMap::new(), HashSet::new());
    let dek_ids: HashSet<Uuid> = rows.iter().filter_map(|row| row.try_get("dek_id").ok()).collect();

    for dek_id in dek_ids {
        let key = match keys::data_key(dek_id, &material).await {
            Ok(key) => key,
            Err(error) if error.to_string().contains("shredded") => return empty(false),
            Err(error) if is_unopenable(&error) => {
                failed.insert(dek_id);
                continue;
            }
            Err(error) => return Err(error),
        };
        for row in rows
            .iter()
            .filter(|row| row.try_get::<Uuid>("dek_id").ok() == Some(dek_id))
        {
            values.insert(
                row.try_get("field_id")?,
                keys::decrypt_field_with_key(&row.try_get::<String>("value_encrypted")?, &key)?,
            );
        }
    }

    if failed.is_empty() {
        return Ok(Draft {
            values,
            restore_failed: false,
        });
    }
    if draft_secret.is_none() {
        return empty(true);
    }

    tracing::warn!(%access_token_id, "saved draft could not be opened with this browser's draft secret; discarding it");
    let failed: Vec<Uuid> = failed.into_iter().collect();
    db::transaction(async |_| {
        for dek_id in &failed {
            keys::shred_data_key(*dek_id).await?;
        }
        db::query!("DELETE FROM submission_values WHERE submission_id = {draft_id} AND dek_id IN ({...failed})")
            .delete()
            .await?;
        Ok(())
    })
    .await?;

    empty(true)
}

fn is_unopenable(error: &laravel::Error) -> bool {
    let message = error.to_string();
    message.contains("Vault is locked")
        || message.contains("unable to authenticate data")
        || message.contains("Malformed ciphertext")
}
