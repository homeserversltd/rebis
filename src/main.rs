mod armament;
mod cli;
mod postures;
mod receipt;
mod state;

use std::process;

fn main() {
    if let Err(err) = cli::run() {
        println!("{}", receipt::error_json(&err));
        process::exit(2);
    }
}
