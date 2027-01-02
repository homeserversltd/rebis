use crate::postures::Step;
use std::fmt;
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::thread;

pub(crate) mod dns;

const ARMORED_TABLE: &str = "rebis_armored";
const REMOVE_ARMORED_TABLE: &str = "destroy table inet rebis_armored\n";
const ARMORED_RULESET: &str = r#"table inet rebis_armored {
  chain output {
    type filter hook output priority -50; policy drop;
    oifname { "lo", "tailscale0" } ct state established,related accept
    meta mark & 0x00080000 == 0x00080000 ct state established,related accept
    oifname "lo" accept
    ip6 daddr fe80::/10 accept
    udp dport { 67, 68 } accept
    oifname "tailscale0" accept
    meta mark & 0x00080000 == 0x00080000 accept
    reject with icmpx type admin-prohibited
  }
  chain input {
    type filter hook input priority -50; policy drop;
    iifname "lo" accept
    ct state established,related accept
    iifname "tailscale0" accept
    udp dport 41641 accept
    udp dport 68 accept
    ip6 nexthdr ipv6-icmp accept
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
    pub fn new(mode: ExecutionMode) -> Self {
        Self { mode }
    }
}

pub struct StepResult {
    verified: bool,
    fact: &'static str,
    diagnostic: Option<CommandError>,
}

impl StepResult {
    fn verified(fact: &'static str) -> Self {
        Self { verified: true, fact, diagnostic: None }
    }

    fn refused(fact: &'static str) -> Self {
        Self { verified: false, fact, diagnostic: None }
    }

    fn failed(fact: &'static str, error: CommandError) -> Self {
        Self { verified: false, fact, diagnostic: Some(error) }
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
        if let Some(error) = result.diagnostic {
            transition.facts.push(format!("{dimension}:command-error: {error}"));
        }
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

pub(crate) fn prove_secure_membrane(armor_first: bool) -> StepResult {
    let not_running = if armor_first {
        "secure-membrane:tailscale-not-running;firewall-installed-before-readiness-check"
    } else {
        "secure-membrane:tailscale-not-running;armored-refused-before-firewall"
    };
    match tailscale_running() {
        Ok(()) => StepResult::verified("secure-membrane:tailscale-running-on-tailscale0"),
        Err(error) => StepResult::failed(not_running, error),
    }
}

pub(crate) fn apply_armored_nftables(armor_first: bool) -> StepResult {
    // Replace any prior Rebis rules in one transaction, with no unarmored gap.
    if let Err(error) = run_nft_stdin(&format!("{REMOVE_ARMORED_TABLE}{ARMORED_RULESET}")) {
        return StepResult::failed("firewall:nftables-armored-apply-failed", error);
    }
    match armored_table_present() {
        Ok(true) => {}
        Ok(false) => return StepResult::refused("firewall:rebis-armored-table-not-confirmed"),
        Err(error) => return StepResult::failed("firewall:rebis-armored-table-not-confirmed", error),
    }
    if armor_first {
        return StepResult::verified("firewall:rebis-armored-table-verified");
    }
    if let Err(error) = tailscale_running() {
        return StepResult::failed("firewall:rebis-armored-table-present-but-tailscale-not-running", error);
    }
    StepResult::verified("firewall:rebis-armored-table-present-and-tailscale-running")
}

pub(crate) fn apply_open_home_nftables() -> StepResult {
    if let Err(error) = run_nft_stdin(REMOVE_ARMORED_TABLE) {
        return StepResult::failed("firewall:nftables-local-removal-failed", error);
    }
    match armored_table_listed() {
        Ok(false) => StepResult::verified("firewall:rebis-armored-table-absent"),
        Ok(true) => StepResult::refused("firewall:rebis-table-still-present"),
        Err(error) => StepResult::failed("firewall:nftables-table-inventory-unavailable", error),
    }
}

pub(crate) fn tailscale_running() -> Result<(), CommandError> {
    run_command(Command::new(system_program("systemctl")?).args(["is-active", "--quiet", "tailscaled.service"]), None)?;
    run_command(Command::new(system_program("ip")?).args(["link", "show", "dev", "tailscale0"]), None)?;
    let mut command = Command::new(system_program("tailscale")?);
    let status = command_stdout(command.args(["status", "--json"]))?;
    tailscale_status_running(&status).map_err(|reason| CommandError::Output(command.get_program().into(), reason))
}

fn tailscale_status_running(status_json: &str) -> Result<(), &'static str> {
    let status = serde_json::from_str::<serde_json::Value>(status_json)
        .map_err(|_| "invalid status JSON")?;
    match status.get("BackendState").and_then(serde_json::Value::as_str) {
        Some("Running") => Ok(()),
        Some(_) => Err("BackendState is not Running"),
        None => Err("missing or invalid BackendState"),
    }
}

pub(crate) fn armored_table_present() -> Result<bool, CommandError> {
    if !armored_table_listed()? {
        return Ok(false);
    }
    let table = command_stdout(nft_command()?.args(["list", "table", "inet", ARMORED_TABLE]))?;
    // Match each chain's hook, policy, and ordered rules. Checking only the
    // required rules would miss an extra, overly broad accept.
    let actual = table.lines().map(str::trim).filter(|line| !line.is_empty());
    let expected = ARMORED_RULESET.lines().map(str::trim);
    Ok(actual.map(normalize_nft_line).eq(expected.map(normalize_nft_line)))
}

fn normalize_nft_line(line: &str) -> Vec<&str> {
    // nft's listing can omit the optional `type` keyword in this reject rule.
    let mut tokens: Vec<_> = line.split_ascii_whitespace().collect();
    if tokens == ["reject", "with", "icmpx", "type", "admin-prohibited"] {
        tokens.remove(3);
    }
    tokens
}

fn armored_table_listed() -> Result<bool, CommandError> {
    let tables = command_stdout(nft_command()?.args(["list", "tables", "inet"]))?;
    Ok(has_table(&tables, ARMORED_TABLE))
}

fn has_table(tables: &str, name: &str) -> bool {
    tables.lines().any(|line| line.split_ascii_whitespace().eq(["table", "inet", name]))
}

#[derive(Debug)]
pub(crate) enum CommandError {
    Missing(&'static str),
    Io(PathBuf, &'static str, io::Error),
    Exit(PathBuf, ExitStatus, String),
    Output(PathBuf, &'static str),
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(program) => write!(f, "{program}: executable not found in system directories"),
            Self::Io(path, operation, error) => write!(f, "{}: {operation}: {error}", path.display()),
            Self::Exit(path, status, stderr) => {
                write!(f, "{}: {status}", path.display())?;
                if !stderr.is_empty() {
                    write!(f, ": {stderr}")?;
                }
                Ok(())
            }
            Self::Output(path, reason) => write!(f, "{}: {reason}", path.display()),
        }
    }
}

fn system_program(name: &'static str) -> Result<PathBuf, CommandError> {
    ["/usr/sbin", "/usr/bin", "/sbin", "/bin"]
        .into_iter()
        .map(|dir| Path::new(dir).join(name))
        .find(|path| path.metadata().is_ok_and(|metadata| {
            metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
        }))
        .ok_or(CommandError::Missing(name))
}

fn nft_command() -> Result<Command, CommandError> {
    privileged_command(&system_program("nft")?)
}

fn privileged_command(program: &Path) -> Result<Command, CommandError> {
    unsafe extern "C" {
        fn geteuid() -> std::os::raw::c_uint;
    }
    // SAFETY: Linux geteuid takes no arguments and returns the process's effective uid_t.
    if unsafe { geteuid() } == 0 {
        Ok(Command::new(program))
    } else {
        let mut command = Command::new(system_program("sudo")?);
        command.arg("-n").arg(program);
        Ok(command)
    }
}

fn run_nft_stdin(ruleset: &str) -> Result<(), CommandError> {
    run_command(nft_command()?.args(["-f", "-"]), Some(ruleset.as_bytes())).map(|_| ())
}

fn command_stdout(command: &mut Command) -> Result<String, CommandError> {
    String::from_utf8(run_command(command, None)?)
        .map_err(|_| CommandError::Output(command.get_program().into(), "stdout is not UTF-8"))
}

const STDERR_LIMIT: usize = 1024;

fn drain_stderr(mut stderr: impl Read) -> io::Result<String> {
    let mut bytes = Vec::with_capacity(STDERR_LIMIT);
    stderr.by_ref().take(STDERR_LIMIT as u64).read_to_end(&mut bytes)?;
    io::copy(&mut stderr, &mut io::sink())?;
    let text = String::from_utf8_lossy(&bytes);
    let mut end = text.len().min(STDERR_LIMIT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Ok(text[..end].trim().to_owned())
}

fn run_command(command: &mut Command, input: Option<&[u8]>) -> Result<Vec<u8>, CommandError> {
    let program = PathBuf::from(command.get_program());
    let io_error = |operation, error| CommandError::Io(program.clone(), operation, error);
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        .map_err(|error| io_error("spawn", error))?;
    let stderr = child.stderr.take().expect("piped command stderr");
    let stdin = child.stdin.take();
    // Drain both output streams while feeding stdin, then prefer a failed child
    // status over a broken pipe caused by the child refusing its input.
    let (output, stderr, written) = thread::scope(|scope| {
        let stderr = scope.spawn(move || drain_stderr(stderr));
        let writer = input.map(|bytes| {
            let mut stdin = stdin.expect("piped command stdin");
            scope.spawn(move || stdin.write_all(bytes))
        });
        let output = child.wait_with_output();
        (output, stderr.join().expect("stderr reader"), writer.map(|writer| writer.join().expect("stdin writer")))
    });
    let output = output.map_err(|error| io_error("wait for command output", error))?;
    if !output.status.success() {
        let stderr = stderr.unwrap_or_else(|error| format!("stderr read failed: {error}"));
        return Err(CommandError::Exit(program, output.status, stderr));
    }
    stderr.map_err(|error| io_error("read stderr", error))?;
    if let Some(written) = written {
        written.map_err(|error| io_error("write stdin", error))?;
    }
    Ok(output.stdout)
}
