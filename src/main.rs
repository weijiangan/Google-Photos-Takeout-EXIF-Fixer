use std::process;

use clap::Parser;
use gphotos_takeout_tool::cli::Config;
use gphotos_takeout_tool::takeout::Takeout;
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

    // Build catalog, match JSON sidecars, and optionally write metadata.
    let takeout = Takeout::new(config.input.clone());
    let result = match takeout.process(&config.input, config.dry_run) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Error processing takeout: {}", e);
            process::exit(1);
        }
    };

    // ---- final summary ----
    print_summary(&result, config.dry_run);

    // ---- CSV export ----
    if let Some(ref csv_path) = config.export_csv {
        match gphotos_takeout_tool::report::export_csv(&result.matched, csv_path) {
            Ok(()) => info!("CSV exported to {}", csv_path.display()),
            Err(e) => tracing::error!("Failed to export CSV: {e}"),
        }
    }

    if config.dry_run {
        info!("Dry-run complete — no files were modified.");
        return;
    }

    for err in &result.writes_failed {
        tracing::warn!("  {}  —  {}", err.file, err.error);
    }
}

fn print_summary(result: &gphotos_takeout_tool::takeout::ProcessingResult, dry_run: bool) {
    let total = result.stats.total_json + result.stats.total_media;
    let unmatched = result.stats.unmatched_jsons + result.stats.unmatched_media;
    let errors = result.writes_failed.len();

    println!();
    println!("══════════════════════════════════════════════");
    if dry_run {
        println!("  gphotos-takeout-tool — Dry-Run Summary");
    } else {
        println!("  gphotos-takeout-tool — Processing Summary");
    }
    println!("══════════════════════════════════════════════");
    println!();
    println!("  Processed: {} files", total);
    println!("    Matched with metadata: {}", result.stats.matched);
    println!("    Without metadata: {}", unmatched);
    println!("    Duplicates skipped: {}", result.stats.duplicates);
    if dry_run {
        println!("    Errors: N/A (dry-run)");
    } else {
        println!("    Errors: {}", errors);
    }
    println!();

    if !result.matched.is_empty() {
        let label = if dry_run {
            "Matched pairs (would write metadata to each)"
        } else {
            "Matched pairs"
        };
        println!("  {}:", label);
        for m in &result.matched {
            print!("    {}  ←  {}.json", m.file.path.display(), m.file.path.display());
            if m.livephoto_partner.is_some() {
                print!("  📷 live-photo");
            }
            let has_ts = m.metadata.photo_taken_time.is_some();
            let has_gps = m.metadata.geo_data_exif.is_some() || m.metadata.geo_data.is_some();
            if has_ts && has_gps {
                print!("  [timestamp + GPS]");
            } else if has_ts {
                print!("  [timestamp]");
            } else if has_gps {
                print!("  [GPS]");
            }
            println!("  [{}]", m.matcher_used);
        }
        println!();
    }

    if !result.duplicates.is_empty() {
        println!("  Duplicates:");
        for d in &result.duplicates {
            println!("    {}  →  duplicate of {}  ({})", d.duplicate, d.original, d.reason);
        }
        println!();
    }

    if !result.unmatched_jsons.is_empty() {
        println!("  Unmatched JSONs (no media found):");
        for j in &result.unmatched_jsons {
            println!("    {}", j);
        }
        println!();
    }

    if !result.unmatched_media.is_empty() {
        println!("  Unmatched media (no JSON found):");
        for m in &result.unmatched_media {
            println!("    {}", m);
        }
        println!();
    }

    if dry_run {
        println!("══════════════════════════════════════════════");
        println!("  No files were modified.");
        println!("══════════════════════════════════════════════");
    } else if !result.writes_failed.is_empty() {
        println!("══════════════════════════════════════════════");
        println!("  Write errors:");
        for err in &result.writes_failed {
            println!("    {}  —  {}", err.file, err.error);
        }
        println!("══════════════════════════════════════════════");
    }
    println!();
}
