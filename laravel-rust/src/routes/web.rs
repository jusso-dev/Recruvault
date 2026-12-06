use laravel::auth::{Authenticate, RedirectIfAuthenticated};
use laravel::http::middleware::{PreventRequestForgery, Throttle, ValidateSignature};
use laravel::prelude::*;

use crate::http::handlers::{
    landing, links, magic_links, organisations, passkeys, passwords, registrations, sessions, vault, verification,
};

pub fn routes(route: &mut Router) {
    route.get("/", landing::show);

    route.middleware(RedirectIfAuthenticated).group(|route| {
        route.get("/sign-in", sessions::create);
        route.post("/sign-in", sessions::store);
        route.get("/sign-up", registrations::create);
        route.post("/sign-up", registrations::store);
        route.get("/forgot-password", passwords::create);
        route.post("/forgot-password", passwords::store);
        route.get("/reset-password/{token}", passwords::edit);
        route.post("/reset-password", passwords::update);
        route.post("/magic-link", magic_links::store);
        route.post("/passkeys/challenge", passkeys::challenge);
        route.post("/passkeys/authenticate", passkeys::authenticate);
    });

    route.get("/r/{token}", links::show);
    route.post("/r/{token}/code", links::send_code);
    route.post("/r/{token}/verify", links::verify);
    route.get("/r/{token}/respond", links::respond);
    route
        .post("/r/{token}/respond", links::submit)
        .middleware(laravel::http::middleware::LimitUploads::megabytes(64));
    route.post("/r/{token}/draft", links::save_draft);
    route.get("/r/{token}/done", links::done);

    route.get("/setup", organisations::setup_page);
    route.get("/invite/{token}", organisations::invitation_page);

    route
        .get("/magic-link", magic_links::show)
        .middleware(ValidateSignature)
        .middleware(Throttle::per_minute(10).bucket("magic-link-open"));

    route.middleware(Authenticate).group(|route| {
        route.post("/sign-out", sessions::destroy);

        route.get("/verify-email", verification::notice);
        route
            .post("/verify-email", verification::store)
            .middleware(Throttle::per_minute(3).bucket("verification-resend"));
        route
            .get("/verify-email/{id}/{hash}", verification::verify)
            .middleware(Throttle::per_minute(6).bucket("verification-verify"));

        route.get("/account/passkeys", passkeys::index);
        route.post("/account/passkeys/options", passkeys::create);
        route.post("/account/passkeys", passkeys::store);
        route.delete("/account/passkeys/{id}", passkeys::destroy);

        route.post("/setup", organisations::setup);
        route.get("/onboarding", organisations::onboarding_page);
        route.post("/organisations", organisations::store);
        route.post("/invite/{token}", organisations::accept);

        route.post("/dashboard/settings/invitations", organisations::invite);
        route.delete("/dashboard/settings/invitations/{id}", organisations::revoke_invitation);
        route.patch("/dashboard/settings/members/{id}", organisations::update_member);
        route.delete("/dashboard/settings/members/{id}", organisations::remove_member);
        route.patch("/dashboard/settings", organisations::update_settings);
        route.post("/dashboard/settings/domain/verify", organisations::verify_domain);

        route.get("/vault/enroll", vault::enroll_page);
        route.post("/vault/enroll", vault::enroll);
        route.get("/vault/unlock", vault::unlock_page);
        route.post("/vault/unlock", vault::unlock);
        route.post("/vault/lock", vault::lock);
        route.get("/vault/waiting", vault::waiting);
        route.get("/vault/rotate", vault::rotate_page);
        route.post("/vault/rotate", vault::rotate);
        route.post("/vault/rotate/cancel", vault::cancel_rotation);
        route.post("/vault/legacy-migration", vault::migrate_legacy);
    });

    route
        .fallback(async || laravel::abort(404))
        .without_middleware::<PreventRequestForgery>();
}
