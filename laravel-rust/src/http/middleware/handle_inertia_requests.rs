use laravel::inertia::{self, Props, props};
use laravel::prelude::*;

use crate::models::User;

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let user: Option<User> = request.user().await?;
        let auth = user.map(|user| {
            serde_json::json!({
                "id": user.id,
                "name": user.name,
                "email": user.email,
                "accountType": user.account_type,
                "emailVerified": user.email_verified,
            })
        });

        let session = request.session().ok();
        Ok(props! {
            name => laravel::config().app.name.clone(),
            auth => auth,
            status => session.as_ref().and_then(|session| session.get::<String>("status")),
            actionError => session.as_ref().and_then(|session| session.get::<String>("action_error")),
        })
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }

    /// Workspace pages carry decrypted career records, so the back button mustn't restore them
    /// after sign-out.
    fn configure(&self, config: inertia::Config) -> inertia::Config {
        config.encrypt_history(true)
    }
}
