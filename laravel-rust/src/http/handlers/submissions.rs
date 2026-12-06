//! Reviewing one application: decrypted answers, documents, stage changes, and reviewer shares.

use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde_json::json;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::crypto::keys::KeyMaterial;
use crate::domain::references;
use crate::domain::retention;
use crate::domain::review::load_for_review;
use crate::domain::{clearance, courtesy, requests};
use crate::domain::{signals, triage};
use crate::http::{RequestMeta, shell};
use crate::models::{ActorType, User};

pub async fn show(
    Authenticated(user): Authenticated<User>,
    Params((_role, id)): Params<(Uuid, Uuid)>,
) -> laravel::Result<Page> {
    let (ctx, vault) = guards::require_unlocked_org(Some(&user), None).await?;
    let vault_crk = vault.crk.clone();
    let references = references::recruiter_view(&ctx, id, &KeyMaterial::crk(vault.crk.clone())).await?;
    let review = load_for_review(&ctx, id, vault.crk.clone()).await?;
    let clearance = clearance::for_submission(id, &review.request, &ctx.org_name, &KeyMaterial::crk(vault.crk)).await?;
    let org = ctx.org_id;
    courtesy::mark_viewed(id, &ctx.user_id).await?;
    let feedback = courtesy::feedback_for(&ctx, id, &vault_crk).await?;
    let my_note = feedback
        .iter()
        .find(|f| f.user_id == ctx.user_id)
        .and_then(|f| f.note.clone());
    let is_reviewer =
        db::query!("SELECT 1 FROM submission_shares WHERE submission_id = {id} AND user_id = {ctx.user_id}")
            .select_one()
            .await?
            .is_some();

    let reviewers = if ctx.can(Permission::RequestsCreate) {
        db::query!(
            "SELECT u.id, u.name, u.email FROM memberships m JOIN \"user\" u ON u.id = m.user_id
             WHERE m.org_id = {org} AND m.role = 'reviewer' ORDER BY u.name"
        )
        .select()
        .await?
        .iter()
        .map(|r| Ok(json!({ "userId": r.try_get::<String>("id")?, "name": r.try_get::<String>("name")?, "email": r.try_get::<String>("email")? })))
        .collect::<laravel::Result<Vec<_>>>()?
    } else {
        Vec::new()
    };

    let manages_shares = review.request.created_by == ctx.user_id || ctx.can(Permission::UsersManage);
    let (courtesy_log, waiting) = if ctx.can(Permission::SubmissionsViewOwn) {
        let overview = courtesy::overview(&ctx).await?;
        (
            courtesy::log_for(id).await?,
            overview.waiting.into_iter().filter(|w| w.submission_id == id).collect(),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    let shares = if manages_shares {
        db::query!(
            "SELECT s.user_id, s.created_at, u.name, u.email FROM submission_shares s JOIN \"user\" u ON u.id = s.user_id
             WHERE s.submission_id = {id}"
        )
        .select()
        .await?
        .iter()
        .map(|r| {
            Ok(json!({
                "userId": r.try_get::<String>("user_id")?, "name": r.try_get::<String>("name")?,
                "email": r.try_get::<String>("email")?, "createdAt": r.try_get::<Timestamp>("created_at")?,
            }))
        })
        .collect::<laravel::Result<Vec<_>>>()?
    } else {
        Vec::new()
    };

    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            "submission.viewed",
            "submission",
            Some(&id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await?;

    let signals = signals::for_submission(&ctx, id).await?;
    let triage = if review.submission.purged_at.is_none() {
        triage::evaluate(&review.request, &[id], &vault_crk).await?.remove(&id)
    } else {
        None
    };
    let representation = crate::domain::representation::status_for(&review.submission, &review.request).await?;
    let placement_id: Option<Uuid> = if crate::domain::placements::can_view_placements(&ctx) {
        db::query!("SELECT id FROM placements WHERE submission_id = {id} AND org_id = {org}")
            .scalar()
            .await?
    } else {
        None
    };

    let submission = &review.submission;
    Ok(inertia::render(
        "dashboard/submissions/Show",
        props! {
            shell => shell::org(&ctx),
            submission => json!({
                "id": submission.id, "requestId": review.request.id, "status": submission.status,
                "responderEmail": submission.responder_email, "submittedAt": submission.submitted_at,
                "purgedAt": submission.purged_at,
            }),
            roleTitle => review.request.title.clone(),
            values => review.values,
            documents => review.documents,
            reviewers => reviewers,
            shares => shares,
            canSetStatus => ctx.can(Permission::SubmissionsViewOwn),
            canDelete => ctx.can(Permission::DeletionAction),
            representation => representation,
            clearance => clearance,
            canAttest => crate::access::rbac::can_attest_clearance(ctx.role),
            placementId => placement_id,
            signals => signals,
            triage => triage,
            canReviewSignals => ctx.can(Permission::SubmissionsViewOwn),
            feedback => feedback,
            canGiveFeedback => is_reviewer,
            myNote => my_note,
            courtesyLog => courtesy_log,
            waitingOnReviewers => waiting,
            references => references,
            canRequestReferences => ctx.can(Permission::SubmissionsViewOwn),
        },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct UpdateStatus {
    #[validate(required)]
    pub status: String,
    pub hold_courtesy: Option<String>,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<UpdateStatus>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::SubmissionsViewOwn)).await?;
    requests::set_submission_status(&ctx, id, &form.status, form.hold_courtesy.is_some()).await?;
    inertia::flash("toast", "Application stage updated.")?;
    Ok(Redirect::back())
}

/// Compliance deletion: crypto-shreds the application; a metadata-only audit record remains.
pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::DeletionAction)).await?;
    let org = ctx.org_id;
    let found = db::query!(
        "SELECT 1 FROM submissions s JOIN requests r ON r.id = s.request_id WHERE s.id = {id} AND r.org_id = {org}"
    )
    .select_one()
    .await?;
    if found.is_none() {
        return Err(laravel::abort_with(404, "Submission not found."));
    }
    retention::purge_submission(id, ActorType::OrgUser, Some(&ctx.user_id)).await?;
    inertia::flash("toast", "Application data deleted.")?;
    Ok(Redirect::back())
}

#[laravel::input]
#[validate(authenticated)]
pub struct Share {
    #[validate(required)]
    pub user_id: String,
}

pub async fn share(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<Share>,
) -> laravel::Result<Redirect> {
    let (ctx, _) = guards::require_unlocked_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    requests::share_submission(&ctx, id, &form.user_id).await?;
    inertia::flash("toast", "Application shared with the reviewer.")?;
    Ok(Redirect::back())
}

/// Removing access works while locked, like other revocations.
pub async fn unshare(
    Authenticated(user): Authenticated<User>,
    Params((id, user_id)): Params<(Uuid, String)>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), None).await?;
    requests::unshare_submission(&ctx, id, &user_id).await?;
    inertia::flash("toast", "Reviewer access removed.")?;
    Ok(Redirect::back())
}
