# Google Photos Takeout EXIF Fixer

Restore original EXIF metadata (capture date, GPS, etc.) from Google Takeout JSON
sidecar files back into your photos and videos.

Google Takeout strips EXIF from media files during export and stores the original
metadata in JSON sidecars instead. This tool matches each sidecar to its media file — even
when filenames have been truncated, emoji-encoded, or suffixed with edit markers — and
writes the metadata back using `exiftool`.

My intention with this tool is to, as much as possible, retain and be faithful to
the original metadata. I try not to modify or transform — just restore what was
there. This tool is also not tied to any particular service or self-hosted tool
(Immich, Nextcloud, etc.) — it works at the EXIF level, so the output is usable
by anything that reads standard EXIF. Things like detected faces are not added to
EXIF — there is no standardised way to store them, and services like Immich do a
much better job of re-detecting faces than any static export could preserve.

## Scope

**What this tool does** — it reads the JSON sidecars from a Google Takeout export,
finds the matching media files, and writes the metadata (date taken, GPS coordinates)
back into the file's EXIF. That's it. The tool fixes EXIF only.

**What this tool does NOT do:**

- It does **not** upload or import anything to any photo service (Google Photos, Immich,
  Nextcloud, etc.)
- It does **not** reorganize your Takeout directory — files stay exactly where they are
- It does **not** remove or deduplicate files
- It does **not** convert file formats
- It does **not** delete or edit your Google Takeout JSON files

This tool simply puts the metadata back where it belongs — in the files themselves.
Once that's done, you can import the files into any service and the dates and locations
will be correct.

## Features

- **Filename matching** — handles UTF-16 truncation, emoji encoding differences,
  `(1)`/`(2)` duplicate numbering, edit suffixes, UUID-based
  `.suppl.json` sidecars, and variant extensions (`.jpeg`/`.heif`/`.tif` ↔ canonical)
- **Extension mismatch detection** — Google Photos sometimes exports compressed
  images with the original extension (e.g., a JPEG saved as `.HEIC`). The tool
  detects actual file types from magic bytes and renames both the media file and
  its JSON sidecar so `exiftool` can write to them
- **EXIF restoration** — writes `DateTimeOriginal`, GPS coordinates, and other
  metadata via `exiftool`
- **Live Photo pairing** — detects HEIC/HEIF + MOV/MP4 pairs so both halves get the
  same metadata
- **Cross-directory dedup** — identifies duplicates across different Takeout folders
- **`--dry-run`** — preview changes before writing
- **`--compare`** — diff existing EXIF against JSON values, highlighting what would
  change. Comparisons are lenient to avoid false conflicts:
  - **Timezone-aware timestamps** — normalises UTC offsets so matching times in
    different zones don't show as changed
  - **GPS lat/lon** — 1e-4° tolerance (~11 m at the equator) to absorb Google's
    JSON rounding
  - **Altitude** — rounded to nearest metre with 2 m tolerance for phone GPS
    precision
- **`--write-diff-only`** — only write values that differ from current EXIF (batch-reads first)
- **`--live-photo-json`** — export Live Photo pair mapping for downstream tooling
- **`--export-csv`** — export matched pairs to CSV
- **Nextcloud integration** — `nc-link-live-photos` binary sets `files-live-photo`
  metadata via WebDAV

## Quick start

```bash
# Basic usage — processes every file in the takeout directory
gphotos-takeout-tool --input ./Takeout

# Dry-run — see what would be matched and written
gphotos-takeout-tool --input ./Takeout --dry-run

# Compare existing EXIF vs JSON values
gphotos-takeout-tool --input ./Takeout --compare

# Export Live Photo pairs for downstream tooling
gphotos-takeout-tool --input ./Takeout --live-photo-json pairs.json
```

### Requirements

- [exiftool](https://exiftool.org/) must be installed and available in `PATH`

### From source

```bash
cargo build --release
./target/release/gphotos-takeout-tool --input ./Takeout
```

## How it works

1. **Pass one** — walks the Takeout directory, building a catalog of media files and
   JSON sidecars
2. **Solve puzzle** — runs four matchers in priority order to pair each media file
   with its sidecar
3. **Dedup** — cross-directory duplicates are identified and flagged
4. **Live Photo pairing** — HEIC/HEIF stills are matched with their MOV/MP4 partners
5. **Write metadata** — `exiftool` is invoked per file (or in batches with
   `--write-diff-only`) to restore `DateTimeOriginal`, GPS, and other tags

## CLI flags

| Flag | Default | Description |
|---|---|---|
| `--input` | *(required)* | Path to Google Takeout directory |
| `--dry-run` | `false` | Preview: no metadata written |
| `--compare` | `false` | Diff existing EXIF vs JSON (implies `--dry-run`) |
| `--conflicts-only` | `false` | With `--compare`: only show conflicting values |
| `--write-diff-only` | `false` | Only write values differing from existing EXIF |
| `--live-photo-json` | *(none)* | Export Live Photo pairs to JSON |
| `--export-csv` | *(none)* | Export matched pairs to CSV |
| `--log` | `info` | Log level (`debug`, `info`, `warn`, `error`) |

## Documentation

| Document | Description |
|---|---|
| [Spec](docs/00-spec.md) | Requirements and design decisions |
| [Implementation plan](docs/01-implementation-plan.md) | Original architecture and task breakdown |
| [Status](docs/02-implementation-status.md) | What was built, additions, and deviations |
| [`--compare` flag](docs/03-compare-flag.md) | How comparison mode works |
| [Batch writes](docs/04-batch-write-plan.md) | Batch write and `--write-diff-only` design |
| [Live Photo JSON](docs/05-live-photo-json.md) | `--live-photo-json` output format |
| [Nextcloud live photos](docs/06-nextcloud-live-photo.md) | Setting `files-live-photo` metadata via WebDAV |
| [Phase tasks](docs/tasks/) | Implementation phases (00–06) |

## Credits

This tool was written mostly with the help of LLMs:

- Qwen 3.6 35BA3B (self-hosted, Unsloth's UD-Q4_K_XL quant)
- DeepSeek V4 Flash Preview
- DeepSeek 4 Preview

With Claude Code and Pi as the harness.

## License

MIT
