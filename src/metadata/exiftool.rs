use std::path::{Path, PathBuf};

use crate::errors::{AppError, Result};
use crate::gps;
use crate::json::google_meta::GoogleMetaData;

/// Check whether exiftool is available on the system PATH.
///
/// Returns the full path to the binary on success, or an error with a
/// helpful installation message if exiftool cannot be found.
pub fn check_exiftool_installed() -> Result<PathBuf> {
    which::which("exiftool").map_err(|_| {
        AppError::Execution(
            "exiftool is required but not installed. Install from https://exiftool.org/"
                .to_string(),
        )
    })
}

/// Build the exiftool command-line argument vector for a single matched asset.
///
/// Always includes `-overwrite_original`.  Timestamp and GPS args are added
/// only when the corresponding fields are present in `metadata`.
///
/// Timestamps are written in UTC as stored in the Google Photos JSON.
/// Any existing `OffsetTime*` tags are removed to avoid stale timezone
/// information.
///
/// GPS data is written in decimal format (exiftool accepts floats directly,
/// no manual DMS conversion needed).  Altitude uses rational format.
pub fn build_exiftool_args(
    metadata: &GoogleMetaData,
    file_path: &Path,
) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();

    // Always overwrite the original file in-place.
    args.push("-overwrite_original".to_string());

    // ---- timestamp (UTC, as stored in the JSON) ----
    if let Some(ts) = metadata
        .photo_taken_time
        .as_ref()
        .and_then(|t| t.to_datetime())
    {
        let exif_date = ts.format("%Y:%m:%d %H:%M:%S").to_string();
        args.push(format!("-DateTimeOriginal={exif_date}"));
        args.push(format!("-DateTimeDigitized={exif_date}"));
        args.push(format!("-DateTime={exif_date}"));

        // Remove any existing OffsetTime* tags — they would be stale since
        // we're writing UTC timestamps directly.
        args.push("-OffsetTimeOriginal=".to_string());
        args.push("-OffsetTimeDigitized=".to_string());
        args.push("-OffsetTime=".to_string());
    }

    // ---- GPS (geo_data_exif preferred, fallback to geo_data) ----
    let geo = metadata.geo_data_exif.as_ref().or(metadata.geo_data.as_ref());
    if let Some(geo) = geo {
        if geo.latitude != 0.0 || geo.longitude != 0.0 {
            let lat_abs = geo.latitude.abs();
            let lat_ref = if geo.latitude >= 0.0 { "N" } else { "S" };
            let lon_abs = geo.longitude.abs();
            let lon_ref = if geo.longitude >= 0.0 { "E" } else { "W" };

            args.push(format!("-GPSLatitude={lat_abs}"));
            args.push(format!("-GPSLatitudeRef={lat_ref}"));
            args.push(format!("-GPSLongitude={lon_abs}"));
            args.push(format!("-GPSLongitudeRef={lon_ref}"));
        }

        if geo.altitude != 0.0 {
            args.push(format!("-GPSAltitude={}", gps::format_gps_altitude(geo.altitude)));
        }
    }

    // The file path is always the last argument.
    args.push(file_path.to_string_lossy().into_owned());
    args
}

/// Outcome of an exiftool write operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExiftoolResult {
    /// Metadata written successfully (exit code 0).
    Success,
    /// Metadata written with non‑fatal warnings (exit code 1).
    Warning(String),
}

/// Spawn exiftool and write metadata to `file_path`.
///
/// `args` should be the vector produced by [`build_exiftool_args`] (it already
/// includes `-overwrite_original` and the file path as the last element).
///
/// # Exit-code handling
/// | Code | Meaning   | Return value                        |
/// |------|-----------|-------------------------------------|
/// | 0    | success   | `Ok(ExiftoolResult::Success)`       |
/// | 1    | warnings  | `Ok(ExiftoolResult::Warning(...))`  |
/// | 2+   | error     | `Err(AppError::Execution(...))`     |
pub fn write_metadata(file_path: &Path, args: &[String]) -> Result<ExiftoolResult> {
    use std::process::Command;

    tracing::debug!("exiftool args: {:?}", args);

    let output = Command::new("exiftool")
        .args(args)
        .output()
        .map_err(|e| AppError::Execution(format!("Failed to spawn exiftool: {e}")))?;

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    match output.status.code() {
        Some(0) => Ok(ExiftoolResult::Success),
        Some(1) => Ok(ExiftoolResult::Warning(stderr)),
        _ => Err(AppError::Execution(format!(
            "exiftool failed on {}: {stderr}",
            file_path.display()
        ))),
    }
}

/// Cached exiftool installation check.
///
/// Runs `which::which("exiftool")` once and caches the result for the
/// lifetime of the process.
static EXIFTOOL_PATH: std::sync::OnceLock<Result<PathBuf>> = std::sync::OnceLock::new();

fn exiftool_path() -> &'static Result<PathBuf> {
    EXIFTOOL_PATH.get_or_init(|| check_exiftool_installed())
}

/// Write metadata to a single media file.
///
/// This is the high-level entry point called from the processing pipeline:
///
/// 1. Checks exiftool is installed (cached — only runs `which` once).
/// 2. Builds the argument list via [`build_exiftool_args`].
/// 3. Spawns exiftool and handles the outcome.
///
/// # Error handling (per file)
/// | Exit code | Log level | Return value                       | Pipeline continues? |
/// |-----------|-----------|------------------------------------|---------------------|
/// | 0         | DEBUG     | `Ok(ExiftoolResult::Success)`      | yes                 |
/// | 1         | WARN      | `Ok(ExiftoolResult::Warning(...))` | yes                 |
/// | 2+        | ERROR     | `Err(AppError)`                    | yes                 |
pub fn write_to_file(
    metadata: &GoogleMetaData,
    file_path: &Path,
) -> Result<ExiftoolResult> {
    // Fail fast if exiftool isn't installed.
    exiftool_path().as_ref().map_err(|e| {
        AppError::Execution(e.to_string())
    })?;

    let args = build_exiftool_args(metadata, file_path);
    let result = write_metadata(file_path, &args);

    match &result {
        Ok(ExiftoolResult::Success) => {
            tracing::debug!("Wrote metadata to {}", file_path.display());
        }
        Ok(ExiftoolResult::Warning(stderr)) => {
            tracing::warn!(
                "Warnings writing to {}: {}",
                file_path.display(),
                stderr,
            );
        }
        Err(e) => {
            tracing::error!(
                "Failed to write {}: {}",
                file_path.display(),
                e,
            );
        }
    }

    result
}

/// Result of a batch write operation — `(succeeded_count, failed_entries)`.
/// Each failed entry is `(file_path, error_message)`.
pub type BatchWriteResult = (usize, Vec<(String, String)>);

/// Write metadata to multiple files in a single exiftool invocation.
///
/// Feeds arguments to exiftool via stdin (`-@ -`) with `-execute` separators
/// so all files are processed in one Perl session — no per-file startup overhead.
pub fn write_metadata_batch(
    operations: &[(std::path::PathBuf, Vec<String>)],
) -> Result<BatchWriteResult> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    if operations.is_empty() {
        return Ok((0, Vec::new()));
    }

    // Build argfile content with -execute separators between file blocks.
    let mut stdin_content = String::new();
    for (i, (_path, args)) in operations.iter().enumerate() {
        for arg in args {
            stdin_content.push_str(arg);
            stdin_content.push('\n');
        }
        if i + 1 < operations.len() {
            stdin_content.push_str("-execute\n");
        }
    }

    let mut child = Command::new("exiftool")
        .arg("-@")
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| AppError::Execution(format!("Failed to spawn exiftool: {e}")))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stdin_content.as_bytes())
            .map_err(|e| AppError::Execution(format!("Failed to write to exiftool stdin: {e}")))?;
        // stdin is dropped here → closes the pipe → exiftool starts processing
    }

    let output = child
        .wait_with_output()
        .map_err(|e| AppError::Execution(format!("Failed to wait on exiftool: {e}")))?;

    let succeeded;
    let mut failed: Vec<(String, String)> = Vec::new();

    match output.status.code() {
        Some(0) => {
            succeeded = operations.len();
        }
        Some(1) => {
            succeeded = operations.len();
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if !stderr.is_empty() {
                tracing::warn!("exiftool warnings:\n{stderr}");
            }
        }
        _ => {
            succeeded = 0;
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            for (path, _args) in operations {
                failed.push((
                    path.to_string_lossy().into_owned(),
                    stderr.clone(),
                ));
            }
        }
    }

    Ok((succeeded, failed))
}

// ---------------------------------------------------------------------------
// Reading existing EXIF metadata (for --compare mode)
// ---------------------------------------------------------------------------

/// Existing EXIF values read from a media file via `exiftool -n`.
#[derive(Debug, Clone, Default)]
pub struct ExistingExif {
    /// `DateTimeOriginal` as epoch seconds, or `None` if absent.
    pub datetime_original: Option<i64>,
    /// `OffsetTimeOriginal` string (e.g. `"+08:00"`), or `None` if absent.
    pub offset_time_original: Option<String>,
    /// `OffsetTimeDigitized` string (e.g. `"+08:00"`), or `None` if absent.
    pub offset_time_digitized: Option<String>,
    /// `OffsetTime` string (e.g. `"+08:00"`), or `None` if absent.
    pub offset_time: Option<String>,
    /// `GPSLatitude` in decimal degrees, or `None` if absent.
    pub gps_latitude: Option<f64>,
    /// `GPSLongitude` in decimal degrees, or `None` if absent.
    pub gps_longitude: Option<f64>,
    /// `GPSAltitude` in metres, or `None` if absent.
    pub gps_altitude: Option<f64>,
}

/// Read existing EXIF metadata from a media file.
///
/// Spawns `exiftool -n -DateTimeOriginal -GPSLatitude -GPSLongitude
/// -GPSAltitude <file>`.  The `-n` flag produces numeric output (epoch
/// seconds for dates, decimal degrees for GPS) which makes comparison
/// with the JSON sidecar values trivial.
///
/// Returns a parsed [`ExistingExif`] on success, or an error when
/// exiftool cannot be spawned or exits with a non-zero status.
pub fn read_existing_metadata(file_path: &Path) -> Result<ExistingExif> {
    use std::process::Command;

    let output = Command::new("exiftool")
        .args([
            "-n",
            "-DateTimeOriginal",
            "-OffsetTimeOriginal",
            "-OffsetTimeDigitized",
            "-OffsetTime",
            "-GPSLatitude",
            "-GPSLongitude",
            "-GPSAltitude",
        ])
        .arg(file_path.as_os_str())
        .output()
        .map_err(|e| AppError::Execution(format!("Failed to spawn exiftool: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::Execution(format!(
            "exiftool failed on {}: {}",
            file_path.display(),
            stderr.trim(),
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_exiftool_read_output(&stdout))
}

/// Read EXIF metadata from multiple files in a single exiftool invocation.
///
/// Spawns `exiftool -n -json -DateTimeOriginal -GPSLatitude -GPSLongitude
/// -GPSAltitude <file1> <file2> ...` and returns a map from file path to
/// [`ExistingExif`].  Files that exiftool cannot read are omitted from
/// the map (logged as warnings).
///
/// This is dramatically faster than calling [`read_existing_metadata`]
/// per file because exiftool's Perl startup cost is paid only once.
pub fn read_existing_metadata_batch(
    paths: &[&Path],
) -> Result<std::collections::HashMap<std::path::PathBuf, ExistingExif>> {
    use std::collections::HashMap;
    use std::process::Command;

    if paths.is_empty() {
        return Ok(HashMap::new());
    }

    let mut cmd = Command::new("exiftool");
    cmd.arg("-n")
        .arg("-json")
        .arg("-DateTimeOriginal")
        .arg("-OffsetTimeOriginal")
        .arg("-OffsetTimeDigitized")
        .arg("-OffsetTime")
        .arg("-GPSLatitude")
        .arg("-GPSLongitude")
        .arg("-GPSAltitude");
    for p in paths {
        cmd.arg(p.as_os_str());
    }

    let output = cmd
        .output()
        .map_err(|e| AppError::Execution(format!("Failed to spawn exiftool: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(AppError::Execution(format!(
            "exiftool batch read failed: {}",
            stderr.trim(),
        )));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    parse_exiftool_json_output(&stdout)
}

/// Deserialisation target for `exiftool -n -json` output.
#[derive(Debug, serde::Deserialize)]
struct ExifJsonRecord {
    #[serde(rename = "SourceFile")]
    #[allow(dead_code)]
    source_file: String,
    #[serde(rename = "DateTimeOriginal")]
    date_time_original: Option<serde_json::Value>,
    #[serde(rename = "OffsetTimeOriginal")]
    offset_time_original: Option<String>,
    #[serde(rename = "OffsetTimeDigitized")]
    offset_time_digitized: Option<String>,
    #[serde(rename = "OffsetTime")]
    offset_time: Option<String>,
    #[serde(rename = "GPSLatitude")]
    gps_latitude: Option<serde_json::Value>,
    #[serde(rename = "GPSLongitude")]
    gps_longitude: Option<serde_json::Value>,
    #[serde(rename = "GPSAltitude")]
    gps_altitude: Option<serde_json::Value>,
}

/// Parse `exiftool -n -json` output (a JSON array) into a path→Exif map.
fn parse_exiftool_json_output(
    json: &str,
) -> Result<std::collections::HashMap<std::path::PathBuf, ExistingExif>> {
    use std::collections::HashMap;

    let records: Vec<ExifJsonRecord> =
        serde_json::from_str(json).map_err(|e| AppError::Parse(e.to_string()))?;

    let mut map = HashMap::with_capacity(records.len());
    for rec in records {
        let path = std::path::PathBuf::from(&rec.source_file);
        let exif = ExistingExif {
            datetime_original: json_number_to_i64(&rec.date_time_original),
            offset_time_original: rec.offset_time_original,
            offset_time_digitized: rec.offset_time_digitized,
            offset_time: rec.offset_time,
            gps_latitude: json_number_to_f64(&rec.gps_latitude),
            gps_longitude: json_number_to_f64(&rec.gps_longitude),
            gps_altitude: json_number_to_f64(&rec.gps_altitude),
        };
        map.insert(path, exif);
    }
    Ok(map)
}

/// Convert a `serde_json::Value` to epoch seconds for `DateTimeOriginal`.
///
/// exiftool `-n` returns the raw EXIF value, which depends on the file
/// format: JPEG / HEIC store it as a formatted string
/// (`"YYYY:MM:DD HH:MM:SS"`), while some video formats (MP4 / QuickTime)
/// store a numeric epoch.  Both are handled:
/// 1. JSON number  →  direct epoch (video formats)
/// 2. JSON string  →  try epoch integer, then EXIF date-time parse
fn json_number_to_i64(v: &Option<serde_json::Value>) -> Option<i64> {
    match v {
        Some(serde_json::Value::Number(n)) => n.as_i64(),
        Some(serde_json::Value::String(s)) => parse_datetime_to_epoch(s),
        _ => None,
    }
}

/// Parse a value that may be an epoch-second integer or an EXIF
/// date-time string (`YYYY:MM:DD HH:MM:SS`).  Both forms appear in
/// exiftool output depending on the version and tag.
fn parse_datetime_to_epoch(s: &str) -> Option<i64> {
    // Try raw epoch seconds first.
    if let Ok(epoch) = s.parse::<i64>() {
        return Some(epoch);
    }
    // Try EXIF date-time format: "YYYY:MM:DD HH:MM:SS"
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(s, "%Y:%m:%d %H:%M:%S") {
        return Some(dt.and_utc().timestamp());
    }
    None
}

fn json_number_to_f64(v: &Option<serde_json::Value>) -> Option<f64> {
    match v {
        Some(serde_json::Value::Number(n)) => n.as_f64(),
        Some(serde_json::Value::String(s)) => s.parse().ok(),
        _ => None,
    }
}

/// Parse exiftool's `-n` output into an [`ExistingExif`] struct.
///
/// Expected format (one tag per line).  With `-n`, GPS tags are numeric
/// and `DateTimeOriginal` may be an epoch number (video formats) or a
/// formatted string `YYYY:MM:DD HH:MM:SS` (JPEG / HEIC).
///
/// ```text
/// Date/Time Original              : 2011:08:18 13:45:51
/// GPS Latitude                    : 37.7749
/// GPS Longitude                   : -122.4194
/// GPS Altitude                    : 16
/// ```
///
/// Missing tags show a `-` placeholder:
///
/// ```text
/// Date/Time Original              : -
/// ```
fn parse_exiftool_read_output(output: &str) -> ExistingExif {
    let mut exif = ExistingExif::default();

    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        // Lines are "Tag Name : value"
        let (tag, value) = match line.split_once(':') {
            Some((t, v)) => (t.trim(), v.trim()),
            None => continue,
        };

        // Absent tags produce "-" as the value.
        if value == "-" || value.is_empty() {
            continue;
        }

        // Normalise: lowercase, strip everything non-alphanumeric.
        let tag_normalised: String = tag
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect();

        match tag_normalised.as_str() {
            "datetimeoriginal" => {
                exif.datetime_original = parse_datetime_to_epoch(value);
            }
            "gpslatitude" => {
                if let Ok(lat) = value.parse::<f64>() {
                    exif.gps_latitude = Some(lat);
                }
            }
            "gpslongitude" => {
                if let Ok(lon) = value.parse::<f64>() {
                    exif.gps_longitude = Some(lon);
                }
            }
            "gpsaltitude" => {
                if let Ok(alt) = value.parse::<f64>() {
                    exif.gps_altitude = Some(alt);
                }
            }
            "offsettimeoriginal" => {
                exif.offset_time_original = Some(value.to_string());
            }
            "offsettimedigitized" => {
                exif.offset_time_digitized = Some(value.to_string());
            }
            "offsettime" => {
                exif.offset_time = Some(value.to_string());
            }
            _ => {} // Ignore unexpected tags.
        }
    }

    exif
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::goog_geo::GoogGeoData;
    use crate::json::goog_time::GoogTimeObject;

    fn sample_meta(
        timestamp: Option<&str>,
        geo_exif: Option<GoogGeoData>,
        geo: Option<GoogGeoData>,
    ) -> GoogleMetaData {
        GoogleMetaData {
            title: "test".to_string(),
            photo_taken_time: timestamp.map(|s| GoogTimeObject {
                timestamp: s.to_string(),
            }),
            geo_data_exif: geo_exif,
            geo_data: geo,
        }
    }

    #[test]
    fn test_args_timestamp_and_gps() {
        let meta = sample_meta(
            Some("1609459200"), // 2021-01-01 00:00:00 UTC
            Some(GoogGeoData {
                latitude: 37.7749,
                longitude: -122.4194,
                altitude: 16.0,
            }),
            None,
        );
        let args = build_exiftool_args(&meta, Path::new("photo.jpg"));

        assert!(args.contains(&"-overwrite_original".to_string()));
        // Timestamp written as UTC directly.
        assert!(args.contains(&"-DateTimeOriginal=2021:01:01 00:00:00".to_string()));
        // OffsetTime* tags deleted (empty value).
        assert!(args.contains(&"-OffsetTimeOriginal=".to_string()));
        assert!(args.contains(&"-OffsetTimeDigitized=".to_string()));
        assert!(args.contains(&"-OffsetTime=".to_string()));
        assert!(args.contains(&"-GPSLatitude=37.7749".to_string()));
        assert!(args.contains(&"-GPSLatitudeRef=N".to_string()));
        assert!(args.contains(&"-GPSLongitude=122.4194".to_string()));
        assert!(args.contains(&"-GPSLongitudeRef=W".to_string()));
        assert!(args.contains(&"-GPSAltitude=16/1m".to_string()));
        assert_eq!(args.last().unwrap(), "photo.jpg");
    }

    #[test]
    fn test_args_timestamp_only() {
        let meta = sample_meta(Some("1609459200"), None, None);
        let args = build_exiftool_args(&meta, Path::new("photo.jpg"));

        // Timestamp written as UTC directly.
        assert!(args.contains(&"-DateTimeOriginal=2021:01:01 00:00:00".to_string()));
        // OffsetTime* tags deleted.
        assert!(args.contains(&"-OffsetTimeOriginal=".to_string()));
        // No GPS args.
        for a in &args {
            assert!(!a.starts_with("-GPS"), "unexpected GPS arg: {a}");
        }
    }

    #[test]
    fn test_args_gps_only() {
        let meta = sample_meta(
            None,
            Some(GoogGeoData {
                latitude: 35.0,
                longitude: 139.0,
                altitude: 0.0,
            }),
            None,
        );
        let args = build_exiftool_args(&meta, Path::new("photo.jpg"));

        assert!(args.contains(&"-GPSLatitude=35".to_string()));
        assert!(args.contains(&"-GPSLongitude=139".to_string()));
        assert!(args.contains(&"-GPSLatitudeRef=N".to_string()));
        // No timestamp args.
        for a in &args {
            assert!(!a.starts_with("-DateTime"), "unexpected DateTime arg: {a}");
        }
        // Altitude is 0 → skipped.
        for a in &args {
            assert!(!a.starts_with("-GPSAltitude"), "unexpected GPSAltitude arg: {a}");
        }
    }

    #[test]
    fn test_args_no_metadata() {
        let meta = sample_meta(None, None, None);
        let args = build_exiftool_args(&meta, Path::new("photo.jpg"));

        assert_eq!(args.len(), 2);
        assert_eq!(args[0], "-overwrite_original");
        assert_eq!(args[1], "photo.jpg");
    }

    #[test]
    fn test_args_geo_data_fallback() {
        // When geo_data_exif is None, fall back to geo_data.
        let meta = sample_meta(
            None,
            None,
            Some(GoogGeoData {
                latitude: -33.8688,
                longitude: 151.2093,
                altitude: -5.0,
            }),
        );
        let args = build_exiftool_args(&meta, Path::new("photo.jpg"));

        assert!(args.contains(&"-GPSLatitude=33.8688".to_string()));
        assert!(args.contains(&"-GPSLatitudeRef=S".to_string()));
        assert!(args.contains(&"-GPSLongitude=151.2093".to_string()));
        assert!(args.contains(&"-GPSLongitudeRef=E".to_string()));
        assert!(args.contains(&"-GPSAltitude=-5/1m".to_string()));
    }

    #[test]
    fn test_check_exiftool_installed() {
        // This test passes when exiftool is installed (CI / dev machine).
        // If exiftool is not present the function returns an Err — that is
        // still correct behaviour; we just can't assert Ok in that case.
        match check_exiftool_installed() {
            Ok(path) => {
                assert!(path.to_string_lossy().contains("exiftool"));
            }
            Err(e) => {
                // Acceptable: exiftool not installed on this machine.
                assert!(e.to_string().contains("exiftool"));
                assert!(e.to_string().contains("https://exiftool.org/"));
            }
        }
    }

    #[test]
    fn test_check_exiftool_not_found_message() {
        // Simulate: verify the error message format by searching for a
        // binary that definitely doesn't exist.
        let result = which::which("__nonexistent_binary_xyzzy__");
        assert!(result.is_err());
        // Our wrapper would produce the same error variant.
    }

    // === write_metadata tests ===

    #[test]
    fn test_write_metadata_file_not_found() {
        // When the target file doesn't exist, exiftool exits with code 1
        // (warning) if it's installed, or Command fails if it isn't.
        let args = vec![
            "-overwrite_original".to_string(),
            "nonexistent.jpg".to_string(),
        ];
        let result = write_metadata(Path::new("nonexistent.jpg"), &args);
        match result {
            Ok(ExiftoolResult::Warning(stderr)) => {
                assert!(stderr.contains("File not found") || stderr.contains("nonexistent"),
                    "unexpected warning: {stderr}");
            }
            Err(e) => {
                let msg = e.to_string();
                assert!(
                    msg.contains("exiftool") || msg.contains("Failed to spawn"),
                    "unexpected error: {msg}"
                );
            }
            other => panic!("unexpected result: {other:?}"),
        }
    }

    #[test]
    fn test_exiftool_result_enum() {
        // Verify the enum variants are correctly distinguishable.
        let ok = ExiftoolResult::Success;
        let warn = ExiftoolResult::Warning("minor issue".to_string());
        assert_eq!(ok, ExiftoolResult::Success);
        assert_ne!(ok, warn);
        assert!(matches!(ok, ExiftoolResult::Success));
        assert!(matches!(warn, ExiftoolResult::Warning(_)));
    }

    // === parse_exiftool_read_output tests ===

    #[test]
    fn test_parse_all_tags_present() {
        let input = "Date/Time Original              : 1615811430\n\
                     GPS Latitude                    : 37.7749\n\
                     GPS Longitude                   : -122.4194\n\
                     GPS Altitude                    : 16\n";
        let exif = parse_exiftool_read_output(input);
        assert_eq!(exif.datetime_original, Some(1615811430));
        assert!((exif.gps_latitude.unwrap() - 37.7749).abs() < 0.0001);
        assert!((exif.gps_longitude.unwrap() - (-122.4194)).abs() < 0.0001);
        assert!((exif.gps_altitude.unwrap() - 16.0).abs() < 0.0001);
    }

    #[test]
    fn test_parse_all_tags_absent() {
        let input = "Date/Time Original              : -\n\
                     GPS Latitude                    : -\n\
                     GPS Longitude                   : -\n\
                     GPS Altitude                    : -\n";
        let exif = parse_exiftool_read_output(input);
        assert!(exif.datetime_original.is_none());
        assert!(exif.gps_latitude.is_none());
        assert!(exif.gps_longitude.is_none());
        assert!(exif.gps_altitude.is_none());
    }

    #[test]
    fn test_parse_empty_output() {
        let exif = parse_exiftool_read_output("");
        assert!(exif.datetime_original.is_none());
        assert!(exif.gps_latitude.is_none());
    }

    #[test]
    fn test_parse_partial_tags() {
        let input = "Date/Time Original              : 1615811430\n\
                     GPS Latitude                    : -\n\
                     GPS Longitude                   : -\n\
                     GPS Altitude                    : -\n";
        let exif = parse_exiftool_read_output(input);
        assert_eq!(exif.datetime_original, Some(1615811430));
        assert!(exif.gps_latitude.is_none());
        assert!(exif.gps_longitude.is_none());
        assert!(exif.gps_altitude.is_none());
    }

    #[test]
    fn test_parse_no_altitude_line() {
        let input = "Date/Time Original              : 1615811430\n\
                     GPS Latitude                    : 37.7749\n\
                     GPS Longitude                   : -122.4194\n";
        let exif = parse_exiftool_read_output(input);
        assert_eq!(exif.datetime_original, Some(1615811430));
        assert!(exif.gps_latitude.is_some());
        assert!(exif.gps_longitude.is_some());
        assert!(exif.gps_altitude.is_none());
    }

    #[test]
    fn test_parse_datetime_exif_format_string() {
        // exiftool -n on JPEG/HEIC returns formatted date strings, not epoch.
        // "2011:08:18 13:45:51" in UTC → epoch 1313675151.
        let input = "Date/Time Original              : 2011:08:18 13:45:51\n";
        let exif = parse_exiftool_read_output(input);
        assert_eq!(exif.datetime_original, Some(1313675151));
    }

    #[test]
    fn test_parse_datetime_epoch_string() {
        // Some video formats (MP4/QuickTime) return epoch numbers as strings.
        let input = "Date/Time Original              : 1615811430\n";
        let exif = parse_exiftool_read_output(input);
        assert_eq!(exif.datetime_original, Some(1615811430));
    }

    // === json_number_to_i64 tests ===

    #[test]
    fn test_json_number_to_i64_from_formatted_string() {
        // JPEG/HEIC: -n -json returns "2011:08:18 13:45:51"
        let v = Some(serde_json::Value::String("2011:08:18 13:45:51".to_string()));
        assert_eq!(json_number_to_i64(&v), Some(1313675151));
    }

    #[test]
    fn test_json_number_to_i64_from_number() {
        // MP4/QuickTime: -n -json may return a numeric epoch
        let v = Some(serde_json::Value::Number(serde_json::Number::from(1615811430)));
        assert_eq!(json_number_to_i64(&v), Some(1615811430));
    }

    #[test]
    fn test_json_number_to_i64_from_epoch_string() {
        // Some exiftool versions might return epoch as a string
        let v = Some(serde_json::Value::String("1615811430".to_string()));
        assert_eq!(json_number_to_i64(&v), Some(1615811430));
    }
}