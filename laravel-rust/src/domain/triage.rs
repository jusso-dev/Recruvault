//! Must-have triage for a role's applications: recruiters set criteria from the structured,
//! self-declared answers a role already collects, and the list can be narrowed to applications
//! that meet them all or miss one. It's a view for a human, not a decision: nothing is rejected,
//! hidden for good, or ranked, and every row says which criteria it meets or misses and why.
//!
//! APP 1.7: this filter assists a human reviewer and must be listed in the organisation's
//! automated-decision register (see the W5 register) as a "human-assist must-have filter".
//!
//! The field library only collects a clearance level today (no citizenship, location,
//! availability, or work-arrangement answers), so minimum clearance is the one criterion.

use std::collections::HashMap;

use laravel::db;
use laravel::prelude::*;
use laravel::str::Uuid;
use serde::{Deserialize, Serialize};

use crate::access::guards::OrgContext;
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::crypto::keys::{self, KeyMaterial};
use crate::domain::fields::{self, ReferenceOption};
use crate::domain::review::can_manage_request;
use crate::http::RequestMeta;
use crate::models::{ActorType, JobRequest, MustHaveKind, RoleMustHave};

pub const CLEARANCE_FIELD: &str = "clearance_level";
pub const NO_CLEARANCE: &str = "none";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum TriageFilter {
    All,
    Meets,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TriageStatus {
    /// The role has no must-haves set.
    NoCriteria,
    Meets,
    Missing,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Criterion {
    pub kind: MustHaveKind,
    pub met: bool,
    pub reason: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Triage {
    pub status: TriageStatus,
    pub criteria: Vec<Criterion>,
}

impl Triage {
    pub fn passes(&self, filter: TriageFilter) -> bool {
        match filter {
            TriageFilter::All => true,
            TriageFilter::Meets => self.status == TriageStatus::Meets,
            TriageFilter::Missing => self.status == TriageStatus::Missing,
        }
    }
}

/// Clearance levels from lowest to highest, by `reference_values.sort_order`, without "none".
pub async fn clearance_ladder(org_id: Uuid) -> laravel::Result<Vec<ReferenceOption>> {
    Ok(fields::load_options(org_id, CLEARANCE_FIELD)
        .await?
        .into_iter()
        .filter(|level| level.code != NO_CLEARANCE)
        .collect())
}

fn label_of<'a>(ladder: &'a [ReferenceOption], code: &'a str) -> &'a str {
    ladder
        .iter()
        .find(|l| l.code == code)
        .map(|l| l.label.as_str())
        .unwrap_or(code)
}

/// Whether a declared clearance is at or above the required one, with the reason in words.
pub fn evaluate_clearance(ladder: &[ReferenceOption], required: &str, held: Option<&str>) -> Criterion {
    let rank = |code: &str| ladder.iter().position(|l| l.code == code);
    let needed = label_of(ladder, required);
    let (met, reason) = match held.map(str::trim).filter(|h| !h.is_empty()) {
        None => (
            false,
            format!("No clearance level given; the role needs {needed} or higher."),
        ),
        Some(NO_CLEARANCE) => (
            false,
            format!("Declared no clearance; the role needs {needed} or higher."),
        ),
        Some(held) => match (rank(held), rank(required)) {
            (Some(have), Some(need)) if have >= need => (
                true,
                format!("Declared {}, which meets {needed} or higher.", label_of(ladder, held)),
            ),
            (Some(_), Some(_)) => (
                false,
                format!(
                    "Declared {}; the role needs {needed} or higher.",
                    label_of(ladder, held)
                ),
            ),
            _ => (
                false,
                format!("Declared a clearance level that isn't on the current list; check it against {needed}."),
            ),
        },
    };
    Criterion {
        kind: MustHaveKind::MinClearance,
        met,
        reason,
    }
}

pub fn summarise(criteria: Vec<Criterion>) -> Triage {
    let status = if criteria.is_empty() {
        TriageStatus::NoCriteria
    } else if criteria.iter().all(|c| c.met) {
        TriageStatus::Meets
    } else {
        TriageStatus::Missing
    };
    Triage { status, criteria }
}

pub async fn must_haves(request_id: Uuid) -> laravel::Result<Vec<RoleMustHave>> {
    RoleMustHave::query()
        .filter(RoleMustHave::request_id.eq(request_id))
        .get()
        .await
}

async fn clearance_field(request_id: Uuid) -> laravel::Result<Option<Uuid>> {
    db::query!("SELECT id FROM request_fields WHERE request_id = {request_id} AND key = {CLEARANCE_FIELD}")
        .scalar()
        .await
}

/// Evaluates each application against the role's must-haves, decrypting only the answers the
/// criteria read, with the caller's unlocked key.
pub async fn evaluate(
    request: &JobRequest,
    submission_ids: &[Uuid],
    crk: &[u8],
) -> laravel::Result<HashMap<Uuid, Triage>> {
    let rules = must_haves(request.id).await?;
    let mut held: HashMap<Uuid, String> = HashMap::new();
    let ladder = if rules.is_empty() {
        Vec::new()
    } else {
        clearance_ladder(request.org_id).await?
    };

    if let Some(field_id) = clearance_field(request.id).await?
        && !rules.is_empty()
        && !submission_ids.is_empty()
    {
        let rows = db::query!(
            "SELECT submission_id, value_encrypted, dek_id FROM submission_values
             WHERE field_id = {field_id} AND submission_id IN ({...submission_ids})"
        )
        .select()
        .await?;
        let material = KeyMaterial::crk(crk.to_vec());
        let mut cache: HashMap<Uuid, Vec<u8>> = HashMap::new();
        for row in rows {
            let dek_id: Uuid = row.try_get("dek_id")?;
            if let std::collections::hash_map::Entry::Vacant(e) = cache.entry(dek_id) {
                e.insert(keys::data_key(dek_id, &material).await?);
            }
            let value = keys::decrypt_field_with_key(&row.try_get::<String>("value_encrypted")?, &cache[&dek_id])?;
            held.insert(row.try_get("submission_id")?, value);
        }
    }

    Ok(submission_ids
        .iter()
        .map(|id| {
            let criteria = rules
                .iter()
                .map(|rule| match rule.kind {
                    MustHaveKind::MinClearance => {
                        evaluate_clearance(&ladder, &rule.value, held.get(id).map(String::as_str))
                    }
                })
                .collect();
            (*id, summarise(criteria))
        })
        .collect())
}

/// Sets or clears the role's minimum clearance. Only roles that ask for a clearance level can
/// use it, since there's nothing else to compare.
pub async fn set_min_clearance(ctx: &OrgContext, request_id: Uuid, code: Option<&str>) -> laravel::Result<()> {
    if !ctx.can(Permission::RequestsCreate) {
        return Err(laravel::abort_with(403, "Your role does not allow this action."));
    }
    let request = JobRequest::find(request_id)
        .await?
        .filter(|r| r.org_id == ctx.org_id && can_manage_request(ctx, &r.created_by))
        .ok_or_else(|| laravel::abort_with(404, "Role not found."))?;
    let code = code.map(str::trim).filter(|c| !c.is_empty());

    if let Some(code) = code {
        if clearance_field(request.id).await?.is_none() {
            return Err(laravel::abort_with(
                422,
                "This role doesn't ask for a clearance level, so there's nothing to compare.",
            ));
        }
        if !clearance_ladder(ctx.org_id).await?.iter().any(|l| l.code == code) {
            return Err(laravel::abort_with(422, "Choose a clearance level from the list."));
        }
    }

    let (org_id, kind) = (ctx.org_id, MustHaveKind::MinClearance);
    db::transaction(async |_| {
        db::query!("DELETE FROM role_must_haves WHERE request_id = {request_id} AND kind = {kind}")
            .delete()
            .await?;
        if let Some(code) = code {
            laravel::model::create!(RoleMustHave {
                org_id,
                request_id,
                kind,
                value: code,
                created_by: &ctx.user_id,
            })
            .await?;
        }
        Ok(())
    })
    .await?;

    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            "request.must_haves.updated",
            "request",
            Some(&request_id.to_string()),
        )
        .org(org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ladder() -> Vec<ReferenceOption> {
        ["baseline", "nv1", "nv2", "pv", "tspa"]
            .into_iter()
            .map(|code| ReferenceOption {
                code: code.into(),
                label: code.to_uppercase(),
                description: None,
            })
            .collect()
    }

    #[test]
    fn compares_clearance_by_reference_order() {
        let ladder = ladder();
        assert!(evaluate_clearance(&ladder, "nv1", Some("nv1")).met);
        assert!(evaluate_clearance(&ladder, "nv1", Some("tspa")).met);
        assert!(!evaluate_clearance(&ladder, "nv1", Some("baseline")).met);
        assert!(!evaluate_clearance(&ladder, "baseline", Some("none")).met);
        assert!(!evaluate_clearance(&ladder, "baseline", None).met);
        assert!(!evaluate_clearance(&ladder, "baseline", Some("secret-squirrel")).met);
        assert_eq!(
            evaluate_clearance(&ladder, "nv2", Some("nv1")).reason,
            "Declared NV1; the role needs NV2 or higher."
        );
    }

    #[test]
    fn summarises_every_criterion() {
        let ladder = ladder();
        assert_eq!(summarise(vec![]).status, TriageStatus::NoCriteria);
        assert_eq!(
            summarise(vec![evaluate_clearance(&ladder, "nv1", Some("nv2"))]).status,
            TriageStatus::Meets
        );
        let missing = summarise(vec![evaluate_clearance(&ladder, "nv1", None)]);
        assert_eq!(missing.status, TriageStatus::Missing);
        assert!(missing.passes(TriageFilter::All) && missing.passes(TriageFilter::Missing));
        assert!(!missing.passes(TriageFilter::Meets));
    }
}
