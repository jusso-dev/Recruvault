//! One candidate's RFQ response workspace: criteria responses, suggestions, and pricing.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;
use serde_json::json;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::domain::review::can_manage_request;
use crate::domain::rfq;
use crate::http::{RequestMeta, shell};
use crate::models::{ActorType, User};

pub async fn show(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Page> {
    let (ctx, vault) = guards::require_unlocked_org(Some(&user), None).await?;
    let (submission, request, detail) = rfq::submission_rfq(&ctx, id).await?;
    let can_edit = ctx.can(Permission::RequestsCreate) && can_manage_request(&ctx, &request.created_by);

    let mut responses = rfq::responses(&vault, id).await?;
    let mut suggestions = if can_edit {
        rfq::suggestions(&ctx, &vault, &submission, &detail.criteria.0).await?
    } else {
        Default::default()
    };
    let criteria: Vec<_> = detail
        .criteria
        .0
        .iter()
        .map(|c| {
            json!({
                "id": c.id, "text": c.text, "wordLimit": c.word_limit,
                "response": responses.remove(&c.id),
                "suggestions": suggestions.remove(&c.id).unwrap_or_default(),
            })
        })
        .collect();
    let pricing = rfq::pricing(id).await?.map(|p| rfq::present_pricing(&p));
    let slots_used = rfq::slots_used(request.id).await?;

    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            "rfq_workspace.viewed",
            "submission",
            Some(&id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await?;

    Ok(inertia::render(
        "dashboard/rfq/Workspace",
        props! {
            shell => shell::org(&ctx),
            submission => json!({
                "id": submission.id, "requestId": request.id, "status": submission.status,
                "responderEmail": submission.responder_email, "purged": submission.purged_at.is_some(),
            }),
            roleTitle => request.title.clone(),
            rfq => rfq::present(&detail, slots_used)?,
            criteria => criteria,
            pricing => pricing,
            signerName => ctx.user_name.clone(),
            canEdit => can_edit,
        },
    ))
}
