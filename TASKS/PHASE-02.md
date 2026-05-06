# Phase 2: Filename Matching (The Puzzle Solver)

## Goal

Match JSON sidecars to media files using the 4 matching rules.

---

## Tasks

### Task 2.1: Create Media Types ✅ COMPLETED

- [x] Create `src/media/types.rs`:
  - `MediaType` enum: `Image`, `Video`, `Unknown`
  - `MediaFile` struct: `path: PathBuf`, `base_name: String`, `extension: String`, `file_size: u64`
  - `SupportedMedia` type with:
    - `is_media(ext: &str) -> bool` — check if extension is in supported list
    - `type_from_ext(ext: &str) -> MediaType`
- [x] Supported extensions: `.jpg`, `.jpeg`, `.png`, `.webp`, `.heic`, `.heif`, `.mp4`, `.mov`, `.mpg`, `.m4v`, `.gif`, `.tiff`, `.bmp`
- [x] **Pass/Fail**:
  - `is_media("jpg")` → true, `is_media("xyz")` → false
  - `type_from_ext("mp4")` → `MediaType::Video`
  - `type_from_ext("jpg")` → `MediaType::Image`
  - `type_from_ext("mpg")` → `MediaType::Video`
  - `type_from_ext("m4v")` → `MediaType::Video`

### Task 2.2: Filename Info Collector ✅ COMPLETED

- [x] Create `src/media/info.rs`:
  - `get_file_index(name: &str) -> Option<u32>` — extract `(N)` suffix from filename
    - Example: `"photo (3).jpg"` → `Some(3)`
    - Example: `"photo.jpg"` → `None`
  - `strip_json_extension(name: &str) -> String` — strip `.json` and all JSON extension variants
    - Example: `"photo.jpg.json"` → `"photo.jpg"`
    - Example: `"photo.jpg.supplemental-metadata(1).json"` → handle intermediate result
  - `strip_supplemental_prefix(name: &str) -> String` — strip known prefixes:
    - `supplemental-metadata`, `suppl`, `supplemental-metad`, `supplemental-me`, `supple`
    - Example: `"supplemental-metadata photo.jpg"` → `"photo.jpg"`
- [x] **Pass/Fail**:
  - `get_file_index("photo (3).jpg")` → `Some(3)`
  - `strip_json_extension("photo.jpg.json")` → `"photo.jpg"`
  - `strip_supplemental_prefix("supplemental-metadata photo.jpg")` → `"photo.jpg"`

### Task 2.3: Implement match_fast_track

- [ ] Create `src/matcher.rs` with `match_fast_track(json_name: &str, media_name: &str) -> bool`:
  - Strip `.json` from JSON name
  - Compare directly with media filename (case-sensitive)
  - Example: `photo.jpg.json` matches `photo.jpg`
- **Pass/Fail**:
  - `match_fast_track("photo.jpg.json", "photo.jpg")` → true
  - `match_fast_track("photo.jpg.json", "other.jpg")` → false
  - `match_fast_track("photo (3).jpg.json", "photo (3).jpg")` → true

### Task 2.4: Implement match_normal

- [ ] Implement `match_normal(json_name: &str, media_name: &str) -> bool`:
  1. Extract and strip `(N)` index from both names
  2. If both have indexes and they differ → false
  3. Strip `supplemental-metadata` prefix from JSON name if present
  4. Strip `.json` extension from JSON name
  5. Check exact match
  6. Handle UTF-16 truncation: if filename > 46 UTF-16 code units, truncate and compare
  7. Handle single UTF-16 character difference
- [ ] Use `char::len_utf16()` for UTF-16 code unit counting
- **Pass/Fail**:
  - `match_normal("photo.jpg.json", "photo.jpg")` → true
  - `match_normal("photo (2).jpg.json", "photo (2).jpg")` → true
  - `match_normal("photo (1).jpg.json", "photo (2).jpg")` → false
  - `match_normal("supplemental-metadata photo.jpg.json", "photo.jpg")` → true
  - Long UTF-16 truncated filenames match appropriately

### Task 2.5: Implement match_edited_name

- [ ] Implement `match_edited_name(json_name: &str, media_name: &str) -> bool`:
  1. Reject if media filename has `(N)` index → false
  2. Strip JSON extension (including `supplemental-metadata`, `suppl`, etc.)
  3. Strip media extension from both names
  4. Check if media filename starts with JSON base name
- **Pass/Fail**:
  - `match_edited_name("photo.jpg.json", "photo (edited).jpg")` → true
  - `match_edited_name("photo.jpg.json", "photo (3).jpg")` → false (has index)
  - `match_edited_name("photo.jpg.json", "other.jpg")` → false

### Task 2.6: Implement match_forgotten_duplicates

- [ ] Implement `match_forgotten_duplicates(json_name: &str, media_name: &str) -> bool`:
  1. Strip extensions from both names
  2. Check if media filename starts with JSON name
  3. Difference must be < 10 UTF-16 code units
- **Pass/Fail**:
  - `match_forgotten_duplicates("photo.jpg.json", "photo (copy).jpg")` → true
  - `match_forgotten_duplicates("photo.jpg.json", "completely_different.jpg")` → false
  - `match_forgotten_duplicates("photo.jpg.json", "photo (a very long suffix that exceeds limit).jpg")` → false

### Task 2.7: Port Go Test Cases to Rust

- [ ] Create `tests/matcher_tests.rs`
- [ ] Port all 30+ test cases from Go reference `matcher_test.go`:
  - Fast track tests: direct matches, case sensitivity
  - Normal tests: indexes, supplemental-metadata, UTF-16 truncation, emoji filenames
  - Edited name tests: prefix matching, index rejection
  - Forgotten duplicates tests: prefix match, length limit
  - Edge cases: UUID-based names, WhatsApp files, Snapchat files, empty strings
- [ ] Add sample files to `resources/sample_takeout/` for integration testing
- **Pass/Fail**: All 30+ test cases pass

---

## Phase 2 Checklist

- [ ] `MediaFile` and `MediaType` types work
- [ ] `get_file_index` extracts `(N)` correctly
- [ ] `strip_json_extension` handles all variants
- [ ] `strip_supplemental_prefix` handles all prefixes
- [ ] `match_fast_track` passes all cases
- [ ] `match_normal` passes all cases
- [ ] `match_edited_name` passes all cases
- [ ] `match_forgotten_duplicates` passes all cases
- [ ] All 30+ Go test cases ported and passing
