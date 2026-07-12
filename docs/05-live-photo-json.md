# Live Photo JSON Export

The `--live-photo-json` flag writes a machine-readable JSON file mapping every
Live Photo pair detected during a takeout processing run.

## Quick start

```bash
# Dry-run: see what would happen + export live-photo pairs
gphotos-takeout-tool --input ./Takeout --dry-run --live-photo-json live_photos.json

# Actual run: write metadata + export live-photo pairs
gphotos-takeout-tool --input ./Takeout --live-photo-json live_photos.json
```

The flag works in **both** dry-run and actual-run modes. Live Photo pairs are
determined during the matching phase, before any metadata is written.

## Output format

```json
{
  "live_photos": [
    {
      "still": "/home/user/Takeout/Google Photos/Photos from 2024/IMG_9525.HEIC",
      "video": "/home/user/Takeout/Google Photos/Photos from 2024/IMG_9525.MP4"
    },
    {
      "still": "/home/user/Takeout/Google Photos/Photos from 2024/IMG_2606.HEIC",
      "video": "/home/user/Takeout/Google Photos/Photos from 2024/IMG_2606.MOV"
    }
  ]
}
```

| Field | Description |
|---|---|
| `still` | Absolute path to the HEIC or HEIF still image |
| `video` | Absolute path to the paired MOV or MP4 video |

If no Live Photos are detected, the file contains `{ "live_photos": [] }`.

## How pairs are detected

1. **`pass_one()`** walks the takeout directory. HEIC/HEIF and MOV/MP4 files
   with the same stem in the same directory are **not** flagged as duplicates —
   they are kept as separate entries in the unmatched-media pool.

2. **`solve_puzzle()`** runs the four filename matchers to pair each media file
   with its JSON sidecar. Once matching is complete:

3. **`find_livephoto_pairs()`** scans all matched HEIC/HEIF assets and looks for
   a remaining unmatched video file (MOV or MP4) in the same directory with the
   same base filename. When found:
   - The video inherits the HEIC's metadata (timestamp, GPS) as a new
     `MatchedAsset` with `matcher_used = "livephoto"`
   - The HEIC's `livephoto_partner` field is set to point at the video file
   - The video is removed from the unmatched pool

4. After `process()` returns, any `MatchedAsset` with
   `livephoto_partner: Some(...)` is written to the JSON output.

## Constraints

| Scenario | Handled? |
|---|---|
| HEIC + MOV | Yes |
| HEIC + MP4 | Yes |
| HEIF + MOV | Yes |
| HEIF + MP4 | Yes |
| Still has no JSON sidecar (unmatched) | **No** — we can only detect the pair when the still image is matched to metadata |
| Video in a different directory than still | **No** — same-directory requirement |
| Same stem, different extension, non-video (e.g. HEIC + JPG) | Not a Live Photo — treated as separate files |

## Consuming the JSON

The JSON is designed for downstream tooling. Example use case: an upload script
that needs to tell a photo library which files are the still and video halves of
a Live Photo so they are stored as a single asset rather than two separate
files.

```python
import json

with open("live_photos.json") as f:
    data = json.load(f)

for pair in data["live_photos"]:
    still = pair["still"]
    video = pair["video"]
    # Upload both as a single Live Photo asset:
    # api.upload_live_photo(still=still, video=video)
```

## Implementation reference

| File | What |
|---|---|
| `src/cli.rs:28-29` | `--live-photo-json` CLI flag |
| `src/takeout/livephoto.rs` | `find_livephoto_pairs()` — detection logic |
| `src/takeout/catalog.rs:32-40` | `MatchedAsset.livephoto_partner` field |
| `src/takeout/catalog.rs:225-228` | Duplicate detection skips different-extension files |
| `src/main.rs:70-77` | Export call site (after `process()`, before early-return) |
| `src/main.rs:403-446` | `export_live_photo_json()` — serialization and write |
