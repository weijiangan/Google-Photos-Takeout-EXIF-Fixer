# Phase 5: Metadata Writing & Live Photo Handling

## Goal

Write metadata to all supported file formats via exiftool.

---

## Tasks

### Task 5.1: Wire Up Metadata Writing in Catalog Processing

- [ ] In `src/takeout/mod.rs`, integrate metadata writing into `Takeout::process()`:
  - After `solve_puzzle()` and `find_livephoto_pairs()`, iterate over matched assets
  - For each `MatchedAsset`, call `write_metadata()` with its metadata
  - Log progress: "Writing metadata: {matched_count}/{total}"
- [ ] Track write results: successful, warnings, errors
- **Pass/Fail**:
  - Processing a directory with matched files writes metadata to all
  - Progress count updates correctly

### Task 5.2: Write Metadata to Single Files

- [ ] In `src/metadata/exiftool_writer.rs`, implement:
  - Check exiftool is installed (cached result from Phase 4)
  - Build args using `build_exiftool_args()`
  - Execute via `write_metadata()`
  - Handle result per exit code
  - Support all formats: JPG, PNG, WebP, HEIC, MP4, MOV
- [ ] Ensure `-overwrite_original` preserves non-target EXIF tags
- **Pass/Fail**:
  - JPG file with timestamp + GPS → metadata written and verified
  - PNG file → metadata written
  - WebP file → metadata written
  - HEIC file → metadata written
  - MP4 file → metadata written
  - MOV file → metadata written

### Task 5.3: Handle Live Photo Pairs

- [ ] In `src/takeout/mod.rs`, handle `MatchedAsset` with `livephoto_partner`:
  - After writing metadata to HEIC, also write to paired MOV:
    ```rust
    if let Some(mov_file) = &asset.livephoto_partner {
        write_to_file(mov_file, &asset.metadata)?;
    }
    ```
  - MOV inherits same timestamp + GPS as HEIC
  - Log: "Wrote metadata to Live Photo pair: {heic_path} + {mov_path}"
- **Pass/Fail**:
  - `photo.HEIC` matched → both HEIC and MOV get metadata
  - `photo.MOV` matched alone (no HEIC) → MOV gets metadata
  - No partner → only HEIC written

### Task 5.4: Handle exiftool Errors Gracefully

- [ ] Implement error handling in `write_to_file()`:
  - Exit 0 (success): log at DEBUG level
  - Exit 1 (warning): log at WARN level, continue processing
  - Exit 2+ (error): log at ERROR level, increment error counter, continue processing
- [ ] Track per-file errors in `ProcessingResult`:
  ```rust
  pub struct ProcessingResult {
      pub writes_succeeded: usize,
      pub writes_warned: usize,
      pub writes_failed: Vec<WriteError>,
      // ... existing fields
  }
  ```
- [ ] `WriteError` struct: `file: String`, `error: String`
- **Pass/Fail**:
  - One file fails to write → other files still processed
  - Error count accurate in summary
  - Failed files listed in error report

### Task 5.5: Dry-Run Mode for Metadata Writing

- [ ] In `--dry-run` mode, skip actual exiftool execution:
  - Still build args and log what would be written
  - Log: "[DRY RUN] Would write metadata to {file_path}"
  - Show what fields would be written (timestamp, GPS, etc.)
- **Pass/Fail**:
  - `--dry-run --input <dir>` → no files modified, shows what would happen
  - Running without `--dry-run` → files actually modified

---

## Phase 5 Checklist

- [ ] Metadata writing wired into catalog processing
- [ ] Single file metadata writing works for all formats
- [ ] Live Photo HEIC+MOV pairs both get metadata
- [ ] exiftool errors handled gracefully (continue processing)
- [ ] Dry-run mode skips writing but shows what would happen
- [ ] Write results tracked (success/warn/fail counts)
