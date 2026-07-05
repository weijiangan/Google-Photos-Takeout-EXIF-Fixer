/// Port of Go reference matcher_test.go — table-driven tests that run each
/// (json_name, file_name) pair through all 4 matchers in priority order
/// (FastTrack → Normal → ForgottenDuplicates → EditedName) and assert
/// the winning matcher matches the expected result.
use gphotos_takeout_tool::matcher;

struct TestCase {
    json_name: &'static str,
    file_name: &'static str,
    /// Expected winning matcher, or empty string for no match
    want: &'static str,
}

const ALL_CASES: &[TestCase] = &[
    // ===== Fast track tests =====
    TestCase {
        json_name: "PXL_20211013_220651983.jpg.json",
        file_name: "PXL_20211013_220651983.jpg",
        want: "matchFastTrack",
    },
    TestCase {
        json_name: "PXL_20211013_220651983.jpg.json",
        file_name: "PXL_20211013_220651958.jpg",
        want: "",
    },
    TestCase {
        json_name: "DSC_0100.JPG.json",
        file_name: "DSC_0100.JPG",
        want: "matchFastTrack",
    },
    TestCase {
        json_name: "PXL_20231118_035751175.MP.jpg.json",
        file_name: "PXL_20231118_035751175.MP.jpg",
        want: "matchFastTrack",
    },
    TestCase {
        json_name: "PXL_20210102_221126856.MP~2.jpg.json",
        file_name: "PXL_20210102_221126856.MP~2.jpg",
        want: "matchFastTrack",
    },

    // ===== Normal tests: indexes =====
    TestCase {
        json_name: "DSC_0101.JPG(1).json",
        file_name: "DSC_0101(1).JPG",
        want: "matchNormal",
    },
    TestCase {
        json_name: "DSC_0102.JPG(2).json",
        file_name: "DSC_0102(1).JPG",
        want: "",
    },
    TestCase {
        json_name: "DSC_0103.JPG(1).json",
        file_name: "DSC_0103.JPG",
        want: "",
    },
    TestCase {
        json_name: "DSC_0104.JPG.json",
        file_name: "DSC_0104(1).JPG",
        want: "",
    },
    TestCase {
        json_name: "IMG_2710.HEIC(1).json",
        file_name: "IMG_2710(1).HEIC",
        want: "matchNormal",
    },

    // ===== Normal tests: truncation and edge cases =====
    TestCase {
        json_name: "PXL_20230809_203449253.LONG_EXPOSURE-02.ORIGIN.json",
        file_name: "PXL_20230809_203449253.LONG_EXPOSURE-02.ORIGINA.jpg",
        want: "matchNormal",
    },
    TestCase {
        json_name: "05yqt21kruxwwlhhgrwrdyb6chhwszi9bqmzu16w0 2.jp.json",
        file_name: "05yqt21kruxwwlhhgrwrdyb6chhwszi9bqmzu16w0 2.jpg",
        want: "matchNormal",
    },
    // Emoji filename: truncation at 46 UTF-16 code units
    TestCase {
        json_name: "😀😃😄😁😆😅😂🤣🥲☺️😊😇🙂🙃😉😌😍🥰😘😗😙😚😋.json",
        file_name: "😀😃😄😁😆😅😂🤣🥲☺️😊😇🙂🙃😉😌😍🥰😘😗😙😚😋😛.jpg",
        want: "matchNormal",
    },
    TestCase {
        json_name: "Backyard_ceremony_wedding_photography_xxxxxxx_(494).json",
        file_name: "Backyard_ceremony_wedding_photography_xxxxxxx_m(494).jpg",
        want: "matchNormal",
    },
    TestCase {
        json_name: "Backyard_ceremony_wedding_photography_xxxxxxx_(494).json",
        file_name: "Backyard_ceremony_wedding_photography_xxxxxxx_m(185).jpg",
        want: "",
    },
    // UUID suffix: single-char difference after truncation
    TestCase {
        json_name: "original_1d4caa6f-16c6-4c3d-901b-9387de10e528_.json",
        file_name: "original_1d4caa6f-16c6-4c3d-901b-9387de10e528_P.jpg",
        want: "matchNormal",
    },
    // Instagram short extension: "j" instead of "jpg"
    TestCase {
        json_name: "13039_327707840323_537645323_9470255_27214_n.j(1).json",
        file_name: "13039_327707840323_537645323_9470255_27214_n(1).jpg",
        want: "matchNormal",
    },
    // Snapchat truncation
    TestCase {
        json_name: "Screenshot_2024-08-31-00-53-48-647_com.snapcha.json",
        file_name: "Screenshot_2024-08-31-00-53-48-647_com.snapchat.jpg",
        want: "matchNormal",
    },

    // ===== Normal tests: supplemental-metadata =====
    TestCase {
        json_name: "20161105_170829.jpg.supplemental-metadata.json",
        file_name: "20161105_170829.jpg",
        want: "matchNormal",
    },
    TestCase {
        json_name: "Screenshot_20231027_123303_Facebook.jpg.supple.json",
        file_name: "Screenshot_20231027_123303_Facebook.jpg",
        want: "matchNormal",
    },
    TestCase {
        json_name: "Screenshot_20231027_123303_Facebook.jpg.supple(1).json",
        file_name: "Screenshot_20231027_123303_Facebook(1).jpg",
        want: "matchNormal",
    },
    TestCase {
        json_name: "MVIMG_20191230_232926.jpg.supplemental-metadat.json",
        file_name: "MVIMG_20191230_232926.jpg",
        want: "matchNormal",
    },
    TestCase {
        json_name: "Screenshot_20200301-161151.png.supplemental-me.json",
        file_name: "Screenshot_20200301-161151.png",
        want: "matchNormal",
    },
    TestCase {
        json_name: "MVIMG_20200207_134534~2.jpg.supplemental-metad.json",
        file_name: "MVIMG_20200207_134534~2.jpg",
        want: "matchNormal",
    },
    // Supplemental with index in different positions
    TestCase {
        json_name: "Scan35.jpg.supplemental-metadata(1).json",
        file_name: "Scan35(1).jpg",
        want: "matchNormal",
    },
    TestCase {
        json_name: "CLIP0001.AVI.supplemental-metadata(10).json",
        file_name: "CLIP0001(10).AVI",
        want: "matchNormal",
    },

    // ===== Edited name tests =====
    TestCase {
        json_name: "PXL_20220405_090123740.PORTRAIT.jpg.json",
        file_name: "PXL_20220405_090123740.PORTRAIT-modifié.jpg",
        want: "matchEditedName",
    },
    TestCase {
        json_name: "PXL_20220405_090123740.PORTRAIT.jpg.json",
        file_name: "PXL_20220405_090123741.PORTRAIT-modifié.jpg",
        want: "",
    },
    // Supplemental-metadata with edited media
    TestCase {
        json_name: "IMAG0061.JPG.supplemental-metadata.json",
        file_name: "IMAG0061-edited.JPG",
        want: "matchEditedName",
    },
    TestCase {
        json_name: "IMG-20230325-WA0122~2.jpg.supplemental-metadat.json",
        file_name: "IMG-20230325-WA0122~2-edited.jpg",
        want: "matchEditedName",
    },
    TestCase {
        json_name: "2234089303984509579.supplemental-metadata.json",
        file_name: "2234089303984509579-edited.jpg",
        want: "matchEditedName",
    },
    TestCase {
        json_name: "Screenshot_20231027_123303_Facebook.jpg.supple.json",
        file_name: "Screenshot_20231027_123303_Facebook-edited.jpg",
        want: "matchEditedName",
    },
    // Supplemental supple(1) with indexed media → matchNormal, not matchEditedName
    TestCase {
        json_name: "Screenshot_20231027_123303_Facebook.jpg.supple(1).json",
        file_name: "Screenshot_20231027_123303_Facebook(1).jpg",
        want: "matchNormal",
    },

    // ===== Forgotten duplicates tests =====
    TestCase {
        json_name: "original_1d4caa6f-16c6-4c3d-901b-9387de10e528_.json",
        file_name: "original_1d4caa6f-16c6-4c3d-901b-9387de10e528_P(1).jpg",
        want: "matchForgottenDuplicates",
    },
];

#[test]
fn all_go_test_cases() {
    for (i, tc) in ALL_CASES.iter().enumerate() {
        let winner = matching_matcher(tc.json_name, tc.file_name);
        assert_eq!(
            winner,
            tc.want,
            "case {}: json={:?} file={:?} — winner={:?} want={:?}",
            i,
            tc.json_name,
            tc.file_name,
            winner,
            tc.want
        );
    }
}

/// Run all 4 matchers in priority order and return the name of the first one
/// that matches. Returns "" if no matcher matches.
fn matching_matcher(json_name: &str, file_name: &str) -> &'static str {
    if matcher::match_fast_track(json_name, file_name) {
        return "matchFastTrack";
    }
    if matcher::match_normal(json_name, file_name) {
        return "matchNormal";
    }
    if matcher::match_forgotten_duplicates(json_name, file_name) {
        return "matchForgottenDuplicates";
    }
    if matcher::match_edited_name(json_name, file_name) {
        return "matchEditedName";
    }
    ""
}
