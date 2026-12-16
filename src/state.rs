use crate::postures::{self, Posture};
use crate::receipt;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub fn latest_receipt_path(state_dir: &Path) -> PathBuf {
    state_dir.join("receipts").join("latest.json")
}

pub fn read_current_posture(state_dir: &Path) -> Option<Posture> {
    let text = fs::read_to_string(latest_receipt_path(state_dir)).ok()?;
    if receipt::extract_json_bool(&text, "ok") == Some(false) {
        let posture = |key| receipt::extract_json_string(&text, key)
            .and_then(|value| postures::parse(&value).ok());
        if (receipt::extract_json_string(&text, "action").as_deref() == Some("boot-replay")
            && posture("desired_posture") == Some(Posture::ArmoredWild))
            || posture("current_posture") == Some(Posture::ArmoredWild)
            || posture("previous_posture") == Some(Posture::ArmoredWild)
        {
            return Some(Posture::ArmoredWild);
        }
        return posture("current_posture").or_else(|| posture("previous_posture"));
    }
    let posture = receipt::extract_json_string(&text, "current_posture")
        .or_else(|| receipt::extract_json_string(&text, "desired_posture"))
        .or_else(|| receipt::extract_json_string(&text, "state"))?;
    postures::parse(&posture).ok()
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

pub fn write_latest_receipt(state_dir: &Path, payload: &str) -> Result<(), String> {
    let path = latest_receipt_path(state_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("create receipt dir {parent:?}: {err}"))?;
    }
    let parent = path.parent().expect("receipt path has a parent");
    loop {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!("latest.json.tmp.{}.{}", std::process::id(), sequence));
        let mut file = match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(file) => file,
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("create receipt temp {temp:?}: {err}")),
        };
        let result = writeln!(file, "{payload}")
            .map_err(|err| format!("write receipt temp {temp:?}: {err}"))
            .and_then(|()| fs::rename(&temp, &path)
                .map_err(|err| format!("rename receipt {temp:?} to {path:?}: {err}")));
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        return result;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::receipt;
    use std::env;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_state() -> PathBuf {
        let mut path = env::temp_dir();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        path.push(format!("rebis-test-{now}"));
        path
    }

    #[test]
    fn receipt_round_trip_drives_toggle_memory() {
        let dir = temp_state();
        let receipt = receipt::build(
            "open-home",
            Posture::OpenHome,
            Posture::ArmoredWild,
            false,
            &dir,
        );
        write_latest_receipt(&dir, &receipt::to_json(&receipt)).unwrap();
        assert_eq!(read_current_posture(&dir), Some(Posture::OpenHome));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn failed_armored_receipt_preserves_armored_last_cast() {
        let dir = temp_state();
        let payload = r#"{"ok":false,"action":"boot-replay","current_posture":"open-home","desired_posture":"armored-wild","previous_posture":"open-home"}"#;
        write_latest_receipt(&dir, payload).unwrap();
        assert_eq!(read_current_posture(&dir), Some(Posture::ArmoredWild));
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn failed_local_receipt_keeps_current_posture_memory() {
        let dir = temp_state();
        let payload = r#"{"ok":false,"action":"local","current_posture":"armored-wild","desired_posture":"open-home","previous_posture":"armored-wild"}"#;
        write_latest_receipt(&dir, payload).unwrap();
        assert_eq!(read_current_posture(&dir), Some(Posture::ArmoredWild));
        fs::remove_dir_all(dir).ok();
    }
}
