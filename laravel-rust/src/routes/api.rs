use laravel::cookie::EncryptCookies;
use laravel::http::middleware::LimitUploads;
use laravel::prelude::*;
use laravel::session::StartSession;
use serde_json::json;

use crate::http::handlers::{
    api_clearance, api_documents, api_placements, api_timesheets, api_v1, health, rfq, webhooks,
};

pub fn routes(route: &mut Router) {
    route.get("/health", health::show);
    route.post("/webhooks/resend", webhooks::resend);

    // A browser on the dashboard may call v1 with its session instead of a key, as the TypeScript
    // API allowed, so this group starts the session; session calls get CSRF protection.
    route
        .prefix("/v1")
        .middleware(EncryptCookies::default())
        .middleware(StartSession)
        .middleware(crate::http::api_csrf)
        .middleware(crate::http::capture_request_meta)
        .middleware(crate::crypto::unlock::share_vault_unlock)
        .group(|route| {
            route.get("/openapi.json", async || Json(crate::api::openapi::document()));
            route.get("/docs", async || crate::api::openapi::reference_page());
            route.get("/me/key", api_v1::my_key);
            route.get("/me/profile", api_v1::show_profile);
            route.patch("/me/profile", api_v1::update_profile);
            route.get("/me/applications", api_v1::my_applications);
            route.get("/me/documents", api_v1::my_documents);

            route.get("/requests", api_v1::list_roles);
            route.post("/requests", api_v1::create_role);
            route.get("/requests/{id}", api_v1::show_role);
            route.patch("/requests/{id}", api_v1::update_role);
            route.post("/requests/{id}/send", api_v1::send_role);
            route
                .post("/requests/{id}/jd", api_documents::upload_jd)
                .middleware(LimitUploads::megabytes(16));
            route
                .post("/requests/{id}/nda", api_documents::upload_nda)
                .middleware(LimitUploads::megabytes(16));
            route.get("/requests/{id}/submissions", api_v1::role_submissions);
            route.patch("/submissions/{id}", api_v1::update_submission);
            route.post("/match", api_v1::match_candidates);
            route.get("/reports/recruiter", api_v1::recruiter_report);
            route.get("/automation-register", api_v1::automation_register);
            route.get("/requests/{id}/rfq", rfq::api::show);
            route.put("/requests/{id}/rfq", rfq::api::update);
            route.get("/submissions/{id}/pricing", rfq::api::show_pricing);
            route.put("/submissions/{id}/pricing", rfq::api::update_pricing);
            route.get("/requests/{id}/pool-suggestions", api_v1::pool_suggestions);
            route.get("/me/talent-pool", api_v1::my_talent_pool);
            route.get("/me/clearance", api_clearance::show);
            route.put("/me/clearance", api_clearance::update);
            route.get("/requests/{id}/clearance", api_clearance::show_requirement);
            route.put("/requests/{id}/clearance", api_clearance::update_requirement);
            route.get("/placements", api_placements::index);
            route.get("/placements/{id}", api_placements::show);
            route.patch("/placements/{id}", api_placements::update);
            route.post("/placements/{id}/margin-steps", api_placements::store_step);
            route.patch("/margin-steps/{id}", api_placements::update_step);
            route.get("/submissions/{id}/signals", api_v1::submission_signals);
            route.patch("/submissions/{id}/signals/{signal}", api_v1::update_submission_signal);
            route.get("/submissions/{id}/references", api_v1::submission_references);
            route.get("/timesheets", api_timesheets::index);
            route.get("/me/timesheets", api_timesheets::my_index);
            route.put("/me/timesheets/{setup}/{period}", api_timesheets::my_store);
            route.post("/me/timesheets/{setup}/{period}/submit", api_timesheets::my_submit);
        });

    route.fallback(async || (StatusCode::NOT_FOUND, Json(json!({ "error": "Not found." }))));
}
