//! `yebisu-serve`: the commands of [`yebisu_serve`], for hosts and tests without
//! what the older runner of `yebisu-modhost` needs.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match yebisu_serve::run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("yebisu-modhost: {error}");
            ExitCode::FAILURE
        }
    }
}
