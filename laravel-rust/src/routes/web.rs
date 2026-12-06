use laravel::auth::{Authenticate, RedirectIfAuthenticated};
use laravel::http::middleware::{PreventRequestForgery, Throttle, ValidateSignature};
use laravel::prelude::*;

use crate::http::handlers::clearance;
use crate::http::handlers::talent_pool;
use crate::http::handlers::{
    api_keys, audit_trail, backups, dashboard, documents, exports, integrations, job_alerts, landing, links,
    magic_links, organisations, passkeys, passwords, registrations, rfq, roles, seeker, sessions, submissions, vault,
    verification, wallet,
};
use crate::http::handlers::{automation_disclosures, automation_register};
use crate::http::handlers::{courtesy_settings, submission_feedback};
use crate::http::handlers::{
    labour_hire_licences, placement_exports, placement_margin_steps, placement_shares, placements,
};
use crate::http::handlers::{must_haves, submission_signals};
use crate::http::handlers::{referee_links, referees, reference_requests, reference_templates};
use crate::http::handlers::{representation_consents, role_representation};
use crate::http::handlers::{
    timesheet_approvals, timesheet_board, timesheet_exports, timesheet_reminders, timesheet_revisions,
    timesheet_setups, timesheet_submissions, timesheets,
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

    route.get("/ref/done", referee_links::done);
    route.get("/ref/{token}", referee_links::show);
    route.post("/ref/{token}/code", referee_links::send_code);
    route.post("/ref/{token}/verify", referee_links::verify);
    route.get("/ref/{token}/respond", referee_links::respond);
    route.post("/ref/{token}/respond", referee_links::submit);
    route.post("/ref/{token}/decline", referee_links::decline);
    route.get("/t/{token}", timesheet_approvals::show);
    route.post("/t/{token}", timesheet_approvals::update);

    route.get("/setup", organisations::setup_page);
    route.get("/documents/{id}/view", documents::show);
    route.get("/account-deleted", wallet::deleted);
    route.get("/invite/{token}", organisations::invitation_page);

    // The emailed one-click renewal: the signature is the proof, so no sign-in is needed.
    route
        .get("/talent-pool/{id}/renew", talent_pool::renewal_page)
        .middleware(ValidateSignature);
    route
        .post("/talent-pool/{id}/renew", talent_pool::renew)
        .middleware(ValidateSignature)
        .middleware(Throttle::per_minute(10).bucket("talent-pool-renew"));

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

        route.get("/dashboard", dashboard::index);
        route.get("/dashboard/requests/new", roles::create);
        route
            .post("/dashboard/requests", roles::store)
            .middleware(laravel::http::middleware::LimitUploads::megabytes(32));
        route.get("/dashboard/requests/{id}", roles::show);
        route.patch("/dashboard/requests/{id}", roles::update);
        route.post("/dashboard/requests/{id}/links", roles::send);
        route.delete("/dashboard/links/{id}", roles::revoke_link);
        route.delete("/dashboard/templates/{id}", roles::destroy_template);
        route.get("/dashboard/requests/{role}/submissions/{id}", submissions::show);
        route.patch("/dashboard/submissions/{id}", submissions::update);
        route.delete("/dashboard/submissions/{id}", submissions::destroy);
        route.post("/dashboard/submissions/{id}/shares", submissions::share);
        route.delete("/dashboard/submissions/{id}/shares/{user}", submissions::unshare);
        route.get("/dashboard/settings", organisations::settings_page);
        route.get("/dashboard/audit", audit_trail::index);
        route.get("/dashboard/job-alerts", job_alerts::index);
        route.get("/dashboard/integrations", integrations::org);
        route.get("/integrations", integrations::seeker);
        route.get("/overview", seeker::overview);
        route.get("/documents", seeker::documents);
        route.get("/wallet", seeker::wallet);
        route.get("/roles", seeker::roles);
        route.put("/job-alerts", seeker::update_alerts);
        route.put("/dashboard/job-alerts", job_alerts::update);
        route.post("/dashboard/settings/invitations", organisations::invite);
        route.delete("/dashboard/settings/invitations/{id}", organisations::revoke_invitation);
        route.patch("/dashboard/settings/members/{id}", organisations::update_member);
        route.delete("/dashboard/settings/members/{id}", organisations::remove_member);
        route.patch("/dashboard/settings", organisations::update_settings);
        route.post("/dashboard/settings/domain/verify", organisations::verify_domain);
        route.put("/dashboard/settings/backups", backups::update);
        route
            .post("/dashboard/settings/backups/runs", backups::store)
            .middleware(Throttle::per_minute(2).bucket("backup-run"));

        route.post("/wallet/items", wallet::store_item);
        route.delete("/wallet/items/{id}", wallet::destroy_item);
        route
            .post("/wallet/documents", wallet::store_document)
            .middleware(laravel::http::middleware::LimitUploads::megabytes(16));
        route.delete("/wallet/documents/{id}", wallet::destroy_document);
        route.delete("/wallet/shares/{id}", wallet::revoke_share);
        route.post("/roles/{id}/save", wallet::toggle_saved_role);
        route.post("/applications/{id}/withdraw", wallet::withdraw);
        route.patch("/wallet/discovery", wallet::update_discovery);
        route.post("/account/erase", wallet::erase);

        route.post("/dashboard/api-keys", api_keys::store_org);
        route.post("/dashboard/api-keys/{id}/rotate", api_keys::rotate_org);
        route.delete("/dashboard/api-keys/{id}", api_keys::destroy_org);
        route.post("/integrations/api-keys", api_keys::store_candidate);
        route.post("/integrations/api-keys/{id}/rotate", api_keys::rotate_candidate);
        route.delete("/integrations/api-keys/{id}", api_keys::destroy_candidate);

        route.get("/wallet/documents/{id}/view", documents::show_wallet);
        route.get("/dashboard/requests/{id}/export", exports::show);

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

        route.patch("/dashboard/requests/{id}/representation", role_representation::update);
        route.delete("/representation-consents/{id}", representation_consents::destroy);
        route.get("/dashboard/settings/automation", automation_register::index);
        route.post("/dashboard/settings/automation/entries", automation_register::store);
        route.patch(
            "/dashboard/settings/automation/entries/{id}",
            automation_register::update,
        );
        route.delete(
            "/dashboard/settings/automation/entries/{id}",
            automation_register::destroy,
        );
        route.post(
            "/dashboard/settings/automation/disclosures",
            automation_disclosures::store,
        );
        route.put("/dashboard/requests/{id}/rfq", rfq::details::update);
        route.get("/dashboard/requests/{id}/rfq-pack", rfq::packs::show);
        route.get("/dashboard/submissions/{id}/rfq", rfq::workspaces::show);
        route.put(
            "/dashboard/submissions/{id}/rfq/criteria/{criterion}",
            rfq::responses::update,
        );
        route.post(
            "/dashboard/submissions/{id}/rfq/criteria/{criterion}/sign-off",
            rfq::sign_offs::store,
        );
        route.put("/dashboard/submissions/{id}/rfq/pricing", rfq::pricing::update);
        route.post(
            "/dashboard/submissions/{id}/rfq/pricing/share",
            rfq::pricing_shares::store,
        );
        route.delete(
            "/dashboard/submissions/{id}/rfq/pricing/share",
            rfq::pricing_shares::destroy,
        );
        route.get("/dashboard/rfq-answers", rfq::answers::index);
        route.post("/dashboard/rfq-answers", rfq::answers::store);
        route.delete("/dashboard/rfq-answers/{id}", rfq::answers::destroy);
        route.post("/talent-pool", talent_pool::store);
        route.patch("/talent-pool/{id}", talent_pool::update);
        route.delete("/talent-pool/{id}", talent_pool::destroy);
        route.post("/dashboard/requests/{id}/pool-suggestions", talent_pool::refresh);
        route.post("/dashboard/pool-suggestions/{id}/invitations", talent_pool::invite);
        route.delete("/dashboard/pool-suggestions/{id}", talent_pool::dismiss);
        route.put("/wallet/clearance", clearance::update);
        route.delete("/wallet/clearance", clearance::destroy);
        route.put("/dashboard/requests/{id}/clearance", clearance::update_requirement);
        route.post("/dashboard/submissions/{id}/clearance-attestation", clearance::attest);
        route.get("/dashboard/placements", placements::index);
        route.get("/dashboard/placements/export", placement_exports::show);
        route.get("/dashboard/placements/{id}", placements::show);
        route.patch("/dashboard/placements/{id}", placements::update);
        route.post("/dashboard/placements/{id}/margin-steps", placement_margin_steps::store);
        route.patch("/dashboard/margin-steps/{id}", placement_margin_steps::update);
        route.delete("/dashboard/margin-steps/{id}", placement_margin_steps::destroy);
        route.post("/dashboard/placements/{id}/share", placement_shares::store);
        route.post("/dashboard/labour-hire-licences", labour_hire_licences::store);
        route.delete("/dashboard/labour-hire-licences/{id}", labour_hire_licences::destroy);
        route.put("/dashboard/requests/{id}/must-haves", must_haves::update);
        route.patch(
            "/dashboard/submissions/{id}/signals/{signal}",
            submission_signals::update,
        );
        route.put("/dashboard/settings/courtesy", courtesy_settings::update);
        route.post("/dashboard/submissions/{id}/feedback", submission_feedback::store);
        route.post(
            "/dashboard/submissions/{id}/reference-requests",
            reference_requests::store,
        );
        route.get("/dashboard/settings/reference-questions", reference_templates::edit);
        route.put("/dashboard/settings/reference-questions", reference_templates::update);
        route.delete("/dashboard/settings/reference-questions", reference_templates::destroy);
        route.get("/applications/{id}/referees", referees::index);
        route.post("/applications/{id}/referees", referees::store);
        route.delete("/referees/{id}", referees::destroy);
        route.get("/dashboard/timesheets", timesheet_board::index);
        route.get("/dashboard/timesheets/export", timesheet_exports::show);
        route.post("/dashboard/timesheets/reminders", timesheet_reminders::store);
        route.put("/dashboard/submissions/{id}/timesheet-setup", timesheet_setups::update);
        route.get("/timesheets", timesheets::index);
        route.get("/timesheets/{setup}", timesheets::show);
        route.put("/timesheets/{setup}/{period}", timesheets::update);
        route.post("/timesheets/{setup}/{period}/submission", timesheet_submissions::store);
        route.post("/timesheets/{setup}/{period}/revisions", timesheet_revisions::store);
    });

    route
        .fallback(async || laravel::abort(404))
        .without_middleware::<PreventRequestForgery>();
}
