use laravel::db::Json;
use laravel::model::model;
use laravel::prelude::*;
use laravel::str::Uuid;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};

/// How a program's output relates to a decision, in APP 1.7's terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum DecisionType {
    SolelyAutomated,
    SubstantiallyAssists,
    NotSignificant,
}

impl DecisionType {
    pub const ALL: [DecisionType; 3] = [Self::SolelyAutomated, Self::SubstantiallyAssists, Self::NotSignificant];

    pub fn name(self) -> &'static str {
        match self {
            Self::SolelyAutomated => "solely_automated",
            Self::SubstantiallyAssists => "substantially_assists",
            Self::NotSignificant => "not_significant",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::SolelyAutomated => "Made solely by a computer program",
            Self::SubstantiallyAssists => "A computer program substantially assists a person",
            Self::NotSignificant => "Not a significant decision",
        }
    }

    /// Whether APP 1.7 asks for the decision to be disclosed in the privacy policy.
    pub fn is_significant(self) -> bool {
        self != Self::NotSignificant
    }
}

/// An automated tool an organisation uses outside Recruvault, such as a job board's screening
/// questions, recorded so its privacy-policy disclosure is complete.
#[model]
pub struct AutomationRegisterEntry {
    pub id: Uuid,
    pub org_id: Uuid,
    pub name: String,
    pub description: String,
    #[default]
    pub personal_information: Json<Vec<String>>,
    pub decision_type: DecisionType,
    pub decision_reason: Option<String>,
    pub human_oversight: String,
    pub opt_out: String,
    #[default]
    pub enabled: bool,
    pub created_by: String,
    pub updated_by: String,
    #[default]
    pub created_at: Timestamp,
    #[default]
    pub updated_at: Timestamp,
}
