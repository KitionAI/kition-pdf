//! The fonts that are files of the kit (Kition platform E9c), which its host brings: Droid Sans
//! Fallback for the Chinese text no other face has, the Japanese faces, Noto Sans Arabic, and the faces
//! that only stand in for a font a page names and does not hold (Arimo, Tinos, Nanum Gothic). The
//! engine knows which characters each has before a file is there, and asks for one once a text or a
//! page's own font needs it ([`wanted`]). Text is written into the file while a command runs, so what a
//! command writes is looked through before it does ([`want_for`]).
//!
//! A page is drawn before that too, for the person who reads it: the characters it needs of a face still to come are
//! drawn with a font of the system ([`interim_text`], [`drawn_with`]). Nothing is written with those.
//!
//! A page and the headless program draw with these. A test that runs the engine in its own process
//! has the faces it adds, and those of [`crate::KITION_FONTS`], until [`fonts_from_package`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kition_fontbook::interim::InterimText;
use kition_fontbook::kition_fonts::{
    ARIMO_VARIABLE, BIZUD_MINCHO_REGULAR, BIZUDP_GOTHIC_REGULAR, DROID_SANS_FALLBACK_FULL, NANUM_GOTHIC_REGULAR, NOTO_SANS_ARABIC_VARIABLE,
    SHIPPORI_MINCHO_REGULAR, TINOS_REGULAR,
};
use kition_fontbook::{Package, PackagedFont};
use skrifa::FontRef;

use crate::{KitionFont, face_for, is_japanese, win_ansi_encodable};

const FACES: usize = 8;
/// The place of Droid Sans Fallback, the Chinese face, among them.
const CHINESE: usize = 4;
/// From here on, the faces no text is written with: they draw a page's own text ([`crate::stand_in_for`]).
const DRAWS_ONLY: usize = 5;
static PACKAGE: [&PackagedFont; FACES] = [
    &BIZUDP_GOTHIC_REGULAR,
    &BIZUD_MINCHO_REGULAR,
    &NOTO_SANS_ARABIC_VARIABLE,
    &SHIPPORI_MINCHO_REGULAR,
    &DROID_SANS_FALLBACK_FULL,
    &ARIMO_VARIABLE,
    &TINOS_REGULAR,
    &NANUM_GOTHIC_REGULAR,
];
/// The faces before their files came: what each is for, and no bytes to draw with.
static TO_COME: [KitionFont; FACES] = [
    to_come(&BIZUDP_GOTHIC_REGULAR, &["Jpan"]),
    to_come(&BIZUD_MINCHO_REGULAR, &["Jpan"]),
    to_come(&NOTO_SANS_ARABIC_VARIABLE, &["Arab"]),
    to_come(&SHIPPORI_MINCHO_REGULAR, &["Jpan"]),
    to_come(&DROID_SANS_FALLBACK_FULL, &["Latn", "Cyrl", "Grek", "Hans", "Hant", "Jpan"]),
    to_come(&ARIMO_VARIABLE, &["Latn", "Cyrl", "Grek"]),
    to_come(&TINOS_REGULAR, &["Latn", "Cyrl", "Grek"]),
    to_come(&NANUM_GOTHIC_REGULAR, &["Kore"]),
];
static STATE: Mutex<State> = Mutex::new(State::NEW);
/// Whether the engine's fonts are files its host brings: in a page and in the headless program.
static IN_USE: AtomicBool = AtomicBool::new(cfg!(target_arch = "wasm32"));

const fn to_come(font: &'static PackagedFont, scripts: &'static [&'static str]) -> KitionFont {
    KitionFont { family: font.family, style: font.style, scripts, bytes: &[] }
}

struct State {
    files: Package,
    /// Each face, or its place in [`TO_COME`]; `None` once its file could not be read.
    faces: [Option<&'static KitionFont>; FACES],
    /// How often characters were drawn for a face still to come.
    drawn: usize,
}

impl State {
    const NEW: Self = Self {
        files: Package::new(&PACKAGE),
        faces: [
            Some(&TO_COME[0]),
            Some(&TO_COME[1]),
            Some(&TO_COME[2]),
            Some(&TO_COME[3]),
            Some(&TO_COME[4]),
            Some(&TO_COME[5]),
            Some(&TO_COME[6]),
            Some(&TO_COME[7]),
        ],
        drawn: 0,
    };
}

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the engine's fonts are files its host brings.
pub fn in_use() -> bool {
    IN_USE.load(Ordering::Relaxed)
}

/// The faces for Japanese and Arabic, each perhaps still to come ([`is_to_come`]).
pub(crate) fn faces() -> Vec<&'static KitionFont> {
    state().faces.iter().take(DRAWS_ONLY).enumerate().filter(|(at, _)| *at != CHINESE).filter_map(|(_, face)| *face).collect()
}

/// Every face, each perhaps still to come; none in a process that has the fonts it is given.
pub(crate) fn every() -> Vec<&'static KitionFont> {
    if in_use() { state().faces.iter().copied().flatten().collect() } else { Vec::new() }
}

/// The Chinese face, perhaps still to come; `None` in a process that has the fonts it is given.
pub(crate) fn chinese() -> Option<&'static KitionFont> {
    if in_use() { state().faces.get(CHINESE).copied().flatten() } else { None }
}

/// Whether `face` is one of these, here or still to come.
pub(crate) fn has(face: &KitionFont) -> bool {
    in_use() && state().faces.iter().flatten().any(|known| std::ptr::eq(*known, face))
}

fn place_to_come(face: &KitionFont) -> Option<usize> {
    TO_COME.iter().position(|known| std::ptr::eq(known, face))
}

/// Whether the file of `face` is still to come: it can be asked for, not drawn with.
pub(crate) fn is_to_come(face: &KitionFont) -> bool {
    place_to_come(face).is_some()
}

/// Whether `face`, still to come, has a glyph for `c`.
pub(crate) fn will_cover(face: &KitionFont, c: char) -> bool {
    place_to_come(face).and_then(|at| PACKAGE.get(at)).is_some_and(|font| font.covers(c))
}

/// `face` when it can be drawn with. One still to come is asked for, and there is none until then.
pub fn ready(face: &KitionFont) -> Option<&KitionFont> {
    let Some(at) = place_to_come(face) else { return Some(face) };
    state().files.want(at);
    None
}

/// The face that stands in for a font of a Chinese character collection (Adobe-GB1, Adobe-CNS1), and
/// for a Japanese one until its own has come, that a PDF names and does not embed. `None` until its
/// file came, which this asks for.
pub fn cjk_stand_in() -> Option<&'static KitionFont> {
    ready(chinese()?)
}

/// Whether a file is still to come; false in a process that has the fonts it is given.
pub fn awaits() -> bool {
    in_use() && state().faces.iter().flatten().any(|face| is_to_come(face))
}

/// How often something to draw pages with came: a file, or characters drawn until it did.
pub fn came() -> usize {
    if !in_use() {
        return 0;
    }
    let state = state();
    state.faces.iter().flatten().filter(|face| !is_to_come(face)).count() + state.drawn
}

/// `text` is on a page that is shown: the faces asked for and still to come draw the characters it has of theirs, and
/// until then a font of the system does ([`interim_text`]).
pub fn want_text(text: &str) {
    let files = &mut state().files;
    let wanted = files.wanted();
    for (at, font) in PACKAGE.iter().enumerate().filter(|(_, font)| wanted.contains(&font.file)) {
        files.want_text(at, font.weight, text.chars());
    }
}

/// The characters to draw with a font of the system until their faces came (engine contract E9c).
pub fn interim_text() -> Vec<InterimText> {
    state().files.interim_text()
}

/// Takes characters drawn for `file` with a font of the system. Answers whether it took any.
pub fn add_interim_glyphs(file: &str, weight: u16, glyphs: &[i32]) -> bool {
    let mut state = state();
    let added = state.files.add_interim(file, weight, glyphs).is_some();
    state.drawn += usize::from(added);
    added
}

/// The font file a page is drawn with for `face`: its own, or until that came, which this asks for, the characters
/// drawn for it. For the screen alone: text is written with [`ready`].
pub fn drawn_with(face: &'static KitionFont) -> Option<Arc<dyn AsRef<[u8]> + Send + Sync>> {
    if let Some(face) = ready(face) {
        return Some(Arc::new(face.bytes));
    }
    let at = place_to_come(face)?;
    Some(state().files.interim(at, PACKAGE.get(at)?.weight)?)
}

/// The Chinese face, for a page that names a font of a Chinese character collection and does not embed it, as
/// [`drawn_with`] has it.
pub fn chinese_drawn_with() -> Option<Arc<dyn AsRef<[u8]> + Send + Sync>> {
    drawn_with(chinese()?)
}

/// The files that text needs and that have not come, by name.
pub fn wanted() -> Vec<String> {
    state().files.wanted().into_iter().map(str::to_owned).collect()
}

/// The families of the files [`wanted`].
pub fn wanted_families() -> Vec<&'static str> {
    let state = state();
    let wanted = state.files.wanted();
    PACKAGE.iter().filter(|font| wanted.contains(&font.file)).map(|font| font.family).collect()
}

/// Asks for the files `texts`, written into a page together, take a character from, and for a font one
/// of them is the name of.
pub fn want_for(texts: &[&str]) {
    if !awaits() {
        return;
    }
    for (face, font) in TO_COME.iter().zip(PACKAGE).take(DRAWS_ONLY) {
        if texts.iter().any(|text| font.is_named(text)) {
            ready(face);
        }
    }
    // Text beside Japanese text may be drawn as Japanese, by the Japanese faces.
    let japanese = texts.iter().any(|text| is_japanese(text));
    for c in texts.iter().flat_map(|text| text.chars()).filter(|c| !win_ansi_encodable(*c) && !c.is_control()) {
        face_for(c, false);
        if japanese {
            face_for(c, true);
        }
    }
}

/// Adds a file of the kit; `bytes` is empty when it could not be read, and the engine does without it
/// then. Answers how many faces it added.
pub fn add(file: &str, bytes: Vec<u8>) -> usize {
    let mut state = state();
    let Some(at) = state.files.settle(file) else { return 0 };
    let (Some(face), Some(known)) = (state.faces.get_mut(at), TO_COME.get(at)) else { return 0 };
    if FontRef::new(&bytes).is_err() {
        *face = None;
        return 0;
    }
    // It lives as long as the process, as every document face does.
    let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    *face = Some(Box::leak(Box::new(KitionFont { family: known.family, style: known.style, scripts: known.scripts, bytes })));
    1
}

/// This process draws with the kit's own font files, which its host brings when text needs one: the
/// headless program calls it when it starts. A page does without. Files that came before are to come again.
pub fn fonts_from_package() {
    *state() = State::NEW;
    IN_USE.store(true, Ordering::Relaxed);
}
