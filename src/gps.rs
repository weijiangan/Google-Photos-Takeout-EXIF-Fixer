/// GPS utilities for EXIF metadata.
///
/// Note: exiftool accepts decimal latitude / longitude directly
/// (`-GPSLatitude=37.7749 -GPSLatitudeRef=N`), so manual DMS conversion is
/// unnecessary.  Only altitude needs a rational-format helper (exiftool
/// expects `"16/1m"`, not a bare float).

/// Format an altitude in metres as an EXIF-compatible rational string.
///
/// `"16/1m"` or `"-5/1m"` for below sea level.
pub fn format_gps_altitude(altitude_m: f64) -> String {
    let num = altitude_m.round() as i64;
    format!("{}/1m", num)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_gps_altitude_positive() {
        assert_eq!(format_gps_altitude(16.0), "16/1m");
    }

    #[test]
    fn test_format_gps_altitude_negative() {
        assert_eq!(format_gps_altitude(-5.0), "-5/1m");
    }

    #[test]
    fn test_format_gps_altitude_zero() {
        assert_eq!(format_gps_altitude(0.0), "0/1m");
    }
}
