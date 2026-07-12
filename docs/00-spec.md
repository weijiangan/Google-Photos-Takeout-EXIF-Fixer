# Google Takeout Metadata Restoration — Requirements

> Build a Rust tool that matches Google Takeout JSON sidecar files to their media files and writes the original metadata (capture date, GPS, etc.) back into those files. No file conversions — just metadata restoration.

---

## 1. Problem Statement

Google Takeout exports photos with JSON sidecar files containing rich metadata (capture date, GPS, original filename, people tags). These sidecars are often **orphaned** from their media files due to:

- Filename truncation to 46 UTF-16 code units
- Emoji encoding differences (1 UTF-16 unit = 4 bytes in UTF-8)
- Duplicate numbering (`(1)`, `(2)`, etc.)
- Edited/captioned photo suffixes (`.PORTRAIT`, `-modifié`, etc.)
- UUID-based names with `.suppl.json` extensions
- Truncated JSON extensions (`.supplemental-metad.json`, `.supplemental-me.json`)

The tool must match sidecars to media files and write metadata back into them, including **HEIC files** which are problematic for `exiftool`.

---

## 2. Takeout Structure

```
takeout/
├── user-generated-memory-titles.json    ← ignore (not asset metadata)
├── print-subscriptions.json             ← ignore
├── shared_album_comments.json           ← ignore
├── Failed Videos/                       ← skip entirely (corrupted videos)
├── Photos from 2013/                    ← main photo directories
│   ├── 20131215_204108.jpg
│   ├── 20131215_204108.jpg.supplemental-metadata.json
│   └── ...
├── Photos from 2019/
│   ├── IMG_20191123_171817.jpg
│   ├── IMG-20190307-WA0034.jpg          ← WhatsApp files
│   └── ...
├── Photos from 2021/
│   ├── IMG_5569.HEIC                    ← HEIC files
│   ├── IMG_5569.MOV                     ← Live Photo video pair
│   ├── IMG_4614.HEIC.supplemental-metadata.json
│   ├── 05480b0f-c429-44f3-a843-687eede9b44f.jpg  ← UUID-named
│   ├── 3d791752-c42b-4c17-b5c4-1b7d78bab12f.jpg.suppl.json  ← short extension
│   └── ...
├── Untitled(1)/                         ← album directories
│   └── metadata.json                    ← album-level metadata only
├── Untitled(7)/                         ← mixed album dirs
│   ├── metadata.json
│   ├── IMG_20160607_153659.jpg          ← photos also exist here
│   └── ...
└── ...
```

### Supported File Types

| Category | Extensions                                         |
| -------- | -------------------------------------------------- |
| Images   | `.jpg`, `.jpeg`, `.heic`, `.heif`, `.png`, `.webp` |
| Videos   | `.mp4`, `.mov`, `.mpg`, `.m4v`                     |

### iOS Live Photos

Live Photos consist of a **HEIC image** + **MOV video** pair sharing the same base filename:

```
IMG_20201111_191428.HEIC
IMG_20201111_191428.HEIC.json
IMG_20201111_191428.MOV
```

The JSON sidecar is associated with the HEIC file. When a matching `.MOV` exists with the same base name, metadata should be written to **both** files (the MOV inherits the HEIC's matched metadata).

**Note**: MOV files can also be standalone iPhone videos (not Live Photo partners). They should be matched independently using the same matching rules as any other media file. Only when a MOV shares the same base name as a matched HEIC is it treated as a Live Photo pair.

### JSON Sidecar Types

| Pattern            | Example                                | Description                           |
| ------------------ | -------------------------------------- | ------------------------------------- |
| Full sidecar       | `photo.jpg.json`                       | Standard asset metadata               |
| Supplemental       | `photo.jpg.supplemental-metadata.json` | Same schema, just different extension |
| Shortened          | `photo.jpg.suppl.json`                 | Truncated extension                   |
| Severely truncated | `photo.jpg.supplemental-metad.json`    | Partially truncated                   |
| Severely truncated | `photo.jpg.supplemental-me.json`       | Partially truncated                   |
| Album metadata     | `metadata.json` (in album dirs)        | Album-level, has `albumData` wrapper  |
| Top-level junk     | `user-generated-memory-titles.json`    | Not asset metadata, ignore            |

---

## 3. JSON Schema

Each asset metadata JSON contains (from Google Takeout):

```json
{
  "title": "Original Photo Name.jpg",
  "description": "",
  "category": "",
  "photoTakenTime": {
    "timestamp": "1609459200",
    "formatted": "Jan 1, 2021, 00:00:00 UTC-8"
  },
  "geoDataExif": {
    "latitude": 37.7749,
    "longitude": -122.4194,
    "altitude": 16.0
  },
  "geoData": {
    "latitude": 37.7749,
    "longitude": -122.4194,
    "altitude": 16.0
  },
  "trashed": false,
  "archived": true,
  "favorited": false,
  "people": [{ "name": "John Doe" }, { "name": "Jane Smith" }],
  "googlePhotosOrigin": {
    "fromPartnerSharing": false
  },
  "enrichments": [
    {
      "narrativeEnrichment": { "text": "Birthday party" },
      "locationEnrichment": {
        "location": [
          {
            "name": "San Francisco",
            "description": "California, USA",
            "latitudeE7": 377749000,
            "longitudeE7": -122419400
          }
        ]
      }
    }
  ]
}
```

**Album metadata** is wrapped in `albumData`:

```json
{
  "albumData": {
    "title": "Summer Vacation",
    "description": "Our trip to Europe",
    "enrichments": [...]
  }
}
```

### Key Fields for Restoration

| JSON Field                               | EXIF Tag                            | Notes                                       |
| ---------------------------------------- | ----------------------------------- | ------------------------------------------- |
| `photoTakenTime.timestamp`               | DateTimeOriginal, DateTimeDigitized | Epoch seconds, **primary capture time**     |
| `geoDataExif.latitude/longitude`         | GPSLatitude, GPSLongitude           | Preferred over `geoData`                    |
| `geoData.latitude/longitude`             | GPSLatitude, GPSLongitude           | Fallback if `geoDataExif` absent            |
| `title`                                  | FileName (or rename file)           | Original filename (may have been truncated) |
| `people[].name`                          | UserComment / XMP:PersonInImage     | Per-photo person tags                       |
| `googlePhotosOrigin.fromPartnerSharing`  | —                                   | Tag as partner photo                        |
| `enrichments[].location[].latitudeE7`    | GPSLatitude (album)                 | Divide by 10⁷, album-level fallback         |
| `enrichments[].narrativeEnrichment.text` | ImageDescription                    | Album narrative text                        |

---

## 4. Filename Matching (The "Puzzle Solver")

This is the **core challenge**. A JSON sidecar must be matched to exactly one media file. Matching rules are applied **in priority order** (first match wins):

### Rule 1: Exact Name Match (Fast Track)

```
photo.jpg  ↔  photo.jpg.json
```

Strip the `.json` extension from the JSON filename. Compare directly with the media filename. Case-sensitive.

### Rule 2: Normal Match with Index Handling

```
photo(1).jpg  ↔  photo(1).jpg.json
photo.jpg     ↔  photo.jpg.json
```

1. Extract and strip index suffixes from both names: `name(1)`, `name(2)`, etc.
2. Handle `supplemental-metadata` prefix: strip from JSON name before comparing
3. Check exact match after stripping index
4. Handle **UTF-16 truncation**: if filename > 46 UTF-16 code units, truncate and compare
5. Handle **single UTF-16 char difference**: sometimes file is 1 UTF-16 unit shorter than JSON

### Rule 3: Edited/Captioned Photo Match

```
PXL_20220405_090123740.PORTRAIT.jpg  ↔  PXL_20220405_090123740.PORTRAIT.jpg.json
PXL_20220405_090123740.jpg           ↔  PXL_20220405_090123740.jpg.json
PXL_20220405_090123740-modifié.jpg   ↔  PXL_20220405_090123740.jpg.json
```

1. Check that the media filename does **not** have an index suffix `(N)`
2. Strip JSON extension (including `.supplemental-metadata`, `.suppl`, `.supplemental-metad`, etc.)
3. If the remaining extension is a media extension, strip it from both names
4. Check if the media filename **starts with** the JSON base name

### Rule 4: Forgotten Duplicates (UUID-based)

```
original_1d4caa6f-..._.json  ↔  original_1d4caa6f-..._P.jpg
original_1d4caa6f-..._.json  ↔  original_1d4caa6f-..._P(1).jpg
```

1. Strip extensions from both names
2. Check if media filename starts with JSON name
3. The difference must be less than 10 UTF-16 code units (handles `_P`, `_P(1)`, etc.)

### Matching Algorithm

```
for each directory:
    for each JSON file:
        for each unmatched media file:
            if match_fast_track(json_name, media_name):
                pair them → matched
            else if match_normal(json_name, media_name):
                pair them → matched
            else if match_edited_name(json_name, media_name):
                pair them → matched
            else if match_forgotten_duplicates(json_name, media_name):
                pair them → matched
```

### Unmatched Media Files

After all matchers run, media files without a JSON sidecar:

- **Default**: skip (no metadata to restore)

---

## 5. Duplicate Detection

Google Takeout duplicates files across album directories. Detection strategy:

### Cross-Directory Duplicates

Track all processed files by **basename + filesize**. If a file with the same basename and filesize was already processed in a previous directory, it's a duplicate — skip it.

### Live Photo Pairs — Not Duplicates

A HEIC file and its paired MOV video share the same base filename (e.g., `IMG_20201111_191428.HEIC` and `IMG_20201111_191428.MOV`). They have **different filenames and different file sizes**, so they are **not** duplicates. The JSON sidecar is associated with the HEIC file. When both files exist:

1. Match the JSON to the HEIC file normally
2. Write metadata to the HEIC file
3. Write the same metadata to the MOV file (capture date, GPS)
4. The MOV file is processed as part of the HEIC match — not independently

### Album Assignment for Duplicates

When a photo appears in both `Photos from 2021/` and `Untitled(7)/`:

- Process it once (first occurrence wins)
- Assign it to **all** albums it appears in
- Album-level GPS/enrichments are used as fallback if the photo itself has no GPS

---

## 6. Metadata Restoration

### 6.1 Target File Types & Write Strategy

All metadata writing uses **exiftool** as the single unified writer. No format-specific code paths.

| File Type   | exiftool Support | Notes                                                                                                                        |
| ----------- | ---------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| **JPG**     | ✅ Excellent     | Standard EXIF tags                                                                                                           |
| **PNG**     | ✅ Good          | Writes tEXt/iTXt chunks                                                                                                      |
| **WebP**    | ✅ Good          | Writes EXIF/XMP                                                                                                              |
| **HEIC**    | ✅ Good          | Writes HEIF metadata — no special handling needed                                                                            |
| **MP4/MOV** | ✅ Good          | Writes QuickTime metadata (`moov` atom). For Live Photo pairs, MOV inherits the HEIC's matched metadata (capture date, GPS). |

### 6.2 Universal Metadata Writing via exiftool

All metadata writing — for **every file format** (JPG, PNG, WebP, HEIC, MP4, MOV) — is delegated to **exiftool** as a single, unified writer.

**Why exiftool as the primary writer:**

| Format  | exiftool Support | Rust Library Needed?                            |
| ------- | ---------------- | ----------------------------------------------- |
| JPG     | ✅ Excellent     | No                                              |
| PNG     | ✅ Good          | No                                              |
| WebP    | ✅ Good          | No                                              |
| HEIC    | ✅ Good          | **No** — eliminates all HEIF library complexity |
| MP4/MOV | ✅ Good          | **No** — eliminates video parsing libraries     |

**Benefits:**

- **One writer for all formats** — no format-specific code paths
- **No HEIF libraries** — `heif-rust`, `libheif-sys`, `image` crate all eliminated
- **No video parsing** — `quicktime`, `mp4parse` eliminated
- **Reliable** — exiftool is battle-tested for every format in the supported list
- **No file conversions** — metadata is written in-place, only metadata restoration

**Implementation:**

1. Check that `exiftool` is installed on the system (document as a prerequisite)
2. Build an exiftool command from the matched metadata (timestamp, GPS, etc.)
3. Spawn exiftool with the appropriate tags for the target file format
4. Parse exiftool's exit code and stderr for error reporting

**exiftool command example:**

```bash
exiftool -overwrite_original \
  -DateTimeOriginal="2021:03:15 14:30:00" \
  -DateTimeDigitized="2021:03:15 14:30:00" \
  -GPSLatitude="37:46:29.70N" \
  -GPSLongitude="122:25:09.20W" \
  "/path/to/IMG_5569.HEIC"
```

**Performance note:** exiftool spawns a process per file (or batch). For 100K+ files, process spawning overhead is acceptable — the bottleneck is I/O, not process creation. Batch processing (multiple files per exiftool invocation) further reduces overhead.

### 6.3 EXIF Tags to Write

| Source                     | Destination Tag     | Format                               |
| -------------------------- | ------------------- | ------------------------------------ |
| `photoTakenTime.timestamp` | `DateTimeOriginal`  | `YYYY:MM:DD HH:MM:SS`                |
| `photoTakenTime.timestamp` | `DateTimeDigitized` | `YYYY:MM:DD HH:MM:SS`                |
| `photoTakenTime.timestamp` | `DateTime`          | `YYYY:MM:DD HH:MM:SS`                |
| `geoDataExif.latitude`     | `GPSLatitude`       | Rational (degrees, minutes, seconds) |
| `geoDataExif.longitude`    | `GPSLongitude`      | Rational (degrees, minutes, seconds) |
| `geoDataExif.altitude`     | `GPSAltitude`       | Rational (meters, ref N/S)           |
| `title`                    | —                   | Optionally rename file               |

### 6.4 GPS Conversion

GPS EXIF tags use **rational numbers** (degrees, minutes, seconds), not decimal degrees.

```
decimal_degrees = degrees + minutes/60 + seconds/3600

Convert:
  degrees = floor(decimal_degrees)
  minutes = floor((decimal_degrees - degrees) * 60)
  seconds = ((decimal_degrees - degrees) * 60 - minutes) * 60
```

Hemisphere: N if latitude ≥ 0, S if latitude < 0. E if longitude ≥ 0, W if longitude < 0.

---

## 7. CLI Design

```bash
gphotos-takeout-tool --input /path/to/takeout [--dry-run] [--log debug|info|warn|error]
```

**Semantics:**

- Without `--dry-run`: the tool matches JSON sidecars to media files and **writes** the metadata into them.
- With `--dry-run`: the tool matches and reports what it would do, but makes **no changes** to any files.

There are **no filters** — every media file in the takeout is processed. The only skipping behavior is for exact duplicates (same basename + filesize in the same directory) and for files in `Failed Videos/` (corrupted content).

---

## 8. Project Structure

```
gphotos-takeout-tool/
├── Cargo.toml
├── README.md
├── docs/00-spec.md                          ← this file
├── src/
│   ├── main.rs                     ← CLI entry point, clap args
│   ├── lib.rs                      ← re-exports
│   ├── takeout/
│   │   ├── mod.rs                  ← Takeout struct, walk directories
│   │   ├── catalog.rs              ← Build file catalog (pass 1)
│   │   ├── matcher.rs              ← Filename matching (the puzzle solver)
│   │   ├── duplicate.rs            ← Duplicate detection
│   │   ├── album.rs                ← Album metadata extraction
│   │   └── livephoto.rs            ← HEIC+MOV Live Photo pairing logic
│   ├── json/
│   │   ├── mod.rs
│   │   ├── types.rs                ← GoogleMetaData, googTimeObject, etc.
│   │   └── parse.rs                ← JSON deserialization
│   ├── media/
│   │   ├── mod.rs
│   │   ├── types.rs                ← MediaFile, MediaType enum
│   │   └── info.rs                 ← Filename info collector (radical, extension)
│   ├── metadata/
│   │   ├── mod.rs
│   │   └── exiftool_writer.rs      ← Unified exiftool writer (all formats)
│   ├── gps.rs                      ← Decimal ↔ Rational conversion
│   └── errors.rs                   ← Custom error types
├── tests/
│   ├── mod.rs
│   ├── matcher_tests.rs            ← Unit tests for all 4 matchers
│   ├── gps_tests.rs                ← GPS conversion tests
│   └── integration.rs              ← Full takeout processing tests
└── resources/
    └── sample_takeout/             ← Small sample for testing
```

---

## 9. Dependencies (Rust Crates)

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

**No media libraries needed** — all metadata writing is delegated to exiftool. The `exif`, `image`, `heif-rust`, `libheif-sys`, `quicktime`, and `mp4parse` crates are **not required**.

---

## 10. Implementation Phases

### Phase 1: Core Matching (No Writing)

- [ ] Parse JSON sidecars (`GoogleMetaData` struct)
- [ ] Walk takeout directory, build file catalog
- [ ] Implement all 4 matchers with unit tests
- [ ] Match JSON files to media files
- [ ] Detect and report duplicates
- [ ] Handle all JSON extension variants (`.json`, `.supplemental-metadata.json`, `.suppl.json`, `.supplemental-metad.json`, `.supplemental-me.json`)

**Deliverable**: `--dry-run` mode that prints all matches, duplicates, and unmatched files.

### Phase 2: Metadata Writing via exiftool

- [ ] GPS decimal → rational conversion
- [ ] Build exiftool command from matched metadata (timestamp, GPS, etc.)
- [ ] Spawn exiftool with appropriate tags for target file format
- [ ] Handle exiftool exit codes and error reporting
- [ ] Test with real takeout files (JPG, PNG, WebP, HEIC, MP4, MOV)

**Deliverable**: Can restore metadata to all supported file formats via exiftool.

### Phase 3: Polish

- [ ] Progress reporting (files processed, errors)
- [ ] Configurable log levels
- [ ] CSV/JSON export of matches for review
- [ ] Undo support (backup original metadata)

---

## 11. Edge Cases & Gotchas

### JSON Extension Variants

The takeout contains these JSON extension patterns — **all must be recognized**:

| Pattern                       | Example                                          |
| ----------------------------- | ------------------------------------------------ |
| `.json`                       | `photo.jpg.json`                                 |
| `.supplemental-metadata.json` | `photo.jpg.supplemental-metadata.json`           |
| `.suppl.json`                 | `photo.jpg.suppl.json`                           |
| `.supplemental-metad.json`    | `photo.jpg.supplemental-metad.json` (truncated!) |
| `.supplemental-me.json`       | `photo.jpg.supplemental-me.json` (truncated!)    |

**Strategy**: Any file ending in `.json` that is **not** a `metadata.json` in an album directory and **does not** have a corresponding media file is likely junk. For matching, strip `.json` first, then try stripping common prefixes: `supplemental-metadata`, `suppl`, `supplemental-metad`, `supplemental-me`.

### Truncated Filenames in JSON

The `title` field in the JSON contains the **original full filename**. This is useful for:

1. Renaming truncated files back to their original names
2. Matching — if a file is truncated, its JSON `title` may be longer

### Supplemental Metadata JSON

Some directories have files like:

```
20130816_185912.jpg
20130816_185912.jpg.supplemental-metadata.json
```

The `.supplemental-metadata.json` files use the **same schema** as regular `.json` sidecars. They should be treated identically.

### Album Directories with Media Files

Some `Untitled(N)/` directories contain both:

- `metadata.json` (album-level metadata)
- Actual media files (photos that were also in the main Photos directories)

These media files should be matched normally and the album metadata assigned to them.

### Filesystem Considerations

- Takeout may span **multiple zip files** or be a single large directory
- Directory names may contain spaces (`Photos from 2021`)
- File encoding: filenames are UTF-8 on Linux, may be UTF-16 on Windows
- The tool should work on **Linux** (user's platform)

---

## 12. Output / Reporting

Regardless of `--dry-run` or not, the tool should output:

### Summary Statistics

```
Processed: 12,345 files
  Matched with metadata: 10,234
  Without metadata: 1,567
  Duplicates skipped: 543
  Errors: 1
```

### Match Report (CSV/JSON export)

```csv
filepath,json_path,status,original_name,capture_date,has_gps
Photos from 2021/IMG_5569.HEIC,Photos from 2021/IMG_5569.HEIC.json,matched,IMG_5569.HEIC,2021-03-15 14:30:00,true
Photos from 2021/05480b0f...jpg,Photos from 2021/05480b0f...jpg.json,matched,Unknown,2021-06-20 09:15:00,false
```

### Error Report

```
ERROR: Photos from 2023/IMG_9346.HEIC — JSON found but no match after all 4 rules
  JSON: Photos from 2023/IMG_9346.HEIC.supplemental-metadata.json
  Possible cause: filename truncation mismatch
```

---

## 13. Non-Functional Requirements

| Requirement        | Detail                                                                  |
| ------------------ | ----------------------------------------------------------------------- |
| **Performance**    | Process 100K+ files in reasonable time (parallel directory walking)     |
| **Memory**         | Stream-based processing where possible, don't load all JSON into memory |
| **Safety**         | `--dry-run` before any write; preserve original metadata where possible |
| **Idempotency**    | Running twice should not corrupt files                                  |
| **Logging**        | Verbose `--log debug` shows every match decision and matcher used       |
| **Cross-platform** | Linux primary, macOS secondary, Windows not required                    |

---

## 14. Open Questions / Decisions Needed

1. ~~**HEIC write strategy**: Pure Rust (`exif` crate) or exiftool fallback?~~ **Resolved: exiftool for all formats.**
2. **Metadata preservation**: Should the tool preserve existing EXIF tags not covered by Google JSON? (exiftool's `-overwrite_original` flag preserves non-target tags by default)
3. **Parallelism**: Use rayon for parallel directory processing?
4. **Output format**: CSV, JSON, or both for the match report?
5. **exiftool prerequisite**: Document exiftool as a system dependency. Should the tool fail gracefully if exiftool is not found?
6. **Batch vs per-file**: Should exiftool process multiple files in a single invocation for performance, or one file at a time for simplicity?
