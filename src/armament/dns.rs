use super::{
    command_stdout, privileged_command, run_command, system_program, CommandError, StepResult,
};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

const TAILSCALE: &str = "tailscale0";
const CATCH_ALL: &str = "~.";

#[derive(Clone, Copy)]
pub(crate) enum Policy {
    Armored,
    Open,
}

pub(crate) fn apply(policy: Policy) -> StepResult {
    let resolver = match active_resolver() {
        Ok(Some(program)) => Resolver(program),
        Ok(None) => return StepResult::verified("dns:systemd-resolved-inactive-skipped"),
        Err(error) => return StepResult::failed("dns:systemd-resolved-check-failed", error),
    };
    let result = match policy {
        Policy::Armored => resolver
            .armored()
            .map(|()| "dns:tailscale-default-and-native-domains-cleared"),
        Policy::Open => resolver
            .open()
            .map(|()| "dns:native-defaults-restored;domains-best-effort"),
    };
    match result {
        Ok(fact) => StepResult::verified(fact),
        Err(error) => StepResult::failed("dns:routing-not-verified", error),
    }
}

fn active_resolver() -> Result<Option<PathBuf>, CommandError> {
    let Ok(resolvectl) = system_program("resolvectl") else {
        return Ok(None);
    };
    let systemctl = system_program("systemctl")?;
    match run_command(
        Command::new(systemctl).args(["is-active", "--quiet", "systemd-resolved"]),
        None,
    ) {
        Ok(_) => Ok(Some(resolvectl)),
        // systemctl uses the LSB statuses for not running / unknown unit.
        Err(CommandError::Exit(_, status, _)) if matches!(status.code(), Some(3 | 4)) => Ok(None),
        Err(error) => Err(error),
    }
}

struct Links {
    tailscale_present: bool,
    active_native: Vec<String>,
}

fn links() -> Result<Links, CommandError> {
    let ip = system_program("ip")?;
    let output = command_stdout(Command::new(&ip).args(["-j", "link", "show"]))?;
    let interfaces: Vec<Value> = serde_json::from_str(&output)
        .map_err(|_| CommandError::Output(ip.clone(), "invalid ip link JSON"))?;
    let mut links = Links {
        tailscale_present: false,
        active_native: Vec::new(),
    };
    for interface in interfaces {
        let name = interface["ifname"]
            .as_str()
            .ok_or_else(|| CommandError::Output(ip.clone(), "missing interface name"))?;
        match name {
            "lo" => continue,
            TAILSCALE => {
                links.tailscale_present = true;
                continue;
            }
            _ => {}
        }
        let flags = interface["flags"]
            .as_array()
            .ok_or_else(|| CommandError::Output(ip.clone(), "missing interface flags"))?;
        let has_flag = |flag| flags.iter().any(|value| value.as_str() == Some(flag));
        if has_flag("UP") && has_flag("LOWER_UP") {
            links.active_native.push(name.to_owned());
        }
    }
    Ok(links)
}

struct Resolver(PathBuf);

impl Resolver {
    fn set(&self, verb: &str, link: &str, values: &[&str]) -> Result<(), CommandError> {
        run_command(
            privileged_command(&self.0)?
                .args(["--", verb, link])
                .args(values),
            None,
        )
        .map(|_| ())
    }

    fn read(&self, verb: &str, link: &str) -> Result<Vec<String>, CommandError> {
        let output = command_stdout(Command::new(&self.0).env("SYSTEMD_COLORS", "0").args([
            "--no-pager",
            "--",
            verb,
            link,
        ]))?;
        // Both getters print `Link <ifindex> (<name>): <values>`; an empty
        // domain list still prints the link header. Do not treat missing output as empty.
        let (header, values) = output
            .split_once(':')
            .ok_or_else(|| self.mismatch("missing resolvectl link header"))?;
        if !header.starts_with("Link ") || !header.ends_with(&format!(" ({link})")) {
            return Err(self.mismatch("unexpected resolvectl link header"));
        }
        Ok(values.split_whitespace().map(str::to_owned).collect())
    }

    fn mismatch(&self, reason: &'static str) -> CommandError {
        CommandError::Output(self.0.clone(), reason)
    }

    fn verify_default(&self, link: &str, enabled: bool) -> Result<(), CommandError> {
        let expected = if enabled { "yes" } else { "no" };
        if self.read("default-route", link)? != [expected] {
            return Err(self.mismatch("unexpected DNS default-route"));
        }
        Ok(())
    }

    fn armored(&self) -> Result<(), CommandError> {
        let links = links()?;
        for link in &links.active_native {
            self.set("default-route", link, &["false"])?;
            self.set("domain", link, &[""])?;
        }
        self.set("default-route", TAILSCALE, &["true"])?;
        let domains = self.read("domain", TAILSCALE)?;
        let mut domains: Vec<&str> = domains.iter().map(String::as_str).collect();
        if !domains.contains(&CATCH_ALL) {
            domains.push(CATCH_ALL);
            self.set("domain", TAILSCALE, &domains)?;
        }
        self.verify_default(TAILSCALE, true)?;
        if !self
            .read("domain", TAILSCALE)?
            .iter()
            .any(|domain| domain == CATCH_ALL)
        {
            return Err(self.mismatch("tailscale0 DNS catch-all missing"));
        }
        for link in &links.active_native {
            self.verify_default(link, false)?;
            if !self.read("domain", link)?.is_empty() {
                return Err(self.mismatch("native DNS domains still present"));
            }
        }
        Ok(())
    }

    fn clear_tailscale_default(&self) -> Result<(), CommandError> {
        self.set("default-route", TAILSCALE, &["false"])?;
        let domains = self.read("domain", TAILSCALE)?;
        let mut domains: Vec<&str> = domains.iter().map(String::as_str).collect();
        let count = domains.len();
        domains.retain(|domain| *domain != CATCH_ALL);
        if domains.len() != count {
            if domains.is_empty() {
                domains.push("");
            }
            self.set("domain", TAILSCALE, &domains)?;
        }
        self.verify_default(TAILSCALE, false)?;
        if self
            .read("domain", TAILSCALE)?
            .iter()
            .any(|domain| domain == CATCH_ALL)
        {
            return Err(self.mismatch("tailscale0 DNS catch-all still present"));
        }
        Ok(())
    }

    fn open(&self) -> Result<(), CommandError> {
        let inventory = links()?;
        let tailscale = if inventory.tailscale_present {
            self.clear_tailscale_default()
        } else {
            Ok(())
        };
        let nmcli = system_program("nmcli").ok();
        for link in &inventory.active_native {
            // Let the link owner reapply DHCP DNS first; then assert Rebis's default-route.
            if let Some(nmcli) = &nmcli {
                let _ = reapply(nmcli, link);
            }
            self.set("default-route", link, &["true"])?;
            self.verify_default(link, true)?;
        }
        // A link may disappear during open-home. Only confirmed absence excuses a failure.
        match tailscale {
            Err(_) if links().is_ok_and(|current| !current.tailscale_present) => Ok(()),
            result => result,
        }
    }
}

fn reapply(nmcli: &Path, link: &str) -> Result<(), CommandError> {
    run_command(
        privileged_command(nmcli)?.args(["--wait", "5", "device", "reapply", link]),
        None,
    )
    .map(|_| ())
}
