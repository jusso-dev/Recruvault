use app::audit::{self, Entry, GENESIS, event_hash};
use app::models::{ActorType, AuditEvent, Organisation};
use laravel::db;
use laravel::model::create;
use laravel::str::Uuid;
use laravel::testing::prelude::*;

#[test]
fn hashes_match_the_typescript_chain() {
    let org: Uuid = "7d1b0a8e-6f3c-4c1e-9d55-0a1b2c3d4e5f".parse().unwrap();
    let at = "2026-03-04T05:06:07.089Z";

    assert_eq!(
        event_hash(
            GENESIS,
            1,
            Some(org),
            "org_user",
            Some("u1"),
            "request.created",
            "request",
            Some("r\"1é"),
            at
        ),
        "99b959644b5484b1406101e01a21d9b776e3551f5c503628722a366feda10fea"
    );
    assert_eq!(
        event_hash(
            &"ab".repeat(32),
            7,
            None,
            "candidate",
            None,
            "wallet.viewed",
            "wallet",
            None,
            at
        ),
        "dbe7a69a007d92264a94615df6ba26833b6fa62c9b9f0857e9f9459e347c28e0"
    );
}

#[laravel::test]
async fn appends_a_verifiable_chain_and_detects_tampering(_app: Application) -> laravel::Result<()> {
    let org = create!(Organisation {
        name: "Acme",
        slug: "acme-audit"
    })
    .await?;

    for action in ["request.created", "request.sent", "submission.viewed"] {
        audit::record(Entry::new(ActorType::OrgUser, Some("u1"), action, "request", Some("r1")).org(org.id)).await?;
    }
    audit::record(Entry::new(
        ActorType::Candidate,
        Some("c1"),
        "wallet.viewed",
        "wallet",
        None,
    ))
    .await?;

    assert!(audit::verify_chain(Some(org.id)).await?.ok);
    assert!(audit::verify_chain(None).await?.ok);
    assert!(audit::verify_chain_incremental(Some(org.id)).await?.ok);

    let seqs: Vec<i32> = AuditEvent::query()
        .filter(AuditEvent::org_id.eq(org.id))
        .get()
        .await?
        .iter()
        .map(|e| e.seq)
        .collect();
    assert_eq!(seqs.len(), 3);

    let org_id = org.id;
    db::query!("UPDATE audit_events SET action = 'request.deleted' WHERE org_id = {org_id} AND seq = 2")
        .update()
        .await?;

    let check = audit::verify_chain(Some(org.id)).await?;
    assert!(!check.ok);
    assert_eq!(check.broken_at_seq, Some(2));

    Ok(())
}
