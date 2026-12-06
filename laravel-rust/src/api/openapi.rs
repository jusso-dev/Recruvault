//! The OpenAPI document served at `/api/v1/openapi.json`, kept with the routes it describes.

use serde_json::{Value, json};

use crate::api::scopes;

fn op(summary: &str, scope: &str, tag: &str) -> Value {
    json!({
        "summary": summary,
        "tags": [tag],
        "security": [{ "bearerAuth": [] }],
        "x-required-scope": scope,
        "responses": {
            "200": { "description": "OK" },
            "401": { "description": "Invalid, expired, or revoked API key." },
            "403": { "description": "Scope, role, verification, or encryption state does not allow this." },
            "429": { "description": "Rate limited. See Retry-After." }
        }
    })
}

pub fn document() -> Value {
    let app_url = laravel::config().app.url.trim_end_matches('/').to_owned();
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Recruvault API",
            "version": "1.0.0",
            "description": "Role-aware REST API. Organisation keys inherit the creator's live role; job-seeker keys reach only the owner's record. Each key carries explicit scopes."
        },
        "servers": [{ "url": format!("{app_url}/api/v1") }],
        "components": {
            "securitySchemes": { "bearerAuth": { "type": "http", "scheme": "bearer", "description": "An `rv_` API key." } },
            "x-scopes": scopes::ALL.iter().map(|s| json!({ "scope": s, "description": scopes::description(s) })).collect::<Vec<_>>()
        },
        "paths": {
            "/me/key": { "get": op("Describe the presented API key", "any", "keys") },
            "/requests": { "get": op("List roles", "roles:read", "roles"), "post": op("Create a role", "roles:write", "roles") },
            "/requests/{id}": { "get": op("Read a role", "roles:read", "roles"), "patch": op("Change a role's status", "roles:write", "roles") },
            "/requests/{id}/send": { "post": op("Send a role's secure link", "invitations:send", "roles") },
            "/requests/{id}/jd": { "post": op("Upload a job description (PDF or .docx)", "jd:write", "roles") },
            "/requests/{id}/nda": { "post": op("Upload an NDA (PDF or .docx)", "jd:write", "roles") },
            "/requests/{id}/submissions": { "get": op("List submission metadata", "submissions:read", "submissions") },
            "/submissions/{id}": { "patch": op("Move an application to a stage", "submissions:write", "submissions") },
            "/match": { "post": op("Match opted-in candidates by opaque handle", "match:read", "matching") },
            "/reports/recruiter": { "get": op("Recruiter pipeline report", "reports:read", "reports") },
            "/me/profile": { "get": op("Read the discovery profile", "profile:read", "job seeker"), "patch": op("Update the discovery profile", "profile:write", "job seeker") },
            "/me/applications": { "get": op("List your applications", "applications:read", "job seeker") },
            "/me/documents": { "get": op("List career-document metadata", "documents:read", "job seeker") }
        }
    })
}
