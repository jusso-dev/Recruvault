//! Integrity signals on applications: things worth a human's second look, never a decision.
//!
//! APP 1.7: these signals assist a human reviewer. They never reject, hide, rank, or move an
//! application; each flag explains itself, and a recruiter marks it reviewed or dismisses it with
//! a note. Because they are computed automatically from personal information, they must be
//! listed in the organisation's automated-decision register (see the W5 register) as a
//! "human-assist integrity flag".
//!
//! Comparisons run over keyed fingerprints only. Each organisation gets its own HMAC key derived
//! from the deployment secret, so a digest can't be reversed and never matches across
//! organisations. Plaintext (emails, phones, file bytes) is fingerprinted while the submission is
//! being written and is never stored for this purpose. Rotating `LOCAL_KEK` resets matching.

use std::collections::{BTreeSet, HashMap, HashSet};

use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use laravel::db::{self, Json};
use laravel::str::Uuid;
use laravel::time::{SignedDuration, Timestamp};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::access::guards::OrgContext;
use crate::access::rbac::Permission;
use crate::audit::{self, Entry};
use crate::config::recruvault::Recruvault;
use crate::domain::review::assert_submission_access;
use crate::http::RequestMeta;
use crate::models::{ActorType, SignalKind, SignalSeverity, SignalStatus, SubmissionSignal};

/// Applications from one network address to one role within this window count as a burst.
pub const BURST_WINDOW: SignedDuration = SignedDuration::from_mins(30);
/// A burst is this many applications from different applicants, including this one.
pub const BURST_MIN_APPLICATIONS: usize = 3;
pub const NOTE_MAX_CHARS: usize = 1000;

// --- Keyed fingerprints -------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrintKind {
    Account,
    LinkEmail,
    AccountEmail,
    Phone,
    Resume,
}

impl PrintKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::LinkEmail => "link_email",
            Self::AccountEmail => "account_email",
            Self::Phone => "phone",
            Self::Resume => "resume",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        [
            Self::Account,
            Self::LinkEmail,
            Self::AccountEmail,
            Self::Phone,
            Self::Resume,
        ]
        .into_iter()
        .find(|kind| kind.name() == name)
    }

    /// Both email kinds share a domain so a link address matches an account address.
    fn domain(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::LinkEmail | Self::AccountEmail => "email",
            Self::Phone => "phone",
            Self::Resume => "resume",
        }
    }

    fn is_email(self) -> bool {
        matches!(self, Self::LinkEmail | Self::AccountEmail)
    }
}

fn org_key(org_id: Uuid) -> laravel::Result<[u8; 32]> {
    let secret = hex::decode(Recruvault::current().local_kek)
        .ok()
        .filter(|key| key.len() == 32)
        .ok_or_else(|| laravel::Error::msg("LOCAL_KEK must be 32 bytes of hex."))?;
    let mut key = [0u8; 32];
    Hkdf::<Sha256>::new(Some(b"recruvault.signals"), &secret)
        .expand(format!("recruvault.signals.v1|{org_id}").as_bytes(), &mut key)
        .expect("32 bytes is a valid HKDF-SHA256 length");
    Ok(key)
}

/// The organisation-keyed HMAC of one normalised value.
pub fn fingerprint(org_id: Uuid, kind: PrintKind, value: &[u8]) -> laravel::Result<String> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&org_key(org_id)?).expect("HMAC accepts any key length");
    mac.update(kind.domain().as_bytes());
    mac.update(b"|");
    mac.update(value);
    Ok(hex::encode(mac.finalize().into_bytes()))
}

/// Lowercased, trimmed, with any `+tag` dropped from the local part.
pub fn normalise_email(email: &str) -> Option<String> {
    let email = email.trim().to_lowercase();
    let (local, domain) = email.rsplit_once('@')?;
    let local = local.split('+').next().unwrap_or(local);
    (!local.is_empty() && !domain.is_empty()).then(|| format!("{local}@{domain}"))
}

/// Digits only, with an Australian domestic `0` prefix written as `61`.
pub fn normalise_phone(phone: &str) -> Option<String> {
    let digits: String = phone.chars().filter(char::is_ascii_digit).collect();
    let digits = match digits.strip_prefix('0') {
        Some(rest) if digits.len() == 10 => format!("61{rest}"),
        _ => digits,
    };
    (digits.len() >= 8).then_some(digits)
}

/// What an application is fingerprinted from, gathered while its plaintext is in hand.
#[derive(Default)]
pub struct Identity<'a> {
    pub candidate_account_id: Option<Uuid>,
    pub link_email: &'a str,
    pub link_phone: Option<&'a str>,
    pub resume: Option<&'a [u8]>,
}

pub async fn fingerprints(org_id: Uuid, identity: Identity<'_>) -> laravel::Result<Vec<(PrintKind, String)>> {
    let mut prints = Vec::new();
    let mut push = |kind: PrintKind, value: &[u8]| -> laravel::Result<()> {
        prints.push((kind, fingerprint(org_id, kind, value)?));
        Ok(())
    };

    if let Some(email) = normalise_email(identity.link_email) {
        push(PrintKind::LinkEmail, email.as_bytes())?;
    }
    let mut phones: BTreeSet<String> = identity.link_phone.and_then(normalise_phone).into_iter().collect();
    if let Some(account) = identity.candidate_account_id {
        push(PrintKind::Account, account.to_string().as_bytes())?;
        let row = db::query!(
            "SELECT u.email, c.phone FROM candidate_accounts c JOIN \"user\" u ON u.id = c.user_id WHERE c.id = {account}"
        )
        .select_one()
        .await?;
        if let Some(row) = row {
            if let Some(email) = normalise_email(&row.try_get::<String>("email")?) {
                push(PrintKind::AccountEmail, email.as_bytes())?;
            }
            phones.extend(
                row.try_get::<Option<String>>("phone")?
                    .as_deref()
                    .and_then(normalise_phone),
            );
        }
    }
    for phone in phones {
        push(PrintKind::Phone, phone.as_bytes())?;
    }
    // Exact match on the file's SHA-256. There is no text extraction, so no near-duplicate check...
    if let Some(bytes) = identity.resume.filter(|b| !b.is_empty()) {
        push(PrintKind::Resume, &Sha256::digest(bytes))?;
    }
    Ok(prints)
}

/// Writes inside the submission's transaction, so a failed submit leaves no fingerprints.
pub async fn store_fingerprints(
    submission_id: Uuid,
    org_id: Uuid,
    prints: &[(PrintKind, String)],
) -> laravel::Result<()> {
    for (kind, digest) in prints {
        let kind = kind.name();
        db::query!(
            "INSERT INTO submission_fingerprints (submission_id, org_id, kind, digest)
             VALUES ({submission_id}, {org_id}, {kind}, {digest}) ON CONFLICT DO NOTHING"
        )
        .insert()
        .await?;
    }
    Ok(())
}

// --- Computing signals --------------------------------------------------------------------

type Prints = HashMap<Uuid, HashSet<(PrintKind, String)>>;

async fn load_prints(org_id: Uuid, submission_ids: &[Uuid]) -> laravel::Result<Prints> {
    let mut prints: Prints = HashMap::new();
    if submission_ids.is_empty() {
        return Ok(prints);
    }
    let rows = db::query!(
        "SELECT submission_id, kind, digest FROM submission_fingerprints
         WHERE org_id = {org_id} AND submission_id IN ({...submission_ids})"
    )
    .select()
    .await?;
    for row in rows {
        let Some(kind) = PrintKind::parse(&row.try_get::<String>("kind")?) else {
            continue;
        };
        prints
            .entry(row.try_get("submission_id")?)
            .or_default()
            .insert((kind, row.try_get("digest")?));
    }
    Ok(prints)
}

fn digests(prints: &HashSet<(PrintKind, String)>, test: impl Fn(PrintKind) -> bool) -> HashSet<&str> {
    prints
        .iter()
        .filter(|(kind, _)| test(*kind))
        .map(|(_, digest)| digest.as_str())
        .collect()
}

/// Two applications are from the same person when they share a job-seeker account or an email.
fn same_person(a: &HashSet<(PrintKind, String)>, b: &HashSet<(PrintKind, String)>) -> bool {
    let shares = |test: fn(PrintKind) -> bool| !digests(a, test).is_disjoint(&digests(b, test));
    shares(|k| k == PrintKind::Account) || shares(PrintKind::is_email)
}

fn shares_kind(a: &HashSet<(PrintKind, String)>, b: &HashSet<(PrintKind, String)>, kind: PrintKind) -> bool {
    !digests(a, |k| k == kind).is_disjoint(&digests(b, |k| k == kind))
}

/// Pairs of applications that warrant a signal of a kind, from this application's point of view.
pub fn matches(
    mine: &HashSet<(PrintKind, String)>,
    others: &HashMap<Uuid, HashSet<(PrintKind, String)>>,
) -> HashMap<SignalKind, Vec<Uuid>> {
    let mut found: HashMap<SignalKind, Vec<Uuid>> = HashMap::new();
    for (other_id, theirs) in others {
        let different_people = !same_person(mine, theirs);
        if different_people && shares_kind(mine, theirs, PrintKind::Resume) {
            found.entry(SignalKind::DuplicateResume).or_default().push(*other_id);
        }
        if different_people && shares_kind(mine, theirs, PrintKind::Phone) {
            found.entry(SignalKind::SharedPhone).or_default().push(*other_id);
        }
        let accounts = (
            digests(mine, |k| k == PrintKind::Account),
            digests(theirs, |k| k == PrintKind::Account),
        );
        let different_accounts =
            !accounts.0.is_empty() && !accounts.1.is_empty() && accounts.0.is_disjoint(&accounts.1);
        if different_accounts && !digests(mine, PrintKind::is_email).is_disjoint(&digests(theirs, PrintKind::is_email))
        {
            found.entry(SignalKind::SharedEmail).or_default().push(*other_id);
        }
    }
    for ids in found.values_mut() {
        ids.sort();
    }
    found
}

/// A signed-in applicant whose account email isn't the address that verified the link.
pub fn account_email_differs(mine: &HashSet<(PrintKind, String)>) -> bool {
    let account = digests(mine, |k| k == PrintKind::AccountEmail);
    let link = digests(mine, |k| k == PrintKind::LinkEmail);
    !account.is_empty() && !link.is_empty() && account.is_disjoint(&link)
}

pub fn severity(kind: SignalKind) -> SignalSeverity {
    match kind {
        SignalKind::DuplicateResume | SignalKind::SharedPhone | SignalKind::SharedEmail => SignalSeverity::Warn,
        SignalKind::AccountEmailMismatch | SignalKind::SameNetworkBurst => SignalSeverity::Info,
    }
}

fn applications(n: usize) -> String {
    if n == 1 {
        "1 other application".into()
    } else {
        format!("{n} other applications")
    }
}

/// Plain, neutral wording: what was seen, and the ordinary reasons it might be fine.
pub fn explanation(kind: SignalKind, related: usize) -> String {
    match kind {
        SignalKind::DuplicateResume => format!(
            "This resume file is identical to the one sent with {} in your organisation by a different applicant. It may be a shared template or an agency resending a file, so it's worth checking before you rely on it.",
            applications(related)
        ),
        SignalKind::SharedPhone => format!(
            "The mobile number on this application also appears on {} from a different applicant. Households and agencies sometimes share a number, so it's worth confirming who you're speaking with.",
            applications(related)
        ),
        SignalKind::SharedEmail => format!(
            "This email address is also linked to {} made from a different job-seeker account. Worth checking whether both accounts belong to the same person.",
            applications(related)
        ),
        SignalKind::AccountEmailMismatch => "The applicant was signed in to a job-seeker account whose email differs from the address that received and verified this secure link. Often harmless (a personal and a work address), but worth confirming the link wasn't passed on.".into(),
        SignalKind::SameNetworkBurst => format!(
            "This application and {} to this role came from the same network address within {} minutes, from different applicants. Often a shared office or campus network; worth a look if the applications are also alike.",
            applications(related),
            BURST_WINDOW.as_mins()
        ),
    }
}

/// Adds a signal, or widens an existing one with more related applications. A reviewed or
/// dismissed signal keeps its decision; the related list still grows so the history is honest.
async fn upsert(org_id: Uuid, submission_id: Uuid, kind: SignalKind, related: &[Uuid]) -> laravel::Result<()> {
    let existing = SubmissionSignal::query()
        .filter(SubmissionSignal::submission_id.eq(submission_id) & SubmissionSignal::kind.eq(kind))
        .first()
        .await?;
    let mut all: BTreeSet<Uuid> = existing
        .as_ref()
        .map(|s| s.related_submission_ids.0.iter().copied().collect())
        .unwrap_or_default();
    all.extend(related.iter().copied());
    let all: Vec<Uuid> = all.into_iter().collect();
    let text = explanation(kind, all.len());
    let at: Timestamp = laravel::now().into();

    match existing {
        Some(signal) => {
            let (id, ids) = (signal.id, Json(all));
            db::query!(
                "UPDATE submission_signals SET related_submission_ids = {ids}, explanation = {text}, updated_at = {at} WHERE id = {id}"
            )
            .update()
            .await?;
        }
        None => {
            laravel::model::create!(SubmissionSignal {
                org_id,
                submission_id,
                kind,
                severity: severity(kind),
                explanation: text,
                related_submission_ids: Json(all),
            })
            .await?;
        }
    }
    Ok(())
}

async fn burst(org_id: Uuid, submission_id: Uuid, mine: &HashSet<(PrintKind, String)>) -> laravel::Result<Vec<Uuid>> {
    let Some(row) = db::query!(
        "SELECT s.request_id, s.submitted_at, c.ip FROM submissions s
         JOIN consents c ON c.submission_id = s.id AND c.type = 'collection'
         WHERE s.id = {submission_id}"
    )
    .select_one()
    .await?
    else {
        return Ok(Vec::new());
    };
    let (request_id, submitted_at, ip): (Uuid, Option<Timestamp>, Option<String>) = (
        row.try_get("request_id")?,
        row.try_get("submitted_at")?,
        row.try_get("ip")?,
    );
    let (Some(at), Some(ip)) = (submitted_at, ip) else {
        return Ok(Vec::new());
    };
    let (from, to) = (at.checked_sub(BURST_WINDOW)?, at.checked_add(BURST_WINDOW)?);

    let nearby: Vec<Uuid> = db::query!(
        "SELECT DISTINCT s.id FROM submissions s
         JOIN consents c ON c.submission_id = s.id AND c.type = 'collection'
         JOIN requests r ON r.id = s.request_id
         WHERE r.org_id = {org_id} AND s.request_id = {request_id} AND s.id <> {submission_id}
           AND s.purged_at IS NULL AND c.ip = {ip} AND s.submitted_at BETWEEN {from} AND {to}"
    )
    .select()
    .await?
    .iter()
    .map(|r| r.try_get("id"))
    .collect::<laravel::Result<_>>()?;

    let theirs = load_prints(org_id, &nearby).await?;
    let mut people: Vec<&HashSet<(PrintKind, String)>> = vec![mine];
    let mut related = Vec::new();
    for id in &nearby {
        let Some(prints) = theirs.get(id) else { continue };
        if people.iter().all(|seen| !same_person(seen, prints)) {
            people.push(prints);
            related.push(*id);
        }
    }
    related.sort();
    Ok(if related.len() + 1 >= BURST_MIN_APPLICATIONS {
        related
    } else {
        Vec::new()
    })
}

/// Compares one new application's fingerprints with the rest of its organisation and records
/// signals on both sides of every match.
pub async fn compute(submission_id: Uuid) -> laravel::Result<()> {
    let Some(org_id) = db::query!(
        "SELECT r.org_id FROM submissions s JOIN requests r ON r.id = s.request_id
         WHERE s.id = {submission_id} AND s.purged_at IS NULL AND s.status <> 'started'"
    )
    .scalar::<Uuid>()
    .await?
    else {
        return Ok(());
    };
    let mine = load_prints(org_id, &[submission_id])
        .await?
        .remove(&submission_id)
        .unwrap_or_default();
    if mine.is_empty() {
        return Ok(());
    }

    let digests: Vec<String> = mine.iter().map(|(_, d)| d.clone()).collect();
    let others: Vec<Uuid> = db::query!(
        "SELECT DISTINCT submission_id FROM submission_fingerprints
         WHERE org_id = {org_id} AND submission_id <> {submission_id} AND digest IN ({...digests})"
    )
    .select()
    .await?
    .iter()
    .map(|r| r.try_get("submission_id"))
    .collect::<laravel::Result<_>>()?;
    let others = load_prints(org_id, &others).await?;

    for (kind, related) in matches(&mine, &others) {
        upsert(org_id, submission_id, kind, &related).await?;
        for other in related {
            upsert(org_id, other, kind, &[submission_id]).await?;
        }
    }
    if account_email_differs(&mine) {
        upsert(org_id, submission_id, SignalKind::AccountEmailMismatch, &[]).await?;
    }
    let related = burst(org_id, submission_id, &mine).await?;
    if !related.is_empty() {
        upsert(org_id, submission_id, SignalKind::SameNetworkBurst, &related).await?;
        for other in related.iter().copied() {
            let rest: Vec<Uuid> = related
                .iter()
                .copied()
                .filter(|id| *id != other)
                .chain([submission_id])
                .collect();
            upsert(org_id, other, SignalKind::SameNetworkBurst, &rest).await?;
        }
    }
    Ok(())
}

// --- Reading and reviewing ----------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelatedApplication {
    pub submission_id: Uuid,
    pub request_id: Uuid,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalView {
    pub id: Uuid,
    pub kind: SignalKind,
    pub severity: SignalSeverity,
    pub explanation: String,
    pub status: SignalStatus,
    pub review_note: Option<String>,
    pub reviewed_at: Option<Timestamp>,
    /// Only the related applications this viewer could open themselves.
    pub related: Vec<RelatedApplication>,
    pub hidden_related: usize,
}

/// Related applications the viewer may open, by the same rule as [`assert_submission_access`].
async fn visible_related(ctx: &OrgContext, ids: &[Uuid]) -> laravel::Result<Vec<RelatedApplication>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let (org_id, user_id) = (ctx.org_id, ctx.user_id.as_str());
    let (view_all, view_own) = (
        ctx.can(Permission::SubmissionsViewAll),
        ctx.can(Permission::SubmissionsViewOwn),
    );
    db::query!(
        "SELECT s.id, s.request_id FROM submissions s JOIN requests r ON r.id = s.request_id
         WHERE s.id IN ({...ids}) AND r.org_id = {org_id} AND s.purged_at IS NULL AND s.status <> 'started'
           AND ({view_all} OR ({view_own} AND r.created_by = {user_id})
                OR EXISTS (SELECT 1 FROM submission_shares sh WHERE sh.submission_id = s.id AND sh.user_id = {user_id}))
         ORDER BY s.submitted_at"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(RelatedApplication {
            submission_id: r.try_get("id")?,
            request_id: r.try_get("request_id")?,
        })
    })
    .collect()
}

/// Signals on one application, for a caller who can already see it.
pub async fn for_submission(ctx: &OrgContext, submission_id: Uuid) -> laravel::Result<Vec<SignalView>> {
    assert_submission_access(ctx, submission_id).await?;
    let signals = SubmissionSignal::query()
        .filter(SubmissionSignal::submission_id.eq(submission_id) & SubmissionSignal::org_id.eq(ctx.org_id))
        .order_by(SubmissionSignal::created_at.asc())
        .get()
        .await?;

    let mut views = Vec::new();
    for signal in signals {
        let related = visible_related(ctx, &signal.related_submission_ids.0).await?;
        views.push(SignalView {
            id: signal.id,
            kind: signal.kind,
            severity: signal.severity,
            explanation: signal.explanation,
            status: signal.status,
            review_note: signal.review_note,
            reviewed_at: signal.reviewed_at,
            hidden_related: signal.related_submission_ids.0.len().saturating_sub(related.len()),
            related,
        });
    }
    Ok(views)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalSummary {
    pub id: Uuid,
    pub kind: SignalKind,
    pub severity: SignalSeverity,
    pub explanation: String,
    pub status: SignalStatus,
}

/// Signals on a set of applications the caller can already see, without related applications.
pub async fn summaries(org_id: Uuid, submission_ids: &[Uuid]) -> laravel::Result<HashMap<Uuid, Vec<SignalSummary>>> {
    let mut found: HashMap<Uuid, Vec<SignalSummary>> = HashMap::new();
    if submission_ids.is_empty() {
        return Ok(found);
    }
    let signals = SubmissionSignal::query()
        .filter(SubmissionSignal::org_id.eq(org_id) & SubmissionSignal::submission_id.is_in(submission_ids))
        .order_by(SubmissionSignal::created_at.asc())
        .get()
        .await?;
    for signal in signals {
        found.entry(signal.submission_id).or_default().push(SignalSummary {
            id: signal.id,
            kind: signal.kind,
            severity: signal.severity,
            explanation: signal.explanation,
            status: signal.status,
        });
    }
    Ok(found)
}

/// Open signal counts for a set of applications the caller can already see.
pub async fn open_counts(org_id: Uuid, submission_ids: &[Uuid]) -> laravel::Result<HashMap<Uuid, i64>> {
    if submission_ids.is_empty() {
        return Ok(HashMap::new());
    }
    db::query!(
        "SELECT submission_id, count(*) AS open FROM submission_signals
         WHERE org_id = {org_id} AND status = 'open' AND submission_id IN ({...submission_ids})
         GROUP BY submission_id"
    )
    .select()
    .await?
    .iter()
    .map(|r| Ok((r.try_get("submission_id")?, r.try_get("open")?)))
    .collect()
}

/// A human's call on one signal. Dismissing needs a note; both are audited (the note is not).
pub async fn review(
    ctx: &OrgContext,
    submission_id: Uuid,
    signal_id: Uuid,
    status: SignalStatus,
    note: Option<&str>,
) -> laravel::Result<()> {
    assert_submission_access(ctx, submission_id).await?;
    if !ctx.can(Permission::SubmissionsViewOwn) {
        return Err(laravel::abort_with(403, "Your role does not allow this action."));
    }
    let note = note.map(str::trim).filter(|n| !n.is_empty());
    let action = match status {
        SignalStatus::Reviewed => "submission.signal.reviewed",
        SignalStatus::Dismissed if note.is_none() => {
            return Err(laravel::abort_with(
                422,
                "Add a short note saying why this isn't relevant.",
            ));
        }
        SignalStatus::Dismissed => "submission.signal.dismissed",
        SignalStatus::Open => return Err(laravel::abort_with(422, "Choose reviewed or dismissed.")),
    };
    if note.is_some_and(|n| n.chars().count() > NOTE_MAX_CHARS) {
        return Err(laravel::abort_with(422, "Keep the note to 1,000 characters or fewer."));
    }

    let org_id = ctx.org_id;
    let found = SubmissionSignal::find(signal_id)
        .await?
        .filter(|s| s.submission_id == submission_id && s.org_id == org_id);
    if found.is_none() {
        return Err(laravel::abort_with(404, "Signal not found."));
    }

    let (at, user_id) = (Timestamp::from(laravel::now()), ctx.user_id.as_str());
    db::query!(
        "UPDATE submission_signals SET status = {status}, review_note = {note}, reviewed_by = {user_id},
           reviewed_at = {at}, updated_at = {at} WHERE id = {signal_id}"
    )
    .update()
    .await?;

    audit::record(
        Entry::new(
            ActorType::OrgUser,
            Some(&ctx.user_id),
            action,
            "submission_signal",
            Some(&signal_id.to_string()),
        )
        .org(org_id)
        .meta(&RequestMeta::current()),
    )
    .await
}

// --- Referee email domains (for W7) ----------------------------------------------------------

/// Free and ISP webmail domains common in Australia. A referee writing from one of these, for an
/// employer with its own domain, is worth a check. Reference checks (W7) use this; there are no
/// referee fields yet.
const FREE_WEBMAIL: [&str; 40] = [
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "outlook.com.au",
    "hotmail.com",
    "hotmail.com.au",
    "live.com",
    "live.com.au",
    "msn.com",
    "yahoo.com",
    "yahoo.com.au",
    "ymail.com",
    "rocketmail.com",
    "icloud.com",
    "me.com",
    "mac.com",
    "aol.com",
    "proton.me",
    "protonmail.com",
    "pm.me",
    "gmx.com",
    "gmx.net",
    "mail.com",
    "zoho.com",
    "yandex.com",
    "fastmail.com",
    "fastmail.fm",
    "tutanota.com",
    "hey.com",
    "qq.com",
    "163.com",
    "bigpond.com",
    "bigpond.net.au",
    "optusnet.com.au",
    "iinet.net.au",
    "tpg.com.au",
    "internode.on.net",
    "westnet.com.au",
    "dodo.com.au",
    "aussiebroadband.com.au",
];

pub fn email_domain(email: &str) -> Option<String> {
    let (_, domain) = email.trim().rsplit_once('@')?;
    let domain = domain.trim().trim_end_matches('.').to_lowercase();
    (!domain.is_empty()).then_some(domain)
}

pub fn is_free_webmail(domain: &str) -> bool {
    FREE_WEBMAIL.contains(&domain.trim().trim_end_matches('.').to_lowercase().as_str())
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let current = row[j + 1];
            row[j + 1] = (previous + usize::from(ca != *cb)).min(row[j] + 1).min(current + 1);
            previous = current;
        }
    }
    row[b.len()]
}

/// Why a referee's address is worth checking against the employer they're vouching for, if it is.
pub fn referee_domain_concern(referee_email: &str, employer_domain: Option<&str>) -> Option<String> {
    let referee = email_domain(referee_email)?;
    let employer = employer_domain
        .map(|d| d.trim().trim_end_matches('.').to_lowercase())
        .filter(|d| !d.is_empty() && !is_free_webmail(d))?;
    if referee == employer || referee.ends_with(&format!(".{employer}")) {
        return None;
    }
    if is_free_webmail(&referee) {
        return Some(format!(
            "The referee uses a personal webmail address ({referee}) although the employer has its own domain ({employer}). Worth confirming they work there."
        ));
    }
    (edit_distance(&referee, &employer) <= 2).then(|| {
        format!("The referee's domain ({referee}) looks very like the employer's ({employer}) but isn't the same. Worth checking.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_contact_details() {
        assert_eq!(
            normalise_email(" Jane+jobs@Example.COM ").as_deref(),
            Some("jane@example.com")
        );
        assert_eq!(normalise_email("nope"), None);
        assert_eq!(normalise_phone("0400 123 456").as_deref(), Some("61400123456"));
        assert_eq!(normalise_phone("+61 400 123 456").as_deref(), Some("61400123456"));
        assert_eq!(normalise_phone("123"), None);
    }

    #[test]
    fn classifies_referee_domains() {
        assert!(is_free_webmail("Gmail.com"));
        assert!(is_free_webmail("bigpond.net.au"));
        assert!(!is_free_webmail("defence.gov.au"));

        let concern = referee_domain_concern("name.surname123@gmail.com", Some("acme.com.au"));
        assert!(concern.is_some_and(|c| c.contains("personal webmail")));
        assert!(
            referee_domain_concern("boss@acme-corp.com.au", Some("acmecorp.com.au"))
                .is_some_and(|c| c.contains("looks very like"))
        );
        assert_eq!(referee_domain_concern("boss@acme.com.au", Some("acme.com.au")), None);
        assert_eq!(
            referee_domain_concern("boss@mail.acme.com.au", Some("acme.com.au")),
            None
        );
        assert_eq!(referee_domain_concern("boss@other.org", Some("acme.com.au")), None);
        // A sole trader on webmail has no corporate domain to compare with...
        assert_eq!(referee_domain_concern("a@gmail.com", Some("gmail.com")), None);
        assert_eq!(referee_domain_concern("a@gmail.com", None), None);
    }

    fn prints(items: &[(PrintKind, &str)]) -> HashSet<(PrintKind, String)> {
        items.iter().map(|(k, d)| (*k, d.to_string())).collect()
    }

    #[test]
    fn matches_only_different_people() {
        let mine = prints(&[
            (PrintKind::LinkEmail, "e1"),
            (PrintKind::Resume, "r1"),
            (PrintKind::Phone, "p1"),
        ]);
        let stranger = Uuid::new_v4();
        let me_again = Uuid::new_v4();
        let others = HashMap::from([
            (
                stranger,
                prints(&[
                    (PrintKind::LinkEmail, "e2"),
                    (PrintKind::Resume, "r1"),
                    (PrintKind::Phone, "p1"),
                ]),
            ),
            (
                me_again,
                prints(&[(PrintKind::AccountEmail, "e1"), (PrintKind::Resume, "r1")]),
            ),
        ]);
        let found = matches(&mine, &others);
        assert_eq!(found[&SignalKind::DuplicateResume], vec![stranger]);
        assert_eq!(found[&SignalKind::SharedPhone], vec![stranger]);
        assert!(!found.contains_key(&SignalKind::SharedEmail));
    }

    #[test]
    fn shared_email_needs_two_different_accounts() {
        let mine = prints(&[(PrintKind::Account, "a1"), (PrintKind::LinkEmail, "e1")]);
        let other = Uuid::new_v4();
        let two_accounts = HashMap::from([(
            other,
            prints(&[(PrintKind::Account, "a2"), (PrintKind::AccountEmail, "e1")]),
        )]);
        assert_eq!(matches(&mine, &two_accounts)[&SignalKind::SharedEmail], vec![other]);

        let anonymous = HashMap::from([(other, prints(&[(PrintKind::LinkEmail, "e1")]))]);
        assert!(matches(&mine, &anonymous).is_empty());
    }

    #[test]
    fn spots_an_account_email_that_differs_from_the_link() {
        assert!(account_email_differs(&prints(&[
            (PrintKind::LinkEmail, "e1"),
            (PrintKind::AccountEmail, "e2")
        ])));
        assert!(!account_email_differs(&prints(&[
            (PrintKind::LinkEmail, "e1"),
            (PrintKind::AccountEmail, "e1")
        ])));
        assert!(!account_email_differs(&prints(&[(PrintKind::LinkEmail, "e1")])));
    }

    #[test]
    fn wording_stays_neutral() {
        for kind in [
            SignalKind::DuplicateResume,
            SignalKind::SharedPhone,
            SignalKind::SharedEmail,
            SignalKind::AccountEmailMismatch,
            SignalKind::SameNetworkBurst,
        ] {
            let text = explanation(kind, 2).to_lowercase();
            assert!(!text.contains("fraud") && !text.contains("fake"), "{text}");
        }
    }
}
