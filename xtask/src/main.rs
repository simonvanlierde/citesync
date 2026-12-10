//! Repository tasks for CI and maintainers, run as `cargo xtask <command>`.

mod csp;
mod dist;
mod docs;
mod rollback;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};

type Error = Box<dyn std::error::Error>;
type Result<T, E = Error> = std::result::Result<T, E>;

/// Repository tasks. Every command exits 0 on success, 1 when a check or step fails and 2 on a
/// usage error.
#[derive(Parser)]
#[command(name = "cargo xtask")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Pack or smoke-test the wheel and native archive for one Rust target.
    ///
    /// Example: cargo xtask dist pack dist x86_64-unknown-linux-gnu
    Dist {
        #[arg(value_enum)]
        action: dist::Action,
        /// Directory with the freshly built wheel.
        directory: PathBuf,
        /// Rust target of the wheel.
        #[arg(value_parser = clap::builder::PossibleValuesParser::new(dist::PLATFORMS.map(|(target, _)| target)))]
        target: String,
        /// Allow a non-PyPI Linux wheel tag for a local proof.
        #[arg(long)]
        local_linux: bool,
    },
    /// Stage the guides, build the Zensical docs into site/docs and apply the site policy.
    ///
    /// Example: cargo xtask docs
    Docs,
    /// Select or unpack a previously deployed Pages artifact.
    ///
    /// Example: cargo xtask pages-rollback select 1234567890
    PagesRollback {
        #[command(subcommand)]
        action: rollback::Action,
    },
    /// Pin the social card's content hash in zensical.toml, so caches fetch a new card.
    ///
    /// Example: cargo xtask og-card-version
    OgCardVersion,
}

/// The repository root: this crate lives one level below it.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// Stop when an invariant does not hold.
fn need(condition: bool, message: impl Into<String>) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(message.into().into())
    }
}

/// Read a file, naming it in the error.
fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()).into())
}

/// Read a UTF-8 file with universal newlines, naming it in the error.
fn read_text(path: &Path) -> Result<String> {
    let text =
        String::from_utf8(read(path)?).map_err(|_| format!("{} is not UTF-8", path.display()))?;
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// Write a file, naming it in the error.
fn write(path: &Path, data: impl AsRef<[u8]>) -> Result<()> {
    std::fs::write(path, data).map_err(|error| format!("{}: {error}", path.display()).into())
}

/// Hex SHA-256, as sha256sum prints it.
fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The CLI crate's version.
fn cargo_version(root: &Path) -> Result<String> {
    let manifest: toml::Table = read_text(&root.join("crates/cli/Cargo.toml"))?.parse()?;
    manifest
        .get("package")
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| "crates/cli/Cargo.toml has no package version".into())
}

/// Every regular file below `directory`, without following directory links.
fn walk(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in
            std::fs::read_dir(&next).map_err(|error| format!("{}: {error}", next.display()))?
        {
            let path = entry?.path();
            if std::fs::symlink_metadata(&path)?.is_dir() {
                pending.push(path);
            } else if path.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn og_card_version(root: &Path) -> Result<()> {
    let digest = sha256_hex(&read(&root.join("playground/og.png"))?);
    let config = root.join("zensical.toml");
    let pattern = regex::Regex::new(r"og\.png(?:\?v=[0-9a-f]+)?")?;
    let text = read_text(&config)?;
    write(
        &config,
        pattern
            .replace_all(&text, format!("og.png?v={}", &digest[..8]))
            .as_bytes(),
    )
}

fn run(cli: Cli) -> Result<()> {
    let root = root();
    match cli.command {
        Command::Dist {
            action,
            directory,
            target,
            local_linux,
        } => dist::run(&root, action, &directory, &target, local_linux),
        Command::Docs => docs::build(&root),
        Command::PagesRollback { action } => rollback::run(action),
        Command::OgCardVersion => og_card_version(&root),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cli_definition_is_valid() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }
}
