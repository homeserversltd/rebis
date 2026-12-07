use crate::postures::{self, Posture};
use crate::receipt;
use std::fs;
use std::path::{Path, PathBuf};

pub fn latest_receipt_path(state_dir: &Path) -> PathBuf {
    state_dir.join("receipts").join("latest.json")
}

pub fn read_current_posture(state_dir: &Path) -> Option<Posture> {
    let text = fs::read_to_string(latest_receipt_path(state_dir)).ok()?;
    if receipt::extract_json_bool(&text, "ok") == Some(false) {
        if let Some(desired) = receipt::extract_json_string(&text, "desired_posture")
            .and_then(|posture| postures::parse(&posture).ok())
        {
            if desired == Posture::ArmoredWild {
                return Some(desired);
            }
        }
        let posture = receipt::extract_json_string(&text, "current_posture")
            .or_else(|| receipt::extract_json_string(&text, "previous_posture"))?;
        return postures::parse(&posture).ok();
    }
    let posture = receipt::extract_json_string(&text, "current_posture")
        .or_else(|| receipt::extract_json_string(&text, "desired_posture"))
        .or_else(|| receipt::extract_json_string(&text, "state"))?;
    postures::parse(&posture).ok()
}

pub fn write_latest_receipt(state_dir: &Path, payload: &str) -> Result<(), String> {
    let path = latest_receipt_path(state_dir);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("create receipt dir {parent:?}: {err}"))?;
    }
    fs::write(&path, format!("{payload}\n")).map_err(|err| format!("write receipt {path:?}: {err}"))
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
        path.push(format!("rebus-test-{now}"));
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
