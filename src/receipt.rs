use crate::armament::{self, ExecutionContext, ExecutionMode};
use crate::postures::{self, Posture, Step};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SECRET_REDACTION: &str = "[REDACTED]";
pub const SCHEMA: &str = "rebis.receipt.v1";

#[derive(Clone, Debug)]
pub struct Receipt {
    pub ok: bool,
    pub action: String,
    pub desired_posture: Posture,
    pub previous_posture: Posture,
    pub current_posture: Posture,
    pub transition_id: String,
    pub mutation_performed: bool,
    pub mode: String,
    pub applied_steps: Vec<Step>,
    pub verified_facts: Vec<String>,
    pub failed_step: Option<String>,
    pub failed_dimension: Option<String>,
    pub rollback_or_fail_closed_result: String,
    pub meaning: String,
}

pub fn build(
    action: &str,
    desired: Posture,
    previous: Posture,
    write_mode: bool,
    state_dir: &std::path::Path,
) -> Receipt {
    let mode_kind = if write_mode {
        ExecutionMode::Live
    } else {
        ExecutionMode::PlanOnly
    };
    let context = ExecutionContext::new(mode_kind, state_dir);
    let transition = armament::run_transition(postures::children_for(desired), &context);
    let mode = match mode_kind {
        ExecutionMode::PlanOnly => "plan-only",
        ExecutionMode::Live => "live-two-state",
    }
    .to_string();
    let current_posture = if transition.ok { desired } else { previous };
    Receipt {
        ok: transition.ok,
        action: action.to_string(),
        desired_posture: desired,
        previous_posture: previous,
        current_posture,
        transition_id: transition_id(action, desired),
        mutation_performed: write_mode,
        mode,
        applied_steps: transition.steps,
        verified_facts: transition.facts,
        failed_step: transition.failed_step,
        failed_dimension: transition.failed_dimension,
        rollback_or_fail_closed_result: rollback_result(desired, transition.ok).to_string(),
        meaning: meaning(desired, transition.ok).to_string(),
    }
}

pub fn to_json(receipt: &Receipt) -> String {
    let steps = receipt
        .applied_steps
        .iter()
        .map(step_to_json)
        .collect::<Vec<_>>()
        .join(",");
    let facts = receipt
        .verified_facts
        .iter()
        .map(|v| json_string(v))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{\"action\":{},\"applied_steps\":[{}],\"current_posture\":\"{}\",\"desired_archetype\":\"{}\",\"desired_posture\":\"{}\",\"desired_side\":\"{}\",\"failed_dimension\":{},\"failed_step\":{},\"meaning\":{},\"mode\":{},\"mutation_performed\":{},\"ok\":{},\"previous_posture\":\"{}\",\"rollback_or_fail_closed_result\":{},\"schema\":\"{}\",\"secret_material\":\"{}\",\"transition_id\":{},\"verified_facts\":[{}]}}",
        json_string(&receipt.action),
        steps,
        receipt.current_posture.canonical(),
        receipt.desired_posture.archetype(),
        receipt.desired_posture.canonical(),
        receipt.desired_posture.side(),
        opt_json(&receipt.failed_dimension),
        opt_json(&receipt.failed_step),
        json_string(&receipt.meaning),
        json_string(&receipt.mode),
        receipt.mutation_performed,
        receipt.ok,
        receipt.previous_posture.canonical(),
        json_string(&receipt.rollback_or_fail_closed_result),
        SCHEMA,
        SECRET_REDACTION,
        json_string(&receipt.transition_id),
        facts
    )
}

pub fn error_json(err: &str) -> String {
    let commands = crate::cli::valid_commands().iter().map(|value| json_string(value)).collect::<Vec<_>>().join(",");
    let postures = crate::cli::valid_postures().iter().map(|value| json_string(value)).collect::<Vec<_>>().join(",");
    format!(
        "{{\"ok\":false,\"schema\":\"{}\",\"action\":\"error\",\"error\":{},\"secret_material\":\"{}\",\"valid_commands\":[{}],\"valid_postures\":[{}],\"next_commands\":[\"rebis help\",\"rebis version\"]}}",
        SCHEMA,
        json_string(err),
        SECRET_REDACTION,
        commands,
        postures
    )
}

fn step_to_json(step: &Step) -> String {
    format!(
        "{{\"command_shape\":{},\"dimension\":{},\"name\":{},\"status\":\"declared\",\"verify\":{}}}",
        json_string(step.command_shape),
        json_string(step.dimension),
        json_string(step.name),
        json_string(step.verify)
    )
}

fn meaning(posture: Posture, ok: bool) -> &'static str {
    if !ok {
        return "Rebis refused the requested two-state transition before entering a false posture.";
    }
    match posture {
        Posture::OpenHome => crate::postures::open_home::MEANING,
        Posture::ArmoredWild => crate::postures::armored_wild::MEANING,
    }
}

fn rollback_result(posture: Posture, ok: bool) -> &'static str {
    match posture {
        Posture::OpenHome => crate::postures::open_home::rollback_result(ok),
        Posture::ArmoredWild => crate::postures::armored_wild::rollback_result(ok),
    }
}

fn opt_json(value: &Option<String>) -> String {
    value
        .as_ref()
        .map(|v| json_string(v))
        .unwrap_or_else(|| "null".to_string())
}

pub fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn extract_json_string(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{}\":\"", key);
    let start = text.find(&needle)? + needle.len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

pub fn extract_json_bool(text: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{}\":", key);
    let start = text.find(&needle)? + needle.len();
    let rest = text[start..].trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

fn transition_id(action: &str, desired: Posture) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("rebis-{}-{}-{}", action, desired.canonical(), now)
}
