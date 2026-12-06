use laravel::db::Json;
use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::{Timestamp, civil::Date};
use serde::{Deserialize, Serialize};

/// One selection criterion. The ID stays stable across edits so responses keep their criterion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RfqCriterion {
    pub id: Uuid,
    pub text: String,
    pub word_limit: Option<i32>,
}

/// BuyICT RFQ details, 1:1 with a role. The BuyICT opportunity ID lives on the role itself.
#[model(table = "rfq_details")]
pub struct RfqDetail {
    #[key]
    pub request_id: Uuid,
    pub org_id: Uuid,
    pub is_rfq: bool,
    pub buyer_agency: Option<String>,
    pub closes_at: Option<Timestamp>,
    pub max_candidates: i32,
    pub aps_level: Option<String>,
    pub clearance: Option<String>,
    pub hours_term: Option<String>,
    pub criteria: Json<Vec<RfqCriterion>>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}

#[model(table = "rfq_responses")]
pub struct RfqResponse {
    pub id: Uuid,
    pub org_id: Uuid,
    pub submission_id: Uuid,
    pub criterion_id: Uuid,
    pub body_encrypted: String,
    pub dek_id: Uuid,
    pub word_count: i32,
    pub authorship: String,
    pub state: String,
    pub signed_off_by: Option<String>,
    pub signed_off_name: Option<String>,
    pub signed_off_at: Option<Timestamp>,
    pub updated_by: String,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}

#[model(table = "rfq_answers")]
pub struct RfqAnswer {
    pub id: Uuid,
    pub org_id: Uuid,
    pub title: String,
    pub tags: Json<Vec<String>>,
    pub body_encrypted: String,
    pub dek_id: Uuid,
    pub created_by: String,
    #[default]
    pub created_at: Timestamp,
}

/// A candidate's DMP2 price breakdown. Money is integer cents; a percentage margin is basis points.
#[model(table = "rfq_pricing")]
pub struct RfqPricing {
    #[key]
    pub submission_id: Uuid,
    pub org_id: Uuid,
    pub pay_rate_cents: i64,
    pub rate_unit: String,
    pub margin_kind: String,
    pub margin_value: i64,
    pub charge_rate_cents: i64,
    pub gst_note: Option<String>,
    pub engagement_end: Option<Date>,
    pub shared_with_candidate_at: Option<Timestamp>,
    pub updated_by: String,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
