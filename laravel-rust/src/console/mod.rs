//! The schedule. Times are UTC, as the Inngest crons were: 16:00 UTC is 02:00 AEST.

mod backups;
mod env_check;

use laravel::schedule::{self, Schedule};
use laravel::time::ToSpan;

use crate::documents::{deletion, migration, reconcile};
use crate::domain::retention;
use crate::jobs::scheduled;

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule
        .call(async || scheduled::queue_retention_purges().await.map(|_| ()))
        .daily_at("16:00")
        .name("retention-purge")
        .on_one_runner();

    schedule
        .call(async || scheduled::queue_expiry_reminders().await.map(|_| ()))
        .daily_at("22:00")
        .name("expiry-reminders")
        .on_one_runner();

    schedule
        .call(async || deletion::process(50, None).await.map(|_| ()))
        .every_minute()
        .name("retry-deletions")
        .without_overlapping_for(10.minutes())
        .on_one_runner();

    schedule
        .call(async || retention::resume_incomplete_erasures().await.map(|_| ()))
        .every_five_minutes()
        .name("resume-erasures")
        .without_overlapping_for(30.minutes())
        .on_one_runner();

    schedule
        .call(async || reconcile::run().await.map(|_| ()))
        .hourly_at(17)
        .name("reconcile-storage")
        .without_overlapping_for(55.minutes())
        .on_one_runner();

    schedule
        .call(async || scheduled::prune_ledger().await.map(|_| ()))
        .daily_at("17:30")
        .name("prune-ledger")
        .on_one_runner();

    schedule
        .call(async || crate::backups::nightly_if_due().await)
        .hourly()
        .name("nightly-backup")
        .without_overlapping_for(55.minutes())
        .on_one_runner();

    schedule
        .call(async || migration::run(25, migration::DEFAULT_LEASE).await.map(|_| ()))
        .every_ten_minutes()
        .name("migrate-legacy-documents")
        .without_overlapping_for(30.minutes())
        .on_one_runner();

    schedule
        .call(async || crate::jobs::queue_talent_pool_expiry().await.map(|_| ()))
        .daily_at("22:30")
        .name("talent-pool-expiry")
        .on_one_runner();

    schedule
        .call(async || scheduled::queue_clearance_reminders().await.map(|_| ()))
        .daily_at("23:00")
        .name("clearance-reminders")
        .on_one_runner();

    schedule
        .call(async || crate::jobs::placements::run_margin_steps().await.map(|_| ()))
        .daily_at("21:30")
        .name("placement-margin-steps")
        .on_one_runner();

    schedule
        .call(async || crate::jobs::placements::queue_licence_reminders().await.map(|_| ()))
        .daily_at("21:45")
        .name("labour-hire-licence-reminders")
        .on_one_runner();

    // Hourly, so a 24-hour hold on a "not progressing" email ends close to when it was promised...
    schedule
        .call(async || crate::jobs::courtesy::queue_courtesy_messages().await.map(|_| ()))
        .hourly_at(23)
        .name("courtesy-updates")
        .without_overlapping_for(55.minutes())
        .on_one_runner();

    schedule
        .call(async || crate::jobs::queue_referee_reminders().await.map(|_| ()))
        .hourly_at(40)
        .name("referee-reminders")
        .on_one_runner();

    // 21:00 UTC is 08:00 AEDT: reminders land at the start of the Australian working day.
    schedule
        .call(async || crate::jobs::timesheets::queue_contractor_reminders().await.map(|_| ()))
        .daily_at("21:00")
        .name("timesheet-contractor-reminders")
        .on_one_runner();

    schedule
        .call(async || crate::jobs::timesheets::queue_approver_reminders().await.map(|_| ()))
        .hourly_at(5)
        .name("timesheet-approver-reminders")
        .without_overlapping_for(55.minutes())
        .on_one_runner();
}
