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

/// Submission metadata with must-have triage and integrity signals, filterable by triage.
fn triage_op() -> Value {
    let mut operation = op(
        "List submission metadata, must-have triage, and integrity signals",
        "submissions:read",
        "submissions",
    );
    operation["description"] = json!(
        "Each application carries `triage` ({status: no_criteria|meets|missing, criteria: [{kind, met, reason}]}) and `signals` ([{id, kind, severity: info|warn, explanation, status: open|reviewed|dismissed}]). Both assist a human reviewer: nothing is rejected, hidden, or ranked."
    );
    operation["parameters"] = json!([{
        "name": "triage", "in": "query", "required": false,
        "schema": { "type": "string", "enum": ["all", "meets", "missing"], "default": "all" },
        "description": "Narrow to applications that meet every must-have, or miss at least one."
    }]);
    operation
}

fn with_body(mut operation: Value, schema: Value) -> Value {
    operation["requestBody"] = json!({ "required": true, "content": { "application/json": { "schema": schema } } });
    operation
}

fn rfq_put() -> Value {
    with_body(
        op("Create or replace a role's BuyICT RFQ details", "roles:write", "rfq"),
        json!({
            "type": "object",
            "properties": {
                "isRfq": { "type": "boolean", "default": true },
                "buyerAgency": { "type": "string" },
                "closesAt": { "type": "string", "format": "date-time", "description": "UTC instant. Or send closesOn/closesTime in Canberra time." },
                "closesOn": { "type": "string", "format": "date", "description": "Closing date in Canberra (Australia/Sydney) time." },
                "closesTime": { "type": "string", "pattern": "^\\d{2}:\\d{2}$", "description": "Canberra time, 24-hour. Defaults to 23:59." },
                "maxCandidates": { "type": "integer", "minimum": 1, "maximum": 20 },
                "apsLevel": { "type": "string", "enum": crate::domain::rfq::APS_LEVELS },
                "clearance": { "type": "string" },
                "hoursTerm": { "type": "string" },
                "criteria": { "type": "array", "maxItems": 12, "items": { "type": "object", "required": ["text"], "properties": {
                    "id": { "type": "string", "format": "uuid" }, "text": { "type": "string" }, "wordLimit": { "type": "integer", "minimum": 1 }
                } } }
            }
        }),
    )
}

fn pricing_put() -> Value {
    with_body(
        op("Set a candidate's RFQ pricing pack", "submissions:write", "rfq"),
        json!({
            "type": "object",
            "required": ["payRate", "marginKind", "marginValue"],
            "properties": {
                "payRate": { "type": "string", "description": "Dollars, like \"85.50\". Stored as integer cents." },
                "rateUnit": { "type": "string", "enum": ["hour", "day"] },
                "marginKind": { "type": "string", "enum": ["percent", "amount"] },
                "marginValue": { "type": "string", "description": "A percentage (\"12.5\") or dollars (\"10.00\")." },
                "gstNote": { "type": "string" },
                "engagementEnd": { "type": "string", "format": "date" },
                "sharedWithCandidate": { "type": "boolean", "description": "Show the candidate their rate, margin, and end date (DMP2 transparency)." }
            }
        }),
    )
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
            "x-scopes": scopes::ALL.iter().map(|s| json!({ "scope": s, "description": scopes::description(s) })).collect::<Vec<_>>(),
            "schemas": representation_schemas()
        },
        "paths": {
            "/me/key": { "get": op("Describe the presented API key", "any", "keys") },
            "/requests": { "get": op("List roles", "roles:read", "roles"), "post": op("Create a role", "roles:write", "roles") },
            "/requests/{id}": { "get": op("Read a role", "roles:read", "roles"), "patch": op("Change a role's status, opportunityRef, or representationRequired", "roles:write", "roles") },
            "/requests/{id}/send": { "post": op("Send a role's secure link", "invitations:send", "roles") },
            "/requests/{id}/jd": { "post": op("Upload a job description (PDF or .docx)", "jd:write", "roles") },
            "/requests/{id}/nda": { "post": op("Upload an NDA (PDF or .docx)", "jd:write", "roles") },
            "/requests/{id}/submissions": { "get": triage_op() },
            "/submissions/{id}": { "patch": op("Move an application to a stage. Shortlist or later needs active representation consent (409 otherwise). Set holdCourtesy to delay a \"not progressing\" email by 24 hours", "submissions:write", "submissions") },
            "/match": { "post": op("Match opted-in candidates by opaque handle", "match:read", "matching") },
            "/reports/recruiter": { "get": op("Recruiter pipeline report, including candidates owed a response and reviewers holding things up", "reports:read", "reports") },
            "/me/profile": { "get": op("Read the discovery profile", "profile:read", "job seeker"), "patch": op("Update the discovery profile", "profile:write", "job seeker") },
            "/me/applications": { "get": op("List your applications", "applications:read", "job seeker") },
            "/me/documents": { "get": op("List career-document metadata", "documents:read", "job seeker") },
            "/automation-register": { "get": op("Read the APP 1.7 automated-decision register and latest disclosure", "register:read", "compliance") },
            "/requests/{id}/rfq": { "get": op("Read a role's BuyICT RFQ details, countdown, and slots used", "roles:read", "rfq"), "put": rfq_put() },
            "/submissions/{id}/pricing": { "get": op("Read a candidate's RFQ pricing pack (cents)", "submissions:read", "rfq"), "put": pricing_put() },
            "/requests/{id}/pool-suggestions": { "get": op("Opted-in talent pool candidates who may fit a role: shared preferences only, no identity", "match:read", "matching") },
            "/me/talent-pool": { "get": op("List organisations you allow to contact you about future roles", "profile:read", "job seeker") },
            "/me/clearance": { "get": op("Read the self-declared clearance record and lifecycle guidance", "profile:read", "job seeker"), "put": op("Save the self-declared clearance record", "profile:write", "job seeker") },
            "/requests/{id}/clearance": { "get": op("Read a role's clearance requirement and sponsorability", "roles:read", "roles"), "put": op("Set a role's clearance requirement and sponsor", "roles:write", "roles") },
            "/placements": { "get": op("List placement compliance records (amounts in cents, percentages in basis points)", "placements:read", "placements") },
            "/placements/{id}": { "get": op("Read a placement record and its margin schedule", "placements:read", "placements"), "patch": op("Update a placement record", "placements:write", "placements") },
            "/placements/{id}/margin-steps": { "post": op("Schedule a margin step-down", "placements:write", "placements") },
            "/margin-steps/{id}": { "patch": op("Confirm a margin step was applied", "placements:write", "placements") },
            "/submissions/{id}/signals": { "get": op("List an application's integrity signals", "submissions:read", "submissions") },
            "/submissions/{id}/signals/{signal}": { "patch": op("Mark a signal reviewed, or dismiss it with a note", "submissions:write", "submissions") },
            "/submissions/{id}/references": { "get": references_op() },
            "/timesheets": { "get": op("Timesheet approval status per placement and period (quantities only, no rates). Filter with ?period=YYYY-MM-DD (period end).", "timesheets:read", "timesheets") },
            "/me/timesheets": { "get": op("List your placements and their timesheet periods", "timesheets:write", "job seeker") },
            "/me/timesheets/{setupId}/{periodEnd}": { "put": op("Save a timesheet draft: {\"days\": [{\"date\", \"quantity\", \"note\"}]}", "timesheets:write", "job seeker") },
            "/me/timesheets/{setupId}/{periodEnd}/submit": { "post": op("Submit a timesheet for the client's approval", "timesheets:write", "job seeker") }
        }
    })
}

/// Right-to-represent fields on roles and submissions.
fn representation_schemas() -> Value {
    json!({
        "RoleRepresentation": {
            "type": "object",
            "description": "Fields on role resources. Send them on POST /requests or PATCH /requests/{id}.",
            "properties": {
                "opportunityRef": { "type": ["string", "null"], "maxLength": 64, "description": "The buyer's opportunity ID, such as BuyICT LH-08685. Trimmed and upper-cased." },
                "representationRequired": { "type": "boolean", "description": "Ask candidates for representation consent even without an opportunityRef." }
            }
        },
        "RepresentationStatus": {
            "type": "object",
            "description": "The `representation` field on submission resources.",
            "properties": {
                "required": { "type": "boolean" },
                "status": { "type": "string", "enum": ["active", "revoked", "expired", "missing"] },
                "duplicate": { "type": "boolean", "description": "Another representation exists for this opportunity. The other agency is never named." },
                "opportunityRef": { "type": ["string", "null"] },
                "grantedAt": { "type": ["string", "null"], "format": "date-time" },
                "expiresAt": { "type": ["string", "null"], "format": "date-time" }
            }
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
                if ["get", "post", "put", "patch", "delete"].contains(&method.as_str()) {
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
