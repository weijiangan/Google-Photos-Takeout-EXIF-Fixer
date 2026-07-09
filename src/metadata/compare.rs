use std::path::{Path, PathBuf};

use crate::gps;
use crate::json::google_meta::GoogleMetaData;
use chrono::TimeZone;
use chrono::Utc;

use super::exiftool::ExistingExif;

// ---------------------------------------------------------------------------
// Data types
// ---------------------------------------------------------------------------

/// Status of one field in the comparison between existing EXIF and JSON sidecar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComparisonStatus {
    /// Value exists and would not change.
    NoChange,
    /// Field has no current value; JSON would add one.
    WouldAdd,
    /// Current value differs from what the JSON would write.
    WouldChange,
}

/// Comparison result for a single metadata field.
#[derive(Debug, Clone)]
pub struct FieldComparison {
    /// Display name of the field (e.g. `"DateTimeOriginal"`, `"GPSLatitude"`).
    pub field_name: String,
    /// Current value from the file (formatted for display), or `None` if absent.
    pub existing: Option<String>,
    /// Value the JSON would write (formatted for display), or `None` if the field
    /// would not be written at all.
    pub would_write: Option<String>,
    /// Comparison status.
    pub status: ComparisonStatus,
}

/// Comparison result for a single matched asset.
#[derive(Debug, Clone)]
pub struct AssetComparison {
    pub file_path: PathBuf,
    pub matcher_used: String,
    pub livephoto_partner: Option<Box<AssetComparison>>,
    pub fields: Vec<FieldComparison>,
}

// ---------------------------------------------------------------------------
// Comparison builder
// ---------------------------------------------------------------------------

/// Build a full comparison between existing EXIF and what the JSON sidecar
/// would write.
///
/// Only fields that the JSON would actually set are included (same logic as
/// [`super::exiftool::build_exiftool_args`]).
pub fn build_comparison(
    file_path: &Path,
    existing: &ExistingExif,
    metadata: &GoogleMetaData,
    matcher_used: &str,
) -> AssetComparison {
    let mut fields: Vec<FieldComparison> = Vec::new();

    // ---- Timestamp ----
    // JSON timestamps are UTC epoch seconds.  Compare with existing values
    // in an offset-aware way: if the file has local time + an offset tag,
    // normalise back to UTC before comparing so we don't flag equivalent
    // times as conflicts.  When writing, we always write UTC directly and
    // delete any stale OffsetTime* tags.
    if let Some(ref ts_obj) = metadata.photo_taken_time {
        if let Some(dt) = ts_obj.to_datetime() {
            let would_write = dt.format("%Y:%m:%d %H:%M:%S").to_string();
            let json_epoch: Option<i64> = ts_obj.timestamp.parse().ok();

            // Normalise existing DateTimeOriginal to UTC for comparison:
            // if the file has an OffsetTimeOriginal tag, subtract its
            // offset from the stored epoch to recover the UTC time.
            let existing_utc_epoch = existing.datetime_original.map(|epoch| {
                if let Some(ref existing_offset) = existing.offset_time_original {
                    let esign = if existing_offset.starts_with('-') { -1 } else { 1 };
                    let erest = existing_offset.trim_start_matches(&['+', '-'][..]);
                    let eparts: Vec<&str> = erest.split(':').collect();
                    if eparts.len() == 2 {
                        let eh: i64 = eparts[0].parse().unwrap_or(0);
                        let em: i64 = eparts[1].parse().unwrap_or(0);
                        let e_minutes = esign as i64 * (eh * 60 + em);
                        epoch - e_minutes * 60
                    } else {
                        epoch
                    }
                } else {
                    epoch
                }
            });

            let existing_display = existing.datetime_original.and_then(|e| {
                Utc.timestamp_opt(e, 0)
                    .single()
                    .map(|dt| dt.format("%Y:%m:%d %H:%M:%S").to_string())
            });

            let status = match (&existing_utc_epoch, json_epoch) {
                (Some(e), Some(j)) if *e == j => ComparisonStatus::NoChange,
                (Some(_), Some(_)) => ComparisonStatus::WouldChange,
                (None, Some(_)) => ComparisonStatus::WouldAdd,
                _ => ComparisonStatus::WouldAdd,
            };

            let ts_changing = status != ComparisonStatus::NoChange;

            fields.push(FieldComparison {
                field_name: "DateTimeOriginal".to_string(),
                existing: existing_display,
                would_write: Some(would_write),
                status,
            });

            // When the timestamp is changing, show that any existing
            // OffsetTime* tags will be deleted.
            if ts_changing {
                if existing.offset_time_original.is_some() {
                    fields.push(FieldComparison {
                        field_name: "OffsetTimeOriginal".to_string(),
                        existing: existing.offset_time_original.clone(),
                        would_write: Some("(deleted)".to_string()),
                        status: ComparisonStatus::WouldChange,
                    });
                }
                if existing.offset_time_digitized.is_some() {
                    fields.push(FieldComparison {
                        field_name: "OffsetTimeDigitized".to_string(),
                        existing: existing.offset_time_digitized.clone(),
                        would_write: Some("(deleted)".to_string()),
                        status: ComparisonStatus::WouldChange,
                    });
                }
                if existing.offset_time.is_some() {
                    fields.push(FieldComparison {
                        field_name: "OffsetTime".to_string(),
                        existing: existing.offset_time.clone(),
                        would_write: Some("(deleted)".to_string()),
                        status: ComparisonStatus::WouldChange,
                    });
                }
            }
        }
    }

    // ---- GPS ----
    let geo = metadata.geo_data_exif.as_ref().or(metadata.geo_data.as_ref());
    if let Some(geo) = geo {
        if geo.latitude != 0.0 || geo.longitude != 0.0 {
            fields.push(compare_gps_field(
                "GPSLatitude",
                existing.gps_latitude,
                Some(geo.latitude),
                |v| {
                    let ns = if v >= 0.0 { "N" } else { "S" };
                    format!("{:.6} {}", v.abs(), ns)
                },
                false, // exact float comparison for lat/lon
            ));

            fields.push(compare_gps_field(
                "GPSLongitude",
                existing.gps_longitude,
                Some(geo.longitude),
                |v| {
                    let ew = if v >= 0.0 { "E" } else { "W" };
                    format!("{:.6} {}", v.abs(), ew)
                },
                false, // exact float comparison for lat/lon
            ));

            if geo.altitude != 0.0 {
                fields.push(compare_gps_field(
                    "GPSAltitude",
                    existing.gps_altitude,
                    Some(geo.altitude),
                    |v| format!("{} m", gps::format_gps_altitude(v)),
                    true, // round before comparing — altitude is stored as integer metres
                ));
            }
        }
    }

    AssetComparison {
        file_path: file_path.to_path_buf(),
        matcher_used: matcher_used.to_string(),
        livephoto_partner: None,
        fields,
    }
}

/// Build exiftool arguments from a comparison, only for fields that actually
/// differ (`WouldAdd` or `WouldChange`).  Fields that already match
/// (`NoChange`) are skipped — no redundant writes.
///
/// Always includes `-overwrite_original` and the file path.
pub fn build_exiftool_args_from_comparison(cmp: &AssetComparison) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    args.push("-overwrite_original".to_string());

    for field in &cmp.fields {
        if field.status == ComparisonStatus::NoChange {
            continue;
        }
        match field.field_name.as_str() {
            "DateTimeOriginal" => {
                if let Some(ref w) = field.would_write {
                    args.push(format!("-DateTimeOriginal={w}"));
                    args.push(format!("-DateTimeDigitized={w}"));
                    args.push(format!("-DateTime={w}"));
                    // Delete any stale OffsetTime* tags — we write UTC.
                    args.push("-OffsetTimeOriginal=".to_string());
                    args.push("-OffsetTimeDigitized=".to_string());
                    args.push("-OffsetTime=".to_string());
                    // Also stamp the filesystem modification time.
                    args.push(format!("-FileModifyDate={w}"));
                    // FileCreateDate is macOS/Windows only — skip on
                    // Linux to avoid a warning for every file.
                    #[cfg(any(target_os = "macos", target_os = "windows"))]
                    args.push(format!("-FileCreateDate={w}"));
                }
            }
            "GPSLatitude" => {
                if let Some(ref w) = field.would_write {
                    // Format: "37.774900 N" → value + ref
                    let parts: Vec<&str> = w.split_whitespace().collect();
                    if let Some(val) = parts.first() {
                        args.push(format!("-GPSLatitude={val}"));
                    }
                    if let Some(r) = parts.get(1) {
                        args.push(format!("-GPSLatitudeRef={r}"));
                    }
                }
            }
            "GPSLongitude" => {
                if let Some(ref w) = field.would_write {
                    let parts: Vec<&str> = w.split_whitespace().collect();
                    if let Some(val) = parts.first() {
                        args.push(format!("-GPSLongitude={val}"));
                    }
                    if let Some(r) = parts.get(1) {
                        args.push(format!("-GPSLongitudeRef={r}"));
                    }
                }
            }
            "OffsetTimeOriginal" | "OffsetTimeDigitized" | "OffsetTime" => {
                // These fields are only present when the timestamp is
                // changing — always delete (empty value), regardless of
                // the display string in would_write.
                args.push(format!("-{}=", field.field_name));
            }
            "GPSAltitude" => {
                if let Some(ref w) = field.would_write {
                    // Format: "16/1m m" → strip trailing " m"
                    let val = w.strip_suffix(" m").unwrap_or(w);
                    args.push(format!("-GPSAltitude={val}"));
                }
            }
            _ => {}
        }
    }

    args.push(cmp.file_path.to_string_lossy().into_owned());
    args
}

/// Compare a single numeric GPS field, formatting both existing and
/// would-write values with the same display function.
///
/// When `round_before_compare` is true, both values are rounded to the
/// nearest integer before comparing.  This is appropriate for altitude
/// (stored as integer metres) where exiftool may return slightly
/// different floating-point representations of the same rational value.
fn compare_gps_field(
    field_name: &str,
    existing_val: Option<f64>,
    would_write_val: Option<f64>,
    fmt: fn(f64) -> String,
    round_before_compare: bool,
) -> FieldComparison {
    let existing_display = existing_val.map(|v| fmt(v));
    let would_write_display = would_write_val.map(|v| fmt(v));

    fn equal(e: f64, w: f64, round: bool) -> bool {
        if round {
            // Altitude from phone GPS is typically ±10m. Allow a 2m
            // tolerance so Google's rounding (e.g. 67.46 → 68) doesn't
            // show as a conflict.
            (e.round() - w.round()).abs() <= 2.0
        } else {
            // 1e-4° ≈ 11m at the equator — phone GPS precision.
            // Catches Google's JSON rounding (e.g. 3.156683 vs 3.156700)
            // without flagging them as real conflicts.
            (e - w).abs() < 1e-4
        }
    }

    let status = match (existing_val, would_write_val) {
        (Some(e), Some(w)) if equal(e, w, round_before_compare) => ComparisonStatus::NoChange,
        (Some(_), Some(_)) => ComparisonStatus::WouldChange,
        (None, Some(_)) => ComparisonStatus::WouldAdd,
        _ => ComparisonStatus::NoChange,
    };

    FieldComparison {
        field_name: field_name.to_string(),
        existing: existing_display,
        would_write: would_write_display,
        status,
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::goog_geo::GoogGeoData;
    use crate::json::goog_time::GoogTimeObject;

    fn meta(ts: Option<&str>, geo: Option<GoogGeoData>) -> GoogleMetaData {
        GoogleMetaData {
            title: "test".to_string(),
            photo_taken_time: ts.map(|s| GoogTimeObject {
                timestamp: s.to_string(),
            }),
            geo_data_exif: geo,
            geo_data: None,
        }
    }

    fn existing(
        ts: Option<i64>,
        lat: Option<f64>,
        lon: Option<f64>,
        alt: Option<f64>,
    ) -> ExistingExif {
        ExistingExif {
            datetime_original: ts,
            offset_time_original: None,
            offset_time_digitized: None,
            offset_time: None,
            gps_latitude: lat,
            gps_longitude: lon,
            gps_altitude: alt,
        }
    }

    // ---- build_comparison tests ----

    #[test]
    fn test_comparison_all_no_change() {
        let m = meta(Some("1615811430"), Some(GoogGeoData {
            latitude: 37.7749,
            longitude: -122.4194,
            altitude: 16.0,
        }));
        // Longitude -122.4 → offset -08:00.
        // JSON UTC 1615811430 → local time = 1615811430 - 28800 = 1615782630.
        let utc: i64 = 1615811430;
        let local = utc - 28800; // offset -08:00
        let mut ex = existing(
            Some(local),
            Some(37.7749),
            Some(-122.4194),
            Some(16.0),
        );
        ex.offset_time_original = Some("-08:00".to_string());
        ex.offset_time_digitized = Some("-08:00".to_string());
        ex.offset_time = Some("-08:00".to_string());
        let c = build_comparison(Path::new("photo.jpg"), &ex, &m, "matchNormal");
        // Timestamp matches → no offset fields added.
        assert!(c.fields.iter().all(|f| f.status == ComparisonStatus::NoChange));
        assert!(c.fields.iter().all(|f| !f.field_name.starts_with("Offset")));
    }

    #[test]
    fn test_comparison_all_would_add() {
        let m = meta(Some("1615811430"), Some(GoogGeoData {
            latitude: 37.7749,
            longitude: -122.4194,
            altitude: 16.0,
        }));
        let ex = existing(None, None, None, None);
        let c = build_comparison(Path::new("photo.jpg"), &ex, &m, "matchNormal");
        assert!(c.fields.iter().all(|f| f.status == ComparisonStatus::WouldAdd));
    }

    #[test]
    fn test_comparison_would_change_timestamp() {
        let m = meta(Some("1615811430"), None);
        let ex = existing(Some(1000000000), None, None, None);
        let c = build_comparison(Path::new("photo.jpg"), &ex, &m, "matchNormal");
        let ts_field = c.fields.iter().find(|f| f.field_name == "DateTimeOriginal").unwrap();
        assert_eq!(ts_field.status, ComparisonStatus::WouldChange);
    }

    #[test]
    fn test_comparison_no_timestamp_in_json() {
        let m = meta(None, None);
        let ex = existing(Some(1615811430), None, None, None);
        let c = build_comparison(Path::new("photo.jpg"), &ex, &m, "matchNormal");
        assert!(c.fields.is_empty());
    }

    #[test]
    fn test_comparison_no_gps_in_json() {
        let m = meta(Some("1615811430"), None);
        let ex = existing(
            Some(1615811430),
            Some(37.7749),
            Some(-122.4194),
            Some(16.0),
        );
        let c = build_comparison(Path::new("photo.jpg"), &ex, &m, "matchNormal");
        // Timestamp unchanged (NoChange) → only DateTimeOriginal, no offset fields.
        assert_eq!(c.fields.len(), 1);
        assert_eq!(c.fields[0].field_name, "DateTimeOriginal");
    }

    #[test]
    fn test_comparison_zero_gps_skipped() {
        let m = meta(None, Some(GoogGeoData {
            latitude: 0.0,
            longitude: 0.0,
            altitude: 0.0,
        }));
        let ex = existing(None, None, None, None);
        let c = build_comparison(Path::new("photo.jpg"), &ex, &m, "matchNormal");
        // 0,0 GPS is meaningless — should not appear in comparison.
        assert!(c.fields.is_empty());
    }

    #[test]
    fn test_comparison_altitude_zero_skipped() {
        let m = meta(None, Some(GoogGeoData {
            latitude: 37.7749,
            longitude: -122.4194,
            altitude: 0.0,
        }));
        let ex = existing(None, Some(37.7749), Some(-122.4194), Some(0.0));
        let c = build_comparison(Path::new("photo.jpg"), &ex, &m, "matchNormal");
        // Lat and lon present, altitude omitted (zero in JSON).
        let names: Vec<&str> = c.fields.iter().map(|f| f.field_name.as_str()).collect();
        assert!(names.contains(&"GPSLatitude"));
        assert!(names.contains(&"GPSLongitude"));
        assert!(!names.contains(&"GPSAltitude"));
    }

    // ---- ComparisonStatus enum test ----

    #[test]
    fn test_comparison_status_equality() {
        assert_eq!(ComparisonStatus::NoChange, ComparisonStatus::NoChange);
        assert_ne!(ComparisonStatus::NoChange, ComparisonStatus::WouldAdd);
        assert_ne!(ComparisonStatus::WouldAdd, ComparisonStatus::WouldChange);
    }

    // ---- build_exiftool_args_from_comparison tests ----

    #[test]
    fn test_args_from_comparison_timestamp_change_deletes_offsets() {
        // When the timestamp would change, offset deletion args are emitted.
        let cmp = AssetComparison {
            file_path: PathBuf::from("photo.jpg"),
            matcher_used: "matchNormal".to_string(),
            livephoto_partner: None,
            fields: vec![
                FieldComparison {
                    field_name: "DateTimeOriginal".to_string(),
                    existing: Some("2020:01:01 00:00:00".to_string()),
                    would_write: Some("2021:01:01 00:00:00".to_string()),
                    status: ComparisonStatus::WouldChange,
                },
            ],
        };
        let args = build_exiftool_args_from_comparison(&cmp);
        assert!(args.contains(&"-DateTimeOriginal=2021:01:01 00:00:00".to_string()));
        assert!(args.contains(&"-OffsetTimeOriginal=".to_string()));
        assert!(args.contains(&"-OffsetTimeDigitized=".to_string()));
        assert!(args.contains(&"-OffsetTime=".to_string()));
        assert_eq!(args.last().unwrap(), "photo.jpg");
    }

    #[test]
    fn test_args_from_comparison_timestamp_add_deletes_offsets() {
        // When the timestamp would be added (no existing), offset deletion
        // args are still emitted to ensure a clean slate.
        let cmp = AssetComparison {
            file_path: PathBuf::from("photo.jpg"),
            matcher_used: "matchNormal".to_string(),
            livephoto_partner: None,
            fields: vec![
                FieldComparison {
                    field_name: "DateTimeOriginal".to_string(),
                    existing: None,
                    would_write: Some("2021:01:01 00:00:00".to_string()),
                    status: ComparisonStatus::WouldAdd,
                },
            ],
        };
        let args = build_exiftool_args_from_comparison(&cmp);
        assert!(args.contains(&"-DateTimeOriginal=2021:01:01 00:00:00".to_string()));
        assert!(args.contains(&"-OffsetTimeOriginal=".to_string()));
        assert!(args.contains(&"-OffsetTimeDigitized=".to_string()));
        assert!(args.contains(&"-OffsetTime=".to_string()));
    }

    #[test]
    fn test_args_from_comparison_no_timestamp_no_offsets() {
        // GPS-only change — no timestamp, so no offset deletion args.
        let cmp = AssetComparison {
            file_path: PathBuf::from("photo.jpg"),
            matcher_used: "matchNormal".to_string(),
            livephoto_partner: None,
            fields: vec![
                FieldComparison {
                    field_name: "GPSLatitude".to_string(),
                    existing: None,
                    would_write: Some("37.774900 N".to_string()),
                    status: ComparisonStatus::WouldAdd,
                },
            ],
        };
        let args = build_exiftool_args_from_comparison(&cmp);
        assert!(!args.iter().any(|a| a.starts_with("-OffsetTime")));
        assert!(args.contains(&"-GPSLatitude=37.774900".to_string()));
    }

    #[test]
    fn test_args_from_comparison_offset_field_emits_deletion() {
        // When the comparison includes an OffsetTime* field (which only
        // happens when the timestamp is changing and the file had an
        // existing offset), the arg should be empty-value (=delete).
        let cmp = AssetComparison {
            file_path: PathBuf::from("photo.jpg"),
            matcher_used: "matchNormal".to_string(),
            livephoto_partner: None,
            fields: vec![
                FieldComparison {
                    field_name: "DateTimeOriginal".to_string(),
                    existing: Some("2020:01:01 00:00:00".to_string()),
                    would_write: Some("2021:01:01 00:00:00".to_string()),
                    status: ComparisonStatus::WouldChange,
                },
                FieldComparison {
                    field_name: "OffsetTimeOriginal".to_string(),
                    existing: Some("+08:00".to_string()),
                    would_write: Some("(deleted)".to_string()),
                    status: ComparisonStatus::WouldChange,
                },
                FieldComparison {
                    field_name: "OffsetTimeDigitized".to_string(),
                    existing: Some("+08:00".to_string()),
                    would_write: Some("(deleted)".to_string()),
                    status: ComparisonStatus::WouldChange,
                },
                FieldComparison {
                    field_name: "OffsetTime".to_string(),
                    existing: Some("+08:00".to_string()),
                    would_write: Some("(deleted)".to_string()),
                    status: ComparisonStatus::WouldChange,
                },
            ],
        };
        let args = build_exiftool_args_from_comparison(&cmp);
        // Offset args should be empty value, not "(deleted)".
        assert!(args.contains(&"-OffsetTimeOriginal=".to_string()));
        assert!(args.contains(&"-OffsetTimeDigitized=".to_string()));
        assert!(args.contains(&"-OffsetTime=".to_string()));
        assert!(!args.iter().any(|a| a.contains("(deleted)")));
    }

    // ---- build_comparison + build_exiftool_args_from_comparison round-trip ----

    #[test]
    fn test_end_to_end_comparison_with_existing_offsets() {
        // File has local time + offset, JSON has UTC — comparison should
        // detect equivalence and produce NoChange (no args to write).
        // 1609459200 = 2021-01-01 00:00:00 UTC
        let m = meta(Some("1609459200"), None);
        let utc: i64 = 1609459200;
        let local = utc + 28800; // +08:00 local = 2021-01-01 08:00:00
        let mut ex = existing(Some(local), None, None, None);
        ex.offset_time_original = Some("+08:00".to_string());
        ex.offset_time_digitized = Some("+08:00".to_string());
        ex.offset_time = Some("+08:00".to_string());

        let c = build_comparison(Path::new("photo.jpg"), &ex, &m, "matchNormal");
        // Should be NoChange — equivalent times.
        assert!(c.fields.iter().all(|f| f.status == ComparisonStatus::NoChange));
        assert!(c.fields.iter().all(|f| !f.field_name.starts_with("Offset")));

        // Args should only have -overwrite_original + file path — no writes.
        let args = build_exiftool_args_from_comparison(&c);
        assert_eq!(args.len(), 2);
        assert_eq!(args[0], "-overwrite_original");
    }

    #[test]
    fn test_end_to_end_comparison_timestamp_mismatch_with_offsets() {
        // File has local time + offset, JSON has a DIFFERENT UTC time —
        // should detect WouldChange and emit offset deletion + new timestamp.
        // 1609459200 = 2021-01-01 00:00:00 UTC
        let m = meta(Some("1609459200"), None);
        let local = 1000000000i64; // unrelated epoch
        let mut ex = existing(Some(local), None, None, None);
        ex.offset_time_original = Some("+08:00".to_string());
        ex.offset_time_digitized = Some("+08:00".to_string());
        ex.offset_time = Some("+08:00".to_string());

        let c = build_comparison(Path::new("photo.jpg"), &ex, &m, "matchNormal");
        // Should flag timestamp as WouldChange.
        let ts = c.fields.iter().find(|f| f.field_name == "DateTimeOriginal").unwrap();
        assert_eq!(ts.status, ComparisonStatus::WouldChange);
        assert_eq!(ts.would_write.as_deref(), Some("2021:01:01 00:00:00"));

        // Existing offsets should be shown as deleted.
        let off = c.fields.iter().find(|f| f.field_name == "OffsetTimeOriginal").unwrap();
        assert_eq!(off.status, ComparisonStatus::WouldChange);
        assert_eq!(off.would_write.as_deref(), Some("(deleted)"));

        // Args should delete offsets and write the new UTC timestamp.
        let args = build_exiftool_args_from_comparison(&c);
        assert!(args.contains(&"-DateTimeOriginal=2021:01:01 00:00:00".to_string()));
        assert!(args.contains(&"-OffsetTimeOriginal=".to_string()));
        assert!(args.contains(&"-OffsetTimeDigitized=".to_string()));
        assert!(args.contains(&"-OffsetTime=".to_string()));
    }
}
