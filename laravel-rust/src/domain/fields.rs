//! The field library: the deliberately small set of facts a recruiter can ask for. Recruvault
//! never collects identity documents, police checks, citizenship evidence, or right-to-work
//! documents. Clearance levels live in `reference_values`, not code, because the AGSVA framework
//! is mid-transition (PV phasing out, TS-PA in).

use laravel::db;
use laravel::str::Uuid;
use serde::{Deserialize, Serialize};

use crate::documents::scan::DOCX_TYPE;
use crate::models::FieldType;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldDefinition {
    pub key: &'static str,
    #[serde(rename = "type")]
    pub kind: FieldType,
    pub label: &'static str,
    pub help_text: &'static str,
    pub sensitive: bool,
    /// The wallet item type this field can pre-fill from.
    pub wallet_type: Option<&'static str>,
    /// The `reference_values` category supplying options for select types.
    pub reference_category: Option<&'static str>,
}

pub const FIELD_LIBRARY: [FieldDefinition; 4] = [
    FieldDefinition {
        key: "clearance_level",
        kind: FieldType::SingleSelect,
        label: "Security clearance level",
        help_text: "Your current AGSVA clearance level.",
        sensitive: true,
        wallet_type: Some("clearance_level"),
        reference_category: Some("clearance_level"),
    },
    FieldDefinition {
        key: "clearance_id",
        kind: FieldType::ShortText,
        label: "Security clearance ID",
        help_text: "Your AGSVA clearance identifier.",
        sensitive: true,
        wallet_type: Some("clearance_id"),
        reference_category: None,
    },
    FieldDefinition {
        key: "resume",
        kind: FieldType::FileUpload,
        label: "Resume / CV",
        help_text: "Your current resume or CV (PDF or Word).",
        sensitive: false,
        wallet_type: Some("resume"),
        reference_category: None,
    },
    FieldDefinition {
        key: "cover_letter",
        kind: FieldType::FileUpload,
        label: "Cover letter / suitability statement",
        help_text: "A tailored cover letter or suitability statement (PDF or Word).",
        sensitive: false,
        wallet_type: Some("cover_letter"),
        reference_category: None,
    },
];

pub fn definition(key: &str) -> Option<&'static FieldDefinition> {
    FIELD_LIBRARY.iter().find(|field| field.key == key)
}

/// Wallet item types a seeker can store: library fields that aren't files.
pub fn wallet_item_types() -> impl Iterator<Item = &'static FieldDefinition> {
    FIELD_LIBRARY
        .iter()
        .filter(|field| field.wallet_type.is_some() && !matches!(field.kind, FieldType::FileUpload))
}

pub const ROLE_REQUEST_FIELD_KEYS: [&str; 4] = ["clearance_level", "clearance_id", "resume", "cover_letter"];
pub const DEFAULT_REQUEST_FIELD_KEYS: [&str; 2] = ["resume", "cover_letter"];

pub const UPLOAD_MAX_BYTES: usize = 15 * 1024 * 1024;
pub const UPLOAD_ALLOWED_TYPES: [&str; 4] = ["application/pdf", "image/jpeg", "image/png", "image/webp"];
pub const DOCUMENT_ALLOWED_TYPES: [&str; 2] = ["application/pdf", DOCX_TYPE];

pub const WALLET_DOCUMENT_KINDS: [(&str, &str); 2] = [
    ("resume", "Resume / CV"),
    ("cover_letter", "Cover letter / suitability statement"),
];

pub fn allowed_types_for_wallet_document(kind: &str) -> &'static [&'static str] {
    if WALLET_DOCUMENT_KINDS.iter().any(|(k, _)| *k == kind) {
        &DOCUMENT_ALLOWED_TYPES
    } else {
        &[]
    }
}

/// Resumes and cover letters accept PDF or Word; other requested files stay PDF or image.
pub fn allowed_types_for_field(key: &str) -> &'static [&'static str] {
    if matches!(key, "resume" | "cover_letter") {
        &DOCUMENT_ALLOWED_TYPES
    } else {
        &UPLOAD_ALLOWED_TYPES
    }
}

/// Stored in `request_templates.definition` and read back to pre-fill the new-role form.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateDefinition {
    pub title: String,
    pub description: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub employment_type: Option<String>,
    #[serde(default)]
    pub work_arrangement: Option<String>,
    #[serde(default)]
    pub salary_min: Option<i32>,
    #[serde(default)]
    pub salary_max: Option<i32>,
    #[serde(default)]
    pub salary_period: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    pub library_keys: Vec<String>,
    pub custom_labels: Vec<String>,
    pub jd_view_mode: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ReferenceOption {
    pub code: String,
    pub label: String,
    pub description: Option<String>,
}

/// Options for a select field: the organisation's own values when configured, else the platform
/// seed.
pub async fn load_options(org_id: Uuid, category: &str) -> laravel::Result<Vec<ReferenceOption>> {
    let rows = db::query!(
        "SELECT code, label, description FROM reference_values
         WHERE category = {category} AND active = true AND org_id = {org_id} ORDER BY sort_order"
    )
    .select()
    .await?;
    let rows = if rows.is_empty() {
        db::query!(
            "SELECT code, label, description FROM reference_values
             WHERE category = {category} AND active = true AND org_id IS NULL ORDER BY sort_order"
        )
        .select()
        .await?
    } else {
        rows
    };

    rows.iter()
        .map(|row| {
            Ok(ReferenceOption {
                code: row.try_get("code")?,
                label: row.try_get("label")?,
                description: row.try_get("description")?,
            })
        })
        .collect()
}

// --- Application statuses -----------------------------------------------------------------

pub const RECRUITER_APPLICATION_STATUSES: [&str; 10] = [
    "received",
    "under_review",
    "shortlisted",
    "interview",
    "offer",
    "accepted",
    "placed",
    "follow_up",
    "declined",
    "withdrawn",
];

pub const ACTIVE_APPLICATION_STATUSES: [&str; 8] = [
    "started",
    "received",
    "under_review",
    "shortlisted",
    "interview",
    "offer",
    "accepted",
    "follow_up",
];

const WITHDRAWABLE: [&str; 7] = [
    "received",
    "under_review",
    "shortlisted",
    "interview",
    "offer",
    "accepted",
    "follow_up",
];

pub fn can_withdraw(status: &str) -> bool {
    WITHDRAWABLE.contains(&status)
}

pub fn status_label(status: &str) -> String {
    match status {
        "started" => "Draft".into(),
        "received" => "Application received".into(),
        "under_review" => "Under review".into(),
        "shortlisted" => "Shortlisted".into(),
        "interview" => "Interview".into(),
        "offer" => "Offer".into(),
        "accepted" => "Offer accepted".into(),
        "placed" => "Placed".into(),
        "follow_up" => "More information needed".into(),
        "declined" => "Not progressing".into(),
        "withdrawn" => "Withdrawn".into(),
        other => other.replace('_', " "),
    }
}

// --- Role metadata ------------------------------------------------------------------------

pub const EMPLOYMENT_TYPES: [&str; 4] = ["permanent", "contract", "fixed_term", "casual"];
pub const WORK_ARRANGEMENTS: [&str; 3] = ["on_site", "hybrid", "remote"];
pub const SALARY_PERIODS: [&str; 3] = ["annual", "daily", "hourly"];
