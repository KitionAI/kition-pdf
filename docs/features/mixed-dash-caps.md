# Dashed and dotted hairlines with caps

The renderer draws zero-width (hairline) strokes with a dash pattern that has zero-length
on-entries, so that each zero entry becomes a dot with the stroke's cap. This page describes what
it handles, what falls back to the general stroker, and the tests that cover it.

## What the renderer handles

A stroke takes this path when it is an ordinary solid-color stroke of width zero with round or
square caps, and its dash pattern mixes zero and positive on-entries (`[0 12 6 12]`) or has only
zero on-entries with positive gaps (`[0 8 0 12]`, a pure dotted pattern).

- Dash lengths and phase are evaluated in user space, before the transformation; the resulting
  segments are stroked together at one device pixel, keeping clipping and painting once, so
  opacity applies once where segments cross.
- A zero on-entry becomes a tiny segment along the transformed tangent, which gives a round or
  square dot its direction. A short positive run is not snapped to zero.
- The path may be one straight segment or several separate straight subpaths (MoveTo + LineTo
  pairs). Each subpath restarts the pattern and phase, and its own transformed tangent sets the
  direction of its dots.
- The walk is bounded: the input, the semantic events (with terminal lookahead) and the emitted
  elements share one budget across the whole path, and allocation is fallible. If any subpath
  cannot be prepared, the whole stroke goes to the general stroker; a partly prepared result is
  never painted.

Example: `[0 12 6 12] 3 d` on an 84-unit line gives dots at 27 and 57 and positive runs 9–15,
39–45 and 69–75. `[0 12 6 12] 0 d` on separate 54-unit and 44-unit lines gives dots at 0 and 30 on
both; the runs are 12–18 and 42–48 on the first and 12–18 and 42–44 on the second.

## What falls back to the general stroker

Connected vertices, curves, ClosePath, dangling moves and collapsed tangents; nonzero widths,
text, pattern and Type3 contexts; positive-only patterns and patterns with zero gaps. Two
boundary cases also fall back: a phase that ends exactly at the end of a positive on-entry, and
an endpoint that coincides with a zero on-entry. Where dots of different subpaths coincide, the
result is painted once but its antialiasing is not checked as a union of the overlapping caps.

## Tests

The fixtures are original PDFs built by the tests (no fonts, images or outside documents). Each
sample has an independent control drawn with explicitly written solid segments and dots, not with
the renderer's dash walker; square-dot controls use endpoint differences that are exact after PDF
number parsing, so their direction holds.

| Test (`crates/render/render/tests/`) | Fixtures |
| --- | --- |
| `mixed_dashed_hairline.rs` | 13 sample/control pairs on one line: round and square caps, anisotropy, shear, rotation, reflection, a 3:4 tangent, phases inside a gap and inside an on-run, a large equivalent phase, an odd array, clipping and alpha overlap |
| `separated_dashed_hairline.rs` | 8 pairs on separate straight subpaths: unequal lengths, phase restart inside a gap, 3:4 and reversed tangents, an odd pattern, a shared shear, clipping and an alpha crossing |
| `pure_zero_separated_hairline.rs` | 8 pairs of pure dotted patterns on separate subpaths (fixtures in `tests/support/pure_zero_separated_fixtures.rs`): round and square caps, unequal gaps, a periodic phase, diagonal and reversed directions, shear, clipping and an alpha crossing |

Every case is rendered at scales 1, 2 and 4 and compared with its control over the whole image
(at most 2 per channel apart, opaque alpha; exact equality is reported on its own). Alpha regions
are checked at scale 1 only: the alpha crossing at (55.5, 64.5) is gray 128 in the pixel
(55, 64, 1, 1).

Run them with `cargo test -p kition-pdf-render --test mixed_dashed_hairline` (and the other two
names). With `KITION_PDF_MIXED_DASH_OUT`, `KITION_PDF_SEPARATED_DASH_OUT` or
`KITION_PDF_PURE_ZERO_SEPARATED_OUT` set to an absolute directory under `target/`, a test also
writes its PDFs, raw RGBA and `manifest.raw.json` there; it refuses to replace different existing
files. The browser check of the same fixtures in the editor's worker is
[web/tests/dash.md](../../web/tests/dash.md).
