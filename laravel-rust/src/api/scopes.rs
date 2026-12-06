//! Explicit API key capabilities. A key never exceeds its creator's live role, and `legacy:full`
//! is only the migration snapshot of keys that already had the creator's full role.

use laravel::time::{SignedDuration, Timestamp};

pub const LEGACY_SCOPE: &str = "legacy:full";

pub const ALL: [&str; 18] = [
    "reports:read",
    "roles:read",
    "roles:write",
    "jd:write",
    "invitations:send",
    "submissions:read",
    "submissions:write",
    "profile:read",
    "profile:write",
    "documents:read",
    "applications:read",
    "match:read",
    "register:read",
    "placements:read",
    "placements:write",
    "references:read",
    "timesheets:read",
    "timesheets:write",
];

pub const ORG: [&str; 13] = [
    "reports:read",
    "roles:read",
    "roles:write",
    "jd:write",
    "invitations:send",
    "submissions:read",
    "submissions:write",
    "match:read",
    "register:read",
    "placements:read",
    "placements:write",
    "references:read",
    "timesheets:read",
];
pub const CANDIDATE: [&str; 5] = [
    "profile:read",
    "profile:write",
    "documents:read",
    "applications:read",
    "timesheets:write",
];

/// Read-only reporting keys for common agent tasks.
pub const REPORTING: [&str; 2] = ["reports:read", "roles:read"];
pub const CANDIDATE_READ: [&str; 3] = ["profile:read", "documents:read", "applications:read"];

/// Scopes whose every use is written to the audit trail with the key ID.
pub const AUDITED: [&str; 11] = [
    "roles:write",
    "jd:write",
    "invitations:send",
    "submissions:read",
    "submissions:write",
    "profile:write",
    "match:read",
    "placements:read",
    "placements:write",
    "references:read",
    "timesheets:write",
];

pub fn description(scope: &str) -> &'static str {
    match scope {
        "reports:read" => "Read recruiter reports",
        "roles:read" => "List and read roles",
        "roles:write" => "Create roles and change their status",
        "jd:write" => "Upload job descriptions and NDAs",
        "invitations:send" => "Send secure links (outbound email)",
        "submissions:read" => "Export submission metadata",
        "submissions:write" => "Change application status",
        "profile:read" => "Read discovery profile",
        "profile:write" => "Change discovery profile",
        "documents:read" => "Read career-document metadata",
        "applications:read" => "Read applications",
        "match:read" => "Match candidates",
        "register:read" => "Read the automated-decision register",
        "placements:read" => "Read placement compliance records",
        "placements:write" => "Change placement records and margin schedules",
        "references:read" => "Read reference-check status and responses (never referee contact details)",
        "timesheets:read" => "Read timesheet approval status",
        "timesheets:write" => "Enter and submit your own timesheets",
        _ => "",
    }
}

pub const DEFAULT_TTL_DAYS: i64 = 90;
pub const MAX_TTL_DAYS: i64 = 365;
pub const MAX_ACTIVE_KEYS: i64 = 10;
pub const MAX_ORG_ACTIVE_KEYS: i64 = 50;
/// Creating or rotating a key needs a sign-in this recent, or the password.
pub const RECENT_AUTH_SECS: i64 = 15 * 60;

pub fn parse_requested(raw: &[String], allowed: &[&str]) -> Result<Vec<String>, &'static str> {
    let mut unique: Vec<String> = Vec::new();
    for scope in raw.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        if !unique.iter().any(|s| s == scope) {
            unique.push(scope.to_owned());
        }
    }
    if unique.is_empty() {
        return Err("Select at least one key scope.");
    }
    if unique.iter().any(|s| s == LEGACY_SCOPE) {
        return Err("New keys cannot use the legacy full-access scope.");
    }
    if unique
        .iter()
        .any(|s| !ALL.contains(&s.as_str()) || !allowed.contains(&s.as_str()))
    {
        return Err("One or more key scopes are not available for this account.");
    }
    Ok(unique)
}

pub fn allows(granted: &[String], required: &str) -> bool {
    granted.iter().any(|s| s == LEGACY_SCOPE || s == required)
}

pub fn expiry(days: i64, now: Timestamp) -> Option<Timestamp> {
    (1..=MAX_TTL_DAYS)
        .contains(&days)
        .then(|| now.checked_add(SignedDuration::from_hours(24 * days)).ok())
        .flatten()
}

/// A key without an expiry is treated as expired.
pub fn is_expired(expires_at: Option<Timestamp>, now: Timestamp) -> bool {
    expires_at.is_none_or(|at| at <= now)
}

/// Route-specific budgets per minute: uploads, outbound delivery, exports and matching are
/// tighter.
pub fn route_budget(scope: &str) -> u32 {
    match scope {
        "jd:write" => 20,
        "invitations:send" | "submissions:read" | "match:read" => 30,
        _ => 120,
    }
}

pub const KEY_BUDGET: u32 = 300;
pub const PRINCIPAL_BUDGET: u32 = 600;
pub const TENANT_BUDGET: u32 = 1200;

#[cfg(test)]
mod tests {
    use super::*;

    fn s(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    #[test]
    fn scopes_are_explicit() {
        assert!(allows(&s(&["roles:read"]), "roles:read"));
        assert!(!allows(&s(&["roles:read"]), "roles:write"));
        assert!(allows(&s(&[LEGACY_SCOPE]), "roles:write"));
        assert!(!allows(&[], "roles:read"));

        assert_eq!(
            parse_requested(&s(&["roles:read", "roles:read"]), &ORG),
            Ok(s(&["roles:read"]))
        );
        assert!(parse_requested(&s(&[LEGACY_SCOPE]), &ORG).is_err());
        assert!(parse_requested(&s(&["profile:read"]), &ORG).is_err());
        assert!(parse_requested(&[], &ORG).is_err());
    }

    #[test]
    fn keys_without_expiry_are_expired() {
        let now = Timestamp::UNIX_EPOCH;
        assert!(is_expired(None, now));
        assert!(expiry(0, now).is_none());
        assert!(expiry(366, now).is_none());
        assert!(!is_expired(expiry(90, now), now));
    }
}
