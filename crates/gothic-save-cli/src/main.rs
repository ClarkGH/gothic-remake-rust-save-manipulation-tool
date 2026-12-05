use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::Context;
use clap::{Parser, Subcommand};
use gothic_save::{
    Container, MAX_COMPRESSED_PAYLOAD, MAX_SIDECAR_BYTES, Oodle, PackOptions, printable,
    read_capped, write_new,
};

#[derive(Parser)]
#[command(name = "gothic-save", about = "Modify Gothic 1 Remake save files")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Show basic info about a save file
    Info {
        /// Path to the .sav
        path: PathBuf,
    },
    /// Write an editable TOML file for a save
    Export {
        /// Path to the .sav
        save: PathBuf,
        /// Where to write the TOML [default: <save>.edit.toml]
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Overwrite the TOML if it already exists
        #[arg(long)]
        force: bool,
    },
    /// Build a new save from the original .sav plus an edited TOML
    Pack {
        /// The original .sav the TOML was exported from
        save: PathBuf,
        /// The edited TOML
        edits: PathBuf,
        /// Where to write the new save
        #[arg(short, long)]
        output: PathBuf,
        /// Overwrite the output if it already exists
        #[arg(long)]
        force: bool,
        /// Apply the TOML even though it was exported from a different save
        #[arg(long)]
        ignore_source_hash: bool,
    },
    /// Check that the Oodle library can be found and loaded
    Doctor,
}

fn read_save(path: &Path) -> anyhow::Result<Vec<u8>> {
    read_capped(path, MAX_COMPRESSED_PAYLOAD)
        .with_context(|| format!("parse: reading {}", path.display()))
}

fn load_oodle() -> anyhow::Result<Oodle> {
    Oodle::load().context("decompress: loading Oodle")
}

fn info(path: &Path) -> anyhow::Result<()> {
    let container = Container::from_path(path)
        .with_context(|| format!("parse: reading save at {}", path.display()))?;
    println!("Save size: {} bytes", container.file_len());
    if let Some(slot) = container.slot_name() {
        println!("Slot: {}", printable(&slot));
    }
    println!("Uncompressed size: {} bytes", container.total());
    println!("Chunks: {}", container.chunk_count());

    let payload = container
        .decompress_payload(&load_oodle()?)
        .context("decompress: unpacking chunks")?;
    println!("Decompressed OK: {} bytes", payload.len());

    gothic_save::validate(&payload).context("validate: walking save structure")?;
    println!("Structure valid");
    Ok(())
}

fn export(save: &Path, output: Option<PathBuf>, force: bool) -> anyhow::Result<()> {
    let output = output.unwrap_or_else(|| {
        let mut p = OsString::from(save.as_os_str());
        p.push(".edit.toml");
        PathBuf::from(p)
    });
    let bytes = read_save(save)?;
    let source = save
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let toml = gothic_save::export(&bytes, &source, &load_oodle()?)?;
    write_new(&output, toml.as_bytes(), force).context("write")?;
    println!("Wrote {}", output.display());
    Ok(())
}

fn pack(
    save: &Path,
    edits: &Path,
    output: &Path,
    force: bool,
    ignore_source_hash: bool,
) -> anyhow::Result<()> {
    let bytes = read_save(save)?;
    let text = read_capped(edits, MAX_SIDECAR_BYTES)
        .with_context(|| format!("parse: reading {}", edits.display()))?;
    let text = String::from_utf8(text).context("parse: edit file is not UTF-8")?;
    let packed = gothic_save::pack(
        &bytes,
        &text,
        PackOptions { ignore_source_hash },
        &load_oodle()?,
    )?;

    if packed.changes.is_empty() {
        println!("No changes; writing an unchanged copy.");
    }
    for change in &packed.changes {
        println!("  {}", printable(change));
    }
    write_new(output, &packed.save, force).context("write")?;
    println!("Wrote {}", output.display());
    Ok(())
}

fn doctor() -> anyhow::Result<()> {
    let path = Oodle::locate().context("Oodle library")?;
    println!("Oodle library: {}", path.display());
    let lib = read_capped(&path, 64 * 1024 * 1024).context("reading Oodle library")?;
    println!("SHA-256: {}", gothic_save::sha256_hex(&lib));
    Oodle::load().context("loading Oodle library")?;
    println!("Loads OK");
    Ok(())
}

fn run(cli: Cli) -> anyhow::Result<()> {
    match cli.command {
        Commands::Info { path } => info(&path),
        Commands::Export {
            save,
            output,
            force,
        } => export(&save, output, force),
        Commands::Pack {
            save,
            edits,
            output,
            force,
            ignore_source_hash,
        } => pack(&save, &edits, &output, force, ignore_source_hash),
        Commands::Doctor => doctor(),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {}", printable(&format!("{e:#}")));
            ExitCode::FAILURE
        }
    }
}
