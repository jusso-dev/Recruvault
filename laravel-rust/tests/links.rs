use app::access::guards::resolve_org_user;
use app::crypto::keys::{self, KeyMaterial, NewVault};
use app::crypto::vault::random_bytes;
use app::domain::requests::{self, NewRequest, Recipient};
use app::domain::tokens::delivery_link_token;
use app::models::{AccessToken, Membership, OrgRole, Organisation, Submission, SubmissionStatus, User};
use laravel::db;
use laravel::mail;
use laravel::model::create;
use laravel::testing::prelude::*;

struct Setup {
    recruiter: User,
    crk: Vec<u8>,
    org: Organisation,
}

async fn organisation() -> laravel::Result<Setup> {
    let recruiter = create!(User::factory().org() { email: "owner@acme.test" }).await?;
    let org = create!(Organisation {
        name: "Acme",
        slug: "acme-links"
    })
    .await?;
    let (org_id, user_id) = (org.id, recruiter.id.clone());
    create!(Membership {
        org_id,
        user_id: &user_id,
        role: OrgRole::Owner
    })
    .await?;

    let crk = random_bytes::<32>().to_vec();
    keys::insert_vault_key(NewVault::active("organisation", org.id, &crk)).await?;

    Ok(Setup { recruiter, crk, org })
}

async fn sent_link(setup: &Setup) -> laravel::Result<(String, AccessToken)> {
    let ctx = resolve_org_user(Some(&setup.recruiter), None)
        .await
        .expect("org context");
    let request_id = requests::create(
        &ctx,
        NewRequest {
            title: "Cleared analyst".into(),
            field_keys: vec!["clearance_id".into()],
            include_defaults: Some(false),
            ..Default::default()
        },
    )
    .await?;
    requests::send(&ctx, request_id, Recipient::Email("Jane@Example.com".into()), None).await?;

    let token = AccessToken::query()
        .filter(AccessToken::request_id.eq(request_id))
        .first()
        .await?
        .expect("access token");
    let (raw, _) = delivery_link_token(token.id);
    Ok((raw, token))
}

fn last_code(mail: &mail::MailFake) -> String {
    let code = std::cell::RefCell::new(String::new());
    mail.assert_sent_where::<app::mail::Email>(|sent| {
        if let Some(c) = &sent.mailable().code {
            *code.borrow_mut() = c.clone();
        }
        sent.mailable().code.is_some()
    });
    code.into_inner()
}

#[laravel::test]
async fn a_recipient_verifies_and_submits_once(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let setup = organisation().await?;
    let (raw, token) = sent_link(&setup).await?;
    assert_eq!(token.recipient_email, "jane@example.com");

    app.get(format!("/r/{raw}"))
        .await
        .assert_inertia()
        .component("links/Verify")
        .equals("maskedEmail", "j***@e***.com");
    app.get(format!("/r/{raw}/respond"))
        .await
        .assert_redirect_to(&format!("/r/{raw}"));

    app.post(format!("/r/{raw}/code")).await.assert_redirect();
    let code = last_code(&mail);
    assert_eq!(code.len(), 6);

    app.post(format!("/r/{raw}/verify"))
        .form([("code", "000000")])
        .await
        .assert_invalid(&["code"]);
    let verified = app
        .post(format!("/r/{raw}/verify"))
        .form([("code", code.as_str())])
        .await;
    verified.assert_redirect_to(&format!("/r/{raw}/respond"));

    let field_id: laravel::str::Uuid =
        db::query!("SELECT id FROM request_fields WHERE request_id = {token.request_id}")
            .scalar()
            .await?
            .expect("field");
    let answer = format!("answers[{field_id}]");

    app.get(format!("/r/{raw}/respond"))
        .with_cookies_from(&verified)
        .await
        .assert_inertia()
        .component("links/Respond");

    app.post(format!("/r/{raw}/respond"))
        .with_cookies_from(&verified)
        .form([(answer.as_str(), "CL-12345"), ("consent", "on")])
        .await
        .assert_redirect_to(&format!("/r/{raw}/done"));

    let submission = Submission::query()
        .filter(Submission::access_token_id.eq(token.id))
        .first()
        .await?
        .expect("submission");
    assert_eq!(submission.status, SubmissionStatus::Received);

    // The answer is sealed to the organisation: it opens with the org key, not without...
    let (encrypted, dek_id): (String, laravel::str::Uuid) = {
        let id = submission.id;
        let row = db::query!("SELECT value_encrypted, dek_id FROM submission_values WHERE submission_id = {id}")
            .select_one()
            .await?
            .expect("value");
        (row.try_get("value_encrypted")?, row.try_get("dek_id")?)
    };
    assert_eq!(
        keys::decrypt_field(&encrypted, dek_id, &KeyMaterial::crk(setup.crk.clone())).await?,
        "CL-12345"
    );
    assert!(
        keys::decrypt_field(&encrypted, dek_id, &KeyMaterial::default())
            .await
            .is_err()
    );

    // Single use...
    app.post(format!("/r/{raw}/respond"))
        .with_cookies_from(&verified)
        .form([(answer.as_str(), "again"), ("consent", "on")])
        .await
        .assert_redirect_to(&format!("/r/{raw}"));
    assert_eq!(
        Submission::query()
            .filter(Submission::access_token_id.eq(token.id))
            .count()
            .await?,
        1
    );

    let _ = setup.org;
    Ok(())
}

#[laravel::test]
async fn submissions_need_consent(app: Application) -> laravel::Result<()> {
    let mail = mail::fake();
    let setup = organisation().await?;
    let (raw, _) = sent_link(&setup).await?;

    app.post(format!("/r/{raw}/code")).await;
    let code = last_code(&mail);
    let verified = app
        .post(format!("/r/{raw}/verify"))
        .form([("code", code.as_str())])
        .await;

    app.post(format!("/r/{raw}/respond"))
        .with_cookies_from(&verified)
        .form([("anything", "x")])
        .await
        .assert_status(422);

    Ok(())
}

#[laravel::test]
async fn revoked_and_unknown_links_show_closed_pages(app: Application) -> laravel::Result<()> {
    let setup = organisation().await?;
    let (raw, token) = sent_link(&setup).await?;
    let (id, now): (laravel::str::Uuid, laravel::time::Timestamp) = (token.id, laravel::now().into());
    db::query!("UPDATE access_tokens SET revoked_at = {now} WHERE id = {id}")
        .update()
        .await?;

    app.get(format!("/r/{raw}"))
        .await
        .assert_inertia()
        .component("links/Closed")
        .equals("reason", "revoked");
    app.get("/r/not-a-real-token")
        .await
        .assert_inertia()
        .component("links/Closed")
        .equals("reason", "invalid");
    app.post(format!("/r/{raw}/code")).await.assert_status(422);

    Ok(())
}
