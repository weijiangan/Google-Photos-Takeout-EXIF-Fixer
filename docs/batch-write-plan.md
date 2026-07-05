# Plan: Batch writes + `--write-diff-only`

## Context

Writes currently spawn exiftool once per file (148 calls = ~37s even on local disk).
Compare already batches reads into 1 call with `read_existing_metadata_batch`.  We want:

1. Batch writes — one exiftool invocation for all files
2. `--write-diff-only` — write only fields that actually differ from existing EXIF
3. Field-level diffing reuses the same relaxed comparison thresholds already in
   `compare_gps_field` (1e-4° for lat/lon, ±2m for altitude)

## Approach

- Use exiftool's `-@ ARGFILE` + `-execute` separators to process all files in a
  single Perl session
- Before writing, batch-read existing EXIF (1 call), build comparisons, only
  emit args for fields with `WouldAdd` or `WouldChange` status

Total exiftool calls: 1 (batch read) + 1 (batch write) = 2, regardless of file count.

## Files to change

### 1. `src/cli.rs` — new flag

```rust
/// Only write values that differ from existing EXIF (requires batch read first)
#[arg(long, default_value_t = false)]
pub write_diff_only: bool,
```

### 2. `src/metadata/exiftool.rs` — batch write + diff-based args

**New function: `write_metadata_batch`**

Takes a list of `(file_path, args)` and writes all files in a single exiftool
invocation via `-@ argfile` with `-execute` separators.

Argfile format:
```
-overwrite_original
-DateTimeOriginal=2020:12:17 11:53:06
/path/file1.jpg
-execute
-overwrite_original
-GPSLatitude=2.2857611
-GPSLatitudeRef=N
-GPSLongitude=102.2141194
-GPSLongitudeRef=E
-GPSAltitude=19/1m
/path/file2.jpg
-execute
```

Returns `(success_count, Vec<WriteError>)`.

**New function: `build_exiftool_args_from_comparison`**

Like `build_exiftool_args` but takes an `AssetComparison` instead of raw metadata.
Only emits args for fields whose status is `WouldAdd` or `WouldChange` — skips
`NoChange` fields entirely.

### 3. `src/takeout/mod.rs` — update `process()`

Add `write_diff_only: bool` parameter.

**Write path (both modes)**:
1. Collect all file paths from `matched_files`
2. Batch-read EXIF → `read_existing_metadata_batch` (1 call)
3. For each file:
   a. Build comparison via `compare::build_comparison`
   b. Generate args via new `build_exiftool_args_from_comparison`
   c. `--write-diff-only`: skip file if no fields differ
4. Write via `write_metadata_batch` (1 call)

### 4. `src/main.rs`

Pass `config.write_diff_only` through to `process()`.

## Comparison thresholds reused

The diff-based arg builder uses the same `compare::build_comparison` → `compare_gps_field`
→ `equal()` path with existing relaxed thresholds:

| Field | Threshold | Effect |
|---|---|---|
| DateTimeOriginal | exact (WouldAdd if missing) | Always written |
| GPS Lat/Lon | 0.0001° (~11m) | Small JSON rounding diffs skipped |
| GPS Altitude | ±2m | Rounding within 2m skipped |

## Verification

1. `cargo build && cargo test` — compiles, all tests pass
2. `--write-diff-only` on sample takeout — only writes files with real differences
3. Real run on NFS takeout — confirms 2 exiftool calls instead of 148
