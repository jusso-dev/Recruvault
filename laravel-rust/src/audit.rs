//! Append-only, hash-chained audit trail. Each event's hash covers the previous event's hash and
//! the event content, so tampering breaks the chain. Chains are scoped per organisation, with a
//! global chain (no organisation) for candidate-side events. Events reference targets by ID and
//! never by value, so no personal information enters the log.

use laravel::db;
use laravel::str::Uuid;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::models::{ActorType, AuditEvent};

pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Clone, Debug)]
pub struct Entry {
    pub org_id: Option<Uuid>,
    pub actor_type: ActorType,
    pub actor_id: Option<String>,
    pub action: String,
    pub target_type: String,
    pub target_id: Option<String>,
    pub ip: Option<String>,
    pub user_agent: Option<String>,
    /// Structured context (IDs and codes only, never personal information). Stored beside the
    /// event but outside the hashed canonical form, like `ip` and `user_agent`.
    pub metadata: Option<serde_json::Value>,
}

impl Entry {
    pub fn new(
        actor_type: ActorType,
        actor_id: Option<&str>,
        action: &str,
        target_type: &str,
        target_id: Option<&str>,
    ) -> Self {
        Self {
            org_id: None,
            actor_type,
            actor_id: actor_id.map(str::to_owned),
            action: action.to_owned(),
            target_type: target_type.to_owned(),
            target_id: target_id.map(str::to_owned),
            ip: None,
            user_agent: None,
            metadata: None,
        }
    }

    pub fn org(mut self, org_id: Uuid) -> Self {
        self.org_id = Some(org_id);
        self
    }

    pub fn meta(mut self, meta: &crate::http::RequestMeta) -> Self {
        self.ip = meta.ip.clone();
        self.user_agent = meta.user_agent.clone();
        self
    }

    pub fn metadata(mut self, metadata: serde_json::Value) -> Self {
        self.metadata = Some(metadata);
        self
    }
}

/// Field order matches the TypeScript app's `JSON.stringify` call, which the hash depends on.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Canonical<'a> {
    prev_hash: &'a str,
    seq: i32,
    org_id: Option<String>,
    actor_type: &'a str,
    actor_id: Option<&'a str>,
    action: &'a str,
    target_type: &'a str,
    target_id: Option<&'a str>,
    at: &'a str,
}

pub fn actor_type_name(actor_type: ActorType) -> &'static str {
    match actor_type {
        ActorType::OrgUser => "org_user",
        ActorType::Candidate => "candidate",
        ActorType::LinkResponder => "link_responder",
        ActorType::System => "system",
    }
}

#[allow(clippy::too_many_arguments)]
pub fn event_hash(
    prev_hash: &str,
    seq: i32,
    org_id: Option<Uuid>,
    actor_type: &str,
    actor_id: Option<&str>,
    action: &str,
    target_type: &str,
    target_id: Option<&str>,
    at: &str,
) -> String {
    let canonical = Canonical {
        prev_hash,
        seq,
        org_id: org_id.map(|id| id.to_string()),
        actor_type,
        actor_id,
        action,
        target_type,
        target_id,
        at,
    };

    hex::encode(Sha256::digest(serde_json::to_vec(&canonical).expect("serialisable")))
}

/// JavaScript's `Date.prototype.toISOString`: UTC with millisecond precision.
pub fn iso_now() -> String {
    let now: laravel::time::Timestamp = laravel::now().into();
    now.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

pub async fn record(entry: Entry) -> laravel::Result<()> {
    db::transaction(async |_| {
        let scope = format!("audit:{}", entry.org_id.map(|id| id.to_string()).unwrap_or_else(|| "global".into()));
        db::query!("SELECT pg_advisory_xact_lock(hashtext({scope}))").statement().await?;

        let org_id = entry.org_id;
        let last = db::query!(
            "SELECT seq, hash FROM audit_events WHERE org_id IS NOT DISTINCT FROM {org_id} ORDER BY seq DESC LIMIT 1"
        )
        .select_one()
        .await?;

        let (seq, prev_hash) = match last {
            Some(row) => (row.try_get::<i32>("seq")? + 1, row.try_get::<String>("hash")?),
            None => (1, GENESIS.to_owned()),
        };
        let at = iso_now();
        let actor_type = actor_type_name(entry.actor_type);
        let hash = event_hash(
            &prev_hash,
            seq,
            org_id,
            actor_type,
            entry.actor_id.as_deref(),
            &entry.action,
            &entry.target_type,
            entry.target_id.as_deref(),
            &at,
        );

        let (actor_id, action, target_type, target_id) = (&entry.actor_id, &entry.action, &entry.target_type, &entry.target_id);
        let (ip, user_agent, metadata) = (&entry.ip, &entry.user_agent, &entry.metadata);
        db::query!(
            "INSERT INTO audit_events (org_id, actor_type, actor_id, action, target_type, target_id, ip, user_agent, seq, prev_hash, hash, hashed_at, metadata)
             VALUES ({org_id}, {actor_type}, {actor_id}, {action}, {target_type}, {target_id}, {ip}, {user_agent}, {seq}, {prev_hash}, {hash}, {at}, {metadata})"
        )
        .insert()
        .await?;

        Ok(())
    })
    .await
}

#[derive(Debug, PartialEq, Eq)]
pub struct ChainCheck {
    pub ok: bool,
    pub broken_at_seq: Option<i32>,
    pub last: Option<(i32, String)>,
}

pub fn verify_rows(rows: &[AuditEvent], start_prev_hash: &str) -> ChainCheck {
    let mut prev = start_prev_hash.to_owned();
    let mut last = None;

    for row in rows {
        let recomputed = event_hash(
            &row.prev_hash,
            row.seq,
            row.org_id,
            actor_type_name(row.actor_type),
            row.actor_id.as_deref(),
            &row.action,
            &row.target_type,
            row.target_id.as_deref(),
            &row.hashed_at,
        );
        if row.prev_hash != prev || recomputed != row.hash {
            return ChainCheck {
                ok: false,
                broken_at_seq: Some(row.seq),
                last: None,
            };
        }
        prev = row.hash.clone();
        last = Some((row.seq, row.hash.clone()));
    }

    ChainCheck {
        ok: true,
        broken_at_seq: None,
        last,
    }
}

async fn chain_rows(org_id: Option<Uuid>, after_seq: i32) -> laravel::Result<Vec<AuditEvent>> {
    let query = AuditEvent::query().filter(AuditEvent::seq.gt(after_seq));
    let query = match org_id {
        Some(org_id) => query.filter(AuditEvent::org_id.eq(org_id)),
        None => query.filter(AuditEvent::org_id.is_null()),
    };

    query.order_by(AuditEvent::seq.asc()).get().await
}

pub async fn verify_chain(org_id: Option<Uuid>) -> laravel::Result<ChainCheck> {
    Ok(verify_rows(&chain_rows(org_id, 0).await?, GENESIS))
}

/// Verifies only rows appended since the last checkpoint, then advances it. A checkpoint attests
/// "verified up to seq N once", so retroactive tampering at or below N needs a full check.
pub async fn verify_chain_incremental(org_id: Option<Uuid>) -> laravel::Result<ChainCheck> {
    let scope = org_id.map(|id| id.to_string()).unwrap_or_else(|| "global".into());
    let checkpoint =
        db::query!("SELECT verified_through_seq, hash FROM audit_chain_checkpoints WHERE chain_scope = {scope}")
            .select_one()
            .await?;

    let (through, start) = match checkpoint {
        Some(row) => (
            row.try_get::<i32>("verified_through_seq")?,
            row.try_get::<String>("hash")?,
        ),
        None => (0, GENESIS.to_owned()),
    };
    let rows = chain_rows(org_id, through).await?;
    let result = verify_rows(&rows, &start);

    if let (true, Some((seq, hash))) = (result.ok, &result.last) {
        let now: laravel::time::Timestamp = laravel::now().into();
        db::query!(
            "INSERT INTO audit_chain_checkpoints (chain_scope, verified_through_seq, hash) VALUES ({scope}, {seq}, {hash})
             ON CONFLICT (chain_scope) DO UPDATE SET verified_through_seq = EXCLUDED.verified_through_seq, hash = EXCLUDED.hash, updated_at = {now}"
        )
        .insert()
        .await?;
    }

    Ok(result)
}

pub async fn list(org_id: Uuid, limit: u64, before_seq: Option<i32>) -> laravel::Result<(Vec<AuditEvent>, bool)> {
    let mut query = AuditEvent::query().filter(AuditEvent::org_id.eq(org_id));
    if let Some(before) = before_seq {
        query = query.filter(AuditEvent::seq.lt(before));
    }
    let mut rows = query.order_by(AuditEvent::seq.desc()).limit(limit + 1).get().await?;
    let has_more = rows.len() as u64 > limit;
    rows.truncate(limit as usize);

    Ok((rows, has_more))
}

pub async fn for_target(target_type: &str, target_id: &str) -> laravel::Result<Vec<AuditEvent>> {
    AuditEvent::query()
        .filter(AuditEvent::target_type.eq(target_type) & AuditEvent::target_id.eq(target_id))
        .order_by(AuditEvent::created_at.desc())
        .get()
        .await
}
