use app::access::guards::resolve_org_user;
use app::domain::organisations;
use app::domain::tokens::invitation_link_token;
use app::models::{Membership, OrgInvitation, OrgRole, User};
use laravel::model::create;
use laravel::testing::prelude::*;
use serde_json::json;

const TOKEN: &str = "bootstrap-token-for-tests-0123456789abcdef";

fn key_body(key: &str) -> serde_json::Value {
    json!({ "keyBackupAck": "yes", "keyMode": "import", "encryptionKey": key, "encryptionKeyConfirm": key })
}

fn app_with_bootstrap_token() -> Application {
    app::testing::configure().with_env("BOOTSTRAP_TOKEN", TOKEN).create()
}

#[laravel::test(app = app_with_bootstrap_token)]
async fn the_first_owner_claims_the_install_once(app: Application) -> laravel::Result<()> {
    let owner = create!(User::factory() { email: "owner@acme.test" }).await?;
    let key = app::crypto::vault::generate_customer_key();

    let mut body = key_body(&key);
    body["organisationName"] = json!("Acme Talent");
    body["bootstrapToken"] = json!("wrong-token-wrong-token-wrong-token-xx");
    app.post("/setup")
        .acting_as(&owner)
        .json(body.clone())
        .await
        .assert_status(422);
    assert!(!organisations::is_bootstrapped().await?);

    body["bootstrapToken"] = json!(TOKEN);
    app.post("/setup")
        .acting_as(&owner)
        .json(body.clone())
        .await
        .assert_redirect_to("/dashboard");

    let owner = User::find(owner.id.clone()).await?.expect("owner");
    assert!(owner.is_org());
    let ctx = resolve_org_user(Some(&owner), None).await.expect("org context");
    assert_eq!(ctx.role, OrgRole::Owner);
    assert!(organisations::is_bootstrapped().await?);

    let second = create!(User::factory() { email: "second@acme.test" }).await?;
    app.post("/setup")
        .acting_as(&second)
        .json(body)
        .await
        .assert_status(422);
    app.get("/setup").await.assert_redirect_to("/sign-in");

    Ok(())
}

#[laravel::test]
async fn invitations_work_once_for_the_invited_verified_address(app: Application) -> laravel::Result<()> {
    let mail = laravel::mail::fake();
    let owner = create!(User::factory().org() { email: "owner@acme.test" }).await?;
    let org = create!(app::models::Organisation {
        name: "Acme",
        slug: "acme-invite"
    })
    .await?;
    let (org_id, owner_id) = (org.id, owner.id.clone());
    create!(Membership {
        org_id,
        user_id: &owner_id,
        role: OrgRole::Owner
    })
    .await?;
    let ctx = resolve_org_user(Some(&owner), None).await.expect("ctx");

    let invitation_id = organisations::invite(&ctx, "Recruiter@Acme.test", OrgRole::Recruiter).await?;
    assert!(
        organisations::invite(&ctx, "recruiter@acme.test", OrgRole::Recruiter)
            .await
            .is_err()
    );
    mail.assert_sent::<app::mail::Email>();

    let (token, _) = invitation_link_token(invitation_id);
    let stranger = create!(User::factory() { email: "stranger@acme.test" }).await?;
    let invitee = create!(User::factory() { email: "recruiter@acme.test" }).await?;

    app.get(format!("/invite/{token}"))
        .await
        .assert_inertia()
        .component("invitations/Show")
        .equals("state", "open");

    app.post(format!("/invite/{token}"))
        .acting_as(&stranger)
        .form([("password", "password")])
        .await
        .assert_status(422);
    app.post(format!("/invite/{token}"))
        .acting_as(&invitee)
        .form([("password", "nope")])
        .await
        .assert_invalid(&["password"]);
    app.post(format!("/invite/{token}"))
        .acting_as(&invitee)
        .form([("password", "password")])
        .await
        .assert_redirect_to("/vault/unlock");

    let invitee = User::find(invitee.id.clone()).await?.expect("invitee");
    assert!(invitee.is_org());
    assert_eq!(
        resolve_org_user(Some(&invitee), None).await.expect("member").role,
        OrgRole::Recruiter
    );
    let accepted = OrgInvitation::find(invitation_id).await?.expect("invitation");
    assert!(accepted.accepted_at.is_some());

    app.get(format!("/invite/{token}"))
        .await
        .assert_inertia()
        .equals("state", "accepted");

    Ok(())
}

#[laravel::test]
async fn removing_a_member_revokes_their_invitations(_app: Application) -> laravel::Result<()> {
    let owner = create!(User::factory().org() { email: "owner@acme.test" }).await?;
    let admin = create!(User::factory().org() { email: "admin@acme.test" }).await?;
    let org = create!(app::models::Organisation {
        name: "Acme",
        slug: "acme-remove"
    })
    .await?;
    let org_id = org.id;
    let (owner_id, admin_id) = (owner.id.clone(), admin.id.clone());
    create!(Membership {
        org_id,
        user_id: &owner_id,
        role: OrgRole::Owner
    })
    .await?;
    let admin_membership = create!(Membership {
        org_id,
        user_id: &admin_id,
        role: OrgRole::Admin
    })
    .await?;

    let admin_ctx = resolve_org_user(Some(&admin), None).await.expect("admin");
    let pending = organisations::invite(&admin_ctx, "new@acme.test", OrgRole::Reviewer).await?;

    let owner_ctx = resolve_org_user(Some(&owner), None).await.expect("owner");
    organisations::remove_member(&owner_ctx, admin_membership.id).await?;

    assert!(
        OrgInvitation::find(pending)
            .await?
            .expect("invitation")
            .revoked_at
            .is_some()
    );
    assert!(resolve_org_user(Some(&admin), None).await.is_err());

    Ok(())
}
