use serde_json::Value;
use std::collections::{BTreeSet, HashSet};
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

fn valid_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn watch_git_path(path: &str) {
    if let Ok(output) = Command::new("git").args(["rev-parse", "--git-path", path]).output() {
        if output.status.success() {
            if let Ok(path) = String::from_utf8(output.stdout) {
                println!("cargo:rerun-if-changed={}", path.trim());
            }
        }
    }
}

fn watch_schema_tree(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    println!("cargo:rerun-if-changed={}", dir.display());
    let metadata = fs::symlink_metadata(dir)
        .map_err(|error| format!("inspect schema directory {}: {error}", dir.display()))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(format!("schema tree contains non-directory root {}", dir.display()));
    }

    let mut entries = fs::read_dir(dir)
        .map_err(|error| format!("read schema directory {}: {error}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| format!("list schema directory {}: {error}", dir.display()))?;
    entries.sort_by_key(|entry| entry.file_name());

    for entry in entries {
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| format!("inspect schema path {}: {error}", path.display()))?;
        if metadata.file_type().is_symlink() {
            return Err(format!("schema tree refuses symlink {}", path.display()));
        }
        if metadata.is_dir() {
            watch_schema_tree(&path, files)?;
        } else if metadata.is_file() {
            println!("cargo:rerun-if-changed={}", path.display());
            files.push(path);
        } else {
            return Err(format!("schema tree refuses non-file {}", path.display()));
        }
    }
    Ok(())
}

fn relative_schema_path(path: &Path) -> Result<String, String> {
    let relative = path
        .strip_prefix("schema")
        .map_err(|_| format!("schema path escaped schema/: {}", path.display()))?;
    if relative.components().any(|part| !matches!(part, Component::Normal(_))) {
        return Err(format!("schema path is not a normal relative path: {}", path.display()));
    }
    relative
        .to_str()
        .map(|value| value.replace(std::path::MAIN_SEPARATOR, "/"))
        .ok_or_else(|| format!("schema path is not UTF-8: {}", path.display()))
}

fn valid_index_path(path: &str) -> bool {
    !path.is_empty()
        && path != "index.json"
        && !path.starts_with('/')
        && !path.contains('\\')
        && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
        && Path::new(path).components().all(|part| matches!(part, Component::Normal(_)))
}

fn validate_links(value: &Value, ids: &HashSet<String>, location: &str) -> Result<(), String> {
    match value {
        Value::Object(fields) => {
            for (key, child) in fields {
                if key == "schema" || key.ends_with("_schema") {
                    let linked = child.as_str().or_else(|| {
                        child.get("const").and_then(Value::as_str)
                    });
                    if let Some(linked) = linked {
                        if !ids.contains(linked) {
                            return Err(format!("unresolved schema link {location}.{key} -> {linked}"));
                        }
                    } else if key.ends_with("_schema") {
                        return Err(format!("schema link {location}.{key} must name a schema id"));
                    }
                }
                validate_links(child, ids, &format!("{location}.{key}"))?;
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                validate_links(child, ids, &format!("{location}[{index}]"))?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn rust_string(value: &str) -> String {
    format!("{value:?}")
}

fn cook_schemas() -> Result<(), String> {
    let schema_root = Path::new("schema");
    let mut actual_files = Vec::new();
    watch_schema_tree(schema_root, &mut actual_files)?;

    let index_path = schema_root.join("index.json");
    let index_text = fs::read_to_string(&index_path)
        .map_err(|error| format!("read {}: {error}", index_path.display()))?;
    let index: Value = serde_json::from_str(&index_text)
        .map_err(|error| format!("parse {}: {error}", index_path.display()))?;
    let entries = index
        .get("schemas")
        .and_then(Value::as_array)
        .ok_or_else(|| "schema/index.json must contain a schemas array".to_owned())?;

    let mut ids = HashSet::new();
    let mut expected_paths = BTreeSet::new();
    let mut commands = HashSet::new();
    let mut cooked = Vec::with_capacity(entries.len());

    for (position, entry) in entries.iter().enumerate() {
        let location = format!("schema/index.json.schemas[{position}]");
        let id = entry
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
            .ok_or_else(|| format!("{location}.id must be a nonempty string"))?;
        let path = entry
            .get("path")
            .and_then(Value::as_str)
            .filter(|path| valid_index_path(path))
            .ok_or_else(|| format!("{location}.path must be a safe schema-relative path"))?;
        if !ids.insert(id.to_owned()) {
            return Err(format!("duplicate schema id {id:?}"));
        }
        if !expected_paths.insert(path.to_owned()) {
            return Err(format!("duplicate schema path {path:?}"));
        }

        let file_path = schema_root.join(path);
        let text = fs::read_to_string(&file_path)
            .map_err(|error| format!("read schema {id:?} at {}: {error}", file_path.display()))?;
        let document: Value = serde_json::from_str(&text)
            .map_err(|error| format!("parse schema {id:?} at {}: {error}", file_path.display()))?;
        if !document.is_object() {
            return Err(format!("schema {id:?} at {} must be a JSON object", file_path.display()));
        }

        let kind = entry
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{location}.kind must be a string"))?;
        if kind == "command" {
            let command = entry
                .get("command")
                .and_then(Value::as_str)
                .filter(|command| !command.trim().is_empty())
                .ok_or_else(|| format!("{location}.command must be a nonempty string"))?;
            if !commands.insert(command.to_owned()) {
                return Err(format!("duplicate command seat {command:?}"));
            }
            if document.get("path").and_then(Value::as_str) != Some(id) {
                return Err(format!("command schema {id:?} must declare its index id in path"));
            }
            if document.get("command").and_then(Value::as_str) != Some(command) {
                return Err(format!("command schema {id:?} does not match index command {command:?}"));
            }
        } else if document.get("schema").and_then(Value::as_str) != Some(id) {
            return Err(format!("schema document {id:?} must declare its own schema id"));
        }
        cooked.push((id.to_owned(), text));
    }

    let actual_paths = actual_files
        .iter()
        .map(|path| relative_schema_path(path))
        .collect::<Result<BTreeSet<_>, _>>()?
        .into_iter()
        .filter(|path| path != "index.json")
        .collect::<BTreeSet<_>>();
    if actual_paths != expected_paths {
        let unindexed = actual_paths.difference(&expected_paths).cloned().collect::<Vec<_>>();
        let missing = expected_paths.difference(&actual_paths).cloned().collect::<Vec<_>>();
        return Err(format!(
            "schema/index.json parity failed; unindexed files: {unindexed:?}; missing files: {missing:?}"
        ));
    }

    for (id, text) in &cooked {
        let document: Value = serde_json::from_str(text)
            .map_err(|error| format!("parse cooked schema {id:?}: {error}"))?;
        validate_links(&document, &ids, id)?;
    }
    let kernel = cooked
        .iter()
        .find(|(id, _)| id == "rebis.command.v1")
        .ok_or_else(|| "schema index is missing rebis.command.v1".to_owned())?;
    let kernel: Value = serde_json::from_str(&kernel.1)
        .map_err(|error| format!("parse rebis.command.v1: {error}"))?;
    let fields = ["schema", "intent_id", "transition", "version", "timestamp"];
    for required in [&kernel["kernel"]["required"], &kernel["rooms"]["kernel"]["required"]] {
        let names = required.as_array().ok_or("rebis.command.v1 is missing a kernel required list")?;
        if names.len() != fields.len() || fields.iter().any(|field| !names.iter().any(|name| name.as_str() == Some(field))) {
            return Err("rebis.command.v1 must require exactly the five frozen kernel fields".into());
        }
    }
    if kernel["kernel"]["fields"]["schema"]["const"].as_str() != Some("rebis.command.v1")
        || !ids.contains("rebis.receipt.v1")
    {
        return Err("rebis.command.v1 must name its schema and have a paired receipt".into());
    }

    let out_dir = env::var_os("OUT_DIR").ok_or_else(|| "Cargo did not set OUT_DIR".to_owned())?;
    let out_path = PathBuf::from(out_dir).join("schema_registry.rs");
    let mut generated = String::from("// Generated by build.rs; schema bytes are embedded in the binary.\n");
    generated.push_str(&format!("static COOKED_INDEX: &[u8] = {}.as_bytes();\n", rust_string(&index_text)));
    generated.push_str("static COOKED_SCHEMAS: &[(&str, &[u8])] = &[\n");
    for (id, text) in cooked {
        generated.push_str(&format!("    ({}, {}.as_bytes()),\n", rust_string(&id), rust_string(&text)));
    }
    generated.push_str("];\nstatic REGISTRY: std::sync::OnceLock<SchemaRegistry> = std::sync::OnceLock::new();\n");
    fs::write(&out_path, generated)
        .map_err(|error| format!("write {}: {error}", out_path.display()))?;
    Ok(())
}

fn main() {
    println!("cargo:rerun-if-env-changed=REBIS_BUILD_SHA");
    println!("cargo:rerun-if-env-changed=CI_COMMIT_SHA");
    watch_git_path("HEAD");
    watch_git_path("packed-refs");
    if let Ok(output) = Command::new("git").args(["symbolic-ref", "-q", "HEAD"]).output() {
        if output.status.success() {
            if let Ok(reference) = String::from_utf8(output.stdout) {
                watch_git_path(reference.trim());
            }
        }
    }

    let sha = env::var("REBIS_BUILD_SHA")
        .ok()
        .filter(|value| valid_sha(value))
        .or_else(|| env::var("CI_COMMIT_SHA").ok().filter(|value| valid_sha(value)))
        .or_else(|| {
            let output = Command::new("git").args(["rev-parse", "HEAD"]).output().ok()?;
            if !output.status.success() {
                return None;
            }
            let value = String::from_utf8(output.stdout).ok()?.trim().to_owned();
            valid_sha(&value).then_some(value)
        })
        .unwrap_or_else(|| "unknown".to_owned());

    println!("cargo:rustc-env=REBIS_BUILD_SHA={sha}");
    println!("cargo:rustc-env=REBIS_LIVENESS_MARKER=rebis.liveness.v1{sha}");
    cook_schemas().unwrap_or_else(|error| panic!("schema cooker: {error}"));
}
