use laravel::foundation::ApplicationBuilder;
use laravel::prelude::IntoResponse;
use laravel::{Application, inertia};

use crate::access::guards::Denied;
use crate::auth::users::Users;
use crate::crypto::unlock::share_vault_unlock;
use crate::http::capture_request_meta;

use crate::http::middleware::{HandleInertiaRequests, example_middleware};
use crate::routes;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(migrations())
        .booted(async |_| {
            let env = crate::config::production::ProductionEnv::current();
            let problems = env.problems();
            if env.is_production() && !problems.is_empty() {
                let names: Vec<&str> = problems.iter().map(|(name, _)| *name).collect();
                return Err(laravel::Error::msg(format!(
                    "The production environment is not safe to start. Run `env:check` for details. Problems with: {}",
                    names.join(", ")
                )));
            }
            Ok(())
        })
        .with_schema(laravel::db::schema!("database/schema"))
        .with_auth(|auth, _| {
            auth.session::<Users>();
        })
        .with_routing(|routing, _| {
            routing
                .web(routes::web::routes)
                .api(routes::api::routes)
                .channels(routes::channels::routes)
                .health("/up");
        })
        .with_errors(|errors, _| {
            // A page visit that hits a guard goes to the step that fixes it; API and form
            // requests keep the status and message.
            errors.render(|denied: &Denied, request, _| {
                if request.method() != laravel::http::Method::GET || request.wants_json() {
                    return None;
                }
                let path = request.uri().path_and_query().map_or(request.path(), |p| p.as_str());
                denied.redirect_for(path).map(laravel::prelude::Redirect::to)
            });
            // A rejected form action returns to its page with the reason as a toast, as the
            // TypeScript server actions did. Field validation errors keep Inertia's own handling.
            errors.respond(|response, error, request| {
                let status = response.status().as_u16();
                let inertia_form =
                    request.header("X-Inertia").is_some() && request.method() != laravel::http::Method::GET;
                let field_errors = error.is::<laravel::validation::InvalidInput>();
                if !inertia_form || !(400..500).contains(&status) || field_errors {
                    return response;
                }
                let message = if status == 419 {
                    "The page expired. Please try again.".to_owned()
                } else {
                    error.to_string()
                };
                laravel::prelude::Redirect::back()
                    .status(303)
                    .with("action_error", message)
                    .into_response()
            });
        })
        .with_middleware(|middleware, _| {
            // The TLS-terminating proxy in front of the app, e.g. "172.16.0.0/12" or "*". Without
            // it, URLs and cookies behind a proxy would be generated for plain HTTP.
            let proxies: Vec<String> = std::env::var("TRUSTED_PROXIES")
                .unwrap_or_default()
                .split(',')
                .map(|p| p.trim().to_owned())
                .filter(|p| !p.is_empty())
                .collect();
            if !proxies.is_empty() {
                middleware.trust_proxies(proxies);
            }
            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests))
                    .append(capture_request_meta)
                    .append(share_vault_unlock)
                    .append(example_middleware);
            });
        })
}

pub fn create() -> Application {
    configure().create()
}
