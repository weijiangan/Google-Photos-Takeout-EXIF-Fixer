use serde::{Deserialize, Serialize};

use super::goog_geo::GoogGeoData;
use super::goog_time::GoogTimeObject;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogleMetaData {
    pub title: String,
    pub photo_taken_time: Option<GoogTimeObject>,
    #[serde(rename = "geoDataExif")]
    pub geo_data_exif: Option<GoogGeoData>,
    #[serde(rename = "geoData")]
    pub geo_data: Option<GoogGeoData>,
}
