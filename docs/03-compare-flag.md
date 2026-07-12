# `--compare` Flag

## Motivation

Dry-run shows what the tool *would* write, but without knowing what's already in the files,
you can't tell whether metadata would be overwritten, added fresh, or left alone.
`--compare` reads the current EXIF values from each matched media file via `exiftool -n`
and prints a side-by-side diff against the JSON sidecar values.

---

## Detailed Plan (approved)

### Approach

Add `--compare` to the CLI. When set, auto-enable dry-run (no separate `--dry-run` needed).
After matching completes, for each matched asset, spawn `exiftool -n` to read the current
DateTimeOriginal / GPS tags, then print a per-file comparison to stdout.

### 1. CLI Changes (`src/cli.rs`)

```rust
/// Compare existing EXIF metadata with JSON sidecar values (implies --dry-run)
#[arg(long, default_value_t = false)]
pub compare: bool,
```

In `main.rs`, if `compare` is true, force `dry_run = true`.

### 2. Reading EXIF Metadata (`src/metadata/exiftool.rs`)

Add a struct and two functions:

```rust
/// Existing EXIF values read from a media file via `exiftool -n`.
#[derive(Debug, Clone, Default)]
pub struct ExistingExif {
    pub datetime_original: Option<i64>,   // epoch seconds
    pub gps_latitude: Option<f64>,        // decimal degrees
    pub gps_longitude: Option<f64>,
    pub gps_altitude: Option<f64>,        // metres
}

/// Spawn `exiftool -n -DateTimeOriginal -GPSLatitude -GPSLongitude
/// -GPSAltitude <file>`, parse stdout.
pub fn read_existing_metadata(file_path: &Path) -> Result<ExistingExif> { ... }

/// Parse exiftool's `-n` output. Handles missing tags (`-`),
/// empty output, and partial results.
fn parse_exiftool_read_output(output: &str) -> ExistingExif { ... }
```

**Key decision — `-n` flag**: Without `-n`, exiftool outputs GPS in DMS format
(e.g. `"37 deg 46' 29.70\" N"`) and DateTimeOriginal as a formatted string. Using
`-n` gives epoch seconds for timestamps and decimal floats for GPS — exactly the
same representation as the JSON sidecar, making comparison trivial.

Expected input format:
```
Date/Time Original              : 1615811430
GPS Latitude                    : 37.7749
GPS Longitude                   : -122.4194
GPS Altitude                    : 16
```

Missing tags show `-`:
```
Date/Time Original              : -
```

### 3. Comparison Logic (`src/metadata/compare.rs` — new file)

Data model:

```rust
pub enum ComparisonStatus {
    NoChange,      // value exists and would not change
    WouldAdd,      // no current value; JSON would add one
    WouldChange,   // current value differs from what JSON would write
}

pub struct FieldComparison {
    pub field_name: String,        // e.g. "DateTimeOriginal", "GPSLatitude"
    pub existing: Option<String>,  // formatted for display
    pub would_write: Option<String>,
    pub status: ComparisonStatus,
}

pub struct AssetComparison {
    pub file_path: PathBuf,
    pub matcher_used: String,
    pub livephoto_partner: Option<Box<AssetComparison>>,
    pub fields: Vec<FieldComparison>,
}
```

`build_comparison(file_path, existing, metadata, matcher_used) -> AssetComparison`
builds the comparison using the same logic as `build_exiftool_args()`:

- **Timestamp** — only compared if `photo_taken_time` is Some with a valid timestamp
- **GPS Lat/Lon** — only compared if non-zero (`0,0` is the default/meaningless value)
- **GPS Altitude** — only compared if non-zero
- Values match → `NoChange`, absent in file → `WouldAdd`, differ → `WouldChange`
- Floating-point GPS values compared with epsilon `1e-6` (~0.1 m at the equator)

### 4. Pipeline Integration (`src/takeout/mod.rs`)

- `process()` gets a third parameter `compare: bool`
- When `compare` is true: check exiftool installed early, then skip the write/dry-run
  loop entirely after matching — comparison rendering happens in `main.rs`
- All existing `process()` call sites updated

### 5. Output (`src/main.rs`)

Routing:
```
--compare set  →  print_comparisons()
--dry-run set  →  print_summary(dry_run=true)
neither        →  print_summary(dry_run=false)
```

Per-file format:
```
── /path/to/IMG_0236.HEIC  [matchNormal]

  DateTimeOriginal      (none)                          →  2020:12:15 04:06:04
  GPSLatitude           (none)                          →  2.285761 N
  GPSLongitude          (none)                          →  102.214119 E
  GPSAltitude           (none)                          →  1887/100m

  ── + live-photo partner: /path/to/IMG_0236.MOV ──

  DateTimeOriginal      (none)                          →  2020:12:15 04:06:04
```

Summary block:
```
══════════════════════════════════════════════
  8 files compared
    2 files: no changes needed
    6 files: would be modified
══════════════════════════════════════════════
```

Annotations:
- `(none)` — file has no existing value for this tag
- `(unchanged)` — existing == would-write, no action needed
- `← WOULD CHANGE` — file has a different value; JSON value will overwrite it
- Arrow only (no annotation) — file has no value; JSON value will be added fresh

### 6. Error Handling

| Scenario | Behaviour |
|---|---|
| exiftool not installed | Fail early in `process()` with message + install URL |
| exiftool fails on single file | Log warning, skip that file, continue |
| File has no EXIF at all | All fields show `(none)`, all status = `WouldAdd` |
| Empty matched set | Print "No matched files to compare" |

### 7. Design Decisions

**Why a separate `compare.rs` module**: Separation of concerns. `exiftool.rs` handles
spawning exiftool and parsing output (I/O layer). `compare.rs` holds the domain model
and comparison logic (business logic layer).

**Why not render comparisons inside `process()`**: `process()` collects data and returns
it. Rendering output is `main.rs`'s job. This makes comparison logic testable without
stdout capture.

**Why auto-enable `--dry-run` when `--compare` is set**: `--compare` is purely diagnostic.
Making `--dry-run` implicit prevents accidental writes and simplifies the mental model.

**Live-photo partner comparison**: When a matched HEIC has a `livephoto_partner` MOV,
the comparison includes a separate block for the partner file because it may have
different existing EXIF.

---

## What Was Actually Implemented

### Files Changed

| File | Lines | Summary |
|---|---|---|
| `src/cli.rs` | +4 | Added `--compare` bool flag to `Config` |
| `src/metadata/exiftool.rs` | +102 | Added `ExistingExif` struct, `read_existing_metadata()`, `parse_exiftool_read_output()`, +5 tests |
| `src/metadata/compare.rs` | +226 (new) | Added `ComparisonStatus`, `FieldComparison`, `AssetComparison`, `build_comparison()`, +7 tests |
| `src/metadata/mod.rs` | +2 | Registered `pub mod compare` |
| `src/takeout/mod.rs` | +12 | `process()` accepts `compare: bool`, early exiftool check, early return |
| `src/main.rs` | +166 | Auto-enable dry-run, `print_comparisons()`, `print_asset_comparison()` |
| `docs/03-compare-flag.md` | new | This document |

### Deviation from Plan

The plan considered storing comparisons inside `ProcessingResult` and building them
during `process()`. The implementation keeps the pipeline clean — `process()` only
checks exiftool and skips the write loop; `main.rs` builds and prints comparisons
after `process()` returns. This avoids bloating the pipeline struct with UI concerns.

### Verification

1. `cargo build` — compiles with zero warnings
2. `cargo test` — all 124 tests pass (including 12 new tests)
3. `cargo run --release -- --help` — shows `--compare` in the flag list
4. `cargo run --release -- --input <takeout> --dry-run` — works unchanged
5. `cargo run --release -- --input <takeout> --compare` — fails with clear message
   when exiftool is not installed: `"exiftool is required but not installed.
   Install from https://exiftool.org/"`
6. On a system with exiftool: produces per-file comparison showing current vs.
   would-write values with status annotations
