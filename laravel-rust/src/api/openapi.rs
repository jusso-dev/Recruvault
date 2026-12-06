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

/// Reference checks expose status and answers; referee contact details are never returned.
fn references_op() -> Value {
    let mut operation = op(
        "Read reference-check status and responses",
        "references:read",
        "references",
    );
    operation["description"] = json!(
        "Referees the candidate nominated for this application, with status (requested, opened, verified, responded, declined, withdrawn, expired), integrity flags worded \"Worth checking\", and answers when they have responded. Referee email addresses and phone numbers are never returned by any endpoint."
    );
    operation["responses"]["200"] = json!({
        "description": "OK",
        "content": { "application/json": { "schema": {
            "type": "object",
            "properties": {
                "submissionId": { "type": "string", "format": "uuid" },
                "requested": { "type": "boolean" },
                "requestedAt": { "type": ["string", "null"], "format": "date-time" },
                "referees": { "type": "array", "items": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "string", "format": "uuid" },
                        "name": { "type": "string" },
                        "relationship": { "type": "string" },
                        "organisation": { "type": "string" },
                        "status": { "type": "string", "enum": ["requested", "opened", "verified", "responded", "declined", "withdrawn", "expired"] },
                        "flags": { "type": "array", "items": { "type": "string" } },
                        "responses": { "type": ["array", "null"], "items": { "type": "object", "properties": {
                            "key": { "type": "string" }, "label": { "type": "string" }, "answer": { "type": ["string", "null"] }
                        } } }
                    }
                } }
            }
        } } }
    });
    operation["responses"]["404"] = json!({ "description": "Not found, or not visible to this caller." });
    operation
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
            "/me/documents": { "get": op("List career-document metadata", "documents:read", "job seeker") },
            "/submissions/{id}/references": { "get": references_op() }
        }
    })
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A same-origin, script-free reference page built from the spec, so it can run under a strict
/// policy and can't be framed.
pub fn reference_page() -> laravel::http::Response {
    use laravel::prelude::IntoResponse;

    let spec = document();
    let title = escape(spec["info"]["title"].as_str().unwrap_or("Recruvault API"));
    let description = escape(spec["info"]["description"].as_str().unwrap_or_default());
    let mut rows = String::new();
    if let Some(paths) = spec["paths"].as_object() {
        for (path, methods) in paths {
            for (method, operation) in methods.as_object().into_iter().flatten() {
                if ["get", "post", "patch", "delete"].contains(&method.as_str()) {
                    rows.push_str(&format!(
                        "<tr><td><code>{}</code></td><td><code>{}</code></td><td>{}</td></tr>",
                        escape(&method.to_uppercase()),
                        escape(path),
                        escape(operation["summary"].as_str().unwrap_or_default()),
                    ));
                }
            }
        }
    }
    let html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\" />\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n  <title>{title}</title>\n</head>\n<body>\n  <h1>{title}</h1>\n  <p>{description}</p>\n  <p>Machine-readable spec: <a href=\"/api/v1/openapi.json\">openapi.json</a></p>\n  <table>\n    <thead><tr><th>Method</th><th>Path</th><th>Summary</th></tr></thead>\n    <tbody>{rows}</tbody>\n  </table>\n</body>\n</html>"
    );
    let mut response = html.into_response();
    let headers = response.headers_mut();
    for (name, value) in [
        ("content-type", "text/html; charset=utf-8"),
        ("cache-control", "no-store"),
        ("x-frame-options", "DENY"),
        (
            "content-security-policy",
            "default-src 'none'; style-src 'none'; script-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    ] {
        headers.insert(name, value.parse().expect("static header"));
    }
    response
}
