//! Generating a privacy-policy disclosure from the automation register. Each generation is a new,
//! hashed snapshot; earlier versions are never changed.

use laravel::inertia;
use laravel::prelude::*;

use crate::access::guards;
use crate::domain::automation_register;
use crate::models::User;

pub async fn store(Authenticated(user): Authenticated<User>) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), None).await?;
    let disclosure = automation_register::generate_disclosure(&ctx).await?;
    inertia::flash("toast", format!("Disclosure version {} generated.", disclosure.version))?;
    Ok(Redirect::back())
}
