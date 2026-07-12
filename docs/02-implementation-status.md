# gphotos-takeout-tool — Implementation Status

> What was built, what's different from `docs/01-implementation-plan.md`, and changes made since.

---

## Project Structure (as built)

```
gphotos-takeout-tool/
├── Cargo.toml
├── docs/01-implementation-plan.md  ← original plan
├── docs/02-implementation-status.md  ← this file
├── src/
│   ├── main.rs               ← CLI entry point, output formatting, Live Photo JSON export
│   ├── lib.rs                ← re-exports
│   ├── cli.rs                ← clap Config (--input, --dry-run, --compare, etc.)
│   ├── logging.rs            ← tracing/logging init
│   ├── errors.rs             ← custom error types
│   ├── gps.rs                ← decimal ↔ EXIF GPS conversion
│   ├── matcher.rs            ← 4 filename matchers (ported from Go reference)
│   ├── report.rs             ← CSV export
│   ├── takeout/
│   │   ├── mod.rs            ← Takeout struct, walk, process(), ProcessingResult
│   │   ├── catalog.rs        ← DirectoryCatalog, pass_one(), solve_puzzle()
│   │   ├── duplicate.rs      ← Cross-directory duplicate detection
│   │   └── livephoto.rs      ← HEIC/HEIF + MOV/MP4 Live Photo pairing
│   ├── json/
│   │   ├── mod.rs
│   │   ├── goog_time.rs      ← GoogTimeObject
│   │   ├── goog_geo.rs       ← GoogGeoData
│   │   ├── google_meta.rs    ← GoogleMetaData struct
│   │   └── parse.rs          ← JSON deserialization (asset vs album)
│   ├── media/
│   │   ├── mod.rs
│   │   ├── types.rs          ← MediaFile, MediaType, SupportedMedia
│   │   └── info.rs           ← Filename index/prefix extraction
│   └── metadata/
│       ├── mod.rs
│       ├── exiftool.rs       ← exiftool read/write, arg building
│       └── compare.rs        ← EXIF-vs-JSON comparison
├── tests/
│   ├── mod.rs
│   ├── matcher_tests.rs      ← 30+ Go test cases ported
│   ├── json_tests.rs         ← JSON parsing tests
│   └── tests.rs
└── resources/
    └── sample_takeout/
```

## Implemented Phases (vs `docs/01-implementation-plan.md`)

### Phase 0: Project Setup & Foundation — DONE

- Cargo project with all planned dependencies
- CLI flags: `--input`, `--dry-run`, `--log`
- Basic directory walking
- Logging via `tracing`

### Phase 1: JSON Parsing — DONE

- `GoogTimeObject`, `GoogGeoData`, `GoogleMetaData` structs
- `isAsset()` / `isAlbum()` detection logic
- Unit tests with real Google Takeout JSON

### Phase 2: Filename Matching — DONE

- All 4 matchers ported from Go reference:
  - `match_fast_track`
  - `match_normal`
  - `match_edited_name`
  - `match_forgotten_duplicates`
- JSON extension stripping (supplemental-metadata prefixes)
- UTF-16 truncation handling
- 30+ test cases ported

### Phase 3: Catalog & Duplicate Detection — DONE

- `DirectoryCatalog::pass_one()` walks directories
- Skips `metadata.json` in album subdirectories
- Skips `Failed Videos/` directory
- Skips banned patterns (`.crdownload`, `.part`, `.tmp`)
- Cross-directory duplicate detection (same basename + same size)
- Live Photo detection (HEIC/HEIF + MOV/MP4 pairing)
- `solve_puzzle()` — per-directory matching with 4 matchers in priority order

### Phase 4: GPS Conversion & exiftool Writer — DONE

- Decimal → DMS conversion with hemisphere
- `exiftool` integration: `-DateTimeOriginal`, `-GPSLatitude`, etc.
- `exiftool` presence check at startup (cached via `OnceLock`)

### Phase 5: Metadata Writing & Live Photo Handling — DONE

- `write_to_file()` — invokes exiftool per file with validation
- Live Photo pairs: writes same metadata to both HEIC and video
- Tracks written partners to avoid double-writes

### Phase 6: Polish & Reporting — DONE

- Summary statistics (processed, matched, unmatched, duplicates, errors)
- Configurable log levels
- CSV export (`--export-csv`)
- Match report with collapse for large outputs
- Relative-path reporting for unmatched files

---

## Additions Beyond `docs/01-implementation-plan.md`

### `--compare` mode

Reads existing EXIF from matched files and diffs against JSON sidecar values,
showing what would change (add, overwrite, or no-change). Implies `--dry-run`.
Use `--conflicts-only` to filter to files where existing metadata differs
from the JSON (i.e., a real overwrite would occur).

### `--live-photo-json <PATH>`

Exports a JSON mapping of every detected Live Photo pair:

```json
{
  "live_photos": [
    {
      "still": "/absolute/path/to/IMG_9525.HEIC",
      "video": "/absolute/path/to/IMG_9525.MP4"
    }
  ]
}
```

Works in both dry-run and actual-run modes. Intended for consumption by
other tools (e.g., an immich upload script) that need to know which files
are the still vs video halves of a Live Photo.

### Output collapse (matched pairs)

When matched pairs exceed 20, only the first 10 and last 10 are shown with
`... N matched items not shown ...` in between. Override the limit with
`GPHOTOS_COLLAPSE_LIMIT=50`. Error items (duplicates, unmatched, write
errors) are never collapsed.

### `GPHOTOS_COLLAPSE_LIMIT` env var

Overrides the default collapse threshold of 20 matched/comparison items.

---

## Deviations from `docs/01-implementation-plan.md`

### Live Photo video format

**Plan**: Only `.mov` files paired with `.heic`/`.heif`.

**Actual**: Both `.mov` **and** `.mp4` are recognised as Live Photo video
companions. Google Takeout frequently exports Live Photo videos as `.mp4`
(for Android Motion Photos, or when Google transcodes the original MOV).

### Local duplicate detection

**Plan**: Any two files with the same stem in the same directory flagged as
duplicates.

**Actual**: Only files with the same stem **and same extension** in the
same directory. Without this, `IMG_9525.HEIC` + `IMG_9525.MP4` (a Live
Photo pair) would be incorrectly flagged as duplicates. This effectively
means local duplicates can only arise from filesystem anomalies (identical
filenames in the same directory), since the catalog key now includes the
extension.

### Media catalog key format

**Plan**: Media files keyed by `rel_stem` (path minus last extension).

**Actual**: Media files keyed by the full relative path **including
extension**. This prevents `IMG_9525.HEIC` and `IMG_9525.MP4` from
colliding in the `unmatched_files` HashMap.

### JSON path storage

**Plan**: JSON metadata stored in `HashMap<String, GoogleMetaData>` only.

**Actual**: A parallel `json_paths: HashMap<String, PathBuf>` stores the
absolute on-disk path. This is used for unmatched-JSON reporting so paths
are consistent with matched output (both use absolute paths).

### Unmatched path reporting

**Plan**: Unmatched items displayed by filename only.

**Actual**: Unmatched media and JSONs display full absolute paths,
consistent with matched-pair output.

---

## Current CLI Flags

| Flag | Default | Description |
|---|---|---|
| `--input` | *(required)* | Path to Google Takeout directory |
| `--dry-run` | `false` | Preview: no metadata written |
| `--compare` | `false` | Diff existing EXIF vs JSON (implies `--dry-run`) |
| `--conflicts-only` | `false` | With `--compare`: only show overwrite conflicts |
| `--log` | `info` | Log level (`debug`, `info`, `warn`, `error`) |
| `--export-csv` | *(none)* | Export matches to CSV |
| `--live-photo-json` | *(none)* | Export Live Photo pairs to JSON |

---

## Test Coverage

- **128 unit tests** (all passing)
- 30+ matcher tests ported from Go reference
- JSON parsing tests with real takeout samples
- GPS conversion tests
- Catalog `pass_one()` integration tests
- `solve_puzzle()` tests covering all 4 matchers
- Duplicate detection tests (cross-directory, local)
- Live Photo pairing tests (HEIC+MOV, HEIC+MP4, HEIF+MOV, HEIF+MP4)
- End-to-end pipeline test with Live Photo HEIC+MP4 pair
- Pipeline idempotency test
- Compare-mode comparison tests
- exiftool arg-building tests
