use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use laravel::time::civil::Date;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum EngagementType {
    PaygLabourHire,
    ContractorOwnCompany,
    ContractorUmbrella,
    Permanent,
}

impl EngagementType {
    pub fn is_permanent(self) -> bool {
        self == Self::Permanent
    }

    /// Every on-hire engagement supplies a worker to a host, which is what the state schemes
    /// license; only a permanent placement doesn't.
    pub fn is_labour_hire(self) -> bool {
        !self.is_permanent()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PaygLabourHire => "PAYG labour hire employee",
            Self::ContractorOwnCompany => "Contractor via own company",
            Self::ContractorUmbrella => "Contractor via umbrella company",
            Self::Permanent => "Permanent placement",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum AuState {
    Nsw,
    Vic,
    Qld,
    Sa,
    Wa,
    Tas,
    Nt,
    Act,
}

impl AuState {
    pub const ALL: [AuState; 8] = [
        Self::Nsw,
        Self::Vic,
        Self::Qld,
        Self::Sa,
        Self::Wa,
        Self::Tas,
        Self::Nt,
        Self::Act,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Nsw => "NSW",
            Self::Vic => "VIC",
            Self::Qld => "QLD",
            Self::Sa => "SA",
            Self::Wa => "WA",
            Self::Tas => "TAS",
            Self::Nt => "NT",
            Self::Act => "ACT",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum SjspStatus {
    Yes,
    No,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum RateUnit {
    Hour,
    Day,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum MarginStepStatus {
    Scheduled,
    Applied,
    Overdue,
}

/// The compliance record for one placed application. Money is integer cents; percentages are
/// basis points (1% = 100).
#[model]
pub struct Placement {
    pub id: Uuid,
    pub org_id: Uuid,
    pub submission_id: Uuid,
    pub engagement_type: Option<EngagementType>,
    pub start_date: Option<Date>,
    pub end_date: Option<Date>,
    pub work_state: Option<AuState>,
    pub labour_hire_licence: Option<String>,
    #[default]
    pub sjsp_applies: SjspStatus,
    pub sjsp_order_ref: Option<String>,
    pub rate_unit: Option<RateUnit>,
    pub pay_rate_cents: Option<i64>,
    pub charge_rate_cents: Option<i64>,
    pub salary_cents: Option<i64>,
    pub fee_basis_points: Option<i32>,
    pub shared_with_candidate_at: Option<Timestamp>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}

#[model]
#[serde(rename_all = "camelCase")]
pub struct PlacementMarginStep {
    pub id: Uuid,
    pub placement_id: Uuid,
    pub effective_on: Date,
    pub margin_basis_points: i32,
    #[default]
    pub status: MarginStepStatus,
    pub reminded_before_at: Option<Timestamp>,
    pub reminded_on_day_at: Option<Timestamp>,
    pub applied_at: Option<Timestamp>,
    pub applied_by: Option<String>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}

/// One state's labour hire licence in an organisation's register.
#[model]
pub struct LabourHireLicence {
    pub id: Uuid,
    pub org_id: Uuid,
    pub state: AuState,
    pub licence_number: String,
    pub expires_on: Date,
    /// The smallest reminder threshold (60, 30 or 7 days) already sent for this expiry date.
    pub reminded_days: Option<i32>,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
