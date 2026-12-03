use std::{env, io, process::Command};

fn main() -> io::Result<()> {
    for source in [
        "catalog.py",
        "rule_catalog.py",
        "config_catalog.py",
        "../../pyproject.toml",
        "../../src/citesync/cli.py",
        "../../src/citesync/codecs.py",
        "../../src/citesync/config.py",
        "../../src/citesync/export.py",
        "../../src/citesync/mapping.py",
        "../../src/citesync/rules.py",
        "../../src/citesync/surface.py",
        "../../src/citesync/formats.py",
        "../../src/citesync/mapping-4.0.json",
        "../../src/citesync/mapping-local.json",
    ] {
        println!("cargo:rerun-if-changed={source}");
    }
    let output = env::var("OUT_DIR").map_err(io::Error::other)?;
    let native = env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|arch| arch != "wasm32");
    let writer = env::var_os("CARGO_FEATURE_WRITER").is_some();
    for script in ["catalog.py"]
        .into_iter()
        .chain((native || writer).then_some("rule_catalog.py"))
        .chain(native.then_some("config_catalog.py"))
    {
        let status = Command::new("python3").args([script, &output]).status()?;
        if !status.success() {
            return Err(io::Error::other(format!("{script} failed")));
        }
    }
    Ok(())
}
