//! The APP 1.7 automated-decision register: Recruvault's own automation plus the organisation's
//! recorded tools. Every member can read it; Owners, Admins and Compliance keep it.

use laravel::inertia::{self, Page, props};
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::domain::automation::REGISTRY_VERSION;
use crate::domain::automation_register::{self, EntryInput};
use crate::http::shell;
use crate::models::{DecisionType, User};

const HISTORY: u64 = 10;

pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let ctx = guards::require_enrolled_org(Some(&user), None).await?;
    let org = ctx.org_id;

    Ok(inertia::render(
        "dashboard/AutomationRegister",
        props! {
            shell => shell::org(&ctx),
            orgName => ctx.org_name.clone(),
            registryVersion => REGISTRY_VERSION,
            items => automation_register::register(org).await?,
            disclosures => automation_register::disclosure_history(org, HISTORY).await?,
            decisionTypes => DecisionType::ALL.iter().map(|d| serde_json::json!({ "value": d.name(), "label": d.label() })).collect::<Vec<_>>(),
            canManage => automation_register::can_manage(&ctx),
        },
    ))
}

#[laravel::input]
#[validate(authenticated)]
pub struct EntryForm {
    #[validate(required, max_length(120))]
    pub name: String,
    #[validate(required, max_length(2000))]
    pub description: String,
    /// One kind per line.
    #[validate(required, max_length(4000))]
    pub personal_information: String,
    pub decision_type: DecisionType,
    #[validate(max_length(2000))]
    pub decision_reason: Option<String>,
    #[validate(required, max_length(2000))]
    pub human_oversight: String,
    #[validate(required, max_length(2000))]
    pub opt_out: String,
    pub enabled: Option<String>,
}

impl From<EntryForm> for EntryInput {
    fn from(form: EntryForm) -> Self {
        Self {
            name: form.name,
            description: form.description,
            personal_information: form.personal_information.lines().map(str::to_owned).collect(),
            decision_type: form.decision_type,
            decision_reason: form.decision_reason,
            human_oversight: form.human_oversight,
            opt_out: form.opt_out,
            enabled: form.enabled.is_some(),
        }
    }
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(form): Valid<EntryForm>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), None).await?;
    automation_register::create_entry(&ctx, form.into()).await?;
    inertia::flash("toast", "Added to the register.")?;
    Ok(Redirect::back())
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<EntryForm>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), None).await?;
    automation_register::update_entry(&ctx, id, form.into()).await?;
    inertia::flash("toast", "Register entry updated.")?;
    Ok(Redirect::back())
}

pub async fn destroy(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), None).await?;
    automation_register::delete_entry(&ctx, id).await?;
    inertia::flash("toast", "Register entry removed.")?;
    Ok(Redirect::back())
}
