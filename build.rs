use std::env;
use std::process::Command;

fn valid_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn watch_git_path(path: &str) {
    if let Ok(output) = Command::new("git").args(["rev-parse", "--git-path", path]).output() {
        if output.status.success() {
            if let Ok(path) = String::from_utf8(output.stdout) {
                println!("cargo:rerun-if-changed={}", path.trim());
            }
        }
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=REBIS_BUILD_SHA");
    println!("cargo:rerun-if-env-changed=CI_COMMIT_SHA");
    watch_git_path("HEAD");
    watch_git_path("packed-refs");
    if let Ok(output) = Command::new("git").args(["symbolic-ref", "-q", "HEAD"]).output() {
        if output.status.success() {
            if let Ok(reference) = String::from_utf8(output.stdout) {
                watch_git_path(reference.trim());
            }
        }
    }

    let sha = env::var("REBIS_BUILD_SHA")
        .ok()
        .filter(|value| valid_sha(value))
        .or_else(|| env::var("CI_COMMIT_SHA").ok().filter(|value| valid_sha(value)))
        .or_else(|| {
            let output = Command::new("git").args(["rev-parse", "HEAD"]).output().ok()?;
            if !output.status.success() {
                return None;
            }
            let value = String::from_utf8(output.stdout).ok()?.trim().to_owned();
            valid_sha(&value).then_some(value)
        })
        .unwrap_or_else(|| "unknown".to_owned());

    println!("cargo:rustc-env=REBIS_BUILD_SHA={sha}");
    println!("cargo:rustc-env=REBIS_LIVENESS_MARKER=rebis.liveness.v1{sha}");
}
