use std::process;
use std::time::Instant;

use clap::Parser;
use gphotos_takeout_tool::cli::Config;
use gphotos_takeout_tool::metadata::compare::{self, AssetComparison, ComparisonStatus};
use gphotos_takeout_tool::metadata::exiftool;
use gphotos_takeout_tool::takeout::catalog::MatchedAsset;
use gphotos_takeout_tool::takeout::Takeout;
use serde::Serialize;
use tracing::info;

/// Maximum number of matched / comparison items to print before collapsing.
/// Set `GPHOTOS_COLLAPSE_LIMIT` to override (default: 20).
fn collapse_limit() -> usize {
    std::env::var("GPHOTOS_COLLAPSE_LIMIT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20)
}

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
    let t_process = Instant::now();
    let takeout = Takeout::new(config.input.clone());
    let result = match takeout.process(&config.input, dry_run, config.compare) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("Error processing takeout: {}", e);
            process::exit(1);
        }
    };
    let elapsed_process = t_process.elapsed();

    // ---- output ----
    if config.compare {
        print_comparisons(&result, config.conflicts_only, elapsed_process);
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

    // ---- Live Photo JSON export ----
    if let Some(ref json_path) = config.live_photo_json {
        match export_live_photo_json(&result.matched, json_path) {
            Ok(count) => info!(
                "Live Photo JSON ({count} pairs) exported to {}",
                json_path.display(),
            ),
            Err(e) => tracing::error!("Failed to export Live Photo JSON: {e}"),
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
    conflicts_only: bool,
    elapsed_process: std::time::Duration,
) {
    let total = result.matched.len();
    println!();
    println!("══════════════════════════════════════════════");
    if conflicts_only {
        println!("  gphotos-takeout-tool — Compare Report (conflicts only)");
    } else {
        println!("  gphotos-takeout-tool — Compare Report");
    }
    println!("══════════════════════════════════════════════");
    println!();

    // ---- build comparisons ----
    let mut comparisons: Vec<AssetComparison> = Vec::with_capacity(total);
    let mut total_exiftool_ms: u64 = 0;
    let mut total_compare_ms: u64 = 0;
    let mut exiftool_calls: u64 = 0;

    for asset in &result.matched {
        let t_exif = Instant::now();
        match exiftool::read_existing_metadata(&asset.file.path) {
            Ok(existing) => {
                let exif_ms = t_exif.elapsed().as_millis() as u64;
                total_exiftool_ms += exif_ms;
                exiftool_calls += 1;

                let t_cmp = Instant::now();
                let mut cmp = compare::build_comparison(
                    &asset.file.path,
                    &existing,
                    &asset.metadata,
                    &asset.matcher_used,
                );
                total_compare_ms += t_cmp.elapsed().as_millis() as u64;

                // Live-photo partner
                if let Some(ref partner) = asset.livephoto_partner {
                    let t_partner = Instant::now();
                    match exiftool::read_existing_metadata(&partner.path) {
                        Ok(partner_exif) => {
                            total_exiftool_ms += t_partner.elapsed().as_millis() as u64;
                            exiftool_calls += 1;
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
                total_exiftool_ms += t_exif.elapsed().as_millis() as u64;
                tracing::warn!(
                    "Could not read EXIF from {}: {}",
                    asset.file.path.display(),
                    e,
                );
            }
        }
    }

    // ---- conflicts-only filter ----
    let conflicts: Vec<&AssetComparison> = comparisons
        .iter()
        .filter(|c| c.fields.iter().any(|f| f.status == ComparisonStatus::WouldChange))
        .collect();
    let display: Vec<&AssetComparison> = if conflicts_only {
        conflicts.clone()
    } else {
        comparisons.iter().collect()
    };

    // ---- per-file detail ----
    let limit = collapse_limit();
    let total = display.len();
    if total == 0 {
        println!("  (no conflicts found)\n");
    } else if total <= limit {
        for cmp in &display {
            print_asset_comparison(cmp);
        }
    } else {
        let head = limit / 2;
        let tail = limit - head;
        for cmp in &display[..head] {
            print_asset_comparison(cmp);
        }
        println!("... {} comparison items not shown ...\n", total - limit);
        for cmp in &display[total - tail..] {
            print_asset_comparison(cmp);
        }
    }

    // ---- summary stats ----
    let unchanged = comparisons
        .iter()
        .filter(|c| c.fields.iter().all(|f| f.status == ComparisonStatus::NoChange))
        .count();
    let conflicts_count = conflicts.len();
    let additions = comparisons.len() - unchanged - conflicts_count;

    if conflicts_only {
        println!("══════════════════════════════════════════════");
        println!("  {} conflicts ({} files compared total)", conflicts_count, comparisons.len());
        println!("══════════════════════════════════════════════");
    } else {
        println!("══════════════════════════════════════════════");
        println!("  {} files compared", comparisons.len());
        println!("    {} files: no changes needed", unchanged);
        println!("    {} files: would add metadata only", additions);
        println!("    {} files: would overwrite existing values ⚠", conflicts_count);
        println!("══════════════════════════════════════════════");
    }
    println!();

    // ---- timing report ----
    let total_wall = elapsed_process.as_secs_f64()
        + (total_exiftool_ms as f64 / 1000.0);
    let avg_exif = if exiftool_calls > 0 {
        total_exiftool_ms as f64 / exiftool_calls as f64
    } else {
        0.0
    };
    println!("── Timing ────────────────────────────────────");
    println!("  Catalog + matching:  {:>8.1}s", elapsed_process.as_secs_f64());
    println!("  exiftool reads:      {:>8.1}s  ({} calls, avg {:.0}ms each)",
        total_exiftool_ms as f64 / 1000.0, exiftool_calls, avg_exif);
    println!("  Compare/build:       {:>8.1}ms", total_compare_ms);
    println!("  Total wall:          {:>8.1}s", total_wall);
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

/// Print one matched-asset line (used by both full and collapsed output).
fn print_matched_asset(m: &MatchedAsset) {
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
        let limit = collapse_limit();
        let total = result.matched.len();

        if total <= limit {
            println!("  {}:", label);
            for m in &result.matched {
                print_matched_asset(m);
            }
        } else {
            let head = limit / 2;
            let tail = limit - head;
            println!(
                "  {} ({} total, showing first {} and last {}):",
                label, total, head, tail,
            );
            for m in &result.matched[..head] {
                print_matched_asset(m);
            }
            println!("    ... {} matched items not shown ...", total - limit);
            for m in &result.matched[total - tail..] {
                print_matched_asset(m);
            }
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

// ---------------------------------------------------------------------------
// Live Photo JSON export
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct LivePhotoPair {
    still: String,
    video: String,
}

#[derive(Serialize)]
struct LivePhotoExport {
    live_photos: Vec<LivePhotoPair>,
}

fn export_live_photo_json(
    matched: &[MatchedAsset],
    path: &std::path::Path,
) -> Result<usize, Box<dyn std::error::Error>> {
    let pairs: Vec<LivePhotoPair> = matched
        .iter()
        .filter(|m| m.livephoto_partner.is_some())
        .map(|m| LivePhotoPair {
            still: m.file.path.to_string_lossy().to_string(),
            video: m
                .livephoto_partner
                .as_ref()
                .unwrap()
                .path
                .to_string_lossy()
                .to_string(),
        })
        .collect();

    let count = pairs.len();
    let export = LivePhotoExport {
        live_photos: pairs,
    };

    let json = serde_json::to_string_pretty(&export)?;
    std::fs::write(path, json)?;

    Ok(count)
}
