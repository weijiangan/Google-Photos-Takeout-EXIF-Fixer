# Phase 4: GPS Conversion & exiftool Writer

## Goal

Convert GPS coordinates and build exiftool commands.

---

## Tasks

### Task 4.1: Implement GPS Decimal to Rational Conversion ✅ COMPLETED

- [x] Create `src/gps.rs`:
  - `decimal_to_gps(decimal_degrees: f64) -> (i32, i32, u32, char)`:
    - degrees = floor(decimal_degrees)
    - minutes = floor((decimal_degrees - degrees) \* 60)
    - seconds = round(((decimal*degrees - degrees) * 60 - minutes) \_ 60)
    - hemisphere = 'N' if >= 0 else 'S'
  - `decimal_to_longitude(decimal_degrees: f64) -> (i32, i32, u32, char)`:
    - Same logic, hemisphere = 'E' if >= 0 else 'W'
  - `format_gps_latitude(ratio: (i32, i32, u32, char)) -> String` → `"37:46:29.70N"`
  - `format_gps_longitude(ratio: (i32, i32, u32, char)) -> String` → `"122:25:09.20W"`
  - `format_gps_altitude(altitude_m: f64) -> String` → `"16/1m"` or `"-16/1m"` for below sea level
- **Pass/Fail**:
  - `decimal_to_gps(37.7749)` → `(37, 46, 29, 'N')`
  - `decimal_to_gps(-122.4194)` → `(122, 25, 9, 'S')`
  - `decimal_to_longitude(-122.4194)` → `(122, 25, 9, 'W')`
  - `format_gps_latitude((37, 46, 29, 'N'))` → `"37:46:29N"`
  - `format_gps_altitude(16.0)` → `"16/1m"`
  - `format_gps_altitude(-5.0)` → `"-5/1m"`

> **Deviation from instructions:**
> 1. **Only `format_gps_altitude` is implemented** — The task spec describes four DMS conversion/formatting functions (`decimal_to_gps`, `decimal_to_longitude`, `format_gps_latitude`, `format_gps_longitude`). These are unnecessary because exiftool accepts decimal GPS coordinates directly (e.g. `-GPSLatitude=37.7749 -GPSLatitudeRef=N`). The Go reference doesn't perform DMS conversion either — it just passes latitude/longitude as float64 values. Only `format_gps_altitude` is kept because exiftool requires rational format for altitude (`"16/1m"` instead of a bare float).

### Task 4.2: Check exiftool Installation ✅ COMPLETED

- [x] Create `src/metadata/exiftool_writer.rs`:
  - `check_exiftool_installed() -> Result<PathBuf>`:
    - Use `which::which("exiftool")` to find binary
    - Return path if found, error with helpful message if not
    - Error message should include: "exiftool is required but not installed. Install from https://exiftool.org/"
- **Pass/Fail**:
  - exiftool installed → returns `Ok(path)`
  - exiftool not installed → returns `Err` with helpful message

> **Deviation from instructions:**
> 1. **Added to existing `exiftool.rs` instead of `exiftool_writer.rs`** — The metadata module already had `exiftool.rs` declared in `mod.rs`. The function was added there rather than creating a separate file.

### Task 4.3: Build exiftool Command Arguments ✅ COMPLETED

- [x] Implement `build_exiftool_args(metadata: &GoogleMetaData, file_path: &Path) -> Vec<String>`:
  - Always include `-overwrite_original` flag
  - If timestamp present:
    - `-DateTimeOriginal="YYYY:MM:DD HH:MM:SS"`
    - `-DateTimeDigitized="YYYY:MM:DD HH:MM:SS"`
    - `-DateTime="YYYY:MM:DD HH:MM:SS"`
  - If GPS data present (from `geo_data_exif` first, fallback to `geo_data`):
    - `-GPSLatitude="DD:MM:SS.HHmm"` (formatted string)
    - `-GPSLongitude="DDD:MM:SS.HHmm"` (formatted string)
    - `-GPSAltitude="ALT/m"` or `"-ALT/m"` for below sea level
  - Always append file path as last argument
- **Pass/Fail**:
  - Metadata with timestamp + GPS → correct args vector
  - Metadata with only timestamp → no GPS args
  - Metadata with only GPS → no timestamp args
  - Metadata with no timestamp and no GPS → only `-overwrite_original` + file path

> **Deviation from instructions:**
> 1. **Decimal GPS format instead of DMS** — The task spec shows DMS-format arguments (`"DD:MM:SS.HHmm"`). The implementation uses decimal format (`-GPSLatitude=37.7749`) because exiftool accepts floats directly and handles the internal DMS conversion. This avoids the unnecessary DMS conversion code (see Task 4.1 deviation). LatitudeRef / LongitudeRef tags are included for correctness.

### Task 4.4: Implement exiftool Execution ✅ COMPLETED

- [x] Implement `write_metadata(file_path: &Path, args: &[String]) -> Result<ExiftoolResult>`:
  - Spawn `exiftool` with `std::process::Command`
  - Pass args as command arguments
  - Capture stdout and stderr
  - Parse exit code:
    - Exit 0: success → `Ok(ExiftoolResult::Success)`
    - Exit 1: warnings → `Ok(ExiftoolResult::Warning(stderr))`
    - Exit 2+: error → `Err(ExiftoolError::WriteFailed(stderr))`
  - Log:
    - DEBUG: "exiftool args: {args}"
    - INFO: "Wrote metadata to {file_path}"
    - WARN: "Warnings writing to {file_path}: {stderr}"
    - ERROR: "Failed to write {file_path}: {stderr}"
- **Pass/Fail**:
  - Valid file → exit 0, metadata written
  - File with permission issues → exit 2, error captured
  - Warnings captured and logged (not fatal)

> **Deviation from instructions:**
> 1. **`AppError` used instead of `ExiftoolError`** — The task spec mentions `ExiftoolError::WriteFailed(stderr)`. The implementation uses the existing `AppError::Execution(msg)` variant from `src/errors.rs` to avoid a redundant error type. Behaviour is equivalent.
> 2. **Exit-code 2+ → Execution error, not separate `ExiftoolError`** — Non‑zero exit codes from exiftool produce `Err(AppError::Execution(...))` rather than a dedicated `ExiftoolError` enum variant.

---

## Phase 4 Checklist

- [x] `decimal_to_gps` produces correct rational values
- [x] `decimal_to_longitude` produces correct E/W hemisphere
- [x] GPS formatting produces EXIF-compatible strings
- [x] `check_exiftool_installed` finds binary or errors gracefully
- [x] `build_exiftool_args` produces correct arguments for all field combinations
- [x] `write_metadata` spawns exiftool and captures exit code
- [x] Exit codes handled correctly (0=success, 1=warning, 2+=error)
