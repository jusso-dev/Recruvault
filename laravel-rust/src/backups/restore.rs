//! Restores an archive into an isolated, already-migrated database. Ciphertext and wrapped keys
//! are copied as they are: nothing here decrypts a record, and shredded keys stay shredded, so a
//! restore can't bring back access deletion removed. Reports hold counts only.

use std::collections::{HashMap, HashSet};

use laravel::db::{self, sqlx::AssertSqlSafe};

use serde::Serialize;
use serde_json::{Map, Value};

use crate::backups::FRAMEWORK_TABLES;
use crate::backups::archive::{self, Contents};

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub tables: Vec<(String, usize)>,
    pub skipped_tables: Vec<String>,
    pub dropped_columns: usize,
    pub objects: usize,
}

fn ident(name: &str) -> laravel::Result<String> {
    let valid = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid {
        return Err(laravel::Error::msg("Unexpected identifier in backup."));
    }
    Ok(format!("\"{name}\""))
}

/// The tagged values the dump wrote back to SQL-friendly JSON: `$date` to its timestamp text,
/// `$bigint` to its digits.
fn revive(value: &Value) -> Value {
    match value {
        Value::Object(map) if map.len() == 1 => match map.iter().next() {
            Some((tag, Value::String(inner))) if tag == "$date" || tag == "$bigint" || tag == "$bytea" => {
                Value::String(inner.clone())
            }
            _ => Value::Object(map.iter().map(|(k, v)| (k.clone(), revive(v))).collect()),
        },
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (k.clone(), revive(v))).collect()),
        Value::Array(items) => Value::Array(items.iter().map(revive).collect()),
        other => other.clone(),
    }
}

/// Parents before children, from the target's foreign keys.
async fn insert_order(tables: &[String]) -> laravel::Result<Vec<String>> {
    let edges = db::query!(
        "SELECT c.conrelid::regclass::text AS child, c.confrelid::regclass::text AS parent
         FROM pg_constraint c JOIN pg_namespace n ON n.oid = c.connamespace
         WHERE c.contype = 'f' AND n.nspname = 'public'"
    )
    .select()
    .await?;
    let strip = |name: String| name.trim_start_matches("public.").replace('"', "");
    let wanted: HashSet<&String> = tables.iter().collect();
    let mut deps: HashMap<String, HashSet<String>> = tables.iter().map(|t| (t.clone(), HashSet::new())).collect();
    for edge in &edges {
        let (child, parent) = (strip(edge.try_get("child")?), strip(edge.try_get("parent")?));
        if child != parent && wanted.contains(&child) && wanted.contains(&parent) {
            deps.get_mut(&child).expect("table").insert(parent);
        }
    }

    let (mut ordered, mut placed): (Vec<String>, HashSet<String>) = (Vec::new(), HashSet::new());
    while ordered.len() < tables.len() {
        let ready: Vec<String> = tables
            .iter()
            .filter(|t| !placed.contains(*t) && deps[*t].iter().all(|p| placed.contains(p)))
            .cloned()
            .collect();
        if ready.is_empty() {
            return Err(laravel::Error::msg("Backup tables have a foreign-key cycle."));
        }
        for table in ready {
            placed.insert(table.clone());
            ordered.push(table);
        }
    }
    Ok(ordered)
}

pub fn open(archive_bytes: &[u8], backup_key: &str) -> laravel::Result<Contents> {
    let key = archive::decode_key(backup_key).map_err(|e| laravel::Error::msg(e.0))?;
    let plaintext = archive::open(&key, archive_bytes).map_err(|e| laravel::Error::msg(e.0))?;
    archive::read(&plaintext).map_err(|e| laravel::Error::msg(e.0))
}

/// Inserts every table the target still has, through `jsonb_populate_record` so PostgreSQL casts
/// each value to its column type. Refuses a non-empty target unless told to truncate.
pub async fn into_database(contents: &Contents, truncate: bool) -> laravel::Result<Report> {
    let columns =
        db::query!("SELECT table_name, column_name FROM information_schema.columns WHERE table_schema = 'public'")
            .select()
            .await?;
    let mut target: HashMap<String, HashSet<String>> = HashMap::new();
    for row in &columns {
        target
            .entry(row.try_get("table_name")?)
            .or_default()
            .insert(row.try_get("column_name")?);
    }
    target.retain(|table, _| !FRAMEWORK_TABLES.contains(&table.as_str()));

    let mut report = Report {
        skipped_tables: contents
            .tables
            .iter()
            .filter(|(t, _)| !target.contains_key(t))
            .map(|(t, _)| t.clone())
            .collect(),
        ..Report::default()
    };
    let by_name: HashMap<&String, &Vec<Map<String, Value>>> = contents
        .tables
        .iter()
        .filter(|(t, _)| target.contains_key(t))
        .map(|(t, r)| (t, r))
        .collect();
    let names: Vec<String> = by_name.keys().map(|t| (*t).clone()).collect();

    db::transaction(async |tx| {
        let all: Vec<String> = target.keys().filter_map(|t| ident(t).ok()).collect();
        if truncate {
            tx.query(AssertSqlSafe(format!("TRUNCATE {} CASCADE", all.join(", ")))).statement().await?;
        } else {
            for table in &all {
                if tx.query(AssertSqlSafe(format!("SELECT 1 FROM {table} LIMIT 1"))).select_one().await?.is_some() {
                    return Err(laravel::Error::msg("The target database is not empty. Restore only into an isolated database."));
                }
            }
        }

        for table in insert_order(&names).await? {
            let rows = by_name[&table];
            let known = &target[&table];
            let quoted = ident(&table)?;
            let backup_columns: HashSet<&String> = rows.iter().flat_map(|r| r.keys()).collect();
            report.dropped_columns += backup_columns.iter().filter(|c| !known.contains(**c)).count();

            for row in rows {
                let kept: Map<String, Value> = row.iter().filter(|(k, _)| known.contains(*k)).map(|(k, v)| (k.clone(), revive(v))).collect();
                if kept.is_empty() {
                    continue;
                }
                let columns = kept.keys().map(|c| ident(c)).collect::<laravel::Result<Vec<_>>>()?.join(", ");
                let record = Value::Object(kept);
                let sql = format!("INSERT INTO {quoted} ({columns}) SELECT {columns} FROM jsonb_populate_record(NULL::{quoted}, $1::jsonb)");
                tx.query(AssertSqlSafe(sql)).bind(record.to_string()).insert().await?;
            }
            report.tables.push((table.clone(), rows.len()));
        }
        Ok(())
    })
    .await?;

    report.objects = contents.objects.len();
    Ok(report)
}
