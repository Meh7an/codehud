//! Generates `codehud-theme`'s constants from `design/tokens/` and `design/designs/`, and its
//! string functions from `design/content/strings.en.json`. A problem in a file fails the build
//! with a message that names the file and the token or key.

#[path = "build/generator.rs"]
mod generator;

use std::{env, error::Error, fs, path::PathBuf, process::ExitCode};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: design files: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    for path in [
        "build.rs",
        "build",
        "../design/tokens",
        "../design/designs",
        "../design/content/strings.en.json",
    ] {
        println!("cargo::rerun-if-changed={path}");
    }
    let design_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../design");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?);
    let tokens = generator::generate(&generator::read_sources(&design_dir)?)?;
    fs::write(out_dir.join("tokens.rs"), tokens)?;
    let strings = generator::generate_strings(&generator::read_strings(&design_dir)?)?;
    fs::write(out_dir.join("strings.rs"), strings)?;
    Ok(())
}
