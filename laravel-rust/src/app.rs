use laravel::foundation::ApplicationBuilder;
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
        })
        .with_middleware(|middleware, _| {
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
