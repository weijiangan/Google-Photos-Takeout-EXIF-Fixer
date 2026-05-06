use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoogGeoData {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude: f64,
}
