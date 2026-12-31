# kition-pdf-fonts

Layer L2. Font helpers for the appearance streams Kition PDF generates (comments, form fields).

Today it holds what generated appearances need without a font program:

- `helvetica_width`: an approximation of Helvetica's proportions by character class. No metrics
  file or font program from any vendor is bundled; widths are Kition PDF's own estimates, good
  enough for line breaking and alignment, not for typesetting.
- `wrap`: greedy line breaking with that measure (paragraphs on newlines, long words split).
- `win_ansi`: Unicode → WinAnsiEncoding bytes (`?` for characters it can't represent), and
  `literal` to write bytes as a PDF literal string.
- `Signs`: what the codes and glyph names of Symbol and ZapfDingbats mean, the two standard fonts whose
  encoding is their own. Where the file has a program for such a font, the program says which glyph a
  code is.
- `type3_font`: a Type 3 font drawn from a document face's glyph outlines, with a ToUnicode map,
  holding only the characters given (at most `TYPE3_GLYPHS`): how added page text and form-field
  appearances draw what the standard fonts can't (Chinese in a Helvetica field, say).
- `Outlined`: plans which characters of an appearance's text a WinAnsi font can't draw, finds a
  document face for each, shows the text in runs (the host font's, and Type 3 fonts of those
  glyphs) and writes the Type 3 fonts; form-field and text-box (FreeText comment) appearances
  share it.
- `undrawn`: what is drawn as `?` because no font here has it. Whoever draws a text notes it
  (`note`), whoever runs an edit takes it (`during`) and tells it (`name`). It is in no file.

The faces that draw Chinese, Japanese and Arabic come from
[kition-resources](https://github.com/KitionAI/kition-resources) and are compiled into nothing. In a page and in
the headless program (`fonts_from_package`) they are files of the kit, which its host brings once a text
or a page's own font needs one (`src/package.rs`, kition-base engine contract E9c; `kit.json`
`resources`): Droid Sans Fallback for Chinese, BIZ UDPGothic, BIZ UDMincho and Shippori Mincho for
Japanese, Noto Sans Arabic for Arabic. Arimo, Tinos and Nanum Gothic only stand in for a font a page
names and does not hold (`stand_in_for`), where the standard fonts lack its letters: Russian, Greek,
Central European, Korean. No text is written with them. The engine knows which characters each has before its file is
there (`kition_fontbook::kition_fonts`).

This crate's tests, and those of the crates that turn on its feature `testing`, draw with the faces of
the checkout `KITION_RESOURCES_DIR` names: its Japanese, Arabic and Telugu ones (manifest scripts `Jpan`,
`Arab` or `Telu`, and not `Hans` or `Hant`), as `KITION_FONTS`. Its Chinese, Latin and emoji faces are
those a test adds (`add_document_font`): with Arimo always there, every Helvetica text item would be
drawn as Type 3 outlines. A face that covers Chinese (Droid Sans Fallback) draws Han characters in their
Chinese forms, so it is not used as a Japanese face either. The other way round, a Japanese face draws
only Japanese text: `face_for(c, japanese)`, the face page text falls back to, offers it only for text
that `is_japanese` (has kana), so "Café 中" takes 中 from the Chinese face, or is refused without one.

The three Japanese faces and Noto Sans Arabic are OFL-1.1. Shippori Mincho's kanji come from
Genryu Mincho, a derivative of Source Han Serif: it is the one exception to [Nothing from Adobe products](../../../docs/development.md#nothing-from-adobe-products).
`KITION_RESOURCES_DIR_SET` records whether the variable is set; `check_test_faces` uses it so that the
tests of these faces skip without the variable and, with it, fail and name each face they need that the
checkout lacks.

Without the variable `KITION_FONTS` is empty and everything below copes:

- `ui_japanese_fonts`: the `Jpan` faces for the interface, BIZ UDPGothic first.
- `ui_chinese_fonts`: the `Hans` faces for the interface, in manifest order. Empty, since the
  Chinese face is not among them.
- `ui_cjk_fonts(prefer_hans)`: both in fallback order for the UI language (Chinese group first
  in Chinese mode, so one line never mixes faces with different vertical metrics).
- `ui_arabic_fonts`: the `Arab` faces for Arabic-script interface text (file names, document
  titles), in manifest order.
- `ui_telugu_fonts`: the `Telu` faces for Telugu interface text (the Telugu catalog, file names,
  document titles), in manifest order.
- `document_japanese_font` / `japanese_glyph`: the face (Shippori Mincho, then BIZ UDMincho) whose
  outlines become the Type 3 fallback font for Japanese text written into PDFs. Without it,
  `japanese_glyph` returns `GlyphError::NoFont` and the editor reports a clear error.
- `document_japanese_font_for_style` / `japanese_glyph_from`: select and draw a real Japanese
  fallback face for edited text. Sans sources prefer BIZ UDPGothic Regular/Bold; serif sources
  keep Mincho. Type 3 paths and advances both come from that selected face. Missing weights
  fall back to a real Regular face, never synthetic bold; no italic face is supplied. The
  default `document_japanese_font` / `japanese_glyph` APIs still use regular document Mincho.
- `document_arabic_font` / `shape_arabic` / `arabic_glyph`: the first `Arab` face, shaped with
  harfrust (joining forms, ligatures, mark positions) into clusters for Arabic text written into
  PDFs; the editor draws each cluster as one Type 3 glyph with a ToUnicode entry. Without the face
  they return `GlyphError::NoFont` and the editor reports a clear error.
- `document_japanese_fonts_for_style`: every `Jpan` face in that order of preference, so the
  editor can use the first one that has all of the replacement's glyphs (the faces differ in
  coverage, e.g. of Cyrillic).
- `document_cjk_fonts(text, …)`: those faces and the Chinese one with those the host added, for text
  written over a page's own: the Japanese ones first for Japanese text, else the Chinese one.
- `SHIPPORI_MINCHO`: Shippori Mincho's bytes for the tests, or `None`.

Generated Japanese Type 3 fonts record the fallback face's family and style in an indirect
`FontDescriptor`. `pdf::Metrics::base_font` uses its `FontName` when the Type 3 dictionary has
no `BaseFont`, so text inspection and edit-tool results identify the fallback after save/reopen.
The descriptor does not change glyph programs or replace the Type 3 `FontBBox` metrics when
`Ascent`/`Descent` are omitted (PDF Reference 1.7, tables 5.9 and 5.19).

The kit's faces also draw the composite fonts a PDF names and does not embed. Font files
are never committed here ([Fonts live in kition-resources](../../../docs/development.md#fonts-live-in-kition-resources)).

The full font subsystem (parsing, shaping, subsetting and embedding) is not here yet.
