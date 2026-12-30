use crate::{armament, hyalos, postures::Posture, receipt, schema, state};
use serde_json::{json, Value};
use std::{env, io, path::{Path, PathBuf}, time::Instant};

const STATE_DIR_FLAG: &str = "--state-dir";
const HELP: &[&str] = &["help", "--help", "-h"];
const ALKAHEST: &str = "alkahest";

fn names(seat: &Value) -> impl Iterator<Item = &str> {
    ["cli_tokens", "cli_aliases"].into_iter().flat_map(|field| {
        seat[field].as_array().into_iter().flatten().filter_map(Value::as_str)
    })
}

fn lookup(name: &str) -> Option<&'static str> {
    schema::commands().find(|seat| names(seat).any(|token| token == name))?["command"].as_str()
}

pub fn valid_commands() -> Vec<&'static str> {
    schema::commands().flat_map(names).chain([ALKAHEST]).chain(HELP.iter().copied()).collect()
}

pub fn valid_postures() -> Vec<&'static str> {
    ["open-home", "armored-wild"].into_iter().filter_map(schema::seat)
        .flat_map(names).chain(["toggle"]).collect()
}

pub fn run() -> Result<i32, String> {
    let mut args = Vec::new();
    let mut input = env::args().skip(1);
    let mut state_dir = None;
    while let Some(arg) = input.next() {
        if arg == STATE_DIR_FLAG {
            if state_dir.is_some() { return Err("duplicate flag --state-dir".into()); }
            let value = input.next()
                .filter(|value| !value.is_empty() && !value.starts_with("--") && value != "-h")
                .ok_or("missing value for --state-dir")?;
            state_dir = Some(PathBuf::from(value));
        } else {
            args.push(arg);
        }
    }
    let state_dir = state_dir.or_else(|| env::var_os("REBIS_STATE_DIR").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/var/lib/rebis"));
    let Some(name) = args.first().map(String::as_str) else {
        print_herma();
        return Ok(0);
    };
    let verb = if name == ALKAHEST || HELP.contains(&name) { name } else {
        lookup(name).ok_or_else(|| format!("unknown command or flag {name:?}"))?
    };
    let max_args = if matches!(verb, "plan" | "schema") { 2 } else { 1 };
    if args.len() > max_args { return Err(format!("unexpected argument {:?}", args[max_args])); }
    let arg = args.get(1).map(String::as_str);
    if let Some(flag) = arg.filter(|arg| arg.starts_with('-')) { return Err(format!("unknown flag {flag:?}")); }
    if verb == ALKAHEST { return Ok(alkahest(&state_dir)); }
    if HELP.contains(&verb) { print_help(); return Ok(0); }
    if verb == "schema" {
        let text = cooked_schema(arg).ok_or_else(|| format!("unknown schema seat {:?}", arg.unwrap_or_default()))?;
        print!("{text}");
        if !text.ends_with('\n') { println!(); }
        return Ok(0);
    }
    let arg = if verb == "plan" {
        match arg {
            None | Some("toggle") => None,
            Some(name) => Some(lookup(name).filter(|name| matches!(*name, "open-home" | "armored-wild"))
                .ok_or_else(|| format!("unknown posture {name:?}"))?),
        }
    } else { arg };
    let answer = dispatch(&state_dir, verb, arg)?;
    println!("{}", answer.payload);
    // Native status also feeds Waybar: a displayable unavailable state is a
    // successful render, even when the Alkahest observation is refused.
    Ok(i32::from(!answer.ok && verb != "status"))
}

struct Answer {
    ok: bool,
    signal: Option<&'static str>,
    payload: Value,
    observed: Value,
    proposed: Value,
}

impl Answer {
    fn new(payload: Value) -> Self {
        Self { ok: true, signal: None, payload, observed: Value::Null, proposed: Value::Null }
    }

    fn transition(result: &receipt::Receipt, firewall_seen: bool) -> Self {
        let mut answer = Self::new(receipt::native(result));
        answer.ok = result.ok;
        answer.signal = (!result.ok).then_some(match result.failed_dimension.as_deref() {
            Some("firewall") => "firewall", Some("secure-membrane") => "secure-membrane", _ => "transition-refused",
        });
        answer.observed = json!({"firewall_state_available": firewall_seen});
        answer.proposed = json!({"desired_posture_at": "/payload/desired_posture"});
        answer
    }
}

fn cooked_schema(id: Option<&str>) -> Option<&'static str> {
    match id { Some(id) => schema::get(id), None => Some(schema::index()) }
}

fn dispatch(state_dir: &Path, verb: &str, arg: Option<&str>) -> Result<Answer, String> {
    match verb {
        "version" => {
            let marker = std::hint::black_box(env!("REBIS_LIVENESS_MARKER"));
            Ok(Answer::new(json!({"binary":"rebis", "source_sha": &marker["rebis.liveness.v1".len()..]})))
        }
        "schema" => {
            let text = cooked_schema(arg).ok_or("unknown-schema-seat")?;
            Ok(Answer::new(serde_json::from_str(text).expect("cooked schema JSON")))
        }
        "status" => status(state_dir),
        "receipt" => latest_receipt(state_dir),
        "plan" => {
            let probe = observed_posture();
            let observed = probe.as_ref().ok().copied();
            let desired = match arg {
                None | Some("toggle") => toggle_target(observed),
                Some("open-home") => Posture::OpenHome,
                Some("armored-wild") => Posture::ArmoredWild,
                _ => return Err("invalid-target-posture".into()),
            };
            let mut result = receipt::build("plan", desired, observed, false, state_dir);
            if let Err(error) = probe {
                result.verified_facts.push(format!("firewall:pre-probe-error: {error}"));
            }
            Ok(Answer::transition(&result, observed.is_some()))
        }
        "boot" => transition(state_dir, "boot-replay", None),
        "open-home" => transition(state_dir, "local", Some(Posture::OpenHome)),
        "armored-wild" => transition(state_dir, "armored", Some(Posture::ArmoredWild)),
        "toggle" => transition(state_dir, "toggle", None),
        _ => Err("unknown-command-seat".into()),
    }
}

fn admit(envelope: &Value) -> Result<(&str, Option<&str>), &'static str> {
    let object = envelope.as_object().ok_or("invalid-envelope-object")?;
    let kernel = schema::kernel();
    for required in kernel["required"].as_array().expect("cooked kernel required") {
        let key = required.as_str().expect("cooked kernel field name");
        if !object.get(key).and_then(Value::as_str).is_some_and(|text| !text.is_empty()) {
            return Err(match key {
                "schema" => "missing-schema", "intent_id" => "missing-intent-id", "transition" => "missing-transition",
                "version" => "missing-version", "timestamp" => "missing-timestamp", _ => "missing-kernel-field",
            });
        }
    }
    if envelope["schema"] != kernel["fields"]["schema"]["const"] { return Err("invalid-command-schema"); }
    let verb = envelope["transition"].as_str().expect("admitted transition string");
    let seat = schema::seat(verb).ok_or("unknown-command-seat")?;
    if !envelope["routine"].is_null() { return Err("invalid-primitive-routine"); }
    for (room, signal) in [("target", "invalid-target-object"), ("flags", "invalid-flags-object")] {
        if object.get(room).is_some_and(|value| !value.is_object()) { return Err(signal); }
    }
    let arg = match verb {
        "plan" => {
            let posture = &envelope["target"]["posture"];
            if !posture.is_null() && !seat["target"]["fields"]["posture"]["enum"].as_array()
                .is_some_and(|choices| choices.contains(posture)) { return Err("invalid-target-posture"); }
            posture.as_str()
        }
        "schema" => match &envelope["target"]["schema_id"] {
            Value::String(id) => Some(id.as_str()), Value::Null => None,
            _ => return Err("invalid-target-schema-id"),
        },
        _ => None,
    };
    Ok((verb, arg))
}

fn alkahest(state_dir: &Path) -> i32 {
    let envelope = match serde_json::from_reader::<_, Value>(io::stdin().lock()) {
        Ok(value) => value,
        Err(_) => return canonical(None, Err("invalid-command-json")),
    };
    let result = match admit(&envelope) {
        Ok((verb, arg)) => dispatch(state_dir, verb, arg).map_err(|error| {
            if error == "unknown-schema-seat" { "unknown-schema-seat" } else { "rebis-operation-failed" }
        }),
        Err(signal) => return canonical(None, Err(signal)),
    };
    canonical(Some(envelope), result)
}

fn canonical(envelope: Option<Value>, result: Result<Answer, &'static str>) -> i32 {
    let admitted = envelope.is_some();
    let verb = envelope.as_ref().and_then(|value| value["transition"].as_str());
    let mut answer = match result {
        Ok(answer) => answer,
        Err(signal) => Answer { ok: false, signal: Some(signal), ..Answer::new(Value::Null) },
    };
    if matches!(verb, Some("receipt" | "boot" | "plan" | "open-home" | "armored-wild" | "toggle")) {
        if let Some(object) = answer.payload.as_object_mut() {
            if verb == Some("receipt") && answer.ok && object.get("ok") == Some(&Value::Bool(false)) {
                object.remove("ok");
                object.insert("settled_ok".to_owned(), Value::Bool(false));
            } else {
                object.remove("ok");
            }
            object.remove("schema");
        }
    }
    let attempt = verb.map(|name| json!({"operation": if name == "plan" { "preview" } else { "dispatch" }}));
    let stamps = admitted.then(|| vec![json!({"stage": "admitted"}),
        json!({"stage": if answer.ok { "answered" } else { "refused" }})]).unwrap_or_default();
    println!("{}", json!({
        "schema": receipt::SCHEMA, "ok": answer.ok, "first_missing_signal": answer.signal,
        "observed": answer.observed, "could_change_to": answer.proposed, "attempt": attempt,
        "final_receipt": {"stamps": stamps}, "envelope": envelope, "payload": answer.payload,
    }));
    if answer.ok { 0 } else if admitted { 1 } else { 2 }
}

fn transition(state_dir: &Path, action: &str, desired: Option<Posture>) -> Result<Answer, String> {
    let _lock = state::lock_transition(state_dir)?;
    let started = Instant::now();
    let probe = observed_posture();
    let observed = probe.as_ref().ok().copied();
    let last = state::read_latest(state_dir)?.cast;
    let desired = desired.unwrap_or_else(|| {
        if action == "boot-replay" { last.unwrap_or(Posture::OpenHome) } else { toggle_target(observed) }
    });
    let id = receipt::transition_id(action, desired);
    let (run, interruptions) = state::start_run(state_dir, &id, action, observed.or(last).unwrap_or(desired), desired, last)?;
    for interruption in interruptions {
        hyalos::reflect(&interruption.id, &interruption.action, interruption.desired.canonical(),
            false, Some("interrupted-run"), 0);
    }
    let mut result = receipt::build_with_id(action, desired, observed, true, state_dir, id);
    if let Err(error) = probe {
        result.verified_facts.push(format!("firewall:pre-probe-error: {error}"));
    }
    if result.failed_dimension.as_deref() == Some("firewall") {
        result.current_posture = match observed_posture() {
            Ok(live) => Some(live),
            Err(error) => {
                result.verified_facts.push(format!("firewall:post-probe-error: {error}"));
                None
            }
        };
    }
    run.settle(&result)?;
    hyalos::reflect(&result.transition_id, action, desired.canonical(), result.ok,
        result.failed_dimension.as_deref(), started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64);
    Ok(Answer::transition(&result, observed.is_some()))
}

fn toggle_target(observed: Option<Posture>) -> Posture {
    observed.map_or(Posture::ArmoredWild, Posture::opposite)
}

fn observed_posture() -> Result<Posture, armament::CommandError> {
    armament::armored_table_present().map(|armored| {
        if armored { Posture::ArmoredWild } else { Posture::OpenHome }
    })
}

fn status(state_dir: &Path) -> Result<Answer, String> {
    let probe = observed_posture();
    let observed = probe.as_ref().ok().copied();
    let available = observed.is_some();
    let latest = state::read_latest(state_dir)?;
    let last_cast = latest.cast;
    let replay_needed = last_cast.zip(observed).is_some_and(|(last, live)| last != live);
    let tailscale_running = armament::tailscale_running().is_ok();
    let last = latest.receipt.unwrap_or(Value::Null);
    let failed_note = if last["ok"].as_bool() == Some(false) && observed != Some(Posture::ArmoredWild) {
        format!("\nlast refused transition: {}", last["failed_dimension"].as_str().unwrap_or_default())
    } else { String::new() };
    let replay_note = if let Some(last) = last_cast {
        if !available {
            format!("\nlast cast: {}; replay need unknown", last.canonical())
        } else if replay_needed {
            format!("\nlast cast: {}; boot replay needed", last.canonical())
        } else {
            format!("\nlast cast: {}; live posture matches", last.canonical())
        }
    } else { "\nlast cast: none".to_owned() };
    let tailscale_note = if tailscale_running { "running" } else { "not ready" };
    let (posture, class, display, detail) = match observed {
        Some(posture) => (posture.canonical(), posture.css_class(), posture.display(), posture.human()),
        None => ("unknown", "unavailable", "UNAVAILABLE", "firewall state unavailable"),
    };
    let tooltip = format!("Rebis: {display}\n{detail}{replay_note}\nTailscale: {tailscale_note}{failed_note}");
    let mut answer = Answer::new(json!({"class": class, "last_posture": last_cast.map(Posture::canonical),
        "posture": posture, "firewall_state_available": available, "replay_needed": replay_needed,
        "tailscale_running": tailscale_running, "text": format!("⚗ {display}"), "tooltip": tooltip}));
    answer.observed = json!({"firewall_state_available": available});
    if let Err(error) = probe {
        answer.ok = false;
        answer.signal = Some("firewall-state-unavailable");
        answer.observed["firewall_diagnostic"] = json!(error.to_string());
    }
    Ok(answer)
}

fn latest_receipt(state_dir: &Path) -> Result<Answer, String> {
    if let Some(latest) = state::read_latest(state_dir)?.receipt { return Ok(Answer::new(latest)); }
    let state_arg = format!("'{}'", state_dir.to_string_lossy().replace('\'', "'\\''"));
    let payload = json!({"ok":false, "schema":receipt::SCHEMA, "action":"receipt",
        "reason":"no-receipt-local-default", "valid_commands":valid_commands(), "valid_postures":valid_postures(),
        "next_commands":["rebis help".to_owned(), format!("rebis plan open-home --state-dir {state_arg}")]});
    Ok(Answer { ok: false, signal: Some("no-receipt-local-default"), ..Answer::new(payload) })
}

fn print_herma() {
    println!("Rebis selects and observes network postures.");
    println!("Commands: {}", valid_commands().join(" "));
    println!("Postures: {}", valid_postures().join(" "));
    println!("Run `rebis help` for guidance.");
}

fn print_help() {
    println!("Rebis selects and observes network postures.\nTransitions change the Rebis firewall; plans do not.\n\nCommands:");
    for seat in schema::commands() {
        let verb = seat["command"].as_str().expect("cooked command name");
        let aliases = names(seat).filter(|token| *token != verb).collect::<Vec<_>>();
        let aliases = if aliases.is_empty() { String::new() } else { format!(" ({})", aliases.join(", ")) };
        let arg = if verb == "schema" { " [ID]" } else { "" };
        println!("  {verb}{arg}{aliases}  {}", seat["six_lines"]["struck"].as_str()
            .unwrap_or("").trim_start_matches("The Rebis handler performs the command: "));
    }
    println!("  alkahest  read one command envelope from stdin\n  help (--help, -h)  show this guide");
    println!("Postures for plan: {}", valid_postures().join(", "));
    println!("  {STATE_DIR_FLAG} PATH  choose the state directory");
    println!("\nRuns:\n  rebis version\n  rebis plan armored-wild\n  rebis status");
}
