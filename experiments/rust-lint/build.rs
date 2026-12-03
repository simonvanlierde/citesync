use std::{env, io, process::Command};

fn main() -> io::Result<()> {
    for source in [
        "catalog.py",
        "../../pyproject.toml",
        "../../src/citesync/cli.py",
        "../../src/citesync/rules.py",
        "../../src/citesync/formats.py",
        "../../src/citesync/mapping-4.0.json",
        "../../src/citesync/mapping-local.json",
    ] {
        println!("cargo:rerun-if-changed={source}");
    }
    let status = Command::new("python3")
        .args([
            "catalog.py",
            &env::var("OUT_DIR").map_err(io::Error::other)?,
        ])
        .status()?;
    if !status.success() {
        return Err(io::Error::other(
            "could not generate the CodeMeta lint catalog",
        ));
    }
    Ok(())
}
