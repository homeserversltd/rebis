use crate::armament::{self, ExecutionContext, ExecutionMode};
use crate::postures::{self, Posture, Step};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub const SCHEMA: &str = "rebis.receipt.v1";
pub(crate) const PREVIOUS_UNAVAILABLE: &str = "firewall:previous-posture-unavailable";
pub(crate) const CURRENT_UNAVAILABLE: &str = "firewall:current-posture-unavailable";

static TRANSITION_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
pub struct Receipt {
    pub ok: bool,
    pub action: String,
    pub desired_posture: Posture,
    pub previous_posture: Option<Posture>,
    pub current_posture: Option<Posture>,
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
    previous: Option<Posture>,
    write_mode: bool,
    state_dir: &std::path::Path,
) -> Receipt {
    build_with_id(
        action,
        desired,
        previous,
        write_mode,
        state_dir,
        transition_id(action, desired),
    )
}

pub fn build_with_id(
    action: &str,
    desired: Posture,
    previous: Option<Posture>,
    write_mode: bool,
    state_dir: &std::path::Path,
    transition_id: String,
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
    let current_posture = if transition.ok && write_mode { Some(desired) } else { previous };
    Receipt {
        ok: transition.ok,
        action: action.to_string(),
        desired_posture: desired,
        previous_posture: previous,
        current_posture,
        transition_id,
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

pub fn native(receipt: &Receipt) -> Value {
    let steps = receipt
        .applied_steps
        .iter()
        .map(|step| {
            json!({
                "command_shape": step.command_shape,
                "dimension": step.dimension,
                "name": step.name,
                "status": "declared",
                "verify": step.verify,
            })
        })
        .collect::<Vec<_>>();
    let mut facts = receipt.verified_facts.clone();
    if receipt.previous_posture.is_none() {
        facts.push(PREVIOUS_UNAVAILABLE.into());
    }
    if receipt.current_posture.is_none() {
        facts.push(CURRENT_UNAVAILABLE.into());
    }
    let mut value = json!({
        "action": receipt.action,
        "applied_steps": steps,
        "desired_archetype": receipt.desired_posture.archetype(),
        "desired_posture": receipt.desired_posture.canonical(),
        "desired_side": receipt.desired_posture.side(),
        "failed_dimension": receipt.failed_dimension,
        "failed_step": receipt.failed_step,
        "meaning": receipt.meaning,
        "mode": receipt.mode,
        "mutation_performed": receipt.mutation_performed,
        "ok": receipt.ok,
        "rollback_or_fail_closed_result": receipt.rollback_or_fail_closed_result,
        "schema": SCHEMA,
        "transition_id": receipt.transition_id,
        "verified_facts": facts,
    });
    project_observed_postures(&mut value, receipt.previous_posture, receipt.current_posture);
    value
}

pub(crate) fn project_observed_postures(value: &mut Value, previous: Option<Posture>, current: Option<Posture>) {
    for (field, posture) in [("previous_posture", previous), ("current_posture", current)] {
        if let Some(posture) = posture {
            value[field] = json!(posture.canonical());
        }
    }
}

pub fn error_json(err: &str) -> String {
    let commands = crate::cli::valid_commands();
    let postures = crate::cli::valid_postures();
    let value = json!({
        "ok": false,
        "schema": SCHEMA,
        "action": "error",
        "error": err,
        "valid_commands": commands,
        "valid_postures": postures,
        "next_commands": ["rebis help", "rebis version"],
    });
    serde_json::to_string(&value).expect("error receipt is serializable JSON")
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

pub fn transition_id(action: &str, desired: Posture) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = TRANSITION_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!(
        "rebis-{}-{now}-{}-{action}-{}",
        std::process::id(),
        sequence,
        desired.canonical()
    )
}
