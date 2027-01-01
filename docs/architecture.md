# Kition PDF architecture

How Kition PDF is built today: this file describes what is on `main`. Each crate's `README.md`
has the detail.

## Shape

One Cargo workspace (`Cargo.toml`, edition 2024, Rust ≥ 1.95, `Apache-2.0`), 29 library
crates in `crates/`, the kit's two bindings in `bindings/`, its editor in `web/` (React on
kition-base's `@kition/base/editor`), build tooling in `tools/xtask/`, and patched third-party crates in
`vendor/`.

| Binary | What it is |
|---|---|
| `bindings/headless` (`kition-pdf`) | The kit's headless executable: Kition starts it with `--kition-kit`, and agents reach it through the KHP `pdf_*` tools of Kition's kits MCP server |
| `bindings/wasm` (`kition-pdf-kit`) | The engine compiled to WebAssembly for the kit's editor (`web/`) |

This repository has no desktop app and no command-line tool. The engine, its bindings and the
build (`xtask`) are Rust; the editor (`web/`) is handwritten TypeScript and React on
`@kition/base/editor`, and its browser tests (`web/tests/`) are JavaScript.

The editor is styled only with the host's theme tokens and `@kition/base/editor` components; a host
(Kition, or `web/dev.html` for development) shows it in an iframe over the Kit UI protocol
(`kition-kit-ui/1`, kition-base `docs/platform/reference/ui-protocol.md`), and files go only through
the host. The kit contract and the Kition platform rules live in kition-base
(`docs/platform/kits/engine.md`), the agent protocol in KHP
([kitharness/kitharness](https://github.com/kitharness/kitharness)); they are changed there, not
here. `kition-pdf-kit` keeps passing `kition_kit::testing::check_contract`, and `kit.json` passes
kition-base's `tools/check-manifest.mjs`.

## Layers

`cargo xtask layers` enforces the layering (`tools/xtask/src/layers.rs`). A crate may depend only on
crates in lower layers; L0–L1 crates are standalone and publishable.

| Layer | Crates today | Role |
|---|---|---|
| L0 foundation | `filters`, `crypt` | Stream filters (Flate, LZW, predictors, ASCII85, ASCIIHex, RunLength); standard security handler R2–R6 (RC4, AES-128/256, SASLprep) |
| L1 objects | `cos` | Lazy, tolerant parser with xref repair; copy-on-write object graph; incremental and full writers with object streams; decryption on load and re-encryption on save |
| L2 core model | `content`, `model`, `fonts` | Content-stream operators with source spans and a serializer; typed page tree with inherited attributes and display geometry (`/UserUnit`, `/Rotate`); font metrics and encodings for generated appearances |
| L3 core services | `render`, `annot`, `forms`, `xfa` | Rendering and inspection (bootstrap: vendored `hayro`, `lopdf`); annotation builders and appearance streams; AcroForm model, filling, appearances, the standard format, validate and calculate rules performed natively (no script is ever run); XFA template layout and data |
| L4 features | `edit`, `organize`, `redact`, `xfdf`, `sign`, `ocr`, `create`, `export`, `optimize`, `preflight`, `a11y`, `compare`, `measure`, `print` | One crate per tool family |
| L5 bridge | `kdm-model` | The `kit.pdf` KDM bridge (Kition's own): the document as a kition-base KDM state, a base file and an overlay of edited objects |
| L6 façade | `engine` | Session, open documents, edit history, the command registry and tool catalogue. Frontends never reach past it |
| L7 platform and bindings | `platform`, `automation`, `kition-pdf-kit`, `kition-pdf` | OS services; headless JSON-Schema tools; the engine the kit's editor runs in the page (WebAssembly) and the headless executable for agents, both on those tools |

## Data model and editing

The PDF object graph *is* the model (`crates/engine/engine/README.md` §The editing model). Unknown
data is preserved, saves are incremental unless a full rewrite is required, and nothing is dropped
or repaired silently: a lenient reader that falls back records the repair.

1. Each open document holds a `kition_pdf_cos::Document`: the parsed objects plus a copy-on-write
   overlay. Unknown data is preserved because nothing is rebuilt that wasn't understood.
2. An edit runs on a clone. A person or agent gets an undo step. A host edit adds none.
   Clones share unchanged data, so snapshots are cheap.
3. After every edit an incremental write produces the working file (original bytes plus one
   revision); the view is refreshed from those bytes, so what you see is what Save writes.
4. Saves are incremental and atomic. A full rewrite happens only where it must: redaction, PDF/A
   conversion, print imposition, a changed password, Save As with garbage collection.
5. Saving is the host's: the editor hands the saved bytes to the host (`host/write`), and the
   host decides when (the SDK's save machine can save on a timer). There is no autosave or crash
   recovery of the kit's own. A save keeps an encrypted document encrypted; signed documents are
   protected from rewrites.
6. A certified document (a certification signature with DocMDP permissions) takes only the edits
   its level allows, checked before the edit is made with the same classification the signature
   validator applies to later revisions (`kition_pdf_sign::disallowed_changes`): level 1 allows
   none, level 2 filling in forms and signing, level 3 also comments; page content, pages and the
   document's structure are refused at every level. The refusal (`EditError::Certified`) names
   the edit, what the certification permits and what the edit would change, and nothing changes.

### Comments

A comment is a PDF annotation on every host: the comments panel reads threads from
`comment.list` (a top-level annotation and its `/IRT` replies) and writes them with the
`comment.*` commands, so a new comment is in the file the next save writes. A host that keeps
comment threads itself (capability `comment-anchors`, Kition One) is not handed the PDF's: the
editor turns the host connection's `commentAnchors` off before it draws (`web/src/hostComments.ts`).
The author's display name is `/T`; the identity the host gives (`author` beside `name`, KitCommon
CM-C5) is kept beside the file, never in it (KitCommon CM-C13): the document's objects hold it as
the private key `/KitionAuthor` (`kition_pdf_annot::AUTHOR_ID_KEY`) while it is open, and so does
its KDM state, but no save writes the key (`kition_pdf_cos::PRIVATE_COMMENT_KEYS`). The session
keeps the ids across saves (`kition_pdf_annot::CommentIds`, `Document::comment_ids`): taken from
the objects after every change made while the document is open (an object read from the file
holds neither key: `kition_pdf_cos` drops them as it reads), and from the comments part stored
with the file (`reconcileComments`, `kition_kit::comments::reconcile_own`, by `/NM`);
they are put back into a comment's object before its text or mentions change. `comment.list`
answers the id as `author` (the name for a comment without one). Only the local person can supply
an author. Hosts and agents write all annotations under their own IDs
(`Automation::comment_rights`, `kition_kit::comments::Caller::serving`).
A thread is a comment and every reply under it by the file's `/IRT` references, however deep
(`kition_pdf_annot::with_replies`). A delete takes from the comment's page those that are objects of
their own, with its pop-up, and with the replies to that when it says that it is the comment's
(`/Parent`); whose words it is checked against, and the leases it needs, go by the same list and the
replies elsewhere (`kition_pdf_annot::deleted_with`). The replies to a pop-up that does not say whose it
is stay, and hinder one who may only comment when they are somebody else's (`left_by_deletion`). Several at once take the leases of their comments
when none of these has a pop-up or a reply or is listed twice (`stand_alone`), else that of the whole document.
The people a comment mentions (KitCommon CM-C11, the shared `kdm.CommentMentions`) are taken by
`comment.add`, `comment.reply` and `comment.edit` (`mentions`) only where the text says "@" + their
name; the text stays the plain "@Name" in `/Contents`, and the people and their ranges are the
private key `/KitionMentions` (`kition_pdf_annot::MENTIONS_KEY`, [format.md](format.md#round-trip))
of the open document, read only where the text still says them, and kept beside the file like the
author's id: no save writes them, and a file opened again alone gets them back from its comments
part for a comment whose text is still the part's.
The panel is the SDK's (`commentOptions` in `web/src/App.tsx`): a search, the filters Open,
Resolved, All and Mine, and the document's order or newest first; "@" in its fields offers the
people the host finds (`people.mention`), and the host is told whom a posted comment mentions
(`people.notify`). The editor adds the chosen thread's review state and its text edited in place
(a double-click on its row), which mentions people the same way; an edit in place whose row a
search or a filter hides ends. A comment made in the editor carries the time it was written (the
page's clock), so the panel shows it and orders by it.

A comment on selected text is a highlight with the comment as its contents (the format's own way),
written by one field beside the selection (`web/src/SelectionBar.tsx`): the selection's Add
comment, the panel's New, Mod+Alt+M and the context menu's New Comment all open it while text is
selected (`commentOptions.onNew`). It quotes the selected text, offers the host's people after
"@", keeps the selection marked until the comment is posted or cancelled, and posts through the
panel's path (`useComments`' `add`, so the mentions and the host's `people.notify` are the
panel's). A selection across pages takes no comment: the button is off and says why, and the other
entries say the same. With nothing selected, New Comment opens the panel's field for a note where
the page was last pressed; with no page pressed yet, the field opens at once and says to click a
page, and its Send is held (Mod+Enter sends nothing) until a press on a page or a selection gives it
a place; Escape cancels it. A comment never goes where the person did not point. The marks on
commented text show with every tool (only the Select tool lets them be pressed); pressing one shows
its thread beside it (`markers: 'kit'`). Pressing a thread's row in the panel shows its page, also
when it is the selected thread already. When the panel's new thread field closes, the pages take
the keyboard back.

The PDF file stays the store. The object model reads it three ways, all read-only projections the
kit keeps in step with the file on every change (`crates/kdm/kdm-model/src/projection.rs`), as it
does pages, links, fields and bookmarks:

- `Annotation` (in its page's `annotations`): a comment annotation as the file holds it, by its
  `/NM`. Its `body` is the text people type together on a shared document; the annotation's
  `/Contents` and appearance follow it.
- `CommentThread` and `Comment`, the shared types of KitModel M23 (in the root's `comments`): a
  thread is a top-level comment annotation and every annotation under it (`/IRT`, through replies
  to replies); its comments are the annotation and the replies that are not state replies, in
  document order (by page, then by top edge, then by place in `/Annots`); it is `resolved` when its
  last review state reply sets a state other than `none`. The anchor is `{ page, point, label }`
  (KitCommon CM-C3): the page's number as text, the top-left of the annotation's rectangle in view
  space, and `Page <n>`. A comment's `author` is the identity the session wrote (`/KitionAuthor`,
  which no file holds), else `/T`, else empty; `name` is `/T`; `body` is `/Contents`; `created` is
  `/M` as ISO 8601 UTC (empty when the file has none).
  Both types carry `annotation`, the id of the annotation (`thread:<id>` and `comment:<id>` are
  their tool ids), which is what the `comment.*` commands take.

`comment.list`, `comment.goto`, `comment.next` and `comment.previous` answer these threads (the same
`ThreadView`s the KDM state holds) with this kit's own members beside them (`page`, `index`, `kind`,
`frame`, `areas`, `color`, `reviewState`, `marked`, `locked`). A text markup thread's anchor also
has its `quote`: the page text under its quads, read when the list is made (whitespace runs as one
space, at most 200 characters); the file keeps only the quads, and the KDM state's anchor has none.
They are written only through the `comment.*` commands, which change the annotations.

A PDF's comments are the file's annotations, so commenting on a PDF needs the right to edit it: a
commenter (a person who may only comment) cannot add, reply to or resolve comments on a PDF. So
`kit.json` declares no `collaboration.comments` (KitModel M23, K13): every comment command also
writes the file (the KDM state's `overlay`) and the `Annotation` objects, which a commenter may not
change.

### Values

The object model's values follow KitModel M28 and M29 (`crates/kdm/kdm-model/model/schema.json`
says it field by field, and [format.md](format.md), generated from it, describes every stored
value):

- A member that is not set is left out; nothing is `null`. A link has exactly one of `url`,
  `toPage` and `other`.
- Lengths (widths, a page's size, rectangles) are points. A page's `width` and `height` are its
  displayed size, after `/Rotate` and `/UserUnit`.
- Frames. Every rectangle the object model reads (an annotation's, a link's and a widget's
  `frame`, a page's `boxes`) is `{x, y, width, height}` in points from the top-left corner of the
  page's media box, y down, before `/Rotate`, after `/UserUnit`, rounded to 0.01 pt
  (`projection::frame`). On a page neither turned nor cropped that is the view space every tool
  reports and takes (points from the top-left corner of the displayed page, y down, after
  `/Rotate`, `projection::PageGeometry`); a thread's anchor point is in view space. A frame does
  not move when its page is turned or cropped: the premise guard compares frames with what an
  agent saw, so a page turned or cropped since changes nothing on it. The file's own `/Rect`
  (`[left, bottom, right, top]` in PDF user space, y up) stays in the code that reads and writes
  the file.
- Angles are degrees clockwise: a page's `rotation`, and a widget's `rotation` (the file's
  `/MK /R` turns counterclockwise; the projection converts it). A field's choices are objects,
  `{ "value": <export value>, "label": <text shown> }`.
- Dates are ISO 8601 in UTC (`2026-11-20T09:00:00Z`), converted from the PDF's date strings
  (`D:20261120100000+01'00'`). The file keeps its own string: an annotation's `/M` is written back
  unchanged when its text changes.
- A colour is one object told apart by the one member it holds: `{ "rgb": "#RRGGBB" }` (the member
  the office kits' shared colour uses, so an RGB colour reads the same in every kit),
  `{ "gray": g }` or `{ "cmyk": [c, m, y, k] }`, with fractions from 0 to 1; an annotation without
  a colour (or with an empty one, transparent) has none. Opacity is a separate fraction.
  `comment.list` gives a thread's colour and fill, and `link.list` a link's colour, in the same form,
  in the colour space the file writes them in. The commands that write an annotation's colour
  (`comment.add`, `comment.edit`, `link.add`, `link.edit`, `redaction.mark`) take all three and write
  the colour in the colour space it is given (`/C`, `/IC` with one, three or four numbers; a text
  box's `/DA` with `g`, `rg` or `k`), so a colour read goes back unchanged. The commands that write
  page content or form appearances (added text, `text.edit`, `form.setProps`' appearance, headers
  and footers, watermarks, backgrounds) take `{ "rgb": "#RRGGBB" }`. A bare `"#RRGGBB"`, a colour
  name, an `alpha`, transforms and the shared colour type's other bases are refused with how to
  write the colour.
- Bytes the KDM state does not hold inline are named by an asset reference (KitModel M30):
  `{ "asset": "kition-asset:<sha256>", "mime": "application/pdf", "size": n }`. The `Pdf` object's
  `base` (a `blob` field) is one, and so is a stream's `data` in an `overlay` entry (`mime`
  `application/octet-stream`). The session keeps the bytes by that SHA-256 and drops those no
  state, undo or redo step still names.

### Document identity

A PDF carries no Kition identity (document-data A1): no save writes a document id into it, and
the `/Info /KitionDocId` an older build wrote is not read and is dropped whenever a save writes the
information dictionary (`crates/engine/cos/src/writer.rs`, `OLD_DOC_ID_KEY`).

- A KDM state made for a file has the id the file's bytes name (a version 8 UUID of their SHA-256,
  `crates/kdm/kdm-model/src/identity.rs`), so the same file opened twice, in the editor or headless,
  is the same document; the id is kept across KDM state resets. It is the KDM state's own, never
  written into the file.
- `file.identity` answers none and `file.fork` writes the same bytes (`FileIdentity::NotEmbedded`,
  `bindings/headless/src/main.rs`).
- A saved file still "holds" its KDM state's view when its information dictionary differs only by
  what a save stamps or drops (`/ModDate`, an older build's id): `held.rs`.

### What a save keeps and what a full rewrite drops

An incremental save keeps every byte of the file it extends: objects the kit does not understand,
earlier revisions, XMP, embedded files, scripts and XFA packets stay as they were, and only the
objects an edit changed (and the revision's cross-reference section, trailer and `/Info`) are
appended. The KDM state keeps the base file byte for byte too. Earlier revisions stay readable in the
file: a deleted comment or replaced text is still in the bytes before the last revision.

A few edits rewrite the whole file instead: applying redactions, sanitizing, adding, changing or
removing a password, converting an encrypted file to PDF/A, print imposition, Save As with
optimization, and saving a damaged file whose cross-reference chain had to be rebuilt. A full
rewrite writes only the objects reachable from the trailer's `/Root`, `/Info` and `/Encrypt`,
renumbered, so it drops unreachable objects and every earlier revision (which is what redaction and
sanitizing are for). It refuses, rather than guesses, when the trailer holds keys other than
`/Size`, `/Root`, `/Info`, `/Encrypt` and `/ID` (a `/DocChecksum` is dropped, since the bytes it is of
are gone; the `/AdditionalStreams` of a hybrid PDF refuse), and when an object
the document names is in the file and could not be read: the error names it, and nothing is written
(`CosError::UnreadableObject`). A damaged file with such an object, which only a full rewrite could
save, opens read-only and says so (`check_rewrite_keeps_objects`); its pages can still be extracted. A
reference to an object that is nowhere in the file is `null` before and after. A signed document is
never rewritten in full.

An edit must not lose such an object before the writer sees it. What an edit copies, or writes anew with
something changed, it reads with `Document::read` (`read_dict`, `read_array`), which tells a missing
object (`null`) from one that could not be read (the error). `Document::get` and `resolve` give `null`
for both: they are for showing. A stream whose length is an object that could not be read ends at the
first `endstream`, which may be a part of its data; it is shown so, and `Document::check_whole` stops
whatever would write it anew.

A command names a page by its number, which is the one the renderer shows; an edit finds the page in
the page tree. The two agree, or the document only opens to be read (`view_only` in the engine): the
whole page tree can be read, and it has as many pages as are shown. A damaged page, one that is listed
twice and one written into the tree instead of referred to would each move an edit, a comment or a
redaction to another page.

Of several definitions of an object in a file without a usable index the last one counts, whether it is
in an object stream or not, for the renderer and the editor alike.

A new object takes the number after the highest the file defines, or after what its `/Size` counts;
a `/Size` that leaves no room for new objects is not believed. A file with an object numbered so high
that nothing fits above it opens read-only and says so (`Document::check_numbers_left`).

### Encrypted PDFs

`PdfDocument::open_with_password` tells a file that wants its password from one whose password is
wrong and from one that does not read (engine contract E25). The document keeps the strongest
password it was given for its saves, which stay encrypted until `file.unprotect`. A file whose
password only restricts printing, copying or changes opens for anybody, under its restrictions.

### Encrypted PDFs on Kition One

A password is never replicated: each person opens a protected base with their own. The headless
kit that writes a shared document's checkpoints on Kition One has no password, so it cannot open an
encrypted base. An encrypted PDF on Kition One is therefore edited by one person at a time, the
others following (the host's whole-document mode), not co-edited.

### The person's view

The page shown and the camera (`x`, `y`, `zoom`) are kept by the host per person and device, by
document id (Kit UI protocol section 7n, capability `view-state`), in the shape every kit shares:
`{ v: 1, page, camera: { x, y, zoom } }`, with `page` the page's number as text
(`web/src/viewState.ts`, `web/src/viewStateShape.ts`). Never in the file, the KDM state or the
shared changes. With a host that keeps it, the opening fit waits until it is read and then shows
the page it names at its zoom (a page that is gone leaves the opening fit); it is written a second
after the view stops changing, when the page changes, when the page goes away and with each save.
A host that keeps no view state opens every document at the fit.

## Rendering and text

- Pages are rasterized on the CPU by the vendored `hayro` family (`hayro`, `hayro-interpret`,
  `hayro-syntax`, `hayro-jbig2`), with local patches for appearance states, layers, resource
  limits, cancellation, tiles and `/UserUnit` (`vendor/README.md`). In the editor one renderer
  runs in a Web Worker, a request at a time: the SDK's canvas asks for the view (in slices for its
  margins) and the editor's thumbnails queue behind it (`web/src/thumbnailQueue.ts`); there is no
  pool and no rendering of neighbouring pages ahead. Zoomed tiles are kept by each page's content
  stamp (`bindings/wasm/src/tile_cache.rs`), so an edit draws again only the pages it changed; a
  watchdog skips pathological pages.
- The kit's editor (`web/`) shows the rasters; the headless executable returns them as PNG
  previews.
- Text extraction (reading order, columns, vertical CJK, rotated text) feeds find, select, copy,
  redaction, export and compare.
- The planned replacement is the `model` crate, our own font engine and DisplayList devices;
  only the first pieces of `model` exist.

## File I/O

- PDF in: any revision chain, xref tables or streams, hybrid files, damaged files (repaired and
  logged), all standard-security revisions. Image codecs (DCT, JPX, JBIG2, CCITT) decode through
  the bootstrap renderer.
- PDF out: incremental or full saves, object streams, re-encryption, resource de-duplication when
  combining.
- Other formats: images and text in (`create`); PNG/JPEG/TIFF, text, RTF, Word and HTML out
  (`export`, `render`); FDF/XFDF/XML/CSV/TXT form and comment data (`xfdf`); PKCS #12, X.509,
  PEM/DER certificates (`sign`). Full matrix: [file-format-parity.md](parity/file-format-parity.md).

## Agent control

Every user-facing feature is reachable headlessly. A feature is callable without the editor: an
engine API, then a tool in `crates/engine/automation`, which `kition-pdf-kit` and
`bindings/headless` both reach through the same table. A feature is not done until its tool exists
and has an end-to-end test (`crates/engine/automation/README.md`, "Adding a tool").

- Tools are **safe by default**: they never discard unsaved work silently, write atomically, keep
  every path inside the root folder set by `Automation::with_root`, and return errors an agent can
  act on (what was wrong and what is allowed).
- **Parity is tracked honestly.** Every user-facing feature has an entry in
  `tools/parity/acrobat-features.toml`. It is `shipped` only when it works end to end and the entry
  cites a passing test (`evidence`): "shipped" means "exists and tested", and its notes say what is
  still missing. `cargo xtask parity` (part of `cargo xtask ci`) rejects claims whose commands,
  tools or tests do not exist.
- The automation tools are also how a change is checked: drive the engine through them and look at
  `page.render`'s output; for editor changes, look at the real editor (`cd web && pnpm dev`).

The editor's pointer tools live in `web/src/page/`: Select, the page layer (a press goes to the
selected comment's handles, a form field, a comment, a link, then text selection), the hand, and
the comment tools on the tool rail (`useDrawTool.ts`, `tools.ts`), which make each comment with one
`comment.add`. A parameters dialog's point, rectangle or points are picked on the page while the
dialog is away (`usePickTool.ts`, `pick.ts`); the Forms tab's Fill & Sign puts text or a mark where
the page is clicked (`useFillTool.ts`, one `fillSign.add` each); form fields are filled on the page
through controls laid over them (`FormFields.tsx`, one `form.fill` each); pages are selected,
dragged, deleted and turned in the thumbnails (`Thumbnails.tsx`, one `page.move`, `page.delete` or
`page.rotate` each) and bookmarks renamed, added and deleted in place (`Bookmarks.tsx`). The engine
has no tools of its own, and every edit is one of the automation tools. Editor chrome is never
drawn into the rendered pixels: frames, handles, menus and cards are HTML over the canvas. The
editor's gestures and keys are tested with real pointer and keys in `web/tests/hand/`
(`test:hand-input`, `test:hand-page` and `test:hand-accept`).

How the tools reach the editor and agents:

- the **automation tool table** (`crates/engine/automation`) is what the engine (`bindings/wasm`)
  offers as commands: the editor's ribbon tabs and parameters dialogs are built from it, and the
  same commands reach agents as the KHP `pdf_*` tools on `kition-pdf`;
- the **command registry** (`crates/engine/engine/src/commands.rs`) says when a command can run
  (it is enabled) and names its menu; the editor does not build its menus or keys from it. The
  editor's keys are its own (`web/src/App.tsx`, the panels and the page layer in `web/src/page/`)
  and the SDK's (Cmd+S, Cmd+Z, Shift+Cmd+Z, Cmd+0, Cmd+=, Cmd+-), and are tested by hand in
  `web/tests/hand/`.

## Never crash

Kition PDF opens files from strangers, and people trust it with their work. A malformed PDF, a bad
tool argument, a corrupt settings file or a full disk must produce an error the user (or agent) can
act on, never a crash and never lost work. This outranks feature work: a feature does not ship by
adding a panic path, and a crash is fixed before anything is built on top of it.

- **Fail with `Result`.** Non-test code returns errors through the crate's error type and `?`.
  Where readers are lenient by design, they fall back gracefully and record the repair.
- **No panicking shortcuts.** No `unwrap()`, `expect()`, `panic!`, `unreachable!`, `todo!` or
  `unimplemented!` outside tests, unless the call is provably infallible (e.g. writing to a `Vec`),
  with a comment saying why. `assert!` only for internal invariants that input cannot reach.
- **No `unsafe`.** The workspace sets `unsafe_code = "forbid"`. If a platform API needs it, use a
  maintained safe wrapper crate; a real exception needs a maintainer's sign-off.
- **Every input-derived number is hostile.** Use `get()` instead of `[i]` or `[a..b]`. Slice
  strings only at char boundaries. Use checked/saturating arithmetic for lengths, offsets and
  counts. Guard against division by zero and NaN/inf casts, and never cast a negative value to
  `usize`. Cap allocations sized by the file (decompression, images, recursion, content per page).
- **Bound recursion.** Object graphs can be cyclic or deeply nested. Walk them with seen-sets or
  depth limits.
- **Don't cascade.** Handle lock poisoning, and keep a panic in a worker thread from taking the
  kit down. Engine entry points that run untrusted-document code keep their last-resort
  `catch_unwind` guard, and command execution and file import/export sit behind one that turns an
  escaped panic into an error message and keeps the user's document. `panic = "unwind"` (the
  default) stays, so the guard works. It is a safety net, not a substitute for the rules above.
- **Prove it.** Every crash fix comes with a small synthetic regression test that panicked before
  the fix. `crates/formats/filters/fuzz` is a cargo-fuzz target for the stream decoders.
- **Enforced by clippy.** The root `.clippy.toml` lets tests use `unwrap`/`expect`/`panic!`. A crate
  that is clean carries `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic,
  clippy::unimplemented, clippy::todo, clippy::unreachable)]` in its crate root; new crates start
  with it.

## Build and checks

`cargo xtask ci` runs fmt, clippy (`-D warnings`), tests, the layering check, the WASM check,
`xtask assets` (asset licences and hashes), `xtask parity` (checklist claims must cite real commands,
tools and tests) and `xtask deny` (dependency licences). Other tasks: `xtask demo-pdf`, `xtask models` (OCR models),
`xtask version`, and `xtask eval` (real-model cases; only a maintainer starts it). This repository has two
workflows: `.github/workflows/ci.yml`, the kit's CI run (Kition's reusable kit CI: the Rust checks,
`cargo xtask ci` and the browser tests of `web/`), and the Package workflow
(`.github/workflows/package.yml`), which builds and publishes the kit's package on GitHub with
Kition's reusable `kit-package.yml` and only the owner starts.

## Revision history

| Date | Change | Summary |
|---|---|---|
| 2026-11-17 | major | First public version |


## Editing a shared PDF

The editor negotiates `live-editing` at open. Each writer opens the same PDF, KDM state snapshot and blobs and starts at the host's checkpoint sequence. The host orders exported changes, delivers the blobs with them, and acknowledges the author's exact submission. A comment body is Unicode text in the KDM state. Its PDF annotation dictionary and appearance follow that text. A posted draft carries its original body so it can keep typing received while the card was open. Opening a matching checkpoint preserves its bytes and version.

| Operation | Scope acquired through the host | Lifetime |
| --- | --- | --- |
| Move, resize or restyle an annotation, change its state, reply, or delete it | JSON object scope with `type: "object"`, `page` and `id`. Both identifiers are durable KDM state ids. Operations on a thread that moves or removes its children acquire their scopes too. | Drag through release or cancellation, or the duration of the command |
| Type in a note or free-text body, create a new annotation, link or field | No individual object lease | Text merges in host order |
| Fill or change a form field | Object scope for the field on each page containing a widget. A field without a page uses `pdf.fields` as its container. | A page text control holds the grant from focus through commit or cancellation. A discrete fill or multi-field command holds its targets through execution. |
| Change or remove a link | Its object scope on its owning page | Command |
| Insert, reorder, duplicate, rotate or delete pages | JSON page scope with `type: "page"` and `page: "pdf.pages"` for the order, plus page scopes for the affected existing pages and their child scopes | Thumbnail reorder gesture or command |
| Edit page content streams, image operators, boxes or numbering | Affected page scopes. Content operators have positional indices in this model. | Command |
| Change a bookmark or its subtree | Object scope within its parent. Structural edits take the affected parent order and the subtree being moved or removed. The root order belongs to `pdf`. | Command |
| Rewrite the backing file, including undo or redo across such a rewrite | `*` | Command |
| Any other writing command (one the table above does not name, such as flattening or changing the document's properties) | The page scopes of the pages its parameters name; the whole document `*` when they name none, or an object or page the document does not have | Command |

The table is `web/src/leaseScopes.ts`. The engine answers only whether a command needs `*` (`leaseScope`: a full rewrite, or an undo or redo across one); every other scope is looked up by command id and parameters, with the objects' places from the engine's `collaborationScene`, which also tells the comments that a deletion concerns. The writing commands that take no lease are listed there with the reason (`LEASE_FREE`: what creates a new object, merges by character, or undoes this person's own step), and `web/src/leaseScopes.test.mjs` walks every writing command of the engine and fails on one that would run without a lease and is not listed. A grant held from a press or a focus to its commit (a dragged annotation or page, a page text control) is confirmed before the command that writes reuses it (`web/src/leaseGrants.ts`, the SDK's `reconfirm`): when it expired while the connection was down and someone else holds it now, or the host cannot be reached, nothing is written, every scope taken for the command is released, and the person is told who holds it or that the other editors cannot be reached.

The SDK renders peer selections, carets, held objects and history authors in a separate canvas overlay. The preview, PDF writer and print command render the document from the engine. A remote deletion closes an open note card, discards its unposted draft, clears the selection and tells the editor. The host releases grants on disconnect and carries the same holder name and colour in presence, lease lists and refusals.
