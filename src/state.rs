use crate::postures::{self, Posture};
use crate::receipt;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use serde_json::{json, Map, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DATABASE_NAME: &str = "rebis.sqlite3";
const MAX_TEXT_BYTES: usize = 4096;
const MAX_STEPS: usize = 128;
const MAX_FACTS: usize = 128;
const MAX_LEGACY_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub cast: Option<Posture>,
    pub receipt: Option<Value>,
}

#[derive(Clone, Debug)]
pub struct Interrupted {
    pub id: String,
    pub action: String,
    pub desired: Posture,
}

pub struct Run {
    database: PathBuf,
    id: String,
    action: String,
    desired: Posture,
    last_cast: Option<Posture>,
}

fn latest_receipt_path(state_dir: &Path) -> PathBuf {
    state_dir.join("receipts").join("latest.json")
}

fn database_path(state_dir: &Path) -> PathBuf {
    state_dir.join(DATABASE_NAME)
}

pub fn read_latest(state_dir: &Path) -> Result<Snapshot, String> {
    let database = database_path(state_dir);
    match fs::metadata(&database) {
        Ok(metadata) if metadata.is_file() => read_database_snapshot(&database, state_dir),
        Ok(_) => Err(format!("state database path {database:?} is not a regular file")),
        Err(error) if error.kind() == ErrorKind::NotFound => read_legacy_snapshot(state_dir),
        Err(error) => Err(format!("inspect state database {database:?}: {error}")),
    }
}

fn read_database_snapshot(database: &Path, state_dir: &Path) -> Result<Snapshot, String> {
    let mut connection = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|error| format!("open state database {database:?}: {error}"))?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|error| format!("set state database timeout {database:?}: {error}"))?;

    let snapshot = connection.transaction()
        .map_err(|error| format!("begin state snapshot {database:?}: {error}"))?;
    let initialized: bool = snapshot.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'rebis_cast')",
        [], |row| row.get(0),
    ).map_err(|error| format!("inspect state schema {database:?}: {error}"))?;
    if !initialized {
        return read_legacy_snapshot(state_dir);
    }
    let cast_name: Option<String> = snapshot
        .query_row(
            "SELECT posture FROM rebis_cast WHERE singleton = 1",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(|error| format!("read persisted cast from {database:?}: {error}"))?;
    let cast = cast_name
        .as_deref()
        .map(parse_stored_posture)
        .transpose()?;

    let deed = snapshot
        .query_row(
            "SELECT action, desired_posture, previous_posture, current_posture, transition_id, \
             ok, mutation_performed, mode, applied_steps_json, verified_facts_json, \
             failed_step, failed_dimension, rollback_result, meaning \
             FROM rebis_deeds WHERE singleton = 1",
            [],
            |row| {
                Ok(StoredDeed {
                    action: row.get(0)?,
                    desired_posture: row.get(1)?,
                    previous_posture: row.get(2)?,
                    current_posture: row.get(3)?,
                    transition_id: row.get(4)?,
                    ok: row.get(5)?,
                    mutation_performed: row.get(6)?,
                    mode: row.get(7)?,
                    applied_steps_json: row.get(8)?,
                    verified_facts_json: row.get(9)?,
                    failed_step: row.get(10)?,
                    failed_dimension: row.get(11)?,
                    rollback_result: row.get(12)?,
                    meaning: row.get(13)?,
                })
            },
        )
        .optional()
        .map_err(|error| format!("read latest deed from {database:?}: {error}"))?
        .map(stored_deed_value)
        .transpose()?;

    let legacy = if cast.is_none() || deed.is_none() {
        Some(read_legacy_snapshot(state_dir)?)
    } else {
        None
    };
    Ok(Snapshot {
        cast: cast.or_else(|| legacy.as_ref().and_then(|snapshot| snapshot.cast)),
        receipt: deed.or_else(|| legacy.and_then(|snapshot| snapshot.receipt)),
    })
}

#[derive(Debug)]
struct StoredDeed {
    action: String,
    desired_posture: String,
    previous_posture: String,
    current_posture: String,
    transition_id: String,
    ok: i64,
    mutation_performed: i64,
    mode: String,
    applied_steps_json: String,
    verified_facts_json: String,
    failed_step: Option<String>,
    failed_dimension: Option<String>,
    rollback_result: String,
    meaning: String,
}

fn stored_deed_value(deed: StoredDeed) -> Result<Value, String> {
    let desired = parse_stored_posture(&deed.desired_posture)?;
    let previous = parse_stored_posture(&deed.previous_posture)?;
    let current = parse_stored_posture(&deed.current_posture)?;
    let ok = integer_bool(deed.ok, "ok")?;
    let mutation_performed = integer_bool(deed.mutation_performed, "mutation_performed")?;
    let steps: Value = serde_json::from_str(&deed.applied_steps_json)
        .map_err(|error| format!("decode stored applied steps: {error}"))?;
    let facts: Value = serde_json::from_str(&deed.verified_facts_json)
        .map_err(|error| format!("decode stored verified facts: {error}"))?;
    let applied_steps = project_steps(&steps)
        .ok_or_else(|| "stored applied steps are not a bounded native projection".to_string())?;
    let verified_facts = project_facts(&facts)
        .ok_or_else(|| "stored verified facts are not a bounded native projection".to_string())?;
    let has_fact = |token| verified_facts.as_array().into_iter().flatten()
        .any(|fact| fact.as_str() == Some(token));
    let previous = (!has_fact(receipt::PREVIOUS_UNAVAILABLE)).then_some(previous);
    let current = (!has_fact(receipt::CURRENT_UNAVAILABLE)).then_some(current);
    for (name, value) in [
        ("action", deed.action.as_str()),
        ("transition_id", deed.transition_id.as_str()),
        ("mode", deed.mode.as_str()),
        ("rollback_result", deed.rollback_result.as_str()),
        ("meaning", deed.meaning.as_str()),
    ] {
        ensure_bounded(name, value)?;
    }
    for (name, value) in [
        ("failed_step", deed.failed_step.as_deref()),
        ("failed_dimension", deed.failed_dimension.as_deref()),
    ] {
        if let Some(value) = value {
            ensure_bounded(name, value)?;
        }
    }
    let mut value = json!({
        "action": deed.action,
        "applied_steps": applied_steps,
        "desired_archetype": desired.archetype(),
        "desired_posture": desired.canonical(),
        "desired_side": desired.side(),
        "failed_dimension": deed.failed_dimension,
        "failed_step": deed.failed_step,
        "meaning": deed.meaning,
        "mode": deed.mode,
        "mutation_performed": mutation_performed,
        "ok": ok,
        "rollback_or_fail_closed_result": deed.rollback_result,
        "schema": receipt::SCHEMA,
        "transition_id": deed.transition_id,
        "verified_facts": verified_facts,
    });
    receipt::project_observed_postures(&mut value, previous, current);
    Ok(value)
}

fn integer_bool(value: i64, field: &str) -> Result<bool, String> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(format!("stored {field} value {value} is not boolean")),
    }
}

fn read_legacy_snapshot(state_dir: &Path) -> Result<Snapshot, String> {
    let path = latest_receipt_path(state_dir);
    let metadata = match fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(Snapshot {
                cast: None,
                receipt: None,
            })
        }
        Err(error) => return Err(format!("inspect legacy receipt {path:?}: {error}")),
    };
    if metadata.len() > MAX_LEGACY_BYTES as u64 {
        return Err(format!("legacy receipt {path:?} exceeds the bounded read size"));
    }
    if !metadata.is_file() {
        return Err(format!("legacy receipt {path:?} is not a regular file"));
    }
    let mut text = String::new();
    File::open(&path)
        .and_then(|file| file.take(MAX_LEGACY_BYTES as u64 + 1).read_to_string(&mut text))
        .map_err(|error| format!("read legacy receipt {path:?}: {error}"))?;
    if text.len() > MAX_LEGACY_BYTES {
        return Err(format!("legacy receipt {path:?} exceeds the bounded read size"));
    }
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| format!("parse legacy receipt {path:?}: {error}"))?;
    Ok(Snapshot {
        cast: legacy_cast(&value),
        receipt: filter_legacy_native(&value),
    })
}

fn filter_legacy_native(value: &Value) -> Option<Value> {
    let source = value.as_object()?;
    let mut projected = Map::new();
    for key in [
        "action",
        "current_posture",
        "desired_archetype",
        "desired_posture",
        "desired_side",
        "meaning",
        "mode",
        "previous_posture",
        "rollback_or_fail_closed_result",
        "schema",
        "transition_id",
        "error",
        "reason",
    ] {
        if let Some(text) = source.get(key).and_then(Value::as_str) {
            if text.len() <= MAX_TEXT_BYTES {
                projected.insert(key.to_string(), Value::String(text.to_string()));
            }
        }
    }
    for key in ["ok", "mutation_performed"] {
        if let Some(flag) = source.get(key).and_then(Value::as_bool) {
            projected.insert(key.to_string(), Value::Bool(flag));
        }
    }
    for key in ["failed_dimension", "failed_step"] {
        if let Some(value) = source.get(key) {
            if value.is_null()
                || value
                    .as_str()
                    .is_some_and(|text| text.len() <= MAX_TEXT_BYTES)
            {
                projected.insert(key.to_string(), value.clone());
            }
        }
    }
    if let Some(value) = source.get("applied_steps").and_then(project_steps) {
        projected.insert("applied_steps".to_string(), value);
    }
    if let Some(value) = source.get("verified_facts").and_then(project_facts) {
        projected.insert("verified_facts".to_string(), value);
    }
    for key in ["valid_commands", "valid_postures", "next_commands"] {
        if let Some(value) = source.get(key).and_then(project_string_array) {
            projected.insert(key.to_string(), value);
        }
    }
    if projected.is_empty() {
        None
    } else {
        Some(Value::Object(projected))
    }
}

fn project_steps(value: &Value) -> Option<Value> {
    let steps = value.as_array()?;
    if steps.len() > MAX_STEPS {
        return None;
    }
    let mut projected = Vec::with_capacity(steps.len());
    for step in steps {
        let source = step.as_object()?;
        let mut target = Map::new();
        for key in ["command_shape", "dimension", "name", "status", "verify"] {
            let text = source.get(key)?.as_str()?;
            if text.len() > MAX_TEXT_BYTES {
                return None;
            }
            target.insert(key.to_string(), Value::String(text.to_string()));
        }
        projected.push(Value::Object(target));
    }
    Some(Value::Array(projected))
}

fn project_facts(value: &Value) -> Option<Value> {
    let facts = value.as_array()?;
    if facts.len() > MAX_FACTS {
        return None;
    }
    let mut projected = Vec::with_capacity(facts.len());
    for fact in facts {
        let text = fact.as_str()?;
        if text.len() > MAX_TEXT_BYTES {
            return None;
        }
        projected.push(Value::String(text.to_string()));
    }
    Some(Value::Array(projected))
}

fn project_string_array(value: &Value) -> Option<Value> {
    let values = value.as_array()?;
    if values.len() > MAX_FACTS {
        return None;
    }
    let mut projected = Vec::with_capacity(values.len());
    for item in values {
        let text = item.as_str()?;
        if text.len() > MAX_TEXT_BYTES {
            return None;
        }
        projected.push(Value::String(text.to_string()));
    }
    Some(Value::Array(projected))
}

fn legacy_cast(value: &Value) -> Option<Posture> {
    let posture = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .and_then(|name| postures::parse(name).ok())
    };
    if value.get("ok").and_then(Value::as_bool) == Some(false) {
        let armored_boot = value.get("action").and_then(Value::as_str) == Some("boot-replay")
            && posture("desired_posture") == Some(Posture::ArmoredWild);
        if armored_boot
            || posture("current_posture") == Some(Posture::ArmoredWild)
            || posture("previous_posture") == Some(Posture::ArmoredWild)
        {
            return Some(Posture::ArmoredWild);
        }
        return posture("current_posture").or_else(|| posture("previous_posture"));
    }
    posture("current_posture")
        .or_else(|| posture("desired_posture"))
        .or_else(|| posture("state"))
}

fn parse_stored_posture(value: &str) -> Result<Posture, String> {
    let posture = postures::parse(value)
        .map_err(|error| format!("invalid posture in state database: {error}"))?;
    if posture.canonical() != value {
        return Err(format!("non-canonical posture in state database: {value:?}"));
    }
    Ok(posture)
}

fn ensure_bounded(field: &str, value: &str) -> Result<(), String> {
    if value.len() > MAX_TEXT_BYTES {
        Err(format!("native deed field {field} exceeds its bound"))
    } else {
        Ok(())
    }
}

pub fn lock_transition(state_dir: &Path) -> Result<File, String> {
    fs::create_dir_all(state_dir)
        .map_err(|err| format!("create state dir {state_dir:?}: {err}"))?;
    let path = state_dir.join("rebis.lock");
    let file = OpenOptions::new().write(true).create(true).open(&path)
        .map_err(|err| format!("open transition lock {path:?}: {err}"))?;
    file.lock().map_err(|err| format!("lock transition {path:?}: {err}"))?;
    Ok(file)
}

pub fn start_run(
    state_dir: &Path,
    run_id: &str,
    action: &str,
    previous: Posture,
    desired: Posture,
    last_cast: Option<Posture>,
) -> Result<(Run, Vec<Interrupted>), String> {
    ensure_bounded("run id", run_id)?;
    ensure_bounded("action", action)?;
    fs::create_dir_all(state_dir)
        .map_err(|error| format!("create state dir {state_dir:?}: {error}"))?;
    let database = database_path(state_dir);
    let mut connection = Connection::open(&database)
        .map_err(|error| format!("open state database {database:?}: {error}"))?;
    connection
        .busy_timeout(Duration::from_secs(5))
        .map_err(|error| format!("set state database timeout {database:?}: {error}"))?;
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| format!("begin state transaction {database:?}: {error}"))?;
    transaction.execute_batch(
        "CREATE TABLE IF NOT EXISTS rebis_cast (
            singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
            posture TEXT NOT NULL CHECK (posture IN ('open-home', 'armored-wild'))
        );
        CREATE TABLE IF NOT EXISTS rebis_runs (
            id TEXT PRIMARY KEY NOT NULL,
            action TEXT NOT NULL,
            previous_posture TEXT NOT NULL CHECK (previous_posture IN ('open-home', 'armored-wild')),
            desired_posture TEXT NOT NULL CHECK (desired_posture IN ('open-home', 'armored-wild')),
            last_cast TEXT CHECK (last_cast IS NULL OR last_cast IN ('open-home', 'armored-wild')),
            started_at INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS rebis_deeds (
            singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
            action TEXT NOT NULL,
            desired_posture TEXT NOT NULL CHECK (desired_posture IN ('open-home', 'armored-wild')),
            previous_posture TEXT NOT NULL CHECK (previous_posture IN ('open-home', 'armored-wild')),
            current_posture TEXT NOT NULL CHECK (current_posture IN ('open-home', 'armored-wild')),
            transition_id TEXT NOT NULL,
            ok INTEGER NOT NULL CHECK (ok IN (0, 1)),
            mutation_performed INTEGER NOT NULL CHECK (mutation_performed IN (0, 1)),
            mode TEXT NOT NULL,
            applied_steps_json TEXT NOT NULL,
            verified_facts_json TEXT NOT NULL,
            failed_step TEXT,
            failed_dimension TEXT,
            rollback_result TEXT NOT NULL,
            meaning TEXT NOT NULL
        );",
    )
    .map_err(|error| format!("initialize state database {database:?}: {error}"))?;

    let persisted_cast: Option<Posture> = transaction
        .query_row(
            "SELECT posture FROM rebis_cast WHERE singleton = 1",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| format!("read persisted cast from {database:?}: {error}"))?
        .as_deref()
        .map(parse_stored_posture)
        .transpose()?;
    let old_runs = {
        let mut statement = transaction
            .prepare("SELECT id, action, desired_posture, last_cast FROM rebis_runs ORDER BY rowid")
            .map_err(|error| format!("read interrupted runs from {database:?}: {error}"))?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                ))
            })
            .map_err(|error| format!("read interrupted runs from {database:?}: {error}"))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .map_err(|error| format!("decode interrupted runs from {database:?}: {error}"))?
    };
    let mut interrupted = Vec::with_capacity(old_runs.len());
    let mut abandoned_cast = None;
    for (id, old_action, old_desired, old_cast) in &old_runs {
        ensure_bounded("interrupted run id", id)?;
        ensure_bounded("interrupted action", old_action)?;
        let old_desired = parse_stored_posture(old_desired)?;
        if abandoned_cast.is_none() {
            abandoned_cast = old_cast
                .as_deref()
                .map(parse_stored_posture)
                .transpose()?;
        }
        interrupted.push(Interrupted {
            id: id.clone(),
            action: old_action.clone(),
            desired: old_desired,
        });
    }
    let had_persisted_cast = persisted_cast.is_some();
    let effective_cast = persisted_cast.or(last_cast).or(abandoned_cast);
    if !had_persisted_cast {
        if let Some(cast) = effective_cast {
            transaction
                .execute(
                    "INSERT INTO rebis_cast (singleton, posture) VALUES (1, ?1)",
                    [cast.canonical()],
                )
                .map_err(|error| format!("persist starting cast in {database:?}: {error}"))?;
        }
    }
    transaction
        .execute("DELETE FROM rebis_runs", [])
        .map_err(|error| format!("retire interrupted runs in {database:?}: {error}"))?;
    let started_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64;
    transaction
        .execute(
            "INSERT INTO rebis_runs (id, action, previous_posture, desired_posture, last_cast, started_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                run_id,
                action,
                previous.canonical(),
                desired.canonical(),
                effective_cast.map(Posture::canonical),
                started_at,
            ],
        )
        .map_err(|error| format!("insert active run in {database:?}: {error}"))?;
    transaction
        .commit()
        .map_err(|error| format!("commit active run in {database:?}: {error}"))?;
    Ok((
        Run {
            database,
            id: run_id.to_string(),
            action: action.to_string(),
            desired,
            last_cast: effective_cast,
        },
        interrupted,
    ))
}

impl Run {
    pub fn settle(self, receipt_value: &receipt::Receipt) -> Result<(), String> {
        if receipt_value.transition_id != self.id || receipt_value.action != self.action || receipt_value.desired_posture != self.desired {
            return Err("receipt does not match its active run".to_string());
        }
        let native = receipt::native(receipt_value);
        let fields = deed_fields(&native)?;
        // A failed act cannot discard a previously committed armored cast.
        let cast = if !receipt_value.ok && self.last_cast == Some(Posture::ArmoredWild) {
            self.last_cast
        } else {
            legacy_cast(&native)
        };
        let mut connection = Connection::open_with_flags(&self.database, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|error| format!("open state database {:?}: {error}", self.database))?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .map_err(|error| format!("set state database timeout {:?}: {error}", self.database))?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|error| format!("begin settlement transaction {:?}: {error}", self.database))?;
        let active: bool = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM rebis_runs WHERE id = ?1)",
                [&self.id],
                |row| row.get(0),
            )
            .map_err(|error| format!("verify active run {:?}: {error}", self.database))?;
        if !active {
            return Err(format!("active run {:?} is no longer present", self.id));
        }
        transaction
            .execute(
                "INSERT INTO rebis_deeds (
                    singleton, action, desired_posture, previous_posture, current_posture,
                    transition_id, ok, mutation_performed, mode, applied_steps_json,
                    verified_facts_json, failed_step, failed_dimension, rollback_result, meaning
                 ) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
                 ON CONFLICT(singleton) DO UPDATE SET
                   action=excluded.action, desired_posture=excluded.desired_posture,
                   previous_posture=excluded.previous_posture, current_posture=excluded.current_posture,
                   transition_id=excluded.transition_id, ok=excluded.ok,
                   mutation_performed=excluded.mutation_performed, mode=excluded.mode,
                   applied_steps_json=excluded.applied_steps_json, verified_facts_json=excluded.verified_facts_json,
                   failed_step=excluded.failed_step, failed_dimension=excluded.failed_dimension,
                   rollback_result=excluded.rollback_result, meaning=excluded.meaning",
                params![
                    fields.action,
                    fields.desired.canonical(),
                    // Keep the existing two-value columns. The facts record
                    // which slots are unavailable and mask them on readback.
                    fields.previous.unwrap_or(fields.desired).canonical(),
                    fields.current.unwrap_or(fields.desired).canonical(),
                    fields.transition_id,
                    fields.ok,
                    fields.mutation_performed,
                    fields.mode,
                    fields.applied_steps_json,
                    fields.verified_facts_json,
                    fields.failed_step,
                    fields.failed_dimension,
                    fields.rollback_result,
                    fields.meaning,
                ],
            )
            .map_err(|error| format!("record settled deed in {:?}: {error}", self.database))?;
        if let Some(cast) = cast {
            transaction
                .execute(
                    "INSERT INTO rebis_cast (singleton, posture) VALUES (1, ?1)
                     ON CONFLICT(singleton) DO UPDATE SET posture = excluded.posture",
                    [cast.canonical()],
                )
                .map_err(|error| format!("update persisted cast in {:?}: {error}", self.database))?;
        }
        transaction
            .execute("DELETE FROM rebis_runs WHERE id = ?1", [&self.id])
            .map_err(|error| format!("remove settled run from {:?}: {error}", self.database))?;
        transaction
            .commit()
            .map_err(|error| format!("commit settled deed in {:?}: {error}", self.database))
    }
}

struct DeedFields {
    action: String,
    desired: Posture,
    previous: Option<Posture>,
    current: Option<Posture>,
    transition_id: String,
    ok: bool,
    mutation_performed: bool,
    mode: String,
    applied_steps_json: String,
    verified_facts_json: String,
    failed_step: Option<String>,
    failed_dimension: Option<String>,
    rollback_result: String,
    meaning: String,
}

fn deed_fields(value: &Value) -> Result<DeedFields, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "native receipt is not a JSON object".to_string())?;
    let string = |key: &str| -> Result<String, String> {
        let value = object
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| format!("native receipt field {key} is not a string"))?;
        ensure_bounded(key, value)?;
        Ok(value.to_string())
    };
    let optional_string = |key: &str| -> Result<Option<String>, String> {
        match object.get(key) {
            Some(Value::Null) => Ok(None),
            Some(Value::String(value)) => {
                ensure_bounded(key, value)?;
                Ok(Some(value.clone()))
            }
            _ => Err(format!("native receipt field {key} is not string-or-null")),
        }
    };
    let observed = |key| object.get(key).map(|_| string(key).and_then(|name| parse_stored_posture(&name))).transpose();
    let bool_field = |key: &str| -> Result<bool, String> {
        object
            .get(key)
            .and_then(Value::as_bool)
            .ok_or_else(|| format!("native receipt field {key} is not boolean"))
    };
    let steps = project_steps(
        object
            .get("applied_steps")
            .ok_or_else(|| "native receipt has no applied_steps array".to_string())?,
    )
    .ok_or_else(|| "native applied_steps exceed the bounded projection".to_string())?;
    let facts = project_facts(
        object
            .get("verified_facts")
            .ok_or_else(|| "native receipt has no verified_facts array".to_string())?,
    )
    .ok_or_else(|| "native verified_facts exceed the bounded projection".to_string())?;
    let applied_steps_json = serde_json::to_string(&steps)
        .map_err(|error| format!("encode native applied steps: {error}"))?;
    let verified_facts_json = serde_json::to_string(&facts)
        .map_err(|error| format!("encode native verified facts: {error}"))?;
    Ok(DeedFields {
        action: string("action")?,
        desired: parse_stored_posture(&string("desired_posture")?)?,
        previous: observed("previous_posture")?,
        current: observed("current_posture")?,
        transition_id: string("transition_id")?,
        ok: bool_field("ok")?,
        mutation_performed: bool_field("mutation_performed")?,
        mode: string("mode")?,
        applied_steps_json,
        verified_facts_json,
        failed_step: optional_string("failed_step")?,
        failed_dimension: optional_string("failed_dimension")?,
        rollback_result: string("rollback_or_fail_closed_result")?,
        meaning: string("meaning")?,
    })
}
