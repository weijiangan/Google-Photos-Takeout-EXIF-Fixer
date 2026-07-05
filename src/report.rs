use std::fs;
use std::io::Write;
use std::path::Path;

use crate::errors::{AppError, Result};
use crate::takeout::catalog::MatchedAsset;

/// Helper: map a `csv::Error` into our `AppError` to work with `?`.
fn csv_err(e: csv::Error) -> AppError {
    AppError::Execution(format!("CSV error: {e}"))
}

/// Export matched assets to a CSV file.
///
/// Columns: `file`, `metadata_file`, `matcher_used`, `timestamp`,
/// `gps_latitude`, `gps_longitude`.
///
/// Live-photo partners (MOV paired with HEIC/HEIF) appear as separate rows
/// with the same metadata values.
pub fn export_csv(matches: &[MatchedAsset], path: &Path) -> Result<()> {
    let mut wtr = csv_writer(path)?;

    // Header
    wtr.write_record(&[
        "file",
        "metadata_file",
        "matcher_used",
        "timestamp",
        "gps_latitude",
        "gps_longitude",
    ])
    .map_err(csv_err)?;

    for m in matches {
        write_csv_row(&mut wtr, m)?;

        // Live-photo partner as a separate row.
        if let Some(ref partner) = m.livephoto_partner {
            write_csv_row(
                &mut wtr,
                &MatchedAsset {
                    file: partner.clone(),
                    metadata: m.metadata.clone(),
                    matcher_used: "livephoto".to_string(),
                    livephoto_partner: None,
                },
            )?;
        }
    }

    wtr.flush().map_err(AppError::Io)?;
    Ok(())
}

fn csv_writer(path: &Path) -> Result<csv::Writer<Box<dyn Write>>> {
    let file = fs::File::create(path).map_err(AppError::Io)?;
    Ok(csv::Writer::from_writer(Box::new(file) as Box<dyn Write>))
}

fn write_csv_row(wtr: &mut csv::Writer<Box<dyn Write>>, m: &MatchedAsset) -> Result<()> {
    let timestamp = m
        .metadata
        .photo_taken_time
        .as_ref()
        .and_then(|t| t.to_datetime())
        .map(|dt| dt.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default();

    let (lat, lon) = m
        .metadata
        .geo_data_exif
        .as_ref()
        .or(m.metadata.geo_data.as_ref())
        .map(|geo| (geo.latitude.to_string(), geo.longitude.to_string()))
        .unwrap_or_default();

    let file_path = m.file.path.to_string_lossy().into_owned();
    let metadata_file = format!("{file_path}.json");

    wtr.write_record(&[
        file_path.as_str(),
        &metadata_file,
        &m.matcher_used,
        &timestamp,
        &lat,
        &lon,
    ])
    .map_err(csv_err)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::google_meta::GoogleMetaData;
    use crate::media::types::MediaFile;
    use std::path::PathBuf;

    fn asset(path: &str, matcher: &str) -> MatchedAsset {
        MatchedAsset {
            file: MediaFile {
                path: PathBuf::from(path),
                base_name: "test".to_string(),
                extension: "jpg".to_string(),
                file_size: 100,
            },
            metadata: GoogleMetaData::default(),
            matcher_used: matcher.to_string(),
            livephoto_partner: None,
        }
    }

    #[test]
    fn test_export_csv_columns() {
        let matches = vec![
            asset("photo.jpg", "matchFastTrack"),
        ];
        let tmp = std::env::temp_dir().join("test_export_cols.csv");
        export_csv(&matches, &tmp).expect("export_csv");

        let content = std::fs::read_to_string(&tmp).unwrap();
        assert!(content.starts_with("file,metadata_file,matcher_used,timestamp,gps_latitude,gps_longitude"));
        assert!(content.contains("photo.jpg"));
        assert!(content.contains("matchFastTrack"));

        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn test_export_csv_livephoto_partner() {
        let mut heic = asset("photo.HEIC", "matchFastTrack");
        heic.livephoto_partner = Some(MediaFile {
            path: PathBuf::from("photo.MOV"),
            base_name: "photo".to_string(),
            extension: "MOV".to_string(),
            file_size: 200,
        });

        let tmp = std::env::temp_dir().join("test_export_livephoto.csv");
        export_csv(&[heic], &tmp).expect("export_csv");

        let content = std::fs::read_to_string(&tmp).unwrap();
        // Both HEIC and MOV should appear.
        assert!(content.contains("photo.HEIC"));
        assert!(content.contains("photo.MOV"));
        assert!(content.contains("livephoto"));

        let _ = std::fs::remove_file(&tmp);
    }
}
