use std::process;

use clap::Parser;
use gphotos_takeout_tool::cli::Config;
use tracing::info;

fn main() {
    // Parse CLI arguments
    let config = Config::parse();

    // Validate configuration
    if let Err(e) = config.validate() {
        eprintln!("Error: {}", e);
        process::exit(1);
    }

    // Initialize logging (Task 0.5)
    gphotos_takeout_tool::logging::init_logging(&config.log);

    info!(
        "Starting gphotos-takeout-tool (input: {}, dry_run: {})",
        config.input.display(),
        config.dry_run
    );

    // Directory walking (Task 0.4)
    let takeout = gphotos_takeout_tool::takeout::Takeout::new(config.input.clone());
    info!("Walking directory: {}", config.input.display());
    let collection = takeout.walk();

    info!(
        "Directory walk complete: {} JSON sidecars, {} media files, {} other files (total: {})",
        collection.json_files.len(),
        collection.media_files.len(),
        collection.other_files.len(),
        collection.total()
    );

    if config.dry_run {
        info!("Dry-run mode: no metadata writing will be performed");
    }

    // TODO: Build catalog and match JSON sidecars to media files (Phase 1-3)
    // TODO: Write metadata using exiftool (Phase 4-5)

    info!("Phase 0 foundation complete.");
}
