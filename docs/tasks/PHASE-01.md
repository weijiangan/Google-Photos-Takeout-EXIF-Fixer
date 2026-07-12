# Phase 1: JSON Parsing

## Goal

Parse Google Takeout JSON sidecar files into Rust structs.

---

## Tasks

### Task 1.1: Create JSON Types ✅ COMPLETED

- [x] Populate existing `src/json/` module files with structs matching Go reference (`json.go`):

  **`src/json/goog_time.rs`** — `GoogTimeObject`:
  - `timestamp` field (`String`, epoch seconds as string)
  - Derive `Debug, Clone, Serialize, Deserialize`
  - `#[serde(rename_all = "camelCase")]` for JSON field mapping

  **`src/json/goog_geo.rs`** — `GoogGeoData`:
  - `latitude`, `longitude`, `altitude` (all `f64`, **not** `Option` — the struct as a whole is `Option`)
  - Derive `Debug, Clone, Serialize, Deserialize`
  - `#[serde(rename_all = "camelCase")]`

  **`src/json/google_meta.rs`** — `GoogleMetaData` (only fields needed for EXIF):

  ```rust
  #[derive(Debug, Clone, Serialize, Deserialize)]
  #[serde(rename_all = "camelCase")]
  pub struct GoogleMetaData {
      pub title: String,
      pub photo_taken_time: Option<GoogTimeObject>,
      #[serde(rename = "geoDataExif")]
      pub geo_data_exif: Option<GoogGeoData>,
      #[serde(rename = "geoData")]
      pub geo_data: Option<GoogGeoData>,
  }
  ```

  - `title` is needed for the `is_album()` check
  - `photo_taken_time` is the primary capture time → DateTime EXIF tags
  - `geo_data_exif` is the preferred GPS source → GPS EXIF tags
  - `geo_data` is the fallback GPS source if `geo_data_exif` is absent
  - All other JSON fields (description, category, trashed, people, etc.) are silently ignored by serde

- [x] **Pass/Fail**: Structs compile. `serde::Deserialize` derive works. `#[serde(rename)]` correctly maps camelCase JSON to snake_case Rust fields.

### Task 1.2: Implement JSON Parse (Asset vs Album) ✅ COMPLETED

- [x] Implement `GoogleMetaData::from_json(data: &[u8]) -> Result<Self>` in `src/json/parse.rs` (from Go `json.go` lines 37–53):
  - Check if JSON contains `"albumData"` key → unwrap inner object and deserialize
  - Otherwise deserialize as asset JSON directly
- [x] Implement `is_asset(&self) -> bool` (from Go `json.go` lines 112–116):
  - Returns `true` if `photo_taken_time.is_some()` **AND** `photo_taken_time.timestamp` is non-empty
  - Returns `false` if `photo_taken_time` is `None` or timestamp is `""`
- [x] Implement `is_album(&self) -> bool` (from Go `json.go` lines 107–111):
  - Returns `true` if `!self.is_asset()` **AND** `!title.is_empty()`
  - NOT based on `enrichments` presence
- [x] **Pass/Fail**:
  - Parse asset JSON → `is_asset() == true`, `is_album() == false`
  - Parse album JSON (`"albumData": {...}`) → `is_album() == true`, `is_asset() == false`

### Task 1.3: Implement Time Parsing ✅ COMPLETED

- [x] In `src/json/goog_time.rs`, implement `GoogTimeObject::to_datetime(&self) -> Option<DateTime<Utc>>` (from Go `json.go` lines 192–200):
  - Parse `timestamp` string (epoch seconds as string) → `DateTime<Utc>`
  - Handle invalid timestamp gracefully (return `None`)
  - Handle `"0"` or empty timestamp → return `None` (not epoch start — from Go `json.go` line 90)
- [x] **Pass/Fail**:
  - `"1615819800"` → `DateTime<Utc>` for `2021-03-15 14:30:00 UTC`
  - `"0"` → `None`
  - `""` → `None`
  - `"invalid"` → `None`

### Task 1.4: Write Unit Tests for JSON Parsing ✅ COMPLETED

- [x] Create `tests/json_tests.rs` with test cases:
  - Parse a real `photo.jpg.json` → extract timestamp, GPS, title
  - Parse an album `metadata.json` → detect as album, `is_album() == true`
  - Parse a junk/invalid JSON file → returns descriptive error
  - Parse JSON with missing optional fields → all `None`/defaults
  - Parse JSON with `"geoDataExif"` present → `geo_data_exif` is `Some`
  - Parse JSON without `"geoDataExif"` → `geo_data_exif` is `None`
- [x] Add sample JSON files to `resources/sample_takeout/` for testing
- [x] **Pass/Fail**: All 6 test cases pass

---

## Phase 1 Checklist ✅ COMPLETE

- [x] `GoogleMetaData` struct compiles with all fields
- [x] `Serde` rename annotations correctly map camelCase JSON to snake_case Rust
- [x] `is_asset()` checks non-empty timestamp (not just presence)
- [x] `is_album()` checks `!is_asset() && !title.is_empty()`
- [x] `"0"` timestamp returns `None`
