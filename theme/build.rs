//! Generates `codehud-theme`'s constants from `design/tokens/` and `design/designs/`. A token
//! problem fails the build with a message that names the file and the token.

#[path = "build/generator.rs"]
mod generator;

use std::{env, error::Error, fs, path::PathBuf, process::ExitCode};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: design tokens: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    for path in ["build.rs", "build", "../design/tokens", "../design/designs"] {
        println!("cargo::rerun-if-changed={path}");
    }
    let design_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../design");
    let code = generator::generate(&generator::read_sources(&design_dir)?)?;
    let out_dir = env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?;
    fs::write(PathBuf::from(out_dir).join("tokens.rs"), code)?;
    Ok(())
}
