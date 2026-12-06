use std::path::{Component, Path, PathBuf};

use laravel::config::database::ConnectionConfig;
use laravel::console::{Console, command};
use laravel::container::Inject;
use laravel::db::{self, DatabaseManager};
use tokio::io::AsyncReadExt;

use crate::backups::{self, restore};

fn same_database(a: &str, b: &str) -> bool {
    match (url::Url::parse(a), url::Url::parse(b)) {
        (Ok(a), Ok(b)) => {
            a.host_str() == b.host_str() && a.port().unwrap_or(5432) == b.port().unwrap_or(5432) && a.path() == b.path()
        }
        _ => a == b,
    }
}

async fn read_key(source: &Path) -> laravel::Result<String> {
    let mut key = String::new();
    if source == Path::new("-") {
        tokio::io::stdin().read_to_string(&mut key).await?;
    } else {
        key = tokio::fs::read_to_string(source).await?;
    }
    Ok(key.trim().to_owned())
}

fn object_path(root: &Path, key: &str) -> laravel::Result<PathBuf> {
    let relative = Path::new(key);
    if relative.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Err(laravel::Error::msg("Unsafe object key in backup."));
    }
    Ok(root.join(relative))
}

/// Restore an encrypted backup into an isolated database and print counts only.
///
/// Set RESTORE_DATABASE_URL to a database already migrated with `migrate`. The backup key is read
/// from a file, or stdin with `--key-file -`, never from the command line, and is never printed.
#[command("backup:restore")]
pub async fn restore_backup(
    /// The `.rvbak` archive downloaded from R2.
    archive: PathBuf,
    /// The file holding the backup key, or `-` for stdin.
    #[arg(long)]
    key_file: PathBuf,
    /// Empty the target's tables first instead of refusing a non-empty database.
    #[arg(long)]
    truncate: bool,
    /// Write the backed-up storage objects (still ciphertext) under this directory.
    #[arg(long)]
    objects_dir: Option<PathBuf>,
    database: Inject<DatabaseManager>,
    console: &mut Console,
) -> laravel::Result<u8> {
    let Some(target) = std::env::var("RESTORE_DATABASE_URL").ok().filter(|u| !u.is_empty()) else {
        console.error("Set RESTORE_DATABASE_URL to the isolated database to restore into.");
        return Ok(1);
    };
    if std::env::var("DATABASE_URL").is_ok_and(|live| same_database(&target, &live)) {
        console.error("RESTORE_DATABASE_URL must not be the live DATABASE_URL.");
        return Ok(1);
    }

    let contents = restore::open(&tokio::fs::read(&archive).await?, &read_key(&key_file).await?)?;
    database.add_connection("restore", ConnectionConfig::new(target));
    let started = std::time::Instant::now();
    let outcome = db::using_connection("restore", async {
        let migrated = db::query!("SELECT to_regclass('public.migrations') IS NOT NULL AS ok")
            .scalar::<bool>()
            .await?
            .unwrap_or(false);
        if !migrated {
            return Err(laravel::Error::msg("Run `migrate` against RESTORE_DATABASE_URL first."));
        }
        restore::into_database(&contents, truncate).await
    })
    .await;
    database.remove_connection("restore");
    let report = outcome?;

    if let Some(root) = objects_dir {
        for (key, body) in &contents.objects {
            let path = object_path(&root, key)?;
            if let Some(parent) = path.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::write(&path, body).await?;
        }
    }

    let rows: usize = report.tables.iter().map(|(_, n)| n).sum();
    console.line(serde_json::to_string_pretty(&serde_json::json!({
        "createdAt": contents.manifest["createdAt"],
        "tables": report.tables.len(),
        "rows": rows,
        "perTable": report.tables,
        "skippedTables": report.skipped_tables,
        "droppedColumns": report.dropped_columns,
        "objects": report.objects,
        "seconds": started.elapsed().as_secs(),
    }))?);
    Ok(0)
}

/// Run an encrypted backup to R2 now.
#[command("backup:run")]
pub async fn run_backup(console: &mut Console) -> laravel::Result<()> {
    let id = backups::run("manual").await?;
    console.success(format!("Backup {id} finished."));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_the_live_database_and_unsafe_keys() {
        assert!(same_database("postgres://a@db:5432/app", "postgres://b:x@db/app"));
        assert!(!same_database("postgres://db/app_restore", "postgres://db/app"));
        assert!(object_path(Path::new("/r"), "../etc/passwd").is_err());
        assert!(object_path(Path::new("/r"), "/etc/passwd").is_err());
        assert_eq!(
            object_path(Path::new("/r"), "org/a/b").unwrap(),
            PathBuf::from("/r/org/a/b")
        );
    }
}
