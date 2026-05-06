# Phase 3: Catalog Building & Duplicate Detection

## Goal

Walk takeout directories, build file catalog, detect duplicates, solve the matching puzzle.

---

## Tasks

### Task 3.1: Create Directory Catalog Structure

- [ ] Create `src/takeout/catalog.rs`:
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

### Task 3.2: Implement pass_one() — Directory Walk & Collection

- [ ] Implement `DirectoryCatalog::pass_one(input_dir: &Path) -> Result<Self>`:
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

### Task 3.3: Implement solve_puzzle() — Apply Matchers

- [ ] Implement `DirectoryCatalog::solve_puzzle(&mut self)`:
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

### Task 3.4: Implement Duplicate Detection

- [ ] Create `src/takeout/duplicate.rs`:
  - `detect_duplicates(catalog: &DirectoryCatalog) -> Vec<DuplicateInfo>`:
    - Cross-directory duplicate detection by basename + filesize
    - First occurrence wins, subsequent matches are duplicates
- [ ] Integrate into `solve_puzzle()` — remove duplicates before matching
- **Pass/Fail**:
  - Two files with same name and size in different dirs → duplicate detected
  - Two files with same name but different size → not a duplicate
  - First occurrence kept, second marked as duplicate

### Task 3.5: Implement Live Photo Pairing

- [ ] Create `src/takeout/livephoto.rs`:
  - `find_livephoto_pairs(catalog: &mut DirectoryCatalog)`:
    - Detect HEIC+MOV pairs sharing the same base filename
    - When HEIC is matched, also match the paired MOV
    - MOV inherits HEIC's matched metadata
    - Pair detection: same base name, one `.heic`/`.heif`, one `.mov`
- [ ] Integrate into catalog processing — run after `solve_puzzle()`
- **Pass/Fail**:
  - `photo.HEIC` + `photo.MOV` → paired correctly
  - `photo.HEIC` matched → `photo.MOV` added as livephoto_partner
  - No MOV present → `livephoto_partner` is `None`

### Task 3.6: Orchestrate in takeout/mod.rs

- [ ] Create `src/takeout/mod.rs` with `Takeout` struct:
  - `Takeout::process(input_dir: &Path) -> Result<ProcessingResult>`:
    - Call `pass_one()` → build catalog
    - Call `detect_duplicates()` → remove duplicates
    - Call `solve_puzzle()` → match files
    - Call `find_livephoto_pairs()` → pair HEIC+MOV
    - Return `ProcessingResult` with all data
- [ ] `ProcessingResult` struct:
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

---

## Phase 3 Checklist

- [ ] `DirectoryCatalog` struct compiles with all fields
- [ ] `pass_one()` walks directories correctly
- [ ] `solve_puzzle()` applies matchers in correct priority order
- [ ] Duplicate detection works (cross-directory)
- [ ] Live Photo HEIC+MOV pairing works
- [ ] `Takeout::process()` orchestrates all steps
- [ ] `--dry-run` produces correct summary
