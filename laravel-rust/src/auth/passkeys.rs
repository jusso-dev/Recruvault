//! Passkey sign-in and registration with webauthn-rs. Ceremony state lives in the session, and
//! credentials better-auth registered are imported from their stored COSE key, so existing users
//! keep their passkeys.

use std::str::FromStr;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use laravel::db;
use laravel::prelude::Session;
use serde_json::Value;
use webauthn_rs::prelude::*;
use webauthn_rs_core::proto::{AttestationMetadata, AuthenticatorTransport, UserVerificationPolicy};

use crate::models::{Passkey as PasskeyRow, User};

const REGISTRATION: &str = "passkey.registration";
const AUTHENTICATION: &str = "passkey.authentication";

fn webauthn() -> laravel::Result<Webauthn> {
    let app_url = &laravel::config().app.url;
    let origin = Url::parse(app_url).map_err(|_| laravel::Error::msg("APP_URL is not a valid URL."))?;
    let rp_id = origin
        .host_str()
        .ok_or_else(|| laravel::Error::msg("APP_URL has no host."))?
        .to_owned();

    WebauthnBuilder::new(&rp_id, &origin)
        .and_then(|builder| builder.rp_name("Recruvault").build())
        .map_err(|error| laravel::Error::msg(format!("Passkeys are misconfigured: {error}")))
}

fn ceremony_failed() -> laravel::Error {
    laravel::abort_with(422, "We couldn't verify that passkey. Please try again.")
}

/// Rebuilds a webauthn-rs passkey from a row, importing better-auth's base64 COSE key when the
/// row predates the Rust app.
pub fn row_to_passkey(row: &PasskeyRow) -> laravel::Result<Passkey> {
    if let Some(state) = &row.webauthn {
        return serde_json::from_value(state.clone()).map_err(|_| laravel::Error::msg("Stored passkey is unreadable."));
    }

    let cose_bytes = STANDARD
        .decode(&row.public_key)
        .map_err(|_| laravel::Error::msg("Stored passkey key is unreadable."))?;
    let cbor: serde_cbor_2::Value =
        serde_cbor_2::from_slice(&cose_bytes).map_err(|_| laravel::Error::msg("Stored passkey key is unreadable."))?;
    let cred = COSEKey::try_from(&cbor).map_err(|_| laravel::Error::msg("Stored passkey key is unsupported."))?;
    let cred_id = URL_SAFE_NO_PAD
        .decode(&row.credential_i_d)
        .map_err(|_| laravel::Error::msg("Stored passkey ID is unreadable."))?;
    let transports = row.transports.as_deref().filter(|t| !t.is_empty()).map(|t| {
        t.split(',')
            .filter_map(|t| AuthenticatorTransport::from_str(t).ok())
            .collect()
    });

    let credential = Credential {
        cred_id: cred_id.into(),
        cred,
        counter: row.counter.max(0) as u32,
        transports,
        // better-auth's default ceremony prefers verification, so imported keys can't demand it...
        user_verified: false,
        backup_eligible: row.device_type == "multiDevice",
        backup_state: row.backed_up,
        registration_policy: UserVerificationPolicy::Preferred,
        extensions: Default::default(),
        attestation: ParsedAttestation {
            data: ParsedAttestationData::None,
            metadata: AttestationMetadata::None,
        },
        attestation_format: AttestationFormat::None,
    };

    Ok(Passkey::from(credential))
}

fn credential_id(passkey: &Passkey) -> String {
    URL_SAFE_NO_PAD.encode(passkey.cred_id())
}

pub async fn for_user(user_id: &str) -> laravel::Result<Vec<PasskeyRow>> {
    PasskeyRow::query().filter(PasskeyRow::user_id.eq(user_id)).get().await
}

pub async fn start_registration(user: &User, session: &Session) -> laravel::Result<CreationChallengeResponse> {
    let existing = for_user(&user.id).await?;
    let exclude: Vec<CredentialID> = existing
        .iter()
        .filter_map(|row| row_to_passkey(row).ok())
        .map(|p| p.cred_id().clone())
        .collect();
    let handle = Uuid::new_v4();

    let (challenge, state) = webauthn()?
        .start_passkey_registration(handle, &user.email, &user.name, Some(exclude))
        .map_err(|_| ceremony_failed())?;
    session.put(REGISTRATION, state);

    Ok(challenge)
}

pub async fn finish_registration(
    user: &User,
    session: &Session,
    credential: RegisterPublicKeyCredential,
    name: Option<String>,
) -> laravel::Result<PasskeyRow> {
    let state: PasskeyRegistration = session.pull(REGISTRATION).ok_or_else(ceremony_failed)?;
    let passkey = webauthn()?
        .finish_passkey_registration(&credential, &state)
        .map_err(|_| ceremony_failed())?;

    let id = laravel::str::random(32);
    let credential_id = credential_id(&passkey);
    let public_key = STANDARD.encode(serde_cbor_2::to_vec(passkey.get_public_key()).unwrap_or_default());
    let state = serde_json::to_value(&passkey).map_err(laravel::Error::from)?;
    let user_id = &user.id;
    let now: laravel::time::Timestamp = laravel::now().into();

    let inserted = db::query!(
        "INSERT INTO passkey (id, name, public_key, user_id, credential_i_d, counter, device_type, backed_up, transports, created_at, webauthn)
         VALUES ({id}, {name}, {public_key}, {user_id}, {credential_id}, 0, 'multiDevice', false, '', {now}, {state})"
    )
    .insert()
    .await;

    // A credential already on any account must never be registered again...
    if let Err(error) = inserted {
        if db::is_unique_violation(&error) {
            return Err(laravel::abort_with(422, "That passkey is already registered."));
        }
        return Err(error);
    }

    PasskeyRow::find(id)
        .await?
        .ok_or_else(|| laravel::Error::msg("Passkey vanished after insert."))
}

/// Starts a usernameless sign-in: the browser offers any passkey it holds for this site.
pub fn start_authentication(session: &Session) -> laravel::Result<RequestChallengeResponse> {
    let (challenge, state) = webauthn()?
        .start_discoverable_authentication()
        .map_err(|_| ceremony_failed())?;
    session.put(AUTHENTICATION, state);

    Ok(challenge)
}

/// Verifies the assertion, advances the stored counter, and returns the passkey's user.
pub async fn finish_authentication(session: &Session, credential: PublicKeyCredential) -> laravel::Result<User> {
    let state: DiscoverableAuthentication = session.pull(AUTHENTICATION).ok_or_else(ceremony_failed)?;
    let presented = URL_SAFE_NO_PAD.encode::<&[u8]>(credential.raw_id.as_slice());

    let row = PasskeyRow::query()
        .filter(PasskeyRow::credential_i_d.eq(presented))
        .first()
        .await?
        .ok_or_else(ceremony_failed)?;
    let mut passkey = row_to_passkey(&row)?;

    let result = webauthn()?
        .finish_discoverable_authentication_v2(&credential, state, &passkey)
        .map_err(|_| ceremony_failed())?;

    // A counter that didn't advance may mean a cloned authenticator...
    if result.counter() > 0 && result.counter() <= row.counter.max(0) as u32 {
        return Err(ceremony_failed());
    }

    passkey.update_credential(&result);
    let (id, counter) = (&row.id, result.counter() as i32);
    let state: Value = serde_json::to_value(&passkey).map_err(laravel::Error::from)?;
    db::query!("UPDATE passkey SET counter = {counter}, webauthn = {state} WHERE id = {id}")
        .update()
        .await?;

    User::query()
        .filter(User::id.eq(row.user_id.as_str()) & User::erased_at.is_null())
        .first()
        .await?
        .ok_or_else(ceremony_failed)
}

pub async fn destroy(user: &User, passkey_id: &str) -> laravel::Result<bool> {
    let user_id = &user.id;
    Ok(
        db::query!("DELETE FROM passkey WHERE id = {passkey_id} AND user_id = {user_id}")
            .delete()
            .await?
            > 0,
    )
}
