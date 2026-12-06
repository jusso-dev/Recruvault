//! A candidate's DMP2 pricing pack.

use laravel::inertia;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::domain::rfq::{self, PricingInput};
use crate::models::User;

#[laravel::input]
#[validate(authenticated)]
pub struct SavePricing {
    #[validate(required, max_length(20))]
    pub pay_rate: String,
    #[validate(one_of("hour", "day"))]
    pub rate_unit: Option<String>,
    #[validate(required, one_of("percent", "amount"))]
    pub margin_kind: String,
    #[validate(required, max_length(20))]
    pub margin_value: String,
    #[validate(max_length(300))]
    pub gst_note: Option<String>,
    pub engagement_end: Option<String>,
}

pub async fn update(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<Uuid>,
    Valid(form): Valid<SavePricing>,
) -> laravel::Result<Redirect> {
    let ctx = guards::require_enrolled_org(Some(&user), Some(Permission::RequestsCreate)).await?;
    rfq::save_pricing(
        &ctx,
        id,
        PricingInput {
            pay_rate: form.pay_rate,
            rate_unit: form.rate_unit,
            margin_kind: form.margin_kind,
            margin_value: form.margin_value,
            gst_note: form.gst_note,
            engagement_end: form.engagement_end,
        },
    )
    .await?;
    inertia::flash("toast", "Pricing saved.")?;
    Ok(Redirect::back())
}
