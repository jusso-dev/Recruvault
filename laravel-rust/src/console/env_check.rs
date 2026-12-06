use laravel::console::{Console, command};

use crate::config::production::ProductionEnv;

/// Check this environment against the production safety rules. Names variables, never values.
#[command("env:check")]
pub async fn env_check(console: &mut Console) -> laravel::Result<u8> {
    let problems = ProductionEnv::current().problems();
    if problems.is_empty() {
        console.success("Environment check passed. No secret values were printed.");
        return Ok(0);
    }
    for (name, message) in &problems {
        console.error(format!("{name}: {message}"));
    }
    Ok(1)
}
