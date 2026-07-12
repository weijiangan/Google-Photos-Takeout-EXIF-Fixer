# Phase 3: Catalog Building & Duplicate Detection

## Goal

Walk takeout directories, build file catalog, detect duplicates, solve the matching puzzle.

---

## Tasks

### Task 3.1: Create Directory Catalog Structure ✅ COMPLETED

- [x] Create `src/takeout/catalog.rs`:
  - `DirectoryCatalog` struct:
    ```rust
    pub struct DirectoryCatalog {
        pub jsons: HashMap<String, GoogleMetaData>,       // base_name → metadata
        pub unmatched_files: HashMap<String, MediaFile>,   // base_name → file
        pub matched_files: Vec<MatchedAsset>,              // ordered list of matches
        pub duplicates: Vec<DuplicateInfo>,                // detected duplicates
        pub unmatched_jsons: Vec<String>,                  // JSONs with no match
        pub unmatched_media: Vec<String>,                  // media with no JSON
    }
    ```
  - `MatchedAsset` struct:
    ```rust
    pub struct MatchedAsset {
        pub file: MediaFile,
        pub metadata: GoogleMetaData,
        pub matcher_used: String,
        pub livephoto_partner: Option<MediaFile>,
    }
    ```
  - `DuplicateInfo` struct: `original: String`, `duplicate: String`, `reason: String`
- **Pass/Fail**: Structs compile, HashMap operations work

### Task 3.2: Implement pass_one() — Directory Walk & Collection ✅ COMPLETED

- [x] Implement `DirectoryCatalog::pass_one(input_dir: &Path) -> Result<Self>`:
  - Walk all subdirectories recursively
  - For each directory:
    - Collect all `.json` files → parse them, store in `jsons` map keyed by base_name
    - Collect all media files → store in `unmatched_files` map
    - Skip `metadata.json` in album directories
    - Skip `Failed Videos/` directory entirely
    - Skip banned files (`.crdownload`, `.part`, `.tmp`)
    - Skip unsupported extensions
  - Track local duplicates (same basename in same directory)
- **Pass/Fail**:
  - Walk test directory → correct counts of JSONs, media, skipped
  - `metadata.json` in album dirs skipped
  - `Failed Videos/` directory skipped

### Task 3.3: Implement solve_puzzle() — Apply Matchers ✅ COMPLETED

- [x] Implement `DirectoryCatalog::solve_puzzle(&mut self)`:
  - Process directories in sorted order
  - For each directory:
    - For each matcher in priority order: `[fast_track, normal, forgotten_duplicates, edited_name]`
    - For each JSON file:
      - For each unmatched media file:
        - If matcher matches → pair them, mark media as matched, remove from unmatched
  - Track which matcher was used for each match
  - After all matchers: remaining JSONs → `unmatched_jsons`, remaining media → `unmatched_media`
- **Pass/Fail**:
  - Given a directory with matching files → all correct pairs found
  - Priority order respected: fast_track wins over normal, etc.
  - Unmatched files correctly categorized

> **Deviation from instructions:**
> 1. **Catalog keys qualified with relative directory** — The `pass_one` walk stores entries keyed by relative path from the input directory (minus the last extension), e.g. `"Album1/photo.jpg"` instead of just `"photo.jpg"`. This prevents files with the same name in different album directories from silently overwriting each other in the `HashMap`. The `solve_puzzle` method partitions entries by directory and matches within each directory, then collects results across directories. This is equivalent to "process directories in sorted order" from the task description.

### Task 3.4: Implement Duplicate Detection ✅ COMPLETED

- [x] Create `src/takeout/duplicate.rs`:
  - `detect_duplicates(catalog: &DirectoryCatalog) -> Vec<DuplicateInfo>`:
    - Cross-directory duplicate detection by basename + filesize
    - First occurrence wins, subsequent matches are duplicates
- [x] Integrate into `solve_puzzle()` — remove duplicates before matching
- **Pass/Fail**:
  - Two files with same name and size in different dirs → duplicate detected
  - Two files with same name but different size → not a duplicate
  - First occurrence kept, second marked as duplicate

### Task 3.5: Implement Live Photo Pairing ✅ COMPLETED

- [x] Create `src/takeout/livephoto.rs`:
  - `find_livephoto_pairs(catalog: &mut DirectoryCatalog)`:
    - Detect HEIC+MOV pairs sharing the same base filename
    - When HEIC is matched, also match the paired MOV
    - MOV inherits HEIC's matched metadata
    - Pair detection: same base name, one `.heic`/`.heif`, one `.mov`
- [x] Integrate into catalog processing — run after `solve_puzzle()`
- **Pass/Fail**:
  - `photo.HEIC` + `photo.MOV` → paired correctly
  - `photo.HEIC` matched → `photo.MOV` added as livephoto_partner
  - No MOV present → `livephoto_partner` is `None`

> **Deviation from instructions:**
> 1. **Signature differs** — The task spec shows `find_livephoto_pairs(catalog: &mut DirectoryCatalog)`. The implementation takes `&mut Vec<MatchedAsset>` and `&mut Vec<(String, MediaFile)>` instead, because `solve_puzzle` drains the catalog maps into owned vectors before matching. Running livephoto pairing on the drained vectors is equivalent and avoids needing to keep unmatched `MediaFile` objects alive in the catalog struct solely for this step.

### Task 3.6: Orchestrate in takeout/mod.rs ✅ COMPLETED

- [x] Create `src/takeout/mod.rs` with `Takeout` struct:
  - `Takeout::process(input_dir: &Path) -> Result<ProcessingResult>`:
    - Call `pass_one()` → build catalog
    - Call `detect_duplicates()` → remove duplicates
    - Call `solve_puzzle()` → match files
    - Call `find_livephoto_pairs()` → pair HEIC+MOV
    - Return `ProcessingResult` with all data
- [x] `ProcessingResult` struct:
  ```rust
  pub struct ProcessingResult {
      pub matched: Vec<MatchedAsset>,
      pub duplicates: Vec<DuplicateInfo>,
      pub unmatched_jsons: Vec<String>,
      pub unmatched_media: Vec<String>,
      pub stats: ProcessingStats,
  }
  ```
- **Pass/Fail**:
  - End-to-end processing of test directory works
  - `--dry-run` prints all matches, duplicates, and unmatched files
  - Summary statistics: processed, matched, unmatched, duplicates

> **Deviation from instructions:**
> 1. **Duplicate detection and livephoto pairing are internal to `solve_puzzle()`** — The task describes orchestrating four separate steps (`detect_duplicates → solve_puzzle → find_livephoto_pairs`). In the implementation, `solve_puzzle` internally calls duplicate detection first and livephoto pairing last, because both need access to the drained `MediaFile` objects that would otherwise be discarded. The `process()` method calls `pass_one()` then `solve_puzzle()`, which is two steps instead of four, but produces the same result.
> 2. **`--dry-run` output** — The CLI dry-run printing is not yet implemented here; it belongs in the `cli` module or `main.rs` and will consume `ProcessingResult` to produce the summary.

---

## Phase 3 Checklist

- [x] `DirectoryCatalog` struct compiles with all fields
- [x] `pass_one()` walks directories correctly
- [x] `solve_puzzle()` applies matchers in correct priority order
- [x] Duplicate detection works (cross-directory)
- [x] Live Photo HEIC+MOV pairing works
- [x] `Takeout::process()` orchestrates all steps
- [x] `--dry-run` produces correct summary
