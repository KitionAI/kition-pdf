# The pdf file format

What Kition PDF stores. The sections outside the generated part are written by hand; see
kition-sdk's `docs/platform/kit-format-page.md` for what each holds, and
`docs/platform/data-architecture.md` for the layers they build on.

## The file and its entries

Kition PDF edits one kind of file, **`.pdf`** (media type `application/pdf`, `kit.json` format
`pdf`); a new document is a blank Letter page (612 × 792 points). The kit has no Kition document
file of its own (`KitModel` M25 to M27 do not apply): the PDF is the document. Its object graph is
the model, and a save is incremental, appending only the objects an edit changed, so every byte the
kit does not understand (other revisions, XMP, embedded files, scripts, XFA packets, signatures)
stays as it was. A Kition container around it would hold the same bytes again and lose that.

What this page describes is the document's **replica** (`kit.pdf`, `crates/kdm/kdm-model`), the
form in which the kit keeps a document in step between people, drafts and checkpoints. Its root,
the one `Pdf` object (id `pdf`), holds:

- `base`, the PDF the edits apply to, as an asset reference (`KitModel` M30): the file as it was
  opened, or as the last full rewrite left it (applying redactions, sanitizing, changing security,
  converting an encrypted file to PDF/A). The bytes are the host's; the replica names them by their
  SHA-256;
- `baseMax`, the highest object number of the base, and `epoch`, which base the edits were written
  against (a full rewrite starts a new epoch and clears the overlay);
- `overlay`, the edits: one entry per PDF object an edit changed, added or freed, and the trailer
  when an edit changed it, each the object itself, losslessly (`OverlayEntry`, `CosObject` below).
  Saving appends the view (the base with the overlay) to the file as one incremental update;
- `pages`, `fields`, `bookmarks` and `comments`, the read-only projections: `Page` (with its
  `Annotation` and `Link` objects), `Field`, `Bookmark` and the shared `CommentThread` and `Comment`
  (`KitModel` M23). The kit derives them from the document after every change
  (`crates/kdm/kdm-model/src/projection.rs`) and never reads them back into the file; the object
  model refuses writes to them, and the kit's commands change the PDF instead.

The document id (`KitModel` M7) is in the PDF itself, `/Info /KitionDocId`; a file without one has
the id its bytes name (a UUID of their SHA-256). The two error codes of a Kition container do not
exist here: a file that does not parse as a PDF is reported as `pdf.unreadable` by the kit's check,
and there is no newer format version a reader could refuse.

## The kit's own value types

The values that are not shared types, with an example of each. Every member is lower camel case
(`KitModel` M28); a member that is not set is left out, and nothing is `null`.

A **colour** (an annotation's `color` and `fill`, a link's `color`), as the file gives it, told
apart by its one member; components are fractions:

```json
{ "rgb": "#FFFF00" }
{ "gray": 0.5 }
{ "cmyk": [0, 0, 0, 1] }
```

A **rectangle** (`pdfRect`, a widget's `pdfRect`, each of a page's `boxes`), in PDF user space,
`[left, bottom, right, top]`, y up, from the origin of the page before its rotation:

```json
{ "media": [0, 0, 612, 792], "crop": [10, 10, 602, 782.5], "bleed": [10, 10, 602, 782.5],
  "trim": [10, 10, 602, 782.5], "art": [10, 10, 602, 782.5] }
```

A form field's **value**, **default**, **choices** and **widgets**:

```json
"value":   ["L"]
"options": [{ "value": "S", "label": "Small" }, { "value": "L", "label": "Large" }]
"widgets": [{ "page": "page:p3", "pdfRect": [72, 500, 200, 520], "locked": false, "hidden": false, "rotation": 270 }]
```

A comment thread's **anchor** is the shared `kdm.CommentAnchor`: the page's number from 1 as text,
the top-left corner of the annotation's rectangle in view space (points from the top-left corner
of the displayed page, y down, after its rotation) and a label:

```json
{ "page": "1", "point": { "x": 72, "y": 72 }, "label": "Page 1" }
```

An **overlay entry** (`Pdf.overlay`), keyed by the object's number in the base (`"12"`), by
`<actor>.<n>` for an object added since (the adding replica's actor id in hexadecimal and a
counter), or `trailer`. An object, a freed object, an added annotation its page no longer lists,
and the trailer (its dictionary without `/Size`, `/Prev` and `/XRefStm`, which every save writes
anew):

```json
"12":       { "epoch": "<epoch>", "gen": 0, "object": { "dict": [{ "key": "Type", "value": { "name": "Page" } }] } }
"50":       { "epoch": "<epoch>", "gen": 1, "freed": true }
"1f2e.3":   { "epoch": "<epoch>", "gen": 0, "object": { "dict": [] }, "detached": ["annots"] }
"trailer":  { "epoch": "<epoch>", "object": { "dict": [{ "key": "Root", "value": { "ref": "1", "gen": 0 } }] } }
```

A **PDF object** in an entry (`CosObject`): a boolean, an integer within ±2^53 and an array are
themselves; everything else is an object told apart by its one member:

| PDF object | Stored |
| --- | --- |
| null | `{ "null": true }` |
| integer beyond ±2^53 | `{ "int": "1152921504606846976" }` |
| real | `{ "real": 0.25 }`; one that is not finite `{ "realBits": "7ff0000000000000" }` |
| string | `{ "str": "Grüße" }` when its bytes are UTF-8, else `{ "bin": "feff00" }`; `"hex": true` when the file writes it in hexadecimal |
| name | `{ "name": "Page" }`, or `{ "nameBin": "c328" }` when not UTF-8 |
| dictionary | `{ "dict": [{ "key": "Type", "value": … }, …] }` in the file's order; a key that is not UTF-8 is `"keyBin"` |
| stream | `{ "stream": [<entries>], "inline": "68656c6c6f" }` for up to 256 encoded bytes, else `"data": { "asset": "kition-asset:<sha256>", "mime": "application/octet-stream", "size": 300 }` |
| reference | `{ "ref": "<overlay key>", "gen": 0 }` |

A reference names the object by its overlay key, not its number: two people adding objects at
once never take the same key, and each replica numbers added objects itself when it reads them.

## Units

The `KitModel` M29 units: a page's `width` and `height`, a border `width` and every number of view
space (a thread anchor's point) are points; an angle (a page's and a widget's `rotation`) is in
degrees clockwise, a multiple of 90; a colour component and an `opacity` are fractions from 0 to 1;
a date (`modified`, `created`) is an ISO 8601 UTC string. The kit's own other units:

- a rectangle the file stores (`pdfRect`, `boxes`) is in PDF user space units, rounded to 0.001:
  points, unless the page sets `/UserUnit`, which makes one unit that many points (a page's `width`
  and `height` are after it);
- a PDF object in the overlay holds the numbers the file holds, in the file's own units and
  spelling: it is the file's object, kept losslessly (see "Kept members").

## Kept members

Members the kit keeps for the file and writes back unchanged:

| Where | What |
| --- | --- |
| `Pdf.base` | the PDF as opened (or as the last full rewrite left it), byte for byte |
| `Pdf.overlay` | every PDF object an edit changed, in the file's own form: its dictionary keys and names as PDF spells them (`Type`, `MediaBox`), its numbers in the file's units, its strings as their bytes. An editor or an agent reads the document through the kit's tools and the projections, not through these |

Every other member is regenerated: the `Page`, `Annotation`, `Link`, `Field`, `Bookmark`,
`CommentThread` and `Comment` objects are derived from the document after each change and never
written back. An annotation's and a field's `kind` is the word the kit's commands use
(`comment.add`'s `rectangle`, `oval`, `textbox`, `arrow`, `cloud`; `form.addField`'s `checkbox`), not
the PDF's subtype name (`Square`, `Circle`, `FreeText`), which stays in the code that reads and writes
the file. A comment's `reviewState` and a state reply's `state` are lower camel case words
(`accepted`, `marked`), converted from the file's `/State` names (`Accepted`, `Marked`) where the
file is read. Other members that name something of the file use the file's word for it: a widget's
appearance `state` and `onState` (`Yes`, `Off`); a
field's `flags` are the PDF's field flags and its `align` the PDF's quadding (0 left, 1 centred, 2
right). A field's `actions` is a SHA-256 of its
scripts and button action, so a change to them shows, not the scripts.

## What can be linked to

The kit declares no `view` members of its own yet: a link names the document. Its diagnostics name
a page by its number counted from 1 (`page`), and the objects its tools name by tool id are pages
(`page:<id>`), form fields (`field:<id>`), bookmarks (`bookmark:<id>`), comment threads and
comments (`thread:<id>`, `comment:<id>`), and annotations and links (their `id`, the annotation's
`/NM`).

## Round trip

**`.pdf`.** Nothing is read into a model of the kit's own: the replica keeps the file's bytes as
its base and every edit as the PDF objects it changed, and the file the kit saves is the base with
those objects appended as one incremental update (a document nothing changed saves as the same
bytes). Everything in the file is kept: objects the kit does not understand, earlier revisions,
XMP, embedded files, scripts and XFA packets. A full rewrite (applying redactions, sanitizing,
adding, changing or removing a password, converting an encrypted file to PDF/A, print imposition,
Save As with optimization, saving a damaged file whose cross-reference chain had to be rebuilt)
writes only the objects reachable from the trailer, renumbered: it drops unreachable objects and
earlier revisions, which is what redaction and sanitizing are for, and becomes the new base. A
password is never in the replica; each person opens a protected base with their own.

<!-- kition-format:begin (generated by kition-sdk tools/format-page.mjs from the schema; edit the schema, not this text) -->

## Object types

Generated from the kit's `model/schema.json` (`kit.pdf`, schema version 1). The root type is `Pdf`. A field left out of an object is empty (KitModel M5); a value's kinds are KitModel's field kinds, and a described value has the shape given here (KitModel M31).

### `Pdf`

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `base` | blob | [`kdm.AssetRef`](https://github.com/KitionAI/kition-sdk/blob/main/docs/platform/shared-types.md#kdmassetref) |  |
| `baseMax` | integer |  |  |
| `bookmarks` | list | `Bookmark` | "bookmarks" |
| `comments` | list | `CommentThread` | "comment threads" |
| `epoch` | string |  |  |
| `fields` | list | `Field` | "form fields" |
| `overlay` | map | every entry [`OverlayEntry`](#overlayentry) | The edits over the base, one entry per changed PDF object: the key is the object's number in the base (`"12"`), `<actor>.<n>` for an object added since the base (the adding replica's actor id in hexadecimal and a counter), or `trailer` for the file trailer when an edit changed it. |
| `pages` | list | `Page` | "pages" |

### `Annotation`

read-only (kept as read); tool id `` + `id`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `author` | string |  | optional, "author's name" |
| `body` | text | plain text |  |
| `bodySet` | boolean |  | optional |
| `color` | json | [`kdm.Color`](https://github.com/KitionAI/kition-sdk/blob/main/docs/platform/shared-types.md#kdmcolor) | optional, "colour: {rgb: "#RRGGBB"}, {gray: g} or {cmyk: [c, m, y, k]} (fractions 0 to 1)" |
| `contents` | string |  | optional, "text" |
| `fill` | json | [`kdm.Color`](https://github.com/KitionAI/kition-sdk/blob/main/docs/platform/shared-types.md#kdmcolor) | optional, "fill colour: {rgb: "#RRGGBB"}, {gray: g} or {cmyk: [c, m, y, k]} (fractions 0 to 1)" |
| `id` | string |  | read-only |
| `index` | integer |  | position, "place among the page's annotations", ≥ 1 |
| `kind` | string |  | optional, "annotation kind: the word comment.add takes (note, highlight, underline, strikeout, squiggly, replace, rectangle, oval, line, arrow, ink, textbox, callout, stamp, polygon, cloud, polyline, caret, attachment), else redaction, sound or another lower camel case word" |
| `locked` | boolean |  | "locked" |
| `marked` | boolean |  | "checked" |
| `modified` | string |  | optional, "modification date, ISO 8601 UTC" |
| `opacity` | number |  | optional, "opacity (a fraction)", ≥ 0, ≤ 1 |
| `pdfRect` | json | [`Rect`](#rect) | optional, "rectangle in PDF user space: [left, bottom, right, top] in points from the unrotated page's origin, y up" |
| `replyTo` | string |  | optional, "the annotation it replies to" |
| `reviewState` | string |  | optional, "review state, a lower camel case word: accepted, rejected, cancelled, completed or none" |
| `state` | string |  | optional, "the state a status reply sets, a lower camel case word: accepted, rejected, cancelled, completed, none, marked or unmarked" |
| `width` | number |  | optional, "border width in points", ≥ 0 |

### `Bookmark`

read-only (kept as read); tool id `bookmark:` + `id`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `children` | list | `Bookmark` | "children" |
| `id` | string |  | read-only |
| `open` | boolean |  | "shown expanded" |
| `page` | string |  | optional, "the page it goes to" |
| `title` | string |  | "title" |

### `Comment`

read-only (kept as read); tool id `comment:` + `annotation`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `annotation` | string |  | optional, read-only, "the id of its annotation" |
| `author` | string |  | "author" |
| `body` | text | plain text | "text" |
| `created` | string |  | "date, ISO 8601 UTC (empty when the file gives none)" |
| `name` | string |  | optional, "author's name" |

### `CommentThread`

read-only (kept as read); tool id `thread:` + `annotation`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `anchor` | json | [`kdm.CommentAnchor`](https://github.com/KitionAI/kition-sdk/blob/main/docs/platform/shared-types.md#kdmcommentanchor) | "where it is: page (its number), point (view space: points from the top-left of the displayed page, y down) and label", `page` is the page's number from 1 as text, `point` the top-left corner of the annotation's rectangle in view space (points from the top-left corner of the displayed page, y down, after the page's rotation), `label` `Page <number>`. |
| `annotation` | string |  | optional, read-only, "the id of its annotation, which the comment commands take" |
| `comments` | list | `Comment` | "comments" |
| `resolved` | boolean |  | optional, "resolved" |

### `Field`

read-only (kept as read); tool id `field:` + `id`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `actions` | string |  | "actions" |
| `align` | enum | one of `left`, `center`, `right` | "alignment" |
| `appearance` | string |  | "default appearance" |
| `default` | json | array of string | "default value", The value a reset gives back, as `value` holds one. |
| `flags` | integer |  | "field flags", ≥ 0 |
| `id` | string |  | read-only |
| `kind` | string |  | "field kind: text, checkbox, radio, combo, list, button or signature" |
| `maxLength` | integer |  | optional, "maximum length", ≥ 0 |
| `name` | string |  | read-only |
| `options` | json | array of object: `value`, `label` | "choices", A choice field's choices, and a check box's or radio group's export values, in the file's order. |
| `tooltip` | string |  | optional, "tooltip" |
| `value` | json | array of string | "value", A text field's text; a check box's or radio group's selected appearance state (none when off); a choice field's selected export values. |
| `widgets` | json | array of [`Widget`](#widget) | "widgets", Where the field shows, one widget after another. |

`Field.options[]` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `value` | string |  | required | The export value a choice stores. |
| `label` | string |  | required | The text shown for it. |

### `Link`

read-only (kept as read); tool id `` + `id`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `border` | boolean |  | "draws its border rectangle" |
| `color` | json | [`kdm.Color`](https://github.com/KitionAI/kition-sdk/blob/main/docs/platform/shared-types.md#kdmcolor) | optional, "border colour: {rgb: "#RRGGBB"}, {gray: g} or {cmyk: [c, m, y, k]} (fractions 0 to 1)" |
| `highlight` | string |  | "highlight" |
| `id` | string |  | read-only |
| `index` | integer |  | position, "place among the page's annotations", ≥ 1 |
| `other` | string |  | optional, "another action" |
| `pdfRect` | json | [`Rect`](#rect) | optional, "rectangle in PDF user space: [left, bottom, right, top] in points from the unrotated page's origin, y up" |
| `toPage` | string |  | optional, "the page it goes to" |
| `url` | string |  | optional, "web address (a link has one of url, toPage and other)" |
| `width` | number |  | optional, "border width in points", ≥ 0 |

### `Page`

read-only (kept as read); tool id `page:` + `id`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `annotations` | list | `Annotation` | "annotations" |
| `boxes` | json | members `media`, `crop`, `bleed`, `trim`, `art` | "page boxes (media, crop, bleed, trim, art) in PDF user space: [left, bottom, right, top] in points from the unrotated page's origin, y up" |
| `height` | number |  | "displayed height in points (after rotation and the page's user unit)", ≥ 0 |
| `id` | string |  | read-only |
| `label` | string |  | optional, "page label" |
| `links` | list | `Link` | "links" |
| `rotation` | integer |  | "rotation in degrees, clockwise", ≥ 0, ≤ 270 |
| `width` | number |  | "displayed width in points (after rotation and the page's user unit)", ≥ 0 |

`Page.boxes` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `media` | [`Rect`](#rect) |  | required | The media box. |
| `crop` | [`Rect`](#rect) |  | required | The crop box (the media box when the file gives none). |
| `bleed` | [`Rect`](#rect) |  | required | The bleed box (the crop box when the file gives none). |
| `trim` | [`Rect`](#rect) |  | required | The trim box (the crop box when the file gives none). |
| `art` | [`Rect`](#rect) |  | required | The art box (the crop box when the file gives none). |

## Definitions

The value shapes the schema defines once and names by `type` (KitModel M31):

### `CosEntry`

One entry of a dictionary: its key, as text or (when its bytes are not UTF-8) in hexadecimal, and its value.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `value` | [`CosObject`](#cosobject) |  | required |  |

Told apart by the one member it holds:

- `key`: `key`: string
- `keyBin`: `keyBin`: string

### `CosObject`

A PDF object, losslessly: a boolean, an integer within ±2^53 or an array as itself, everything else an object told apart by its one member (KitModel M28(c)).

Value: boolean, or integer, or array of [`CosObject`](#cosobject), or object that is one of `null`, `int`, `real`, `realBits`, `str`, `bin`, `name`, `nameBin`, `dict`, `stream`, `ref`.

### `OverlayEntry`

One edited PDF object of the overlay, or the trailer: the object as the edit left it, or freed.

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `epoch` | string |  | required | The base it was written against (the `Pdf` object's `epoch` then); an entry of another epoch is deleted by the repair. |
| `gen` | integer (≥ 0, ≤ 65535) |  |  | The object's generation number; left out only in the trailer's entry. |
| `detached` | array of one of `annots`, `kids`, `fields` |  |  | For an object added since the base, the lists its document leaves it out of (a page's `/Annots`, a `/Kids`, the form's `/Fields`), so that the repair does not put it back. |

Told apart by the one member it holds:

- `object`: `object`: [`CosObject`](#cosobject)
- `freed`: `freed`: `true`

### `Rect`

A rectangle in PDF user space, `[left, bottom, right, top]`: points from the origin of the unrotated page, y up, before the page's `/Rotate` and `/UserUnit`, rounded to 0.001 point.

Value: [number, number, number, number].

### `Widget`

One place a form field shows (a widget annotation).

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `page` | string |  |  | The page it is on, by tool id (`page:<id>`); left out when it is on none. |
| `pdfRect` | [`Rect`](#rect) |  |  | Its rectangle. |
| `state` | string |  |  | A check box's or radio button's current appearance state (`/AS`), as the file names it. |
| `onState` | string |  |  | The appearance state that shows it on, as the file names it. |
| `locked` | boolean |  | required | Its properties cannot be changed. |
| `hidden` | boolean |  | required | It is not shown and takes no input. |
| `rotation` | integer (≥ 0, ≤ 270, multiple of 90) | degrees | required | How far its content is turned, clockwise. |

## Shared types

The shared types this format stores, defined in kition-sdk:

- [`kdm.AssetRef`](https://github.com/KitionAI/kition-sdk/blob/main/docs/platform/shared-types.md#kdmassetref)
- [`kdm.Color`](https://github.com/KitionAI/kition-sdk/blob/main/docs/platform/shared-types.md#kdmcolor)
- [`kdm.CommentAnchor`](https://github.com/KitionAI/kition-sdk/blob/main/docs/platform/shared-types.md#kdmcommentanchor)

## Not yet described

The schema describes every value.

<!-- kition-format:end -->

## A minimal file

The replica's content of a one-page PDF (one Letter page, no annotations, fields or bookmarks) just
opened, as the kit stores it; the kit mints a new epoch and new object ids for every replica, and
the document id is the one the file's bytes name (a test checks that this is what it stores, its
minted ids aside):

```json
{
  "docId": "d1931e13-528f-8244-8514-2bcec0d98b8d",
  "kdm": 1,
  "kit": "kit.pdf",
  "objects": {
    "01a24ac7-4311-744f-a524-f1bcddfa752f": {
      "$type": "Page",
      "boxes": {
        "art": [0, 0, 612, 792],
        "bleed": [0, 0, 612, 792],
        "crop": [0, 0, 612, 792],
        "media": [0, 0, 612, 792],
        "trim": [0, 0, 612, 792]
      },
      "height": 792,
      "id": "p3",
      "rotation": 0,
      "width": 612
    },
    "pdf": {
      "$type": "Pdf",
      "base": {
        "asset": "kition-asset:d1931e13528fb24405142bcec0d98b8d71f087847caa60fa8a2fe1b4393f868d",
        "mime": "application/pdf",
        "size": 329
      },
      "baseMax": 3,
      "epoch": "01a24ac7-430f-77b7-bae4-f54c434ba4ef",
      "pages": ["01a24ac7-4311-744f-a524-f1bcddfa752f"]
    }
  },
  "schemaVersion": 1
}
```

- `docId`, `kdm`, `kit`, `schemaVersion`: the content's header; the document id is the UUID the
  PDF's bytes name, since the file carries none yet.
- `pdf.base`: the 329-byte PDF, named by its SHA-256; `baseMax`: its highest object number;
  `epoch`: the base the edits are written against. The overlay is empty (nothing is edited), so it
  is left out, as are the empty `fields`, `bookmarks` and `comments`.
- The `Page`: its id `p3` (the page carries no id of its own, so it is named by its object number),
  its displayed size in points, no rotation, and its five boxes, all the media box. Its empty
  `annotations` and `links` are left out.
