use std::process;

use clap::Parser;
use gphotos_takeout_tool::cli::Config;
use gphotos_takeout_tool::metadata::compare::{self, AssetComparison, ComparisonStatus};
use gphotos_takeout_tool::metadata::exiftool;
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

    // ---- resolve mode ----
    // --compare implies --dry-run (it never writes).
    let dry_run = config.dry_run || config.compare;

    // Initialize logging (Task 0.5)
    gphotos_takeout_tool::logging::init_logging(&config.log);

    info!(
        "Starting gphotos-takeout-tool (input: {}, dry_run: {}, compare: {})",
        config.input.display(),
        dry_run,
        config.compare,
    );
    if config.compare {
        info!("Compare mode — will read current EXIF and diff against JSON sidecars.");
    }

    // Build catalog, match JSON sidecars, and optionally write metadata.
    let takeout = Takeout::new(config.input.clone());
    let result = match takeout.process(&config.input, dry_run, config.compare) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Error processing takeout: {}", e);
            process::exit(1);
        }
    };

    // ---- output ----
    if config.compare {
        print_comparisons(&result);
    } else {
        print_summary(&result, dry_run);
    }

    // ---- CSV export ----
    if let Some(ref csv_path) = config.export_csv {
        match gphotos_takeout_tool::report::export_csv(&result.matched, csv_path) {
            Ok(()) => info!("CSV exported to {}", csv_path.display()),
            Err(e) => tracing::error!("Failed to export CSV: {e}"),
        }
    }

    if dry_run {
        info!("Dry-run complete — no files were modified.");
        return;
    }

    for err in &result.writes_failed {
        tracing::warn!("  {}  —  {}", err.file, err.error);
    }
}

// ---------------------------------------------------------------------------
// compare output
// ---------------------------------------------------------------------------

fn print_comparisons(
    result: &gphotos_takeout_tool::takeout::ProcessingResult,
) {
    let total = result.matched.len();
    println!();
    println!("══════════════════════════════════════════════");
    println!("  gphotos-takeout-tool — Compare Report");
    println!("══════════════════════════════════════════════");
    println!();

    // ---- build comparisons ----
    let mut comparisons: Vec<AssetComparison> = Vec::with_capacity(total);
    for asset in &result.matched {
        match exiftool::read_existing_metadata(&asset.file.path) {
            Ok(existing) => {
                let mut cmp = compare::build_comparison(
                    &asset.file.path,
                    &existing,
                    &asset.metadata,
                    &asset.matcher_used,
                );

                // Live-photo partner
                if let Some(ref partner) = asset.livephoto_partner {
                    match exiftool::read_existing_metadata(&partner.path) {
                        Ok(partner_exif) => {
                            cmp.livephoto_partner = Some(Box::new(
                                compare::build_comparison(
                                    &partner.path,
                                    &partner_exif,
                                    &asset.metadata,
                                    "livephoto",
                                ),
                            ));
                        }
                        Err(e) => {
                            tracing::warn!(
                                "Could not read EXIF from live-photo partner {}: {}",
                                partner.path.display(),
                                e,
                            );
                        }
                    }
                }
                comparisons.push(cmp);
            }
            Err(e) => {
                tracing::warn!(
                    "Could not read EXIF from {}: {}",
                    asset.file.path.display(),
                    e,
                );
            }
        }
    }

    // ---- per-file detail ----
    for cmp in &comparisons {
        print_asset_comparison(cmp);
    }

    // ---- summary stats ----
    let unchanged = comparisons
        .iter()
        .filter(|c| c.fields.iter().all(|f| f.status == ComparisonStatus::NoChange))
        .count();
    let changed = comparisons.len() - unchanged;

    println!("══════════════════════════════════════════════");
    println!("  {} files compared", comparisons.len());
    println!("    {} files: no changes needed", unchanged);
    println!("    {} files: would be modified", changed);
    println!("══════════════════════════════════════════════");
    println!();

    // Also show unmatched summary.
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
}

fn print_asset_comparison(cmp: &AssetComparison) {
    println!("── {}  [{}]", cmp.file_path.display(), cmp.matcher_used);
    println!();

    if cmp.fields.is_empty() {
        println!("    (no metadata to write)");
        println!();
    } else {
        for field in &cmp.fields {
            let existing = field.existing.as_deref().unwrap_or("(none)");
            let would = field.would_write.as_deref().unwrap_or("(none)");
            let annotation = match field.status {
                ComparisonStatus::NoChange => "(unchanged)",
                ComparisonStatus::WouldAdd => "",
                ComparisonStatus::WouldChange => "← WOULD CHANGE",
            };
            println!(
                "  {:<20}  {:<30}  →  {}  {}",
                field.field_name, existing, would, annotation,
            );
        }
        println!();
    }

    // Live-photo partner
    if let Some(ref partner) = cmp.livephoto_partner {
        println!("  ── + live-photo partner: {} ──", partner.file_path.display());
        println!();
        for field in &partner.fields {
            let existing = field.existing.as_deref().unwrap_or("(none)");
            let would = field.would_write.as_deref().unwrap_or("(none)");
            let annotation = match field.status {
                ComparisonStatus::NoChange => "(unchanged)",
                ComparisonStatus::WouldAdd => "",
                ComparisonStatus::WouldChange => "← WOULD CHANGE",
            };
            println!(
                "  {:<20}  {:<30}  →  {}  {}",
                field.field_name, existing, would, annotation,
            );
        }
        println!();
    }
}

// ---------------------------------------------------------------------------
// regular summary output (dry-run / normal mode)
// ---------------------------------------------------------------------------

fn print_summary(
    result: &gphotos_takeout_tool::takeout::ProcessingResult,
    dry_run: bool,
) {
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
            print!(
                "    {}  ←  {}.json",
                m.file.path.display(),
                m.file.path.display()
            );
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
            println!(
                "    {}  →  duplicate of {}  ({})",
                d.duplicate, d.original, d.reason
            );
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
