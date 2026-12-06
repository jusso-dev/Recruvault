//! Permissions are discrete actions; roles are bundles of permissions, mirroring the PRD matrix.

use serde::{Deserialize, Serialize};

use crate::models::OrgRole;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Permission {
    #[serde(rename = "org:manage")]
    OrgManage,
    #[serde(rename = "users:manage")]
    UsersManage,
    #[serde(rename = "branding:manage")]
    BrandingManage,
    #[serde(rename = "retention:manage")]
    RetentionManage,
    #[serde(rename = "templates:manage")]
    TemplatesManage,
    #[serde(rename = "requests:create")]
    RequestsCreate,
    #[serde(rename = "submissions:view_all")]
    SubmissionsViewAll,
    #[serde(rename = "submissions:view_own")]
    SubmissionsViewOwn,
    #[serde(rename = "submissions:view_shared")]
    SubmissionsViewShared,
    #[serde(rename = "documents:view")]
    DocumentsView,
    #[serde(rename = "export:data")]
    ExportData,
    #[serde(rename = "export:documents")]
    ExportDocuments,
    #[serde(rename = "audit:view")]
    AuditView,
    #[serde(rename = "deletion:action")]
    DeletionAction,
    #[serde(rename = "api:manage")]
    ApiManage,
}

use Permission::*;

impl Permission {
    pub const ALL: [Permission; 15] = [
        OrgManage,
        UsersManage,
        BrandingManage,
        RetentionManage,
        TemplatesManage,
        RequestsCreate,
        SubmissionsViewAll,
        SubmissionsViewOwn,
        SubmissionsViewShared,
        DocumentsView,
        ExportData,
        ExportDocuments,
        AuditView,
        DeletionAction,
        ApiManage,
    ];

    pub fn name(self) -> &'static str {
        match self {
            OrgManage => "org:manage",
            UsersManage => "users:manage",
            BrandingManage => "branding:manage",
            RetentionManage => "retention:manage",
            TemplatesManage => "templates:manage",
            RequestsCreate => "requests:create",
            SubmissionsViewAll => "submissions:view_all",
            SubmissionsViewOwn => "submissions:view_own",
            SubmissionsViewShared => "submissions:view_shared",
            DocumentsView => "documents:view",
            ExportData => "export:data",
            ExportDocuments => "export:documents",
            AuditView => "audit:view",
            DeletionAction => "deletion:action",
            ApiManage => "api:manage",
        }
    }
}

pub fn permissions(role: OrgRole) -> &'static [Permission] {
    match role {
        OrgRole::Owner => &Permission::ALL,
        OrgRole::Admin => &[
            UsersManage,
            BrandingManage,
            RetentionManage,
            TemplatesManage,
            RequestsCreate,
            SubmissionsViewAll,
            SubmissionsViewOwn,
            SubmissionsViewShared,
            DocumentsView,
            ExportData,
            ExportDocuments,
            AuditView,
            DeletionAction,
            ApiManage,
        ],
        // export:documents is by org policy for recruiters, enforced at the export call site...
        OrgRole::Recruiter => &[
            TemplatesManage,
            RequestsCreate,
            SubmissionsViewOwn,
            SubmissionsViewShared,
            DocumentsView,
            ExportData,
            ApiManage,
        ],
        OrgRole::Reviewer => &[SubmissionsViewShared],
        OrgRole::Compliance => &[
            SubmissionsViewAll,
            SubmissionsViewOwn,
            SubmissionsViewShared,
            DocumentsView,
            ExportData,
            ExportDocuments,
            AuditView,
            DeletionAction,
        ],
    }
}

pub fn can(role: OrgRole, permission: Permission) -> bool {
    permissions(role).contains(&permission)
}

/// Recording a Security Officer clearance confirmation is a compliance act, so recruiters and
/// reviewers can't.
pub fn can_attest_clearance(role: OrgRole) -> bool {
    matches!(role, OrgRole::Owner | OrgRole::Admin | OrgRole::Compliance)
}

pub const ASSIGNABLE_ROLES: [OrgRole; 4] = [
    OrgRole::Admin,
    OrgRole::Recruiter,
    OrgRole::Reviewer,
    OrgRole::Compliance,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_prd_matrix() {
        assert!(can(OrgRole::Owner, OrgManage));
        assert!(!can(OrgRole::Admin, OrgManage));
        assert!(can(OrgRole::Recruiter, RequestsCreate));
        assert!(!can(OrgRole::Recruiter, ExportDocuments));
        assert!(!can(OrgRole::Reviewer, DocumentsView));
        assert!(can(OrgRole::Compliance, AuditView));
        assert!(!can(OrgRole::Compliance, RequestsCreate));
        assert_eq!(OrgManage.name(), "org:manage");
    }
}
