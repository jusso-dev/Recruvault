//! The printable RFQ response pack: submitted candidates up to the seller cap, their criteria
//! responses, and price breakdowns. An audited export, gated like the data export.

use laravel::db;
use laravel::prelude::*;
use laravel::str::Uuid;

use crate::access::guards;
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::domain::rfq::{self, SUBMITTED_STAGES};
use crate::http::RequestMeta;
use crate::models::{ActorType, JobRequest, RfqPricing, User};

pub fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub fn dollars(cents: i64) -> String {
    let whole = (cents / 100).to_string();
    let mut grouped = String::new();
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("${grouped}.{:02}", cents % 100)
}

fn margin_label(pricing: &RfqPricing) -> String {
    let margin = dollars(pricing.charge_rate_cents - pricing.pay_rate_cents);
    match pricing.margin_kind.as_str() {
        "percent" => format!(
            "{margin} ({}.{:02}%)",
            pricing.margin_value / 100,
            pricing.margin_value % 100
        ),
        _ => margin,
    }
}

pub async fn show(Authenticated(user): Authenticated<User>, Params(id): Params<Uuid>) -> laravel::Result<Response> {
    let (ctx, vault) = guards::require_unlocked_org(Some(&user), Some(Permission::ExportData)).await?;
    let role = JobRequest::find(id)
        .await?
        .filter(|r| r.org_id == ctx.org_id)
        .ok_or_else(|| laravel::abort(404))?;
    if !ctx.can(Permission::SubmissionsViewAll) && role.created_by != ctx.user_id {
        return Err(laravel::abort_with(403, "You can only export your own requests."));
    }
    let detail = rfq::find(&ctx, id)
        .await?
        .filter(|d| d.is_rfq)
        .ok_or_else(|| laravel::abort_with(404, "This role is not an RFQ."))?;

    let stages = SUBMITTED_STAGES;
    let cap = i64::from(detail.max_candidates);
    let candidates = db::query!(
        "SELECT id, responder_email, status FROM submissions
         WHERE request_id = {id} AND purged_at IS NULL AND status IN ({...stages}) ORDER BY updated_at, id LIMIT {cap}"
    )
    .select()
    .await?;

    let mut sections = String::new();
    for (index, row) in candidates.iter().enumerate() {
        let submission_id: Uuid = row.try_get("id")?;
        let who = row
            .try_get::<Option<String>>("responder_email")?
            .unwrap_or_else(|| "Candidate".into());
        let mut responses = rfq::responses(&vault, submission_id).await?;
        let mut criteria = String::new();
        for (number, criterion) in detail.criteria.0.iter().enumerate() {
            let limit = criterion
                .word_limit
                .map(|l| format!(" <small>(limit {l} words)</small>"))
                .unwrap_or_default();
            let body = match responses.remove(&criterion.id) {
                Some(r) if r["state"] == "final" => format!(
                    "<p class=\"response\">{}</p><p class=\"meta\">{} words · {} · signed off by {}</p>",
                    escape(r["body"].as_str().unwrap_or_default()).replace('\n', "<br>"),
                    r["wordCount"],
                    if r["authorship"] == "ai_assisted" {
                        "AI-assisted"
                    } else {
                        "Human-written"
                    },
                    escape(r["signedOffName"].as_str().unwrap_or_default()),
                ),
                Some(_) => "<p class=\"missing\">Draft only. Not signed off, so not included.</p>".into(),
                None => "<p class=\"missing\">No response yet.</p>".into(),
            };
            criteria.push_str(&format!(
                "<li><h4>{}. {}{limit}</h4>{body}</li>",
                number + 1,
                escape(&criterion.text)
            ));
        }
        let price = match rfq::pricing(submission_id).await? {
            Some(p) => format!(
                "<table><tbody><tr><th>Candidate pay rate</th><td>{} per {}</td></tr><tr><th>Margin</th><td>{}</td></tr>\
                 <tr><th>Charge rate</th><td>{} per {}</td></tr><tr><th>GST</th><td>{}</td></tr><tr><th>Engagement end</th><td>{}</td></tr></tbody></table>",
                dollars(p.pay_rate_cents),
                escape(&p.rate_unit),
                margin_label(&p),
                dollars(p.charge_rate_cents),
                escape(&p.rate_unit),
                escape(p.gst_note.as_deref().unwrap_or("Rates exclude GST.")),
                p.engagement_end
                    .map(|d| d.strftime("%-d %B %Y").to_string())
                    .unwrap_or_else(|| "Not set".into()),
            ),
            None => "<p class=\"missing\">No pricing recorded.</p>".into(),
        };
        sections.push_str(&format!(
            "<section><h2>Candidate {}: {}</h2><h3>Selection criteria</h3><ol>{criteria}</ol><h3>Price breakdown</h3>{price}</section>",
            index + 1,
            escape(&who)
        ));
    }
    if sections.is_empty() {
        sections = "<p class=\"missing\">No candidates have been submitted to the buyer yet.</p>".into();
    }

    let closes = detail
        .closes_at
        .map(rfq::canberra_label)
        .transpose()?
        .unwrap_or_else(|| "Not set".into());
    let field = |label: &str, value: Option<&str>| {
        format!(
            "<tr><th>{label}</th><td>{}</td></tr>",
            escape(value.unwrap_or("Not set"))
        )
    };
    let summary = [
        field("Buyer agency", detail.buyer_agency.as_deref()),
        field("Closes (Canberra time)", Some(&closes)),
        field("APS level", detail.aps_level.as_deref()),
        field("Security clearance", detail.clearance.as_deref()),
        field("Hours and term", detail.hours_term.as_deref()),
        field("Location", role.location.as_deref()),
        field(
            "Candidates",
            Some(&format!("{} of {} per seller", candidates.len(), detail.max_candidates)),
        ),
    ]
    .concat();

    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            "export.rfq_pack",
            "request",
            Some(&id.to_string()),
        )
        .org(ctx.org_id)
        .meta(&RequestMeta::current()),
    )
    .await?;

    let title = escape(&role.title);
    let html = format!(
        "<!doctype html>\n<html lang=\"en-AU\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>RFQ response: {title}</title>\n<style>\
         body{{font:14px/1.5 system-ui,sans-serif;color:#1c1917;max-width:52rem;margin:2rem auto;padding:0 1rem}}\
         h1{{font-size:1.5rem;margin:0 0 .25rem}}h2{{font-size:1.15rem;border-top:1px solid #d6d3d1;padding-top:1rem;margin-top:2rem}}\
         h3{{font-size:.95rem;margin:1rem 0 .5rem}}h4{{font-size:.9rem;margin:.75rem 0 .25rem}}\
         table{{border-collapse:collapse;width:100%}}th,td{{text-align:left;padding:.3rem .5rem;border-bottom:1px solid #e7e5e4;vertical-align:top}}\
         th{{width:14rem;font-weight:600}}.meta,.missing{{color:#57534e;font-size:.8rem}}.response{{margin:.25rem 0}}\
         section{{break-inside:avoid-page}}@media print{{body{{margin:0}}}}\
         </style>\n</head>\n<body>\n<p class=\"meta\">BuyICT RFQ response pack · {org}</p>\n<h1>{title}</h1>\n\
         <table><tbody>{summary}</tbody></table>\n{sections}\n\
         <p class=\"meta\">Only responses with a named human sign-off are included. Pricing is in Australian dollars.</p>\n</body>\n</html>",
        org = escape(&ctx.org_name),
    );

    let mut response = html.into_response();
    let headers = response.headers_mut();
    for (name, value) in [
        ("content-type", "text/html; charset=utf-8"),
        ("cache-control", "private, no-store"),
        ("x-frame-options", "DENY"),
        (
            "content-security-policy",
            "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    ] {
        headers.insert(name, value.parse().expect("static header"));
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::{dollars, escape};

    #[test]
    fn formats_cents_as_dollars() {
        assert_eq!(dollars(9_619), "$96.19");
        assert_eq!(dollars(123_456_705), "$1,234,567.05");
        assert_eq!(dollars(0), "$0.00");
    }

    #[test]
    fn escapes_candidate_text() {
        assert_eq!(
            escape("<b>\"x\" & 'y'</b>"),
            "&lt;b&gt;&quot;x&quot; &amp; &#39;y&#39;&lt;/b&gt;"
        );
    }
}
