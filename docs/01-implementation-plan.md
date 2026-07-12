# gphotos-takeout-tool — Implementation Plan

> Build a Rust tool that matches Google Takeout JSON sidecar files to their media files and writes the original metadata (capture date, GPS, etc.) back into them using **exiftool**. No file conversions — just metadata restoration.

---

## Project Structure

```
gphotos-takeout-tool/
├── Cargo.toml
├── README.md
├── docs/00-spec.md
├── docs/01-implementation-plan.md  ← this file
├── src/
│   ├── main.rs               ← CLI entry point, clap args
│   ├── lib.rs                ← re-exports
│   ├── takeout/
│   │   ├── mod.rs            ← Takeout struct, walk directories
│   │   ├── catalog.rs        ← Build file catalog (pass 1)
│   │   ├── matcher.rs        ← Filename matching (the puzzle solver)
│   │   ├── duplicate.rs      ← Duplicate detection
│   │   └── livephoto.rs      ← HEIC+MOV Live Photo pairing logic
│   ├── json/
│   │   ├── mod.rs
│   │   ├── goog_time.rs      ← GoogTimeObject struct
│   │   ├── goog_geo.rs       ← GoogGeoData struct
│   │   ├── google_meta.rs    ← GoogleMetaData (title, timestamp, GPS)
│   │   └── parse.rs          ← JSON deserialization (album vs asset)
│   ├── media/
│   │   ├── mod.rs
│   │   ├── types.rs          ← MediaFile, MediaType enum
│   │   └── info.rs           ← Filename info collector (radical, extension)
│   ├── metadata/
│   │   ├── mod.rs
│   │   └── exiftool_writer.rs← Unified exiftool writer (all formats)
│   ├── gps.rs                ← Decimal ↔ Rational conversion
│   └── errors.rs             ← Custom error types
├── tests/
│   ├── mod.rs
│   ├── matcher_tests.rs      ← Unit tests for all 4 matchers
│   ├── gps_tests.rs          ← GPS conversion tests
│   └── integration.rs        ← Full takeout processing tests
└── resources/
    └── sample_takeout/       ← Small sample for testing
```

---

## Dependencies (Rust Crates)

### Core

| Crate                  | Purpose                              |
| ---------------------- | ------------------------------------ |
| `clap` (with `derive`) | CLI argument parsing                 |
| `serde` + `serde_json` | JSON deserialization                 |
| `thiserror`            | Error types                          |
| `tracing` / `log`      | Logging                              |
| `walkdir`              | Directory traversal                  |
| `chrono`               | Date/time handling                   |
| `globset`              | File pattern matching (banned files) |

### exiftool Integration

| Crate          | Purpose              |
| -------------- | -------------------- |
| `which`        | Find exiftool binary |
| `std::process` | Spawn exiftool       |

---

## Implementation Phases

### Phase 0: Project Setup & Foundation

**Goal**: Build a minimal Rust project that compiles and runs with `--dry-run`.

**Tasks**:

1. Initialize Cargo project with `clap`, `serde`, `serde_json`, `thiserror`, `tracing`, `walkdir`, `chrono`, `globset`, `which`
2. Create project structure from Section 8 of spec.md
3. Implement CLI with `--input`, `--dry-run`, `--log` flags
4. Implement basic directory walking that lists files
5. Add logging infrastructure

**Verification**:

- `cargo build` succeeds
- `cargo run -- --input /path/to/takeout --dry-run` prints directory listing
- `cargo test` passes (empty test suite)

---

### Phase 1: JSON Parsing

**Goal**: Parse Google Takeout JSON sidecar files into Rust structs.

**Tasks**:

1. Populate existing `src/json/` module files (created in Phase 0) with structs matching Go reference (`json.go`):
   - `GoogTimeObject` in `src/json/goog_time.rs` — `timestamp` field (string, epoch seconds), `to_datetime()` method
   - `GoogGeoData` in `src/json/goog_geo.rs` — `latitude`, `longitude`, `altitude` (all `f64`, not `Option`)
   - `GoogleMetaData` in `src/json/google_meta.rs` — only fields needed for EXIF (title, photo_taken_time, geo_data_exif, geo_data)
2. Create `src/json/parse.rs` with:
   - `UnmarshalJSON` impl that handles both asset and album JSON (from Go reference `json.go` lines 37–53)
   - `isAsset()` — checks `photo_taken_time.is_some() && !timestamp.is_empty()` (from Go lines 112–116)
   - `isAlbum()` — checks `!is_asset() && !title.is_empty()` (from Go lines 107–111)
3. Write unit tests for JSON parsing with sample files

**Key structures** (Rust equivalents matching Go reference):

```rust
// GoogTimeObject — from Go json.go lines 178-181
pub struct GoogTimeObject {
    pub timestamp: String,  // epoch seconds as string
}

// GoogGeoData — from Go json.go lines 174-178
pub struct GoogGeoData {
    pub latitude: f64,     // not Option — struct as a whole is Option
    pub longitude: f64,
    pub altitude: f64,
}

// GoogleMetaData — from Go json.go lines 15-35, only fields needed for EXIF
pub struct GoogleMetaData {
    pub title: String,
    pub photo_taken_time: Option<GoogTimeObject>,
    #[serde(rename = "geoDataExif")]
    pub geo_data_exif: Option<GoogGeoData>,
    #[serde(rename = "geoData")]
    pub geo_data: Option<GoogGeoData>,
}
```

**Fields intentionally omitted from EXIF writing** (present in JSON but no EXIF equivalent):

| JSON Field | Parsed? | Written to EXIF? | Reason |
**Fields silently ignored by serde** (present in JSON but not in our struct):

| JSON Field                              | Reason                                     |
| --------------------------------------- | ------------------------------------------ |
| `trashed`, `archived`, `favorited`      | Google Photos flags — no standard EXIF tag |
| `googlePhotosOrigin.fromPartnerSharing` | Immich concept — no EXIF tag               |
| `people`                                | No standard EXIF tag for person tags       |
| `enrichments` (album)                   | Album-level data — not needed for EXIF     |
| `description`, `category`               | No standard EXIF tag needed                |

**Detection logic** (from Go `json.go`):

**Detection logic** (from Go `json.go`):

```go
func (gmd *GoogleMetaData) isAsset() bool {
    if gmd == nil || gmd.PhotoTakenTime == nil { return false }
    return gmd.PhotoTakenTime.Timestamp != ""
}

func (gmd *GoogleMetaData) isAlbum() bool {
    if gmd == nil || gmd.isAsset() { return false }
    return gmd.Title != ""
}
```

**Verification**:

- Parse a sample `photo.jpg.json` → extracts timestamp, GPS, title
- Parse a sample `metadata.json` (album) → detects as album, extracts enrichments
- Parse a junk file → returns appropriate error

---

### Phase 2: Filename Matching (The Puzzle Solver)

**Goal**: Match JSON sidecars to media files using the 4 matching rules.

**Tasks**:

1. Create `media/types.rs` with:
   - `MediaType` enum: `Image`, `Video`, `Unknown`
   - `MediaFile` struct with `base_name`, `extension`, `path`
   - `SupportedMedia` type with `IsMedia(ext)` and `TypeFromExt(ext)` methods
2. Create `media/info.rs` with:
   - `getFileIndex(name)` — extract `(N)` suffix (from Go reference `matchers.go` lines 96-108)
   - `strip_json_extension(name)` — strip `.json` and all JSON extension variants
   - `strip_supplemental_prefix(name)` — strip `supplemental-metadata`, `suppl`, `supplemental-metad`, `supplemental-me`
3. Create `matcher.rs` with all 4 matchers:

**Matcher 1: `match_fast_track`** (from Go reference `matchers.go` lines 18-21)

- Strip `.json` from JSON name
- Compare directly with media filename (case-sensitive)

**Matcher 2: `match_normal`** (from Go reference `matchers.go` lines 23-62)

- Extract and strip `(N)` index from both names
- Check indexes match
- Strip `supplemental-metadata` prefix from JSON name if present
- Strip `.json` extension
- Check exact match
- Handle UTF-16 truncation: if filename > 46 UTF-16 code units, truncate and compare
- Handle single UTF-16 char difference

**Matcher 3: `match_edited_name`** (from Go reference `matchers.go` lines 64-84)

- Reject if media filename has `(N)` index
- Strip JSON extension (including `supplemental-metadata`, `suppl`, etc.)
- Strip media extension from both names
- Check if media filename starts with JSON base name

**Matcher 4: `match_forgotten_duplicates`** (from Go reference `matchers.go` lines 86-94)

- Strip extensions from both names
- Check if media filename starts with JSON name
- Difference must be < 10 UTF-16 code units

**Critical: JSON Extension Stripping Logic**
Before applying any matcher, the JSON filename must be normalized:

1. Strip `.json` suffix
2. Try stripping known supplemental prefixes: `supplemental-metadata`, `suppl`, `supplemental-metad`, `supplemental-me`, `supple`
3. Handle index suffixes on the intermediate result: `photo.jpg.supplemental-metadata(1).json` → `photo.jpg`

**Matching Algorithm** (from Go reference `googlephotos.go` lines 245-270):

```rust
// Process directories in sorted order
for each directory:
    for each matcher in [fast_track, normal, forgotten_duplicates, edited_name]:
        for each JSON file:
            for each unmatched media file:
                if matcher(json_name, media_name):
                    pair them → mark media as matched, delete from unmatched
```

**Verification**:

- Port all 30+ test cases from Go reference `matcher_test.go` as Rust unit tests
- All tests must pass
- Test files available as `resources/sample_takeout/` fixtures

---

### Phase 3: Catalog Building & Duplicate Detection

**Goal**: Walk takeout directories, build file catalog, detect duplicates, solve the matching puzzle.

**Tasks**:

1. Create `takeout/catalog.rs`:
   - `pass_one()` — walk directories, collect JSON files and media files
   - Skip `metadata.json` in album directories (handled separately)
   - Skip `Failed Videos/` directory entirely
   - Skip banned files and unsupported extensions
   - Track local duplicates (same basename in same directory)
2. Create `takeout/duplicate.rs`:
   - Cross-directory duplicate detection by basename + filesize
   - First occurrence wins
3. Create `takeout/livephoto.rs`:
   - Detect HEIC+MOV pairs sharing the same base filename
   - When HEIC is matched, also match the paired MOV
   - MOV inherits HEIC's matched metadata
4. Create `takeout/mod.rs`:
   - Orchestrate pass one, solve puzzle, pass two
   - Track all matches, duplicates, unmatched files

**Key structures**:

```rust
struct DirectoryCatalog {
    jsons: HashMap<String, GoogleMetaData>,      // base_name → metadata
    unmatched_files: HashMap<String, MediaFile>,  // base_name → file
    matched_files: HashMap<String, MatchedAsset>, // base_name → matched
}

struct MatchedAsset {
    file: MediaFile,
    metadata: GoogleMetaData,
    matcher_used: String,
    livephoto_partner: Option<MediaFile>,  // MOV file if HEIC+MOV pair
}
```

**Verification**:

- `--dry-run` mode prints all matches, duplicates, and unmatched files
- Summary statistics: processed, matched, unmatched, duplicates
- Error report for files with JSON but no match

---

### Phase 4: GPS Conversion & exiftool Writer

**Goal**: Convert GPS coordinates and build exiftool commands.

**Tasks**:

1. Create `gps.rs`:
   - `decimal_to_rational(degrees: f64) → (degrees, minutes, seconds)`
   - Hemisphere determination (N/S for latitude, E/W for longitude)
   - Format as EXIF-compatible strings: `"37:46:29.70N"`
2. Create `metadata/exiftool_writer.rs`:
   - `check_exiftool_installed() → Result<PathBuf>` using `which` crate
   - `build_exiftool_args(metadata, file_path) → Vec<String>`
   - `write_metadata(file_path, args) → Result<()>` using `std::process::Command`
   - Parse exiftool exit code and stderr for error reporting

**exiftool Command Building**:

```rust
// For a matched asset with GPS and timestamp:
exiftool -overwrite_original \
  -DateTimeOriginal="2021:03:15 14:30:00" \
  -DateTimeDigitized="2021:03:15 14:30:00" \
  -DateTime="2021:03:15 14:30:00" \
  -GPSLatitude="37:46:29.70N" \
  -GPSLongitude="122:25:09.20W" \
  -GPSAltitude="16/1m" \
  "/path/to/photo.jpg"
```

**GPS Conversion** (from spec.md Section 6.4):

```rust
fn decimal_to_gps(decimal_degrees: f64) -> (i32, i32, u32, char) {
    let degrees = decimal_degrees.floor() as i32;
    let minutes = ((decimal_degrees - degrees as f64) * 60.0).floor() as i32;
    let seconds = ((decimal_degrees - degrees as f64) * 60.0 - minutes as f64) * 60.0;
    let hemisphere = if decimal_degrees >= 0.0 { 'N' } else { 'S' };
    (degrees, minutes, seconds.round() as u32, hemisphere)
}
```

**Verification**:

- GPS conversion produces correct EXIF format strings
- exiftool command builds correctly for all supported formats
- exiftool error handling works (bad file, permission denied, etc.)

---

### Phase 5: Metadata Writing & Live Photo Handling

**Goal**: Write metadata to all supported file formats via exiftool.

**Tasks**:

1. Complete `metadata/exiftool_writer.rs`:
   - Write `DateTimeOriginal`, `DateTimeDigitized`, `DateTime` from timestamp
   - Write `GPSLatitude`, `GPSLongitude`, `GPSAltitude` from GPS data
   - Handle Live Photo pairs: write same metadata to both HEIC and MOV
   - Support batch processing for performance (multiple files per exiftool invocation)
2. Handle exiftool exit codes:
   - Exit 0: success
   - Exit 1: warnings (non-fatal)
   - Exit 2+: errors (fatal)
3. Implement per-file and batch modes (address Open Question #6)

**Live Photo Handling** (from spec.md Section 5):

```rust
fn handle_live_photo(heic_file: &MediaFile, mov_file: &MediaFile, metadata: &GoogleMetaData) {
    write_metadata(heic_file, metadata);
    write_metadata(mov_file, metadata);  // same timestamp + GPS
}
```

**Verification**:

- Test with real takeout files (JPG, PNG, WebP, HEIC, MP4, MOV)
- Verify metadata is written correctly using `exiftool -v`
- Verify Live Photo pairs both get metadata
- Verify exiftool preserves non-target EXIF tags (`-overwrite_original`)

---

### Phase 6: Polish & Reporting

**Goal**: Progress reporting, log levels, match report export.

**Tasks**:

1. Progress reporting:
   - Files processed count
   - Matched count
   - Unmatched count
   - Duplicates skipped count
   - Errors count
2. Configurable log levels (`--log debug|info|warn|error`)
3. CSV/JSON export of matches (address Open Question #4)
4. Backup original metadata before writing (address Open Question #2)
5. Error reporting with context (address spec.md Section 12)

**Output Format** (from spec.md Section 12):

```
Processed: 12,345 files
  Matched with metadata: 10,234
  Without metadata: 1,567
  Duplicates skipped: 543
  Errors: 1
```

**Verification**:

- `--dry-run` produces summary without making changes
- CSV export matches expected format
- Error messages are actionable
- Running twice doesn't corrupt files (idempotency)

---

## Open Questions to Resolve

1. **Metadata preservation**: exiftool's `-overwrite_original` preserves non-target tags by default. ✅ Resolved.
2. **Parallelism**: Use rayon for parallel directory processing? Defer to Phase 6 if performance is an issue.
3. **Output format**: CSV + JSON export, not just one.
4. **exiftool prerequisite**: Document as system dependency. Fail gracefully with clear error message if not found.
5. **Batch vs per-file**: Start with per-file for simplicity. Add batch mode in Phase 6 if performance is a concern.

---

## Go Reference Implementation Mapping

| Go File                  | Purpose                                | Rust Equivalent                                                      |
| ------------------------ | -------------------------------------- | -------------------------------------------------------------------- |
| `json.go`                | GoogleMetaData struct, JSON parsing    | `src/json/goog_time.rs`, `src/json/goog_geo.rs`, `src/json/parse.rs` |
| `matchers.go`            | 4 matching rules                       | `src/matcher.rs`                                                     |
| `matcher_test.go`        | 30+ test cases                         | `tests/matcher_tests.rs`                                             |
| `googlephotos.go`        | Catalog building, solvePuzzle, passTwo | `src/takeout/catalog.rs`, `src/takeout/mod.rs`                       |
| `cmdFromGooglePhotos.go` | CLI flags, command setup               | `src/main.rs`                                                        |

---

## Risk Mitigation

| Risk                             | Mitigation                                      |
| -------------------------------- | ----------------------------------------------- |
| exiftool not installed           | Check at startup, fail with clear error message |
| exiftool version incompatibility | Test with exiftool 12.0+ (widely available)     |
| Large takeout performance        | Start per-file, add batch mode if needed        |
| UTF-16 truncation edge cases     | Port all Go test cases, add more if needed      |
| HEIC metadata not writable       | exiftool handles HEIC well — minimal risk       |
| Live Photo MOV metadata          | exiftool writes QuickTime metadata reliably     |

---

## Testing Strategy

1. **Unit tests**: Port all 30+ Go test cases for matchers
2. **GPS conversion tests**: Test decimal → rational conversion with known values
3. **JSON parsing tests**: Test with real Google Takeout JSON files
4. **Integration tests**: Create sample takeout directory with known files and verify end-to-end matching
5. **Real takeout test**: Run against actual Google Takeout export
