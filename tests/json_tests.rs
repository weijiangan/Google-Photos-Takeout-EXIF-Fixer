use gphotos_takeout_tool::json::google_meta::GoogleMetaData;

fn read_sample(name: &str) -> Vec<u8> {
    let path = format!("resources/sample_takeout/{}", name);
    std::fs::read(path).expect("failed to read sample file")
}

#[test]
fn parse_asset_extracts_timestamp_gps_title() {
    let data = read_sample("photo.jpg.json");
    let meta = GoogleMetaData::from_json(&data).expect("valid asset JSON");

    assert_eq!(meta.title, "photo.jpg");
    assert!(meta.is_asset());
    assert!(!meta.is_album());

    let ts = meta.photo_taken_time.expect("photoTakenTime present");
    let dt = ts.to_datetime().expect("should parse as datetime");
    assert_eq!(dt.timestamp(), 1615819800);

    let gps = meta.geo_data_exif.expect("geoDataExif present");
    assert!((gps.latitude - 1.3521).abs() < f64::EPSILON);
    assert!((gps.longitude - 103.8198).abs() < f64::EPSILON);
}

#[test]
fn parse_album_detected_as_album() {
    let data = read_sample("metadata.json");
    let meta = GoogleMetaData::from_json(&data).expect("valid album JSON");

    assert!(meta.is_album());
    assert!(!meta.is_asset());
    assert_eq!(meta.title, "My Album");
}

#[test]
fn parse_junk_returns_error() {
    let junk = b"this is not json at all {{{";
    let err = GoogleMetaData::from_json(junk).unwrap_err();
    let msg = format!("{}", err);
    assert!(msg.contains("Parse"), "expected Parse error, got: {}", msg);
}

#[test]
fn parse_missing_optional_fields_returns_defaults() {
    let data = read_sample("minimal.json");
    let meta = GoogleMetaData::from_json(&data).expect("valid minimal JSON");

    assert_eq!(meta.title, "minimal.jpg");
    assert!(meta.photo_taken_time.is_none());
    assert!(meta.geo_data_exif.is_none());
    assert!(meta.geo_data.is_none());
    assert!(!meta.is_asset());
    assert!(meta.is_album());
}

#[test]
fn parse_with_geo_data_exif_present() {
    let data = read_sample("with_geo_exif.json");
    let meta = GoogleMetaData::from_json(&data).expect("valid JSON");

    let gps = meta.geo_data_exif.expect("geoDataExif should be Some");
    assert!((gps.latitude - 1.3521).abs() < f64::EPSILON);
    assert!((gps.longitude - 103.8198).abs() < f64::EPSILON);
    assert!((gps.altitude - 15.5).abs() < f64::EPSILON);
    assert!(meta.geo_data.is_none());
}

#[test]
fn parse_without_geo_data_exif_is_none() {
    let data = read_sample("without_geo_exif.json");
    let meta = GoogleMetaData::from_json(&data).expect("valid JSON");

    assert!(meta.geo_data_exif.is_none());
    assert!(meta.geo_data.is_none());
    assert!(meta.photo_taken_time.is_some());
}
