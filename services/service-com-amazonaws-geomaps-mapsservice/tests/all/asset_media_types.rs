// SPDX-License-Identifier: CC0-1.0

//! The media type every map asset is served with.
//!
//! The rule these cases pin, over the whole set of addresses the two asset
//! operations answer rather than over one recorded request: a response
//! announces the media type the MODEL documents for the document it carries,
//! and announces the same one for every address that carries that document.
//!
//! * `GetGlyphs` serves a glyph range addressed by the modelled
//!   `FontUnicodeRange` pattern (`^[0-9]+-[0-9]+\.pbf$`), for any font stack;
//!   `GetGlyphsResponse$Blob` is "the Glyph, as a binary blob", so every range
//!   is announced under the asset bucket's generic object media type;
//! * `GetSprites` serves either of a sheet's two paired files, selected by the
//!   modelled `FileName` pattern (`^sprites(@2x)?\.(png|json)$`), and
//!   `GetSpritesResponse$Blob` is "the body of the sprite sheet or JSON offset
//!   file (image/png or application/json, depending on input)", so the file name
//!   that chooses the document also chooses the media type;
//! * each of those bodies is still the document it is — the glyph protobuf
//!   decodes, the `.png` body carries the PNG signature and the `.json` body
//!   parses as JSON;
//! * the other side of the rule: a body this service COMPUTES from the request —
//!   a style descriptor, a tile, a static map — keeps the media type of its own
//!   catalog record.
//!
//! Both asset operations serve an object of the asset bucket, so the
//! object-store delivery headers are checked here too: the media type a
//! response announces cannot cost it its delivery headers.

use prost::Message as _;
use service_com_amazonaws_geomaps_mapsservice::state::glyph_pbf::Glyphs;
use service_com_amazonaws_geomaps_mapsservice::state::{
    ColorSchemeKind, MapStyleKind, VariantKind,
};

use crate::map_assets::{assert_ok, glyph_address, header, stored_asset_media_type, Emulator};

/// The media type a glyph range — a binary blob, per its own modelled
/// documentation — is delivered under. Written out here rather than read from
/// state, so these cases pin the spelling a client reads off the wire.
const ASSET_MEDIA_TYPE: &str = "binary/octet-stream";

/// The media type each of a sheet's two paired files is announced under, keyed
/// by the extension of the modelled `FileName` that selects it — the two
/// `GetSpritesResponse$Blob` documents.
const SPRITE_MEDIA_TYPES: &[(&str, &str)] = &[("png", "image/png"), ("json", "application/json")];

/// Every (font stack, codepoint range) `GetGlyphs` answers for in these cases.
///
/// Rows: a published stack, a second published stack with other metrics, a
/// comma-separated fallback LIST, a stack the catalog does not publish at all,
/// and a stack whose name needs escaping — each at a different 256-codepoint
/// range, including the first and the last range of the Basic Multilingual
/// Plane. The media type is the same in every row, which is the point: it is a
/// function of where the asset is stored, not of the stack or the range.
const GLYPH_CASES: &[(&str, u32, u32)] = &[
    ("Amazon Ember Regular", 0, 255),
    ("Amazon Ember Bold", 256, 511),
    ("Amazon Ember Condensed RC Regular", 3072, 3327),
    ("Amazon Ember Bold,Noto Sans Bold", 7680, 7935),
    ("Not A Published Font", 65280, 65535),
];

/// The first range of the Basic Multilingual Plane, which is the one that
/// carries the Latin letters.
const LATIN_RANGE: (u32, u32) = (0, 255);

/// The font stacks the glyph cases are driven over: every stack the CATALOG
/// publishes — read from state, so a stack published later is covered without
/// editing a list here — plus a stack it publishes none of and a fallback LIST,
/// both of which `GetGlyphs` answers from the fallback metrics because it models
/// no error to refuse them with.
fn glyph_stacks(emulator: &Emulator) -> Vec<String> {
    let mut stacks: Vec<String> = {
        let catalog = emulator.catalog();
        let catalog = catalog.lock();
        catalog.fonts.keys().cloned().collect()
    };
    assert!(
        stacks.len() > 1,
        "case \"catalog\": the catalog must publish font stacks to serve glyphs for, \
         got {stacks:?}"
    );
    stacks.push("Not A Published Font".to_string());
    stacks.push("Not A Published Font,Noto Sans Regular".to_string());
    stacks
}

/// The two files of a sheet, at both pixel ratios the modelled `FileName`
/// pattern admits — so the rule is pinned across the EXTENSION as well as the
/// pixel ratio that shares the name with it.
const SPRITE_FILES: &[&str] = &[
    "sprites.png",
    "sprites@2x.png",
    "sprites.json",
    "sprites@2x.json",
];

/// The first eight bytes of every PNG document
/// (<https://www.w3.org/TR/png/#5PNG-file-signature>), which is what tells a
/// client the sheet is a PNG now that the header does not.
const PNG_SIGNATURE: &[u8] = &[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

/// The catalog states ONE media type for the objects of the asset bucket whose
/// document the model does not name, and it is the generic object type — the
/// spelling the glyph cases below check the wire against, read here through the
/// helper `map_assets.rs` owns so the wire is checked against state and not
/// against a second copy of it.
#[tokio::test]
async fn the_catalog_states_one_media_type_for_every_stored_asset() {
    let emulator = Emulator::new();
    let stored = stored_asset_media_type(&emulator);
    assert_eq!(
        stored, ASSET_MEDIA_TYPE,
        "case \"catalog\": a stored asset must be delivered as {ASSET_MEDIA_TYPE}, got {stored:?}"
    );
}

#[tokio::test]
async fn every_glyph_range_is_delivered_as_a_stored_object() {
    let emulator = Emulator::new();
    let stored = stored_asset_media_type(&emulator);
    // The rows spelled out above, and every stack the catalog publishes at the
    // first range of the plane.
    let cases: Vec<(String, u32, u32)> = GLYPH_CASES
        .iter()
        .map(|(stack, start, end)| ((*stack).to_string(), *start, *end))
        .chain(
            glyph_stacks(&emulator)
                .into_iter()
                .map(|stack| (stack, LATIN_RANGE.0, LATIN_RANGE.1)),
        )
        .collect();
    for (stack, start, end) in cases {
        let case = format!("{stack} {start}-{end}");
        let response = emulator.get(&glyph_address(&stack, start, end)).await;
        assert_ok(&case, &response);
        let actual = header(&response, "content-type");
        assert_eq!(
            actual, stored,
            "case {case:?}: a glyph range is announced from the catalog, expected {stored}, \
             got {actual:?}"
        );
        assert_eq!(
            actual, ASSET_MEDIA_TYPE,
            "case {case:?}: a glyph range is announced as {ASSET_MEDIA_TYPE}, got {actual:?}"
        );
        // The format the header does NOT announce is still in the body, and the
        // body is the stack and the range the request named.
        let decoded = Glyphs::decode(response.body().as_ref())
            .unwrap_or_else(|error| panic!("case {case:?}: body must be a glyph range: {error}"));
        assert_eq!(
            decoded.stacks.len(),
            1,
            "case {case:?}: a range carries exactly one font stack, got {}",
            decoded.stacks.len()
        );
        let entry = &decoded.stacks[0];
        assert_eq!(
            entry.name, stack,
            "case {case:?}: the stack must be the one requested, got {:?}",
            entry.name
        );
        assert_eq!(
            entry.range,
            format!("{start}-{end}"),
            "case {case:?}: the range must be the one requested, got {:?}",
            entry.range
        );
        assert!(
            !entry.glyphs.is_empty(),
            "case {case:?}: a range must carry glyphs"
        );
        for glyph in &entry.glyphs {
            assert!(
                (start..=end).contains(&glyph.id),
                "case {case:?}: glyph {} is outside the range requested",
                glyph.id
            );
        }
        let etag = header(&response, "etag");
        assert!(
            !etag.is_empty(),
            "case {case:?}: a glyph range must report an ETag, got {etag:?}"
        );
        // The same response is still an object of the asset bucket.
        assert!(
            !header(&response, "x-amz-version-id").is_empty(),
            "case {case:?}: a glyph range must still report the object version it came from"
        );
        assert!(
            !header(&response, "x-amz-server-side-encryption").is_empty(),
            "case {case:?}: a glyph range must still report how the bucket encrypts it"
        );
    }
}

/// The glyph a Latin range is asked for by name: codepoint 65 is 'A', which the
/// first range of the plane must carry with a bitmap and real metrics —
/// whichever stack it was asked for, the catalog's own or a fallback one.
#[tokio::test]
async fn a_latin_glyph_range_carries_its_glyphs_with_metrics() {
    let emulator = Emulator::new();
    let (start, end) = LATIN_RANGE;
    for stack in glyph_stacks(&emulator) {
        let case = format!("{stack} {start}-{end}");
        let response = emulator.get(&glyph_address(&stack, start, end)).await;
        assert_ok(&case, &response);
        let decoded = Glyphs::decode(response.body().as_ref())
            .unwrap_or_else(|error| panic!("case {case:?}: body must be a glyph range: {error}"));
        let stack_entry = &decoded.stacks[0];
        assert_eq!(
            stack_entry.range,
            format!("{start}-{end}"),
            "case {case:?}: the stack must report the range requested, got {:?}",
            stack_entry.range
        );
        let letter_a = stack_entry
            .glyphs
            .iter()
            .find(|glyph| glyph.id == 65)
            .unwrap_or_else(|| panic!("case {case:?}: the {start}-{end} range must carry glyph 65"));
        assert!(
            letter_a.width > 0 && letter_a.height > 0,
            "case {case:?}: glyph 65 must have a non-zero box, got {}x{}",
            letter_a.width,
            letter_a.height
        );
        assert!(
            letter_a.bitmap.as_ref().is_some_and(|sdf| !sdf.is_empty()),
            "case {case:?}: glyph 65 must carry an SDF bitmap"
        );
    }
}

/// Each of a sheet's two paired files is announced under the media type its own
/// document has, and still carries the object-store delivery headers.
#[tokio::test]
async fn every_sprite_file_is_delivered_as_a_stored_object() {
    let emulator = Emulator::new();
    for style in MapStyleKind::ALL {
        for scheme in ColorSchemeKind::ALL {
            for variant in VariantKind::ALL {
                for file in SPRITE_FILES {
                    let path = format!(
                        "/v2/styles/{}/{}/{}/sprites/{file}",
                        style.as_wire(),
                        scheme.as_wire(),
                        variant.as_wire()
                    );
                    let response = emulator.get(&path).await;
                    assert_ok(&path, &response);
                    let extension = file.rsplit('.').next().unwrap_or_default();
                    let expected = SPRITE_MEDIA_TYPES
                        .iter()
                        .find(|(suffix, _)| *suffix == extension)
                        .map(|(_, media_type)| *media_type)
                        .unwrap_or_else(|| panic!("case {path:?}: no media type for {extension}"));
                    let actual = header(&response, "content-type");
                    assert_eq!(
                        actual, expected,
                        "case {path:?}: a sprite file is announced as {expected}, got {actual:?}"
                    );
                    // The body really is the document the header announces.
                    if file.ends_with(".png") {
                        assert_eq!(
                            response.body().get(..PNG_SIGNATURE.len()),
                            Some(PNG_SIGNATURE),
                            "case {path:?}: the sheet's body must open with the PNG signature"
                        );
                    } else {
                        let index: serde_json::Value =
                            serde_json::from_slice(response.body()).unwrap_or_else(|error| {
                                panic!("case {path:?}: the index's body must be JSON: {error}")
                            });
                        assert!(
                            index.as_object().is_some_and(|entries| !entries.is_empty()),
                            "case {path:?}: the index must describe at least one icon"
                        );
                    }
                    assert!(
                        !header(&response, "x-amz-version-id").is_empty(),
                        "case {path:?}: a sprite file must still report the object version it \
                         came from"
                    );
                    assert!(
                        !header(&response, "x-amz-server-side-encryption").is_empty(),
                        "case {path:?}: a sprite file must still report how the bucket encrypts it"
                    );
                }
            }
        }
    }
}

/// The two paired files of ONE sheet are announced DIFFERENTLY: the modelled
/// `FileName` chooses which document is served, and each document has its own
/// media type, so the extension changes the body AND the header while the pixel
/// ratio that shares the `FileName` with it changes only the body.
///
/// This is the discriminating half of the rule: a response that announced the
/// sheet and its index alike would be announcing the bucket rather than the
/// document the model says the body is.
#[tokio::test]
async fn a_sheets_two_paired_files_are_announced_by_their_document() {
    let emulator = Emulator::new();
    for style in MapStyleKind::ALL {
        for scheme in ColorSchemeKind::ALL {
            for variant in VariantKind::ALL {
                // Rows: both pixel ratios the modelled `FileName` admits, each
                // read as the pair of files that ratio names.
                for ratio in ["sprites", "sprites@2x"] {
                    let address = |extension: &str| {
                        format!(
                            "/v2/styles/{}/{}/{}/sprites/{ratio}.{extension}",
                            style.as_wire(),
                            scheme.as_wire(),
                            variant.as_wire()
                        )
                    };
                    let sheet_path = address("png");
                    let index_path = address("json");
                    let sheet = emulator.get(&sheet_path).await;
                    let index = emulator.get(&index_path).await;
                    assert_ok(&sheet_path, &sheet);
                    assert_ok(&index_path, &index);
                    let sheet_type = header(&sheet, "content-type");
                    let index_type = header(&index, "content-type");
                    assert_eq!(
                        sheet_type, "image/png",
                        "case {sheet_path:?}: expected image/png, got {sheet_type:?}"
                    );
                    assert_eq!(
                        index_type, "application/json",
                        "case {index_path:?}: expected application/json, got {index_type:?}"
                    );
                    assert_ne!(
                        sheet_type, index_type,
                        "case {sheet_path:?}: the two paired files are two documents, so they \
                         are announced apart, got {sheet_type:?} and {index_type:?}"
                    );
                    // They are two different documents in the body as well.
                    assert_ne!(
                        sheet.body(),
                        index.body(),
                        "case {sheet_path:?}: the sheet and its index are two documents"
                    );
                }
            }
        }
    }
}

/// The other side of the rule: a body this service computes from the request is
/// NOT an object of the asset bucket, so it is announced under the media type
/// its own catalog record states for that document — which is how a client tells
/// a tile from a static map from a style descriptor.
#[tokio::test]
async fn a_computed_body_keeps_its_own_media_type() {
    let emulator = Emulator::new();
    // Rows: every operation whose body this service builds, with the media type
    // its own catalog record declares.
    let computed: Vec<(String, String)> = {
        let catalog = emulator.catalog();
        let catalog = catalog.lock();
        let mut rows = vec![
            (
                "/v2/styles/Standard/descriptor".to_string(),
                catalog
                    .styles
                    .get(&(MapStyleKind::Standard, ColorSchemeKind::Light))
                    .expect("the catalog publishes the Standard Light style")
                    .content_type
                    .clone(),
            ),
            (
                "/v2/static/map?width=256&height=256&center=0,0&zoom=4".to_string(),
                catalog.static_maps.content_type.clone(),
            ),
        ];
        for (id, record) in &catalog.tilesets {
            rows.push((format!("/v2/tiles/{id}/4/5/6"), record.content_type.clone()));
        }
        rows
    };

    let stored = stored_asset_media_type(&emulator);
    for (path, expected) in computed {
        let response = emulator.get(&path).await;
        assert_ok(&path, &response);
        let actual = header(&response, "content-type");
        assert_eq!(
            actual, expected,
            "case {path:?}: a computed body keeps its own media type, expected {expected}, \
             got {actual:?}"
        );
        assert_ne!(
            actual, stored,
            "case {path:?}: a computed body is not an object of the asset bucket, so it is not \
             announced as one, got {actual:?}"
        );
    }
}
