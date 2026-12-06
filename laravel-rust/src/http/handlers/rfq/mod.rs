//! The BuyICT RFQ response workspace: RFQ details on a role, per-candidate criteria responses
//! with sign-off, the pricing pack, the answer library, the printable pack, and the v1 API.

pub mod answers;
pub mod api;
pub mod details;
pub mod packs;
pub mod pricing;
pub mod pricing_shares;
pub mod responses;
pub mod sign_offs;
pub mod workspaces;

use crate::domain::rfq::{RfqDetails, RfqInput};

/// The RFQ panel posts its state as one JSON field, the same shape the API accepts.
pub fn parse_form(raw: &str) -> laravel::Result<RfqDetails> {
    let input: RfqInput =
        serde_json::from_str(raw).map_err(|_| laravel::abort_with(422, "The RFQ details are malformed."))?;
    RfqDetails::parse(input)
}
