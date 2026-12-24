//! The font that is a file of the kit's package in a page (Kition platform E9c): Droid Sans
//! Fallback, for the Chinese and Japanese text no other face has. The engine knows which characters
//! it has before the file is there, and asks for it once a text or a page's own font needs it
//! ([`wanted`]). Text is written into the file while a command runs, so what a command writes is
//! looked through before it does ([`want_for`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use kition_fontbook::kition_fonts::DROID_SANS_FALLBACK_FULL;
use kition_fontbook::{Package, PackagedFont};
use skrifa::FontRef;

use crate::{KitionFont, face_for, is_japanese, win_ansi_encodable};

static PACKAGE: [&PackagedFont; 1] = [&DROID_SANS_FALLBACK_FULL];
/// The face before its file came: what it is for, and no bytes to draw with.
static TO_COME: KitionFont = KitionFont {
    family: DROID_SANS_FALLBACK_FULL.family,
    style: DROID_SANS_FALLBACK_FULL.style,
    scripts: &["Latn", "Cyrl", "Grek", "Hans", "Hant", "Jpan"],
    bytes: &[],
};
static STATE: Mutex<State> = Mutex::new(State { files: Package::new(&PACKAGE), face: Some(&TO_COME) });
/// Whether the engine's fonts are files of a package: in a page.
static IN_USE: AtomicBool = AtomicBool::new(cfg!(target_arch = "wasm32"));

struct State {
    files: Package,
    /// The face, or [`TO_COME`]; `None` once its file could not be read.
    face: Option<&'static KitionFont>,
}

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The package's face, perhaps still to come ([`is_to_come`]); `None` in a process without a package.
pub(crate) fn face() -> Option<&'static KitionFont> {
    if IN_USE.load(Ordering::Relaxed) { state().face } else { None }
}

/// Whether `face` is the package's before its file came: it can be asked for, not drawn with.
pub(crate) fn is_to_come(face: &KitionFont) -> bool {
    std::ptr::eq(face, &TO_COME)
}

/// Whether the package's face, still to come, has a glyph for `c`.
pub(crate) fn will_cover(c: char) -> bool {
    DROID_SANS_FALLBACK_FULL.covers(c)
}

/// The face is needed: its file is asked for, unless it came.
pub(crate) fn want() {
    state().files.want(0);
}

/// The face that stands in for a font of a Chinese or Japanese character collection
/// (Adobe-GB1, Adobe-CNS1, Adobe-Japan1) that a PDF names and does not embed. `None` until its
/// file came, which this asks for.
pub fn cjk_stand_in() -> Option<&'static KitionFont> {
    let face = face()?;
    if is_to_come(face) {
        want();
        return None;
    }
    Some(face)
}

/// Whether the package's file is still to come; false in a process without a package.
pub fn awaits() -> bool {
    face().is_some_and(is_to_come)
}

/// Whether the package's file came.
pub fn came() -> bool {
    face().is_some_and(|face| !is_to_come(face))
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

/// Asks for the file if `texts`, written into a page together, take a character from it, or one of
/// them is the font's name.
pub fn want_for(texts: &[&str]) {
    if !awaits() {
        return;
    }
    if texts.iter().any(|text| DROID_SANS_FALLBACK_FULL.is_named(text)) {
        want();
    }
    // Text beside Japanese text may be drawn as Japanese, by the Japanese faces a build has.
    let japanese = texts.iter().any(|text| is_japanese(text));
    for c in texts.iter().flat_map(|text| text.chars()).filter(|c| !win_ansi_encodable(*c) && !c.is_control()) {
        face_for(c, false);
        if japanese {
            face_for(c, true);
        }
    }
}

/// Adds a file of the package; `bytes` is empty when it could not be read, and the engine does
/// without it then. Answers how many faces it added.
pub fn add(file: &str, bytes: Vec<u8>) -> usize {
    let mut state = state();
    if state.files.settle(file).is_none() {
        return 0;
    }
    if FontRef::new(&bytes).is_err() {
        state.face = None;
        return 0;
    }
    // It lives as long as the process, as every document face does.
    let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    state.face = Some(Box::leak(Box::new(KitionFont { family: TO_COME.family, style: TO_COME.style, scripts: TO_COME.scripts, bytes })));
    1
}

/// Has this process use the font a page has: the package's, as a file still to come. For the tests.
#[doc(hidden)]
pub fn as_in_a_page() {
    *state() = State { files: Package::new(&PACKAGE), face: Some(&TO_COME) };
    IN_USE.store(true, Ordering::Relaxed);
}
