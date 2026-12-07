use crate::postures::Step;
use std::env;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const ARMORED_TABLE: &str = "rebis_armored";
const REMOVE_ARMORED_TABLE: &str = "destroy table inet rebis_armored\n";
const ARMORED_RULESET: &str = r#"table inet rebis_armored {
  chain output {
    type filter hook output priority -50; policy accept;
    ct state established,related accept
    oifname "lo" accept
    ip6 daddr fe80::/10 accept
    udp dport { 67, 68 } accept
    oifname "tailscale0" accept
    reject with icmpx type admin-prohibited
  }
}
"#;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecutionMode {
    PlanOnly,
    Live,
}

pub struct ExecutionContext {
    mode: ExecutionMode,
}

impl ExecutionContext {
    pub fn new(mode: ExecutionMode, _state_dir: &Path) -> Self {
        Self { mode }
    }
}

pub struct StepResult {
    verified: bool,
    fact: &'static str,
}

impl StepResult {
    fn verified(fact: &'static str) -> Self {
        Self { verified: true, fact }
    }

    fn refused(fact: &'static str) -> Self {
        Self { verified: false, fact }
    }
}

pub trait Armament {
    fn name(&self) -> &'static str;
    fn dimension(&self) -> &'static str;
    fn command_shape(&self) -> &'static str;
    fn verify_shape(&self) -> &'static str;
    fn apply_live(&self) -> StepResult;

    fn plan(&self) -> Step {
        Step {
            name: self.name(),
            dimension: self.dimension(),
            command_shape: self.command_shape(),
            verify: self.verify_shape(),
        }
    }
}

pub struct TransitionResult {
    pub steps: Vec<Step>,
    pub facts: Vec<String>,
    pub ok: bool,
    pub failed_step: Option<String>,
    pub failed_dimension: Option<String>,
}

pub fn run_transition(
    children: Vec<Box<dyn Armament>>,
    context: &ExecutionContext,
) -> TransitionResult {
    let mut transition = TransitionResult {
        steps: Vec::new(),
        facts: Vec::new(),
        ok: true,
        failed_step: None,
        failed_dimension: None,
    };
    for child in children {
        let step = child.plan();
        let name = step.name;
        let dimension = step.dimension;
        transition.steps.push(step);
        if context.mode == ExecutionMode::PlanOnly {
            transition.facts.push(format!("{dimension}:planned-two-state-transition"));
            continue;
        }

        let result = child.apply_live();
        transition.facts.push(result.fact.to_string());
        if !result.verified {
            transition.ok = false;
            transition.failed_step = Some(name.to_string());
            transition.failed_dimension = Some(dimension.to_string());
            transition.facts.push("transition:stopped-before-next-armament".to_string());
            break;
        }
    }
    transition
}

pub(crate) fn prove_secure_membrane() -> StepResult {
    if tailscale_running() {
        StepResult::verified("secure-membrane:tailscale-running-on-tailscale0")
    } else {
        StepResult::refused("secure-membrane:tailscale-not-running;armored-refused-before-firewall")
    }
}

pub(crate) fn apply_armored_nftables() -> StepResult {
    if test_no_nft() {
        return StepResult::verified("firewall:test-simulated-rebis-armored-table-via-tailscale0");
    }

    // Replace any prior Rebis rules in one transaction, with no unarmored gap.
    if !run_nft_stdin(&format!("{REMOVE_ARMORED_TABLE}{ARMORED_RULESET}")) {
        return StepResult::refused("firewall:nftables-armored-apply-failed");
    }
    if !nft_tables().is_some_and(|tables| has_table(&tables, ARMORED_TABLE)) {
        return StepResult::refused("firewall:rebis-armored-table-not-confirmed");
    }
    if !tailscale_running() {
        return StepResult::refused("firewall:rebis-armored-table-present-but-tailscale-not-running");
    }
    StepResult::verified("firewall:rebis-armored-table-present-and-tailscale-running")
}

pub(crate) fn apply_open_home_nftables() -> StepResult {
    if test_no_nft() {
        return StepResult::verified("firewall:test-simulated-local-table-removal");
    }

    if !run_nft_stdin(REMOVE_ARMORED_TABLE) {
        return StepResult::refused("firewall:nftables-local-removal-failed");
    }
    match nft_tables() {
        Some(tables) if !has_table(&tables, ARMORED_TABLE) => {
            StepResult::verified("firewall:rebis-armored-table-absent")
        }
        Some(_) => StepResult::refused("firewall:rebis-table-still-present"),
        None => StepResult::refused("firewall:nftables-table-inventory-unavailable"),
    }
}

pub fn tailscale_running() -> bool {
    match env::var("REBIS_TEST_TAILSCALE_RUNNING").as_deref() {
        Ok("1" | "true" | "yes" | "on") => true,
        Ok("0" | "false" | "no" | "off") => false,
        _ => {
            succeeds("systemctl", &["is-active", "--quiet", "tailscaled.service"])
                && succeeds("ip", &["link", "show", "dev", "tailscale0"])
                && command_stdout(Command::new("tailscale").args(["status", "--json"]))
                    .is_some_and(|status| tailscale_status_running(&status))
        }
    }
}

fn tailscale_status_running(status_json: &str) -> bool {
    let Some(body) = status_json.trim().strip_prefix('{').and_then(|s| s.strip_suffix('}')) else {
        return false;
    };
    // Read only the top-level BackendState field in the CLI's JSON, not peer data or strings.
    let (mut depth, mut start) = (0usize, 0);
    let (mut quoted, mut escaped) = (false, false);
    let mut backend = None;
    for (i, byte) in body.bytes().chain(std::iter::once(b',')).enumerate() {
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
            continue;
        }
        match byte {
            b'"' => quoted = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' if depth > 0 => depth -= 1,
            b'}' | b']' => return false,
            b',' if depth == 0 => {
                if let Some(value) = body[start..i].trim_start().strip_prefix("\"BackendState\"") {
                    let Some(value) = value.trim_start().strip_prefix(':') else {
                        return false;
                    };
                    if backend.replace(value.trim()).is_some() {
                        return false;
                    }
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    !quoted && depth == 0 && backend == Some("\"Running\"")
}

pub fn armored_table_present() -> Option<bool> {
    if env_flag("REBIS_TEST_ARMORED_TABLE_PRESENT") {
        return Some(true);
    }
    if test_no_nft() {
        return Some(false);
    }
    nft_tables().map(|tables| has_table(&tables, ARMORED_TABLE))
}

fn nft_tables() -> Option<String> {
    command_stdout(nft_command().args(["list", "tables", "inet"]))
}

fn has_table(tables: &str, name: &str) -> bool {
    tables.lines().any(|line| line.split_ascii_whitespace().eq(["table", "inet", name]))
}

fn nft_command() -> Command {
    unsafe extern "C" {
        fn geteuid() -> std::os::raw::c_uint;
    }
    // SAFETY: Linux geteuid takes no arguments and returns the process's effective uid_t.
    if unsafe { geteuid() } == 0 {
        Command::new("nft")
    } else {
        let mut command = Command::new("sudo");
        command.args(["-n", "nft"]);
        command
    }
}

fn run_nft_stdin(ruleset: &str) -> bool {
    let Ok(mut child) = nft_command()
        .args(["-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let written = child
        .stdin
        .take()
        .is_some_and(|mut stdin| stdin.write_all(ruleset.as_bytes()).is_ok());
    let success = child.wait().is_ok_and(|status| status.success());
    written && success
}

fn command_stdout(command: &mut Command) -> Option<String> {
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn succeeds(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn test_no_nft() -> bool {
    env_flag("REBIS_TEST_NO_NFT")
}

fn env_flag(name: &str) -> bool {
    matches!(env::var(name).as_deref(), Ok("1" | "true" | "yes" | "on"))
}
