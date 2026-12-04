use anyhow::Context;
use clap::{Parser, Subcommand};
use gothic_save::{Container, Oodle};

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
        /// Path to the .sav (or whatever extension the game uses)
        path: std::path::PathBuf,
    },
    // Future: Edit, Dump, Patch, etc.
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Info { path } => {
            let container = Container::from_path(&path)
                .with_context(|| format!("parse: reading save at {}", path.display()))?;
            println!("Save size: {} bytes", container.file_len());
            println!("Uncompressed size: {} bytes", container.total());
            println!("Chunks: {}", container.chunk_count());

            let oodle = Oodle::load().context("decompress: loading Oodle")?;
            let payload = container
                .decompress_payload(&oodle)
                .context("decompress: unpacking chunks")?;
            println!("Decompressed OK: {} bytes", payload.len());

            gothic_save::validate(&payload).context("validate: walking save structure")?;
            println!("Structure valid");
        }
    }

    Ok(())
}
