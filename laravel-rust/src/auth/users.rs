use laravel::auth::UserProvider;
use laravel::db;
use laravel::hash::PasswordHash;
use scrypt::Params;
use subtle::ConstantTimeEq;
use unicode_normalization::UnicodeNormalization;

use crate::models::User;

/// Finds Recruvault users for the session guard. Erased accounts are never found, so their
/// tombstones can't sign in or stay signed in.
pub struct Users;

#[laravel::container::singleton]
async fn users() -> laravel::Result<Users> {
    Ok(Users)
}

impl UserProvider for Users {
    type User = User;

    async fn find(&self, id: &String) -> laravel::Result<Option<User>> {
        User::query()
            .filter(User::id.eq(id.as_str()) & User::erased_at.is_null())
            .first()
            .await
    }

    async fn find_for_login(&self, email: &str) -> laravel::Result<Option<User>> {
        let email = email.trim().to_lowercase();
        User::query()
            .filter(User::email.eq(email) & User::erased_at.is_null())
            .first()
            .await
    }

    async fn update_password(&self, user: &User, password: &PasswordHash) -> laravel::Result<()> {
        let id = &user.id;
        let now = laravel::now();
        db::query!("UPDATE \"user\" SET password = {password}, updated_at = {now} WHERE id = {id}")
            .update()
            .await?;
        Ok(())
    }

    async fn update_remember_token(&self, user: &User, token: &str) -> laravel::Result<()> {
        let id = &user.id;
        db::query!("UPDATE \"user\" SET remember_token = {token} WHERE id = {id}")
            .update()
            .await?;
        Ok(())
    }

    async fn mark_email_as_verified(&self, user: &User) -> laravel::Result<()> {
        let id = &user.id;
        let now = laravel::now();
        db::query!("UPDATE \"user\" SET email_verified = true, updated_at = {now} WHERE id = {id}")
            .update()
            .await?;
        Ok(())
    }
}

/// Whether a stored hash came from better-auth: hex salt, a colon, then a 64-byte hex key.
pub fn is_better_auth_hash(hash: &str) -> bool {
    hash.split_once(':')
        .is_some_and(|(salt, key)| !salt.is_empty() && key.len() == 128 && key.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Verifies a better-auth scrypt hash (N=16384, r=16, p=1, 64-byte key, NFKC password; the salt
/// is the hex string's bytes, not its decoded value).
pub async fn check_better_auth_hash(password: &str, hash: &str) -> bool {
    let Some((salt, key)) = hash.split_once(':') else {
        return false;
    };
    let Ok(expected) = hex::decode(key) else { return false };
    let (password, salt) = (password.nfkc().collect::<String>(), salt.to_owned());

    let derived = tokio::task::spawn_blocking(move || {
        let params = Params::new(14, 16, 1).expect("better-auth scrypt parameters are valid");
        let mut derived = [0u8; 64];
        scrypt::scrypt(password.as_bytes(), salt.as_bytes(), &params, &mut derived)
            .ok()
            .map(|_| derived)
    })
    .await
    .ok()
    .flatten();

    derived.is_some_and(|derived| expected.len() == 64 && bool::from(derived.ct_eq(&expected)))
}

/// Upgrades a migrated better-auth hash to bcrypt once the password checks, so the session guard's
/// own bcrypt check takes over. A wrong password leaves the hash alone.
pub async fn upgrade_legacy_password(email: &str, password: &str) -> laravel::Result<()> {
    let Some(user) = Users.find_for_login(email).await? else {
        return Ok(());
    };
    let Some(stored) = user.password.as_ref().map(PasswordHash::as_str) else {
        return Ok(());
    };

    if is_better_auth_hash(stored) && check_better_auth_hash(password, stored).await {
        Users
            .update_password(&user, &laravel::hash::make(password).await?)
            .await?;
    }

    Ok(())
}
