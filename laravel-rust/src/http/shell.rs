//! The workspace navigation each signed-in page renders inside. Entries follow the caller's
//! permissions, as the TypeScript layouts did.

use serde_json::{Value, json};

use crate::access::guards::{CandidateContext, OrgContext};
use crate::access::rbac::Permission;

fn item(href: &str, label: &str, icon: &str, exact: bool) -> Value {
    json!({ "href": href, "label": label, "icon": icon, "exact": exact })
}

pub fn org(ctx: &OrgContext) -> Value {
    let mut nav = vec![item("/dashboard", "Dashboard", "overview", false)];
    if ctx.can(Permission::RequestsCreate) {
        nav.push(item("/dashboard/requests/new", "New role", "requests", true));
        nav.push(item("/dashboard/job-alerts", "Matched alerts", "alerts", false));
        nav.push(item("/dashboard/rfq-answers", "Answer library", "requests", false));
    }
    if crate::domain::placements::can_view_placements(ctx) {
        nav.push(item("/dashboard/placements", "Placements", "placements", false));
    }
    if ctx.can(Permission::ApiManage) {
        nav.push(item("/dashboard/integrations", "API & MCP", "integrations", false));
    }
    if ctx.can(Permission::AuditView) {
        nav.push(item("/dashboard/audit", "Audit trail", "audit", false));
    }
    if ctx.can(Permission::UsersManage) {
        nav.push(item("/dashboard/settings", "Settings", "settings", false));
    }
    nav.push(item(
        "/dashboard/settings/automation",
        "Decision register",
        "register",
        false,
    ));
    if ctx.can(Permission::ExportData) {
        nav.push(item("/dashboard/timesheets", "Timesheets", "timesheets", false));
    }
    json!({
        "brandHref": "/dashboard",
        "workspaceName": ctx.org_name,
        "workspaceMeta": ctx.role,
        "userName": ctx.user_name,
        "nav": nav,
    })
}

pub fn seeker(ctx: &CandidateContext) -> Value {
    json!({
        "brandHref": "/overview",
        "workspaceName": "Personal workspace",
        "workspaceMeta": "Job seeker",
        "userName": ctx.user_name,
        "nav": [
            item("/overview", "Overview", "overview", true),
            item("/roles", "Applications", "roles", false),
            item("/documents", "Career documents", "documents", false),
            item("/wallet", "Profile & credentials", "wallet", false),
            item("/integrations", "API & MCP", "integrations", false),
            item("/timesheets", "Timesheets", "timesheets", false),
        ],
    })
}
