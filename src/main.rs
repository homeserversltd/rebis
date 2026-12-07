mod armament;
mod cli;
mod postures;
mod receipt;
mod state;

use std::io::{self, Write};
use std::process;

fn main() {
    if let Err(err) = cli::run() {
        let _ = writeln!(io::stderr(), "rebus: {err}");
        println!("{}", receipt::error_json(&err));
        process::exit(2);
    }
}
