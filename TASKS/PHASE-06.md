# Phase 6: Polish & Reporting

## Goal

Progress reporting, log levels, match report export.

---

## Tasks

### Task 6.1: Progress Reporting

- [ ] In `src/takeout/mod.rs`, add progress tracking during processing:
  - Track counters: `total_files`, `matched`, `unmatched`, `duplicates`, `errors`
  - Print progress at regular intervals (e.g., every 1000 files)
  - Print final summary on completion
- [ ] Format:
  ```
  Processed: 12,345 files
    Matched with metadata: 10,234
    Without metadata: 1,567
    Duplicates skipped: 543
    Errors: 1
  ```
- **Pass/Fail**:
  - Processing a directory shows progress updates
  - Final summary matches actual counts

### Task 6.2: CSV Export of Matches

- [ ] Create `src/report.rs`:
  - `export_csv(matches: &[MatchedAsset], path: &Path) -> Result<()>`:
    - CSV columns: `file,metadata_file,matcher_used,timestamp,gps_latitude,gps_longitude`
    - One row per matched asset
    - Include livephoto_partner file in separate row if applicable
- [ ] Add `--export-csv <PATH>` CLI flag
- **Pass/Fail**:
  - `--export-csv matches.csv` produces valid CSV
  - CSV columns match specification
  - Live Photo pairs appear as separate rows

### Task 6.3: JSON Export of Matches

- [ ] In `src/report.rs`, add:
  - `export_json(result: &ProcessingResult, path: &Path) -> Result<()>`:
    - Full JSON export with all match data
    - Include duplicates, unmatched files, and summary statistics
- [ ] Add `--export-json <PATH>` CLI flag
- **Pass/Fail**:
  - `--export-json matches.json` produces valid JSON
  - JSON contains all match data + stats
  - Parses back correctly with `serde_json`

### Task 6.4: Backup Before Writing

- [ ] In `src/metadata/exiftool_writer.rs`, add backup option:
  - `--backup` flag: copy file to `.bak` before writing metadata
  - `backup_file(original: &Path) -> Result<PathBuf>`:
    - Create `.bak` copy of file
    - Log: "Backed up {original} → {backup_path}"
    - If backup fails, log warning but continue (don't block writing)
- [ ] Add `--no-backup` flag (default: backup enabled)
- **Pass/Fail**:
  - `--backup` → `.bak` files created before writing
  - `--no-backup` → no `.bak` files created
  - Failed backup → warning logged, writing continues

### Task 6.5: Idempotency Verification

- [ ] Verify running the tool twice doesn't corrupt files:
  - exiftool's `-overwrite_original` should be idempotent
  - Second run should produce same results
  - No duplicate `.bak` files or metadata corruption
- **Pass/Fail**:
  - Run once → files modified
  - Run again → same metadata written, no corruption
  - `.bak` files from first run not duplicated

---

## Phase 6 Checklist

- [ ] Progress reporting shows file counts
- [ ] Final summary matches actual counts
- [ ] CSV export produces valid output
- [ ] JSON export produces valid output
- [ ] Backup option creates `.bak` files
- [ ] `--no-backup` skips backups
- [ ] Running twice doesn't corrupt files (idempotent)
