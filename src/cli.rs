use crate::postures::Posture;
use crate::{armament, receipt, state};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
enum CommandKind {
    Version,
    Status,
    Receipt,
    Boot,
    Plan,
    Posture(Posture),
    Toggle,
    Help,
}

struct Command {
    name: &'static str,
    aliases: &'static [&'static str],
    description: &'static str,
    kind: CommandKind,
}

struct CommandTable {
    state_dir_flag: &'static str,
    commands: &'static [Command],
}

// One seat for command dispatch, posture choices, and navigation.
const COMMANDS: CommandTable = CommandTable { state_dir_flag: "--state-dir", commands: &[
    Command { name: "status", aliases: &[], description: "observe live posture", kind: CommandKind::Status },
    Command { name: "receipt", aliases: &[], description: "read the latest receipt", kind: CommandKind::Receipt },
    Command { name: "boot", aliases: &[], description: "restore the last cast", kind: CommandKind::Boot },
    Command { name: "plan", aliases: &[], description: "preview a posture or toggle", kind: CommandKind::Plan },
    Command { name: "open-home", aliases: &["local"], description: "remove the Rebis firewall", kind: CommandKind::Posture(Posture::OpenHome) },
    Command { name: "armored-wild", aliases: &["armored"], description: "apply the armored posture", kind: CommandKind::Posture(Posture::ArmoredWild) },
    Command { name: "toggle", aliases: &[], description: "switch to the opposite posture", kind: CommandKind::Toggle },
    Command { name: "version", aliases: &[], description: "show the source revision", kind: CommandKind::Version },
    Command { name: "help", aliases: &["--help", "-h"], description: "show this guide", kind: CommandKind::Help },
] };

fn lookup(name: &str) -> Option<&'static Command> {
    COMMANDS.commands.iter().find(|command| command.name == name || command.aliases.contains(&name))
}

pub fn valid_commands() -> Vec<&'static str> {
    COMMANDS.commands.iter().flat_map(|command| std::iter::once(command.name).chain(command.aliases.iter().copied())).collect()
}

pub fn valid_postures() -> Vec<&'static str> {
    COMMANDS.commands.iter().filter(|command| matches!(command.kind, CommandKind::Posture(_)))
        .flat_map(|command| std::iter::once(command.name).chain(command.aliases.iter().copied()))
        .chain(std::iter::once("toggle")).collect()
}

pub fn run() -> Result<(), String> {
    let mut args = Vec::new();
    let mut input = env::args().skip(1);
    let mut state_dir = None;
    while let Some(arg) = input.next() {
        if arg == COMMANDS.state_dir_flag {
            if state_dir.is_some() {
                return Err("duplicate flag --state-dir".to_string());
            }
            let value = input.next().filter(|value| !value.is_empty() && !value.starts_with("--") && value != "-h")
                .ok_or_else(|| "missing value for --state-dir".to_string())?;
            state_dir = Some(PathBuf::from(value));
        } else {
            args.push(arg);
        }
    }
    let state_dir = state_dir.or_else(|| env::var_os("REBIS_STATE_DIR").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/var/lib/rebis"));
    let Some(name) = args.first() else {
        print_herma();
        return Ok(());
    };
    let command = lookup(name).ok_or_else(|| format!("unknown command or flag {name:?}"))?;
    let max_args = if matches!(command.kind, CommandKind::Plan) { 2 } else { 1 };
    if args.len() > max_args {
        return Err(format!("unexpected argument {:?}", args[max_args]));
    }
    if let Some(arg) = args.get(1) {
        if arg.starts_with('-') {
            return Err(format!("unknown flag {arg:?}"));
        }
    }
    match command.kind {
        CommandKind::Version => {
            let marker = std::hint::black_box(env!("REBIS_LIVENESS_MARKER"));
            let sha = &marker["rebis.liveness.v1".len()..];
            println!("{{\"binary\":\"rebis\",\"source_sha\":\"{sha}\"}}");
            Ok(())
        }
        CommandKind::Status => print_status(&state_dir),
        CommandKind::Receipt => print_receipt(&state_dir),
        CommandKind::Boot => transition_from(&state_dir, "boot-replay", None),
        CommandKind::Plan => {
            let posture_arg = args.get(1).map(String::as_str).unwrap_or("toggle");
            let selected = if posture_arg == "toggle" {
                None
            } else {
                match lookup(posture_arg).map(|command| command.kind) {
                    Some(CommandKind::Posture(posture)) => Some(posture),
                    _ => return Err(format!("unknown posture {posture_arg:?}")),
                }
            };
            let current = current_posture();
            let desired = selected.unwrap_or_else(|| current.opposite());
            print_receipt_payload(&receipt::build("plan", desired, current, false, &state_dir));
            Ok(())
        }
        CommandKind::Posture(posture) => {
            let action = match posture { Posture::OpenHome => "local", Posture::ArmoredWild => "armored" };
            transition_from(&state_dir, action, Some(posture))
        }
        CommandKind::Toggle => transition_from(&state_dir, "toggle", None),
        CommandKind::Help => { print_help(); Ok(()) }
    }
}

fn transition_from(
    state_dir: &Path,
    action: &str,
    desired: Option<Posture>,
) -> Result<(), String> {
    let _lock = state::lock_transition(state_dir)?;
    let previous = current_posture();
    let desired = desired.unwrap_or_else(|| {
        if action == "boot-replay" {
            last_cast_posture(state_dir).unwrap_or(Posture::OpenHome)
        } else {
            previous.opposite()
        }
    });
    let mut receipt = receipt::build(action, desired, previous, true, state_dir);
    if receipt.failed_dimension.as_deref() == Some("firewall") {
        // A post-apply failure can leave armor installed. Report what is still observable.
        if let Some(live) = observed_posture() {
            receipt.current_posture = live;
        }
    }
    let payload = receipt::to_json(&receipt);
    state::write_latest_receipt(state_dir, &payload)?;
    println!("{payload}");
    if receipt.ok {
        Ok(())
    } else {
        std::process::exit(1);
    }
}

fn observed_posture() -> Option<Posture> {
    armament::armored_table_present().map(|armored| {
        if armored {
            Posture::ArmoredWild
        } else {
            Posture::OpenHome
        }
    })
}

fn current_posture() -> Posture {
    observed_posture().unwrap_or(Posture::OpenHome)
}

fn last_cast_posture(state_dir: &Path) -> Option<Posture> {
    state::read_current_posture(state_dir)
}

fn print_status(state_dir: &Path) -> Result<(), String> {
    let observed = observed_posture();
    let posture = observed.unwrap_or(Posture::OpenHome);
    let last_cast = last_cast_posture(state_dir);
    let replay_needed = last_cast.is_some_and(|last| last != posture);
    let tailscale_running = armament::tailscale_running();
    let receipt_path = state::latest_receipt_path(state_dir);
    let last = fs::read_to_string(&receipt_path).unwrap_or_default();
    let last_ok = receipt::extract_json_bool(&last, "ok");
    let failed_dimension =
        receipt::extract_json_string(&last, "failed_dimension").unwrap_or_default();
    let failed_note = if last_ok == Some(false) && posture == Posture::OpenHome {
        format!("\nlast refused transition: {}", failed_dimension)
    } else {
        String::new()
    };
    let replay_note = if let Some(last) = last_cast {
        if observed.is_none() {
            format!("\nlast cast: {}; firewall state unavailable", last.canonical())
        } else if replay_needed {
            format!("\nlast cast: {}; boot replay needed", last.canonical())
        } else {
            format!("\nlast cast: {}; live posture matches", last.canonical())
        }
    } else {
        "\nlast cast: none; local default".to_string()
    };
    let firewall_note = if observed.is_none() && last_cast.is_none() {
        "\nfirewall state unavailable"
    } else {
        ""
    };
    let tailscale_note = if tailscale_running { "running" } else { "not ready" };
    let tooltip = format!(
        "Rebis: {}\n{}{}{}\nTailscale: {}{}",
        posture.display(),
        posture.human(),
        replay_note,
        firewall_note,
        tailscale_note,
        failed_note
    );
    println!(
        "{{\"class\":\"{}\",\"last_posture\":{},\"posture\":\"{}\",\"replay_needed\":{},\"tailscale_running\":{},\"text\":\"⚗ {}\",\"tooltip\":{}}}",
        posture.css_class(),
        last_cast
            .map(|posture| receipt::json_string(posture.canonical()))
            .unwrap_or_else(|| "null".to_string()),
        posture.canonical(),
        replay_needed,
        tailscale_running,
        posture.display(),
        receipt::json_string(&tooltip)
    );
    Ok(())
}

fn print_receipt(state_dir: &Path) -> Result<(), String> {
    let path = state::latest_receipt_path(state_dir);
    match fs::read_to_string(&path) {
        Ok(text) => {
            print!("{text}");
            if !text.ends_with('\n') {
                println!();
            }
            Ok(())
        }
        Err(_) => {
            let state_arg = format!("'{}'", state_dir.to_string_lossy().replace('\'', "'\\''"));
            let plan = format!("rebis plan open-home --state-dir {state_arg}");
            let commands = valid_commands().iter().map(|value| receipt::json_string(value)).collect::<Vec<_>>().join(",");
            let postures = valid_postures().iter().map(|value| receipt::json_string(value)).collect::<Vec<_>>().join(",");
            println!(
                "{{\"ok\":false,\"schema\":\"{}\",\"action\":\"receipt\",\"current_posture\":\"open-home\",\"reason\":\"no-receipt-local-default\",\"secret_material\":\"{}\",\"valid_commands\":[{}],\"valid_postures\":[{}],\"next_commands\":[\"rebis help\",{}]}}",
                receipt::SCHEMA,
                receipt::SECRET_REDACTION,
                commands,
                postures,
                receipt::json_string(&plan)
            );
            std::process::exit(1);
        }
    }
}

fn print_receipt_payload(receipt_value: &receipt::Receipt) {
    println!("{}", receipt::to_json(receipt_value));
}

fn print_herma() {
    println!("Rebis selects and observes network postures.");
    println!("Commands: {}", valid_commands().join(" "));
    println!("Postures: {}", valid_postures().join(" "));
    println!("Run `rebis help` for guidance.");
}

fn print_help() {
    println!("Rebis selects and observes network postures.");
    println!("Transitions change the Rebis firewall; plans do not.");
    println!();
    println!("Commands:");
    for command in COMMANDS.commands {
        let aliases = if command.aliases.is_empty() { String::new() } else { format!(" ({})", command.aliases.join(", ")) };
        println!("  {}{}  {}", command.name, aliases, command.description);
    }
    println!("Postures for plan: {}", valid_postures().join(", "));
    println!("  {} PATH  choose the receipt directory", COMMANDS.state_dir_flag);
    println!();
    println!("Runs:");
    println!("  rebis version");
    println!("  rebis plan armored-wild");
    println!("  rebis status");
}
