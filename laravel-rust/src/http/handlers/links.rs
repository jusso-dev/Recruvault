use std::collections::HashMap;

use laravel::auth::Auth;
use laravel::http::UploadedFile;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::rate_limit::{self, Limit};
use laravel::str::Uuid;
use serde_json::json;

use crate::access::guards;
use crate::audit::{self, Entry};
use crate::crypto::keys;
use crate::domain::fields;
use crate::domain::links::{self, OtpCheck, OtpIssue};
use crate::domain::representation::{self, Candidate};
use crate::domain::responses::{self, Response as LinkResponse, Upload};
use crate::http::RequestMeta;
use crate::mail::{self, OrgSender};
use crate::models::{AccessToken, ActorType, Document, FieldType, JobRequest, Organisation, User, WalletItem};

/// j***@e***.com: enough to recognise the address without disclosing it.
pub fn mask_email(email: &str) -> String {
    let (local, domain) = email.split_once('@').unwrap_or((email, ""));
    let tld = domain.rfind('.').map(|i| &domain[i..]).unwrap_or("");
    format!(
        "{}***@{}***{tld}",
        local.chars().next().unwrap_or_default(),
        domain.chars().next().unwrap_or_default()
    )
}

async fn context(token: &AccessToken) -> laravel::Result<(JobRequest, Organisation)> {
    let request = JobRequest::find(token.request_id)
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    let org = Organisation::find(request.org_id)
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    Ok((request, org))
}

async fn audit_link(org_id: Uuid, token_id: Uuid, action: &str) -> laravel::Result<()> {
    let id = token_id.to_string();
    audit::record(
        Entry::new(ActorType::LinkResponder, Some(&id), action, "access_token", Some(&id))
            .org(org_id)
            .meta(&RequestMeta::current()),
    )
    .await
}

/// The entry point. The URL token is opaque and only its hash is stored. Nothing is shown before
/// the responder proves they hold the address the recruiter chose, so a forwarded link is
/// useless to anyone else.
pub async fn show(Params(token): Params<String>) -> laravel::Result<Page> {
    let Some(at) = links::find_by_raw(&token).await? else {
        return Ok(inertia::render("links/Closed", props! { reason => "invalid" }));
    };
    if let Err(closed) = links::check_open(&at) {
        let reason = match closed {
            links::Closed::Revoked => "revoked",
            links::Closed::Completed => "completed",
            links::Closed::Expired => "expired",
            links::Closed::Invalid => "invalid",
        };
        return Ok(inertia::render("links/Closed", props! { reason => reason }));
    }

    let (request, org) = context(&at).await?;
    Ok(inertia::render(
        "links/Verify",
        props! { token => token, orgName => org.name, roleTitle => request.title, maskedEmail => mask_email(&at.recipient_email) },
    ))
}

async fn open_token(token: &str) -> laravel::Result<AccessToken> {
    let at = links::find_by_raw(token)
        .await?
        .ok_or_else(|| laravel::abort_with(422, links::Closed::Invalid.message()))?;
    links::check_open(&at).map_err(|closed| laravel::abort_with(422, closed.message()))?;
    Ok(at)
}

/// Issues a code. Ten requests a minute per client across all links, plus per-link limits.
pub async fn send_code(Params(token): Params<String>) -> laravel::Result<Redirect> {
    let key = format!("otp:request:{}", RequestMeta::current().ip_or_marker());
    rate_limit::attempt(&key, Limit::per_minute(10)).await??;

    let at = open_token(&token).await?;
    let code = match links::issue_otp(&at).await? {
        OtpIssue::Issued(code) => code,
        OtpIssue::TooSoon => {
            return Err(laravel::abort_with(
                429,
                "Please wait a moment before requesting another code.",
            ));
        }
        OtpIssue::TooMany => {
            return Err(laravel::abort_with(
                429,
                "Too many code requests. Please try again later.",
            ));
        }
    };

    let (_, org) = context(&at).await?;
    mail::send(mail::otp(&at.recipient_email, &code, &OrgSender::of(&org))).await?;
    audit_link(org.id, at.id, "otp.issued").await?;

    // The recruiter sees that the link was opened...
    let (id, now): (Uuid, laravel::time::Timestamp) = (at.id, laravel::now().into());
    laravel::db::query!(
        "UPDATE deliveries SET status = 'opened', updated_at = {now} WHERE access_token_id = {id} AND status = 'sent'"
    )
    .update()
    .await?;

    inertia::flash("toast", "Check your email for a six-digit verification code.")?;
    Ok(Redirect::back())
}

#[laravel::input]
#[validate(anyone)]
pub struct VerifyCode {
    #[validate(required, max_length(12))]
    pub code: String,
}

pub async fn verify(Params(token): Params<String>, Valid(form): Valid<VerifyCode>) -> laravel::Result<Redirect> {
    let key = format!("otp:verify:{}", RequestMeta::current().ip_or_marker());
    rate_limit::attempt(&key, Limit::per_minute(15)).await??;

    let at = open_token(&token).await?;
    let (request, _) = context(&at).await?;

    match links::verify_otp(&at, &form.code).await? {
        OtpCheck::Verified => {}
        OtpCheck::Wrong => {
            audit_link(request.org_id, at.id, "otp.failed").await?;
            laravel::validation::invalid!(code => "That code is not correct.");
        }
        OtpCheck::Expired => laravel::validation::invalid!(code => "The code has expired. Request a new one."),
        OtpCheck::Exhausted => laravel::validation::invalid!(code => "Too many attempts. Request a new code."),
    }

    audit_link(request.org_id, at.id, "otp.verified").await?;
    let redirect = Redirect::to(format!("/r/{token}/respond")).with_cookie(links::session_cookie(at.id));

    Ok(match links::draft_cookie(at.id, at.expires_at) {
        Some(cookie) => redirect.with_cookie(cookie),
        None => redirect,
    })
}

/// The verified link this browser holds, or a redirect back to verification.
async fn verified(token: &str, request: &Request) -> laravel::Result<Result<AccessToken, Redirect>> {
    let back = || Ok(Err(Redirect::to(format!("/r/{token}"))));
    let Some(at) = links::find_by_raw(token).await? else {
        return back();
    };
    let session = links::read_session(request.cookie(links::SESSION_COOKIE).as_deref());
    if session != Some(at.id) || at.verified_at.is_none() || links::check_open(&at).is_err() {
        return back();
    }
    Ok(Ok(at))
}

/// A signed-in job seeker's candidate account, so the response joins their history.
async fn candidate_for(request: &Request) -> laravel::Result<Option<Uuid>> {
    let user: Option<User> = request.user().await?;
    match user.filter(|u| !u.is_org()) {
        Some(user) => Ok(Some(guards::require_candidate(Some(&user)).await?.candidate_account_id)),
        None => Ok(None),
    }
}

pub async fn respond(Params(token): Params<String>, request: Request) -> laravel::Result<Response> {
    let at = match verified(&token, &request).await? {
        Ok(at) => at,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let (role, org) = context(&at).await?;
    let fields = responses::fields_for(role.id).await?;

    let mut options = HashMap::new();
    for field in fields
        .iter()
        .filter(|f| matches!(f.kind, FieldType::SingleSelect | FieldType::MultiSelect))
    {
        let list = match field.options.as_ref().filter(|o| !o.0.is_empty()) {
            Some(own) => own.0.iter().map(|o| json!({ "code": o, "label": o })).collect(),
            None => match fields::definition(&field.name).and_then(|d| d.reference_category) {
                Some(category) => fields::load_options(org.id, category)
                    .await?
                    .into_iter()
                    .map(|o| json!({ "code": o.code, "label": o.label }))
                    .collect(),
                None => vec![],
            },
        };
        options.insert(field.id, list);
    }

    let candidate_account = candidate_for(&request).await?;
    let representation = if representation::is_required(&role) {
        let candidate = Candidate {
            account_id: candidate_account,
            email: Some(&at.recipient_email),
        };
        json!({
            "noticeVersion": representation::NOTICE_VERSION,
            "notice": representation::notice(&org.name, &role),
            "opportunityRef": role.opportunity_ref,
            "duplicate": representation::has_duplicate(&role, &candidate).await?,
        })
    } else {
        serde_json::Value::Null
    };

    // Wallet pre-fill for a signed-in, unlocked job seeker...
    let mut prefill: HashMap<Uuid, serde_json::Value> = HashMap::new();
    if let Some(candidate) = candidate_account {
        let items = WalletItem::query()
            .filter(WalletItem::candidate_account_id.eq(candidate))
            .get()
            .await?;
        for field in &fields {
            let Some(wallet_type) = fields::definition(&field.name).and_then(|d| d.wallet_type) else {
                continue;
            };
            let Some(item) = items.iter().find(|i| i.kind == wallet_type) else {
                continue;
            };
            if let Ok(value) = keys::decrypt_field(&item.value_encrypted, item.dek_id, &Default::default()).await {
                prefill.insert(field.id, json!({ "value": value, "walletItemId": item.id }));
            }
        }
    }

    let draft_secret = request.cookie(&links::draft_cookie_name(at.id));
    let draft = responses::load_draft(at.id, draft_secret.as_deref()).await?;

    let jd = match role.jd_document_id {
        Some(id) => Document::find(id)
            .await?
            .filter(|d| d.scan_status == crate::models::ScanStatus::Clean),
        None => None,
    };
    let nda = match role.nda_document_id {
        Some(id) => Document::find(id).await?,
        None => None,
    };
    let watermark = format!("{} · {}", at.recipient_email, laravel::now().strftime("%Y-%m-%d %H:%M"));

    Ok(inertia::render(
        "links/Respond",
        props! {
            token => token,
            decisionNotice => crate::domain::automation_register::candidate_notice(org.id).await?,
            orgName => org.name,
            retentionDays => org.retention_days,
            role => json!({
                "title": role.title,
                "description": role.description,
                "consentPurpose": role.consent_purpose,
                "consentNoticeVersion": role.consent_notice_version,
                "jdViewMode": role.jd_view_mode,
                "ndaDocumentId": role.nda_document_id,
            }),
            fields => fields.iter().map(|f| json!({
                "id": f.id, "key": f.name, "type": f.kind, "label": f.label, "helpText": f.help_text,
                "required": f.required, "sensitive": f.sensitive,
            })).collect::<Vec<_>>(),
            options => options,
            prefill => prefill,
            draft => draft.values,
            draftLost => draft.restore_failed,
            jdDocumentId => jd.map(|d| d.id),
            ndaViewable => nda.is_some_and(|d| d.scan_status == crate::models::ScanStatus::Clean),
            watermark => watermark,
            representation => representation,
        },
    )
    .into_response())
}

#[laravel::input]
#[validate(anyone)]
pub struct SubmitForm {
    #[serde(default)]
    pub answers: HashMap<String, String>,
    #[serde(default)]
    pub files: HashMap<String, UploadedFile>,
    pub consent: Option<String>,
    pub nda: Option<String>,
    pub nda_document_id: Option<String>,
    #[serde(default)]
    pub wallet_items_used: Vec<String>,
    pub representation: Option<String>,
    #[validate(max_length(32))]
    pub representation_expires_at: Option<String>,
    pub representation_duplicate_ack: Option<String>,
}

fn parse_ids<V>(map: HashMap<String, V>) -> HashMap<Uuid, V> {
    map.into_iter()
        .filter_map(|(k, v)| k.parse().ok().map(|id| (id, v)))
        .collect()
}

pub async fn submit(
    Params(token): Params<String>,
    form: laravel::validation::ValidRequest<SubmitForm>,
) -> laravel::Result<Response> {
    let (form, request) = form.into_parts();
    let at = match verified(&token, &request).await? {
        Ok(at) => at,
        Err(redirect) => return Ok(redirect.into_response()),
    };
    let candidate = candidate_for(&request).await?;

    let mut files = HashMap::new();
    for (field_id, file) in parse_ids(form.files) {
        let bytes = file.bytes().await.map_err(laravel::Error::from)?;
        files.insert(
            field_id,
            Upload {
                file_name: file.client_name().to_owned(),
                bytes,
            },
        );
    }

    let response = LinkResponse {
        answers: parse_ids(form.answers),
        files,
        consent: form.consent.is_some(),
        nda: form.nda.is_some(),
        nda_document_id: form.nda_document_id.and_then(|id| id.parse().ok()),
        wallet_items_used: form.wallet_items_used.iter().filter_map(|id| id.parse().ok()).collect(),
        representation: match form.representation {
            Some(_) => Some(representation::Grant {
                expires_at: representation::parse_expiry(form.representation_expires_at.as_deref())?,
                duplicate_acknowledged: form.representation_duplicate_ack.is_some(),
            }),
            None => None,
        },
    };
    responses::submit(&at, candidate, response).await?;

    Ok(Redirect::to(format!("/r/{token}/done"))
        .without_cookie(links::SESSION_COOKIE)
        .into_response())
}

#[laravel::input]
#[validate(anyone)]
pub struct DraftForm {
    #[serde(default)]
    pub answers: HashMap<String, String>,
}

pub async fn save_draft(
    Params(token): Params<String>,
    form: laravel::validation::ValidRequest<DraftForm>,
) -> laravel::Result<Redirect> {
    let (form, request) = form.into_parts();
    let at = verified(&token, &request)
        .await?
        .map_err(|_| laravel::abort_with(419, "Your session has expired. Reopen the link."))?;
    let secret = request
        .cookie(&links::draft_cookie_name(at.id))
        .ok_or_else(|| laravel::abort_with(419, "Your session has expired. Reopen the link."))?;

    responses::save_draft(&at, candidate_for(&request).await?, &secret, &parse_ids(form.answers)).await?;
    inertia::flash("toast", "Draft saved. You can finish later from this browser.")?;
    Ok(Redirect::back())
}

/// A signed-in job seeker who just applied is offered the organisation's talent pool. Nobody is
/// opted in by applying; the offer is a separate, explicit choice.
pub async fn done(auth: Auth<User>, Params(token): Params<String>) -> laravel::Result<Page> {
    let mut offer = None;
    if let Some(user) = auth.user().await?.filter(|u| !u.is_org() && !u.is_erased())
        && let Some(at) = links::find_by_raw(&token).await?
    {
        let (request, _) = context(&at).await?;
        let account = guards::require_candidate(Some(&user)).await?.candidate_account_id;
        offer = crate::domain::talent_pool::offer_after_application(account, request.org_id).await?;
    }
    Ok(inertia::render("links/Done", props! { talentPoolOffer => offer }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn masks_addresses() {
        assert_eq!(super::mask_email("jane@example.com.au"), "j***@e***.au");
        assert_eq!(super::mask_email("a@b.io"), "a***@b***.io");
    }
}
