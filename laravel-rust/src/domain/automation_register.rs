//! An organisation's APP 1.7 register: Recruvault's own automation plus the tools the organisation
//! records itself, and the privacy-policy wording generated from them. Every generated version is
//! snapshotted with its hash so the organisation can show what it published and when.

use laravel::db::{self, Json};
use laravel::model::{create, update};
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::access::guards::OrgContext;
use crate::audit::{self, Entry};
use crate::domain::automation::{self, OrgAutomation, REGISTRY_VERSION, RegisterItem};
use crate::http::RequestMeta;
use crate::models::{ActorType, AutomationDisclosure, AutomationRegisterEntry, DecisionType, OrgRole};

/// Owners, Admins and Compliance keep the register; everyone else can only read it.
pub fn can_manage(ctx: &OrgContext) -> bool {
    matches!(ctx.role, OrgRole::Owner | OrgRole::Admin | OrgRole::Compliance)
}

fn require_manager(ctx: &OrgContext) -> laravel::Result<()> {
    if can_manage(ctx) {
        Ok(())
    } else {
        Err(crate::access::guards::Denied::PermissionDenied.into())
    }
}

fn invalid(message: &str) -> laravel::Error {
    laravel::abort_with(422, message)
}

pub struct EntryInput {
    pub name: String,
    pub description: String,
    pub personal_information: Vec<String>,
    pub decision_type: DecisionType,
    pub decision_reason: Option<String>,
    pub human_oversight: String,
    pub opt_out: String,
    pub enabled: bool,
}

impl EntryInput {
    fn validated(mut self) -> laravel::Result<Self> {
        self.name = self.name.trim().to_owned();
        self.description = self.description.trim().to_owned();
        self.human_oversight = self.human_oversight.trim().to_owned();
        self.opt_out = self.opt_out.trim().to_owned();
        self.decision_reason = self
            .decision_reason
            .map(|r| r.trim().to_owned())
            .filter(|r| !r.is_empty());
        self.personal_information = self
            .personal_information
            .into_iter()
            .map(|k| k.trim().to_owned())
            .filter(|k| !k.is_empty())
            .collect();
        self.personal_information.dedup();

        if self.name.is_empty() || self.name.chars().count() > 120 {
            return Err(invalid("Give the tool a name under 120 characters."));
        }
        if [&self.description, &self.human_oversight, &self.opt_out]
            .iter()
            .any(|text| text.is_empty() || text.chars().count() > 2000)
        {
            return Err(invalid(
                "Describe what it does, the human oversight, and how to opt out or contest it (up to 2000 characters each).",
            ));
        }
        if self.personal_information.is_empty()
            || self.personal_information.len() > 30
            || self.personal_information.iter().any(|k| k.chars().count() > 120)
        {
            return Err(invalid(
                "List between one and 30 kinds of personal information, each under 120 characters.",
            ));
        }
        if self.decision_type == DecisionType::NotSignificant && self.decision_reason.is_none() {
            return Err(invalid("Explain why this is not a significant decision."));
        }
        if self.decision_reason.as_ref().is_some_and(|r| r.chars().count() > 2000) {
            return Err(invalid("Keep the reason under 2000 characters."));
        }
        Ok(self)
    }
}

async fn audit_org(ctx: &OrgContext, action: &str, target_type: &str, target_id: Uuid) -> laravel::Result<()> {
    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            action,
            target_type,
            Some(&target_id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

pub async fn org_entries(org_id: Uuid) -> laravel::Result<Vec<AutomationRegisterEntry>> {
    AutomationRegisterEntry::query()
        .filter(AutomationRegisterEntry::org_id.eq(org_id))
        .order_by(AutomationRegisterEntry::created_at.asc())
        .get()
        .await
}

/// Cross-tenant IDs miss, like any other record.
async fn find_entry(ctx: &OrgContext, id: Uuid) -> laravel::Result<AutomationRegisterEntry> {
    AutomationRegisterEntry::query()
        .filter(AutomationRegisterEntry::id.eq(id) & AutomationRegisterEntry::org_id.eq(ctx.org_id))
        .first()
        .await?
        .ok_or_else(|| laravel::abort_with(404, "Register entry not found."))
}

pub async fn create_entry(ctx: &OrgContext, input: EntryInput) -> laravel::Result<Uuid> {
    require_manager(ctx)?;
    let input = input.validated()?;
    let (org_id, by) = (ctx.org_id, ctx.user_id.as_str());
    let entry = create!(AutomationRegisterEntry {
        org_id,
        name: input.name,
        description: input.description,
        personal_information: Json(input.personal_information),
        decision_type: input.decision_type,
        decision_reason: input.decision_reason,
        human_oversight: input.human_oversight,
        opt_out: input.opt_out,
        enabled: input.enabled,
        created_by: by,
        updated_by: by,
    })
    .await?;
    audit_org(
        ctx,
        "automation_register.entry_created",
        "automation_register_entry",
        entry.id,
    )
    .await?;
    Ok(entry.id)
}

pub async fn update_entry(ctx: &OrgContext, id: Uuid, input: EntryInput) -> laravel::Result<()> {
    require_manager(ctx)?;
    let input = input.validated()?;
    let mut entry = find_entry(ctx, id).await?;
    let by = ctx.user_id.as_str();
    update!(entry {
        name: input.name,
        description: input.description,
        personal_information: Json(input.personal_information),
        decision_type: input.decision_type,
        decision_reason: input.decision_reason,
        human_oversight: input.human_oversight,
        opt_out: input.opt_out,
        enabled: input.enabled,
        updated_by: by,
    })
    .await?;
    audit_org(
        ctx,
        "automation_register.entry_updated",
        "automation_register_entry",
        id,
    )
    .await
}

pub async fn delete_entry(ctx: &OrgContext, id: Uuid) -> laravel::Result<()> {
    require_manager(ctx)?;
    let entry = find_entry(ctx, id).await?;
    entry.delete().await?;
    audit_org(
        ctx,
        "automation_register.entry_deleted",
        "automation_register_entry",
        id,
    )
    .await
}

fn org_item(entry: &AutomationRegisterEntry) -> RegisterItem {
    RegisterItem {
        id: Some(entry.id),
        key: format!("org:{}", entry.id),
        source: "organisation",
        name: entry.name.clone(),
        what_it_does: entry.description.clone(),
        personal_information: entry.personal_information.0.clone(),
        decision_type: entry.decision_type,
        decision_label: entry.decision_type.label(),
        decision_reason: entry.decision_reason.clone(),
        human_oversight: entry.human_oversight.clone(),
        opt_out: entry.opt_out.clone(),
        enabled: entry.enabled,
    }
}

/// Recruvault's processes followed by the organisation's own, each marked enabled or not.
pub async fn register(org_id: Uuid) -> laravel::Result<Vec<RegisterItem>> {
    let settings = OrgAutomation::load(org_id).await?;
    let mut items = automation::system_items(&settings);
    items.extend(org_entries(org_id).await?.iter().map(org_item));
    Ok(items)
}

fn bullets(lines: impl IntoIterator<Item = String>) -> String {
    lines.into_iter().map(|line| format!("- {line}\n")).collect()
}

/// Privacy-policy wording grouped as APP 1.8 asks: the kinds of personal information used, then
/// the decisions made solely by a program, then those where a program substantially assists a
/// person. Disabled entries and decisions that aren't significant are left out.
pub fn disclosure_text(org_name: &str, items: &[RegisterItem]) -> String {
    let significant: Vec<&RegisterItem> = items
        .iter()
        .filter(|i| i.enabled && i.decision_type.is_significant())
        .collect();
    let mut text = String::from("Automated decision-making\n\n");

    if significant.is_empty() {
        text.push_str(&format!(
            "{org_name} does not use computer programs to make, or substantially assist with, decisions that could significantly affect your rights or interests. A person makes every recruitment decision, including all shortlisting decisions.\n"
        ));
        return text;
    }

    text.push_str(&format!(
        "{org_name} uses computer programs in some recruitment activities. A person makes every shortlisting decision, and programs are never used to automatically shortlist or reject applicants.\n\n"
    ));

    let mut kinds: Vec<String> = Vec::new();
    for kind in significant.iter().flat_map(|i| i.personal_information.iter()) {
        if !kinds.iter().any(|k| k.eq_ignore_ascii_case(kind)) {
            kinds.push(kind.clone());
        }
    }
    text.push_str("Kinds of personal information used by these programs:\n");
    text.push_str(&bullets(kinds));

    for (heading, kind) in [
        (
            "Decisions made solely by a computer program:",
            DecisionType::SolelyAutomated,
        ),
        (
            "Decisions where a computer program substantially assists a person:",
            DecisionType::SubstantiallyAssists,
        ),
    ] {
        text.push_str(&format!("\n{heading}\n"));
        let group: Vec<String> = significant
            .iter()
            .filter(|i| i.decision_type == kind)
            .map(|i| {
                format!(
                    "{}: {} Oversight: {} Opting out or contesting: {}",
                    i.name, i.what_it_does, i.human_oversight, i.opt_out
                )
            })
            .collect();
        if group.is_empty() {
            text.push_str("- None.\n");
        } else {
            text.push_str(&bullets(group));
        }
    }

    text.push_str(&format!(
        "\nTo ask about a decision, or to have a person review it, contact {org_name} using the details in this privacy policy.\n"
    ));
    text
}

pub fn sha256(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Disclosure {
    pub version: i32,
    pub registry_version: String,
    pub text: String,
    pub sha256: String,
    pub generated_at: Timestamp,
}

impl From<AutomationDisclosure> for Disclosure {
    fn from(row: AutomationDisclosure) -> Self {
        Self {
            version: row.version,
            registry_version: row.registry_version,
            text: row.body,
            sha256: row.sha256,
            generated_at: row.created_at,
        }
    }
}

pub async fn latest_disclosure(org_id: Uuid) -> laravel::Result<Option<Disclosure>> {
    Ok(AutomationDisclosure::query()
        .filter(AutomationDisclosure::org_id.eq(org_id))
        .order_by(AutomationDisclosure::version.desc())
        .first()
        .await?
        .map(Disclosure::from))
}

pub async fn disclosure_history(org_id: Uuid, limit: u64) -> laravel::Result<Vec<Disclosure>> {
    Ok(AutomationDisclosure::query()
        .filter(AutomationDisclosure::org_id.eq(org_id))
        .order_by(AutomationDisclosure::version.desc())
        .limit(limit)
        .get()
        .await?
        .into_iter()
        .map(Disclosure::from)
        .collect())
}

/// Generates the wording from the current register and snapshots it as the next version. The
/// version is numbered under an advisory lock so two concurrent generations can't collide.
pub async fn generate_disclosure(ctx: &OrgContext) -> laravel::Result<Disclosure> {
    require_manager(ctx)?;
    let org_id = ctx.org_id;
    let items = register(org_id).await?;
    let stamp: Timestamp = laravel::now().into();
    let body = format!(
        "{}\nLast updated {} (register version {REGISTRY_VERSION}).\n",
        disclosure_text(&ctx.org_name, &items),
        stamp.strftime("%-d %B %Y"),
    );
    let hash = sha256(&body);
    let by = ctx.user_id.clone();

    let row = db::transaction(async |_| {
        let lock = format!("automation-disclosure:{org_id}");
        db::query!("SELECT pg_advisory_xact_lock(hashtext({lock}))")
            .statement()
            .await?;
        let version =
            db::query!("SELECT coalesce(max(version), 0) + 1 FROM automation_disclosures WHERE org_id = {org_id}")
                .scalar::<i32>()
                .await?
                .unwrap_or(1);
        create!(AutomationDisclosure {
            org_id,
            version,
            registry_version: REGISTRY_VERSION,
            body: &body,
            sha256: &hash,
            generated_by: &by,
        })
        .await
    })
    .await?;

    audit_org(
        ctx,
        "automation_register.disclosure_generated",
        "automation_disclosure",
        row.id,
    )
    .await?;
    Ok(row.into())
}

/// Plain summary for candidate-facing notices: names of enabled, significant automation only.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateNotice {
    pub automation: Vec<NoticeItem>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeItem {
    pub name: String,
    pub what_it_does: String,
    pub decision_label: &'static str,
    pub opt_out: String,
}

pub async fn candidate_notice(org_id: Uuid) -> laravel::Result<CandidateNotice> {
    let automation = register(org_id)
        .await?
        .into_iter()
        .filter(|i| i.enabled && i.decision_type.is_significant())
        .map(|i| NoticeItem {
            name: i.name,
            what_it_does: i.what_it_does,
            decision_label: i.decision_label,
            opt_out: i.opt_out,
        })
        .collect();
    Ok(CandidateNotice { automation })
}
