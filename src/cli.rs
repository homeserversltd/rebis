use crate::postures::{self, Posture};
use crate::{armament, receipt, state};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

pub fn run() -> Result<(), String> {
    let mut args: Vec<String> = env::args().skip(1).collect();
    let state_dir = take_value_flag(&mut args, "--state-dir")
        .map(PathBuf::from)
        .or_else(|| env::var_os("REBIS_STATE_DIR").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/var/lib/rebis"));
    let command = args.first().map(String::as_str).unwrap_or("status");
    match command {
        "version" => {
            let marker = std::hint::black_box(env!("REBIS_LIVENESS_MARKER"));
            let sha = &marker["rebis.liveness.v1".len()..];
            println!("{{\"binary\":\"rebis\",\"source_sha\":\"{sha}\"}}");
            Ok(())
        }
        "status" => print_status(&state_dir),
        "receipt" => print_receipt(&state_dir),
        "boot" | "replay" | "restore" | "restore-last" => replay_last_cast(&state_dir),
        "plan" => {
            let posture_arg = args.get(1).map(String::as_str).unwrap_or("toggle");
            let current = current_posture();
            let desired = if posture_arg == "toggle" {
                current.opposite()
            } else {
                postures::parse(posture_arg)?
            };
            print_receipt_payload(&receipt::build("plan", desired, current, false, &state_dir));
            Ok(())
        }
        "open-home" | "open" | "home" | "feminine" | "local" => {
            transition(&state_dir, "local", Posture::OpenHome)
        }
        "armored-wild" | "armored" | "armor" | "wild" | "masculine" | "closed" | "closed-off" => {
            transition(&state_dir, "armored", Posture::ArmoredWild)
        }
        "toggle" => {
            let current = current_posture();
            transition_from(&state_dir, "toggle", current.opposite(), current)
        }
        "help" | "--help" | "-h" => {
            print_help();
            Ok(())
        }
        other => Err(format!("unknown command {other:?}; use `rebis help`")),
    }
}

fn transition(state_dir: &Path, action: &str, desired: Posture) -> Result<(), String> {
    let previous = current_posture();
    transition_from(state_dir, action, desired, previous)
}

fn transition_from(
    state_dir: &Path,
    action: &str,
    desired: Posture,
    previous: Posture,
) -> Result<(), String> {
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

fn replay_last_cast(state_dir: &Path) -> Result<(), String> {
    let desired = last_cast_posture(state_dir).unwrap_or(Posture::OpenHome);
    let live = current_posture();
    transition_from(state_dir, "boot-replay", desired, live)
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
            println!(
                "{{\"ok\":false,\"schema\":\"{}\",\"action\":\"receipt\",\"current_posture\":\"open-home\",\"reason\":\"no-receipt-local-default\",\"secret_material\":\"{}\"}}",
                receipt::SCHEMA,
                receipt::SECRET_REDACTION
            );
            std::process::exit(1);
        }
    }
}

fn print_receipt_payload(receipt_value: &receipt::Receipt) {
    println!("{}", receipt::to_json(receipt_value));
}

fn take_value_flag(args: &mut Vec<String>, flag: &str) -> Option<String> {
    let pos = args.iter().position(|arg| arg == flag)?;
    args.remove(pos);
    if pos < args.len() {
        Some(args.remove(pos))
    } else {
        None
    }
}

fn print_help() {
    let registered = postures::registered_postures()
        .iter()
        .map(|posture| {
            format!(
                "{}:{}:{}",
                posture.side(),
                posture.archetype(),
                posture.canonical()
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    println!("rebis status|receipt|boot|replay|restore|plan <local|armored|toggle>|local|armored|feminine|masculine|toggle [--state-dir PATH]");
    println!("registered_postures={registered}");
}
