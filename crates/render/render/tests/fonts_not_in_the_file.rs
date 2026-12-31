//! Regression (`regressions/issue-letters-of-fonts-not-in-the-file`): text in a composite font the PDF
//! names and does not hold. Its codes are the numbers of that font's glyphs, which were taken for
//! glyphs of the substitute: other letters were drawn, and those the substitute lacks not at all. A test
//! binary of its own: the fonts are the process's.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kition_pdf_fonts::package;
use kition_pdf_render::{PageRenderer, RenderConfig, RenderRequest, RequestKind};

const DROID: &str = "droid-sans-fallback/DroidSansFallbackFull.ttf";
const GOTHIC: &str = "biz-udpgothic/BIZUDPGothic-Regular.ttf";
const ARIMO: &str = "arimo/Arimo-Variable.ttf";
const TINOS: &str = "tinos/Tinos-Regular.ttf";
const NANUM: &str = "nanum-gothic/NanumGothic-Regular.ttf";
const CELL: usize = 40;

/// The kit's fonts as a page has them, none of them here yet, for one test at a time.
fn no_font_came() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    package::fonts_from_package();
    one
}

/// Gives the engine what it asks for, from the kition-resources checkout `KITION_RESOURCES_DIR` names or
/// the one next to the repository (it is public, so a missing one fails the test).
fn give() -> Vec<String> {
    let dir = std::env::var_os("KITION_RESOURCES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../kition-resources")));
    let asked = package::wanted();
    for file in &asked {
        let path = dir.join("fonts").join(file);
        let bytes = std::fs::read(&path).unwrap_or_else(|error| {
            panic!("{}: {error}. Clone https://github.com/KitionAI/kition-resources next to this repository", path.display())
        });
        assert_eq!(package::add(file, bytes), 1, "{file}");
    }
    asked
}

/// The page that shows `glyphs`, each in a cell of its own, in the font `name` that the file does not
/// hold; `meaning` is its `ToUnicode` map.
fn page(name: &str, glyphs: &[u16], meaning: Option<&str>) -> Vec<u8> {
    let codes: String = glyphs.iter().map(|glyph| format!("{glyph:04X}")).collect();
    let text = format!("BT /F1 {CELL} Tf 0 10 Td <{codes}> Tj ET");
    let map: String = meaning
        .into_iter()
        .flat_map(|meaning| glyphs.iter().zip(meaning.chars()))
        .map(|(glyph, c)| {
            let units: String = c.encode_utf16(&mut [0; 2]).iter().map(|unit| format!("{unit:04X}")).collect();
            format!("1 beginbfchar <{glyph:04X}> <{units}> endbfchar\n")
        })
        .collect();
    let map = format!("begincmap 1 begincodespacerange <0000> <FFFF> endcodespacerange\n{map}endcmap");
    let to_unicode = if meaning.is_some() { "/ToUnicode 8 0 R" } else { "" };
    let pdf = format!(
        "%PDF-1.7
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} 50] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >> endobj
4 0 obj << /Length {length} >> stream\n{text}\nendstream endobj
5 0 obj << /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [6 0 R] {to_unicode} >> endobj
6 0 obj << /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >>
  /FontDescriptor 7 0 R /DW 1000 >> endobj
7 0 obj << /Type /FontDescriptor /FontName /{name} /Flags 4 /FontBBox [0 -200 1000 900] /ItalicAngle 0 /Ascent 900 /Descent -200 /CapHeight 700 /StemV 80 >> endobj
8 0 obj << /Length {map_length} >> stream\n{map}\nendstream endobj
trailer << /Root 1 0 R >>
%%EOF",
        width = glyphs.len() * CELL,
        length = text.len(),
        map_length = map.len(),
    );
    pdf.into_bytes()
}

/// The page's cells, each glyph's pixels: which of them are dark.
fn cells(pdf: Vec<u8>) -> Vec<Vec<bool>> {
    let mut renderer = PageRenderer::new(Arc::new(pdf), RenderConfig::default());
    let page = renderer.render(RenderRequest { page: 0, kind: RequestKind::Pixels, tile: None, scale: 1.0, tag: 0 });
    assert!(page.error.is_none(), "{:?}", page.error);
    let dark: Vec<bool> = page.rgba.as_chunks::<4>().0.iter().map(|pixel| pixel[0] < 128).collect();
    let width = page.width as usize;
    (0..width / CELL).map(|at| dark.chunks(width).flat_map(|row| row[at * CELL..(at + 1) * CELL].to_vec()).collect()).collect()
}

fn inked(cell: &[bool]) -> usize {
    cell.iter().filter(|dark| **dark).count()
}

/// The cell of a glyph that no face here has.
fn missing() -> Vec<bool> {
    let cell = cells(page("NoSuchFont", &[7], None)).remove(0);
    let at = |x: usize, y: usize| cell[y * CELL + x];
    assert!(at(3, 25) && at(36, 25) && at(20, 13) && at(20, 39), "a box");
    assert!(!at(20, 25) && inked(&cell) > 100, "with nothing in it");
    cell
}

/// How the common TrueType fonts number `text`'s glyphs.
fn numbers(text: &str) -> Vec<u16> {
    text.bytes().map(|byte| u16::from(byte) - 29).collect()
}

#[test]
fn latin_letters_with_a_to_unicode_map() {
    let _one = no_font_came();
    let glyphs: Vec<u16> = (900..916).collect();
    let drawn = cells(page("NoSuchFont", &glyphs, Some("Total 2025-01-30")));
    let box_ = missing();
    for (cell, c) in drawn.iter().zip("Total 2025-01-30".chars()) {
        assert!(*cell != box_ && (inked(cell) > 20) == (c != ' '), "{c}");
    }
    assert!(package::wanted().is_empty(), "the standard fonts have them");
}

#[test]
fn chinese_russian_polish_and_other_letters_with_a_to_unicode_map() {
    for (name, text, files) in [
        ("SimSun", "合计", vec![DROID]),
        ("MS-PGothic", "合計ひら", vec![GOTHIC]),
        ("Malgun", "한국어", vec![NANUM]),
        ("ArialMT", "СчётИ№", vec![ARIMO]),
        ("ArialMT", "Łódźżć", vec![ARIMO]),
        ("ArialMT", "ΩαβΆ", vec![ARIMO]),
        ("TimesNewRomanPSMT", "Счёт", vec![TINOS]),
        ("ArialMT", "Счёт合计", vec![DROID, ARIMO]),
    ] {
        let _one = no_font_came();
        let glyphs: Vec<u16> = (900..).take(text.chars().count()).collect();
        let pdf = page(name, &glyphs, Some(text));
        cells(pdf.clone());
        assert_eq!(give(), files, "{name} {text}");
        let drawn = cells(pdf);
        let box_ = missing();
        for (at, c) in text.chars().enumerate() {
            assert!(inked(&drawn[at]) > 40 && drawn[at] != box_, "{c} of {text} in {name}");
            assert!(!drawn[..at].contains(&drawn[at]), "{c} of {text} is a letter of its own");
        }
    }
}

#[test]
fn a_common_font_without_a_to_unicode_map_is_read_by_its_glyph_numbers() {
    let _one = no_font_came();
    let text = "Total 2025-01-30";
    for name in ["ArialMT", "Arial,Bold", "Arial-BoldItalicMT", "TimesNewRomanPSMT", "CourierNew", "Verdana-Bold", "TrebuchetMS-Italic"] {
        let glyphs = numbers(text);
        assert!(cells(page(name, &glyphs, None)) == cells(page(name, &glyphs, Some(text))), "{name}");
    }
    // Calibri numbers its glyphs in an order of its own.
    let glyphs = [100, 286, 400, 410, 3, 1006, 1004];
    assert!(cells(page("Calibri-Bold", &glyphs, None)) == cells(page("Calibri-Bold", &glyphs, Some("Test 20"))));
    assert!(package::wanted().is_empty());

    let glyphs = [587, 625, 634, 620, 651, 296];
    let pdf = page("ArialMT", &glyphs, None);
    cells(pdf.clone());
    assert_eq!(give(), [ARIMO]);
    assert!(cells(pdf) == cells(page("ArialMT", &glyphs, Some("Счёт№ź"))));
}

/// The predefined map of CIDs in the place of a `ToUnicode` map says nothing: it gives each code itself.
#[test]
fn a_map_of_cids_names_no_character() {
    let _one = no_font_came();
    let glyphs = numbers("Total 2025-01-30");
    let with_cids = |name: &str, glyphs: &[u16]| {
        let pdf = String::from_utf8(page(name, glyphs, Some(""))).unwrap();
        cells(pdf.replace("/ToUnicode 8 0 R", "/ToUnicode /Identity-H").into_bytes())
    };
    assert!(with_cids("ArialMT", &glyphs) == cells(page("ArialMT", &glyphs, None)));
    assert!(with_cids("ArialBlack,Bold", &[227])[0] == missing(), "a glyph this font is not known to number");
    let codes: Vec<u16> = "Total".bytes().map(u16::from).collect();
    assert!(with_cids("NoSuchFont", &codes) == cells(page("NoSuchFont", &codes, Some("Total"))), "all there is to go by");
}

/// Damage in what a `ToUnicode` map says of itself leaves the characters it names (`regressions/issue-glyphs-of-cut-fonts`).
#[test]
fn a_map_with_a_damaged_header_still_names_its_characters() {
    let _one = no_font_came();
    let sound = page("NoSuchFont", &[901, 902], Some("Hi"));
    let damaged = String::from_utf8(sound.clone()).unwrap().replace("begincmap", "/A> def  ").into_bytes();
    assert_eq!(damaged.len(), sound.len());
    assert!(cells(damaged) == cells(sound));
}

/// What a glyph is that nothing in the file says is not guessed.
#[test]
fn an_unknown_glyph_is_a_box_and_no_other_letter() {
    let _one = no_font_came();
    let box_ = missing();
    for name in ["NoSuchFont", "Wingdings-Regular", "ArialUnicodeMS"] {
        assert!(cells(page(name, &numbers("Total"), None)).iter().all(|cell| *cell == box_), "{name}");
    }
    // Verdana numbers its Cyrillic another way than Arial.
    assert!(cells(page("Verdana", &[587, 60_000], None)).iter().all(|cell| *cell == box_));
    assert!(cells(page("ArialMT", &[901], Some("\u{E123}")))[0] == box_, "a private character");
    assert!(package::wanted().is_empty());
    for nothing in ["\u{A0}", "\u{3000}", "\u{200B}", "\u{AD}"] {
        assert_eq!(inked(&cells(page("ArialMT", &[901], Some(nothing)))[0]), 0, "{nothing:?} shows nothing");
    }
    // A font file that could not be read is done without.
    let pdf = page("SimSun", &[901], Some("合"));
    cells(pdf.clone());
    assert_eq!(package::add(DROID, Vec::new()), 0);
    for file in [GOTHIC, "biz-udmincho/BIZUDMincho-Regular.ttf", "shippori-mincho/ShipporiMincho-Regular.ttf", NANUM] {
        package::add(file, Vec::new());
    }
    assert!(cells(pdf)[0] == box_);
}
