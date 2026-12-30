mod armament;
mod cli;
mod hyalos;
mod postures;
mod receipt;
mod schema;
mod state;

use std::process::ExitCode;

fn main() -> ExitCode {
    match cli::run() {
        Ok(code) => ExitCode::from(code as u8),
        Err(err) => {
            println!("{}", receipt::error_json(&err));
            ExitCode::from(2)
        }
    }
}
