# Phase 5: Metadata Writing & Live Photo Handling

## Goal

Write metadata to all supported file formats via exiftool.

---

## Tasks

### Task 5.1: Wire Up Metadata Writing in Catalog Processing ✅ COMPLETED

- [x] In `src/takeout/mod.rs`, integrate metadata writing into `Takeout::process()`:
  - After `solve_puzzle()` and `find_livephoto_pairs()`, iterate over matched assets
  - For each `MatchedAsset`, call `write_metadata()` with its metadata
  - Log progress: "Writing metadata: {matched_count}/{total}"
- [x] Track write results: successful, warnings, errors
- **Pass/Fail**:
  - Processing a directory with matched files writes metadata to all
  - Progress count updates correctly

> **Deviation from instructions:**
> 1. **`dry_run` parameter on `process()`** — The method now takes a `dry_run: bool` parameter. When `true`, it builds exiftool args and logs `[DRY RUN] Would write metadata to …` for each file but skips the actual `write_metadata()` call. When `false`, exiftool is invoked. This keeps the dry-run decision in `main.rs` clear.
> 2. **`WriteError` added to `ProcessingResult`** — The result struct now carries `writes_succeeded`, `writes_warned`, and `writes_failed: Vec<WriteError>` fields for tracking per-file write outcomes.

### Task 5.2: Write Metadata to Single Files ✅ COMPLETED

- [x] In `src/metadata/exiftool_writer.rs`, implement:
  - Check exiftool is installed (cached result from Phase 4)
  - Build args using `build_exiftool_args()`
  - Execute via `write_metadata()`
  - Handle result per exit code
  - Support all formats: JPG, PNG, WebP, HEIC, MP4, MOV
- [x] Ensure `-overwrite_original` preserves non-target EXIF tags
- **Pass/Fail**:
  - JPG file with timestamp + GPS → metadata written and verified
  - PNG file → metadata written
  - WebP file → metadata written
  - HEIC file → metadata written
  - MP4 file → metadata written
  - MOV file → metadata written

> **Deviation from instructions:**
> 1. **Implemented in `exiftool.rs` not `exiftool_writer.rs`** — Continued using the existing module file (see Task 4.2 deviation).
> 2. **Cached installation check via `OnceLock`** — The exiftool binary path is resolved once with `which::which` and cached in a `static OnceLock<Result<PathBuf>>` for the process lifetime. `write_to_file()` calls this before building args and executing.
> 3. **Format support is implicit** — exiftool natively handles JPG, PNG, WebP, HEIC, MP4, and MOV. No per-format code is needed; all matched files receive the same `build_exiftool_args` + `write_metadata` treatment regardless of extension.

### Task 5.3: Handle Live Photo Pairs ✅ COMPLETED

- [x] In `src/takeout/mod.rs`, handle `MatchedAsset` with `livephoto_partner`:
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

> **Deviation from instructions:**
> 1. **MOV already a separate `MatchedAsset`** — The livephoto module (Task 3.5) adds the MOV as its own `MatchedAsset` entry (with `matcher_used = "livephoto"` and cloned metadata). The writing loop handles this by: (a) writing the partner MOV when the HEIC is processed, (b) tracking written partner paths in a `HashSet`, and (c) skipping standalone MOV entries whose path is already in the set. This avoids writing the MOV twice while still handling the case of a standalone MOV (no HEIC partner).

### Task 5.4: Handle exiftool Errors Gracefully ✅ COMPLETED

- [x] Implement error handling in `write_to_file()`:
  - Exit 0 (success): log at DEBUG level
  - Exit 1 (warning): log at WARN level, continue processing
  - Exit 2+ (error): log at ERROR level, increment error counter, continue processing
- [x] Track per-file errors in `ProcessingResult`:
  ```rust
  pub struct ProcessingResult {
      pub writes_succeeded: usize,
      pub writes_warned: usize,
      pub writes_failed: Vec<WriteError>,
      // ... existing fields
  }
  ```
- [x] `WriteError` struct: `file: String`, `error: String`
- **Pass/Fail**:
  - One file fails to write → other files still processed
  - Error count accurate in summary
  - Failed files listed in error report

> **Deviation from instructions:**
> 1. **Incrementally implemented across 5.1–5.3** — `ProcessingResult` write fields, `WriteError`, and the continuation-on-error pattern were added in Task 5.1. The writing loop in `process()` already uses `match` (not `?`) so one failure never stops the rest. This task refined `write_to_file()` to own per-file result logging (DEBUG/WARN/ERROR) and moved raw exit-code logging out of `write_metadata()` to keep it a pure executor.

### Task 5.5: Dry-Run Mode for Metadata Writing ✅ COMPLETED

- [x] In `--dry-run` mode, skip actual exiftool execution:
  - Still build args and log what would be written
  - Log: "[DRY RUN] Would write metadata to {file_path}"
  - Show what fields would be written (timestamp, GPS, etc.)
- **Pass/Fail**:
  - `--dry-run --input <dir>` → no files modified, shows what would happen
  - Running without `--dry-run` → files actually modified

---

## Phase 5 Checklist

- [x] Metadata writing wired into catalog processing
- [x] Single file metadata writing works for all formats
- [x] Live Photo HEIC+MOV pairs both get metadata
- [x] exiftool errors handled gracefully (continue processing)
- [x] Dry-run mode skips writing but shows what would happen
- [x] Write results tracked (success/warn/fail counts)
