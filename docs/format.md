# The pdf file format

What Kition PDF stores. The sections outside the generated part are written by hand; see
kition-base's `docs/platform/kit-format-page.md` for what each holds, and
`docs/platform/data-architecture.md` for the layers they build on.

## The file and its entries

Kition PDF edits one kind of file, **`.pdf`** (media type `application/pdf`, `kit.json` format
`pdf`); a new document is a blank Letter page (612 × 792 points). The kit has no Kition document
file of its own (`KitModel` M25 to M27 do not apply): the PDF is the document. Its object graph is
the model, and a save is incremental, appending only the objects an edit changed, so every byte the
kit does not understand (other revisions, XMP, embedded files, scripts, XFA packets, signatures)
stays as it was. A Kition container around it would hold the same bytes again and lose that.

What this page describes is the document's **KDM state** (`kit.pdf`, `crates/kdm/kdm-model`), the
form in which the kit keeps a document in step between people, drafts and checkpoints. Its root,
the one `Pdf` object (id `pdf`), holds:

- `base`, the PDF the edits apply to, as an asset reference (`KitModel` M30): the file as it was
  opened, or as the last full rewrite left it (applying redactions, sanitizing, changing security,
  converting an encrypted file to PDF/A). The bytes are the host's; the KDM state names them by their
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

A PDF carries no Kition identity (document-data A1): the KDM state's document id (`KitModel` M7)
is the one the file's bytes name (a UUID of their SHA-256), never written into the file. The two error codes of a Kition container do not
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

A **frame** (an annotation's, a link's and a widget's `frame`, each of a page's `boxes`):
`{x, y, width, height}` in points, `x` and `y` the top-left corner from the top-left corner of the
page's media box, y down, before the page's rotation and after its user unit, rounded to 0.01
point. On a page that is neither turned nor cropped it is the `frame` every command takes (they
take the displayed page's); it does not move when the page is turned or cropped. A page's boxes,
of a page whose crop box is the media box less 10 points at each side:

```json
{ "media": { "x": 0, "y": 0, "width": 612, "height": 792 },
  "crop": { "x": 10, "y": 10, "width": 592, "height": 772 }, "bleed": { "x": 10, "y": 10, "width": 592, "height": 772 },
  "trim": { "x": 10, "y": 10, "width": 592, "height": 772 }, "art": { "x": 10, "y": 10, "width": 592, "height": 772 } }
```

A form field's **value**, **default**, **choices** and **widgets**:

```json
"value":   ["L"]
"options": [{ "value": "S", "label": "Small" }, { "value": "L", "label": "Large" }]
"widgets": [{ "page": "page:p3", "frame": { "x": 72, "y": 272, "width": 128, "height": 20 }, "locked": false, "hidden": false, "rotation": 270 }]
```

A comment thread's **anchor** is the shared `kdm.CommentAnchor`: the page's id, the top-left
corner of the annotation in view space (points from the top-left corner of the displayed page, y
down, after its rotation) and a label:

```json
{ "page": "page:p3", "point": { "x": 72, "y": 72 }, "label": "Page 1" }
```

`comment.list` and `comment.goto` add a text markup thread's `quote`, the page text under its quads
(`"quote": "We spent 1,840 on seed"`); it is read from the page, not stored.

An **overlay entry** (`Pdf.overlay`), keyed by the object's number in the base (`"12"`), by
`<actor>.<n>` for an object added since (the adding KDM state's actor id in hexadecimal and a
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
once never take the same key, and each KDM state numbers added objects itself when it reads them.

## Units

The `KitModel` M29 units: a page's `width` and `height`, a `strokeWidth` and every number of view
space (a thread anchor's point) and of a frame are points, after the page's `/UserUnit`; an angle (a
page's and a widget's `rotation`) is in degrees clockwise, a multiple of 90; a colour component and
an `opacity` are fractions from 0 to 1; a date (`modified`, `created`) is an ISO 8601 UTC string,
left out when the file gives none. The kit's own other units:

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
(`comment.add`'s `rectangle`, `ellipse`, `textBox`, `strikethrough`, `arrow`, `cloud`;
`form.addField`'s `checkbox`), not the PDF's subtype name (`Square`, `Circle`, `FreeText`), which
stays in the code that reads and writes the file. Rectangles are frames of the page; the file's
`/Rect` (`[left, bottom, right, top]` in PDF user space, y up) stays in that code too. A comment's `reviewState` and a state reply's `state` are lower camel case words
(`accepted`, `marked`), converted from the file's `/State` names (`Accepted`, `Marked`) where the
file is read. Other members that name something of the file use the file's word for it: a widget's
appearance `state` and `onState` (`Yes`, `Off`) and a field's `appearance` (its `/DA` string). A
field's flags are booleans of their own in the words `form.listFields` reads (`readOnly`,
`required`, a text field's `multiline`, `comb`, …), and its `align` is `left`, `center` or
`right`. A field's `actions` is a SHA-256 of its
scripts and button action, so a change to them shows, not the scripts.

## What can be linked to

The kit declares no `view` members of its own yet: a link names the document. Its diagnostics name
a page by its number counted from 1 (`page`), and the objects its tools name by tool id are pages
(`page:<id>`), form fields (`field:<id>`), bookmarks (`bookmark:<id>`), comments (their
annotation, `comment:<id>`, the annotation's `/NM`), comment threads (`thread:<id>`; a thread's
`Comment` objects are parts of it) and links (`link:<id>`).

## Round trip

**`.pdf`.** Nothing is read into a model of the kit's own: the KDM state keeps the file's bytes as
its base and every edit as the PDF objects it changed, and the file the kit saves is the base with
those objects appended as one incremental update (a document nothing changed saves as the same
bytes). Everything in the file is kept: objects the kit does not understand, earlier revisions,
XMP, embedded files, scripts and XFA packets. A full rewrite (applying redactions, sanitizing,
adding, changing or removing a password, converting an encrypted file to PDF/A, print imposition,
Save As with optimization, saving a damaged file whose cross-reference chain had to be rebuilt)
writes only the objects reachable from the trailer, renumbered: it drops unreachable objects and
earlier revisions, which is what redaction and sanitizing are for, and becomes the new base. A
password is never in the KDM state; each person opens a protected base with their own.

**Kition's own keys in the file.** Where PDF has no place for something the kit keeps, it writes a
private key of its own into the dictionary concerned (ISO 32000-2 §7.3.7 lets a reader ignore a key
it does not know), so another reader shows the document as it would without it:

No user id goes into a file (KitCommon CM-C13): the two keys below hold user ids, so the kit keeps
them in the open document and its KDM state only, and no save writes them
(`kition_pdf_cos::PRIVATE_COMMENT_KEYS`). Nor are they read from a file: an object read from the
file's bytes comes without them. The comments part stored beside the file gives them back when it
opens.

- `/KitionAuthor` in a comment annotation: the identity of the person who wrote it, beside `/T`,
  their display name.
- `/KitionMentions` in a comment annotation: the people its text mentions, an array of
  dictionaries `<< /Person (user:42) /Name (Ada) /Start 4 /Length 4 >>` in the order the text
  says them: the person's id, the name shown, and where `/Contents` says "@" + the name, in UTF-16
  units (as a JavaScript string counts). The text itself stays the plain "@Name" in `/Contents`
  (and in a text box's `/RC`). A mention is read only where `/Contents` still says "@" + its name
  there; a change of the text keeps the mentions it leaves alone, moved with the text, and drops
  those it touches. `comment.list` and the `Comment` objects' `mentions` read them.

<!-- kition-format:begin (generated by kition-base tools/format-page.mjs from the schema; edit the schema, not this text) -->

## Object types

Generated from the kit's `model/schema.json` (`kit.pdf`, schema version 1). The root type is `Pdf`. A field left out of an object is empty (KitModel M5); a value's kinds are KitModel's field kinds, and a described value has the shape given here (KitModel M31).

### `Pdf`

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `base` | blob | [`kdm.AssetRef`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmassetref) |  |
| `baseMax` | integer |  |  |
| `bookmarks` | list | `Bookmark` | "bookmarks" |
| `comments` | list | `CommentThread` | "comment threads" |
| `epoch` | string |  |  |
| `fields` | list | `Field` | "form fields" |
| `overlay` | map | every entry [`OverlayEntry`](#overlayentry) | The edits over the base, one entry per changed PDF object: the key is the object's number in the base (`"12"`), `<actor>.<n>` for an object added since the base (the adding KDM state's actor id in hexadecimal and a counter), or `trailer` for the file trailer when an edit changed it. |
| `pages` | list | `Page` | "pages" |

### `Annotation`

read-only (kept as read); tool id `comment:` + `id`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `author` | string |  | optional, "author: the person's identity, else the name" |
| `body` | text | plain text | "text" |
| `color` | json | [`kdm.Color`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmcolor) | optional, "colour: {rgb: "#RRGGBB"}, {gray: g} or {cmyk: [c, m, y, k]} (fractions 0 to 1)" |
| `fill` | json | [`kdm.Color`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmcolor) | optional, "fill colour: {rgb: "#RRGGBB"}, {gray: g} or {cmyk: [c, m, y, k]} (fractions 0 to 1)" |
| `frame` | json | [`office.Frame`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#officeframe) | optional, "position and size on its page: {x, y, width, height}, points from the top-left corner of the page, y down" |
| `id` | string |  | read-only |
| `kind` | string |  | optional, "annotation kind: the word comment.add takes (note, highlight, underline, strikethrough, squiggly, replace, rectangle, ellipse, line, arrow, ink, textBox, callout, stamp, polygon, cloud, polyline, caret, attachment), else redaction, sound or another lower camel case word" |
| `locked` | boolean |  | "locked" |
| `marked` | boolean |  | "checked" |
| `modified` | string |  | optional, "modification date, ISO 8601 UTC" |
| `name` | string |  | optional, "author's name" |
| `opacity` | number | fraction | optional, "opacity (a fraction)", ≥ 0, ≤ 1 |
| `replyTo` | string |  | optional, "the annotation it replies to, by id (`comment:…`)" |
| `reviewState` | string |  | optional, "review state, a lower camel case word: accepted, rejected, cancelled, completed or none" |
| `state` | string |  | optional, "the state a status reply sets, a lower camel case word: accepted, rejected, cancelled, completed, none, marked or unmarked" |
| `strokeWidth` | number | points | optional, "border width in points", ≥ 0 |

### `Bookmark`

read-only (kept as read); tool id `bookmark:` + `id`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `children` | list | `Bookmark` | "children" |
| `expanded` | boolean |  | "shown expanded" |
| `id` | string |  | read-only |
| `page` | string |  | optional, "the page it goes to" |
| `title` | string |  | "title" |

### `Comment`

read-only (kept as read).

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `annotation` | string |  | optional, read-only, "its annotation's id (`comment:…`), which the comment commands take" |
| `author` | string |  | optional, "author: the person's identity, else the name (left out when the file names none)" |
| `body` | text | plain text | "text" |
| `created` | string |  | optional, "date, ISO 8601 UTC (left out when the file gives none)" |
| `mentions` | json | [`kdm.CommentMentions`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmcommentmentions) | optional, "the people the body mentions", Each person's id and name and the "@Name" it covers in the body, in UTF-16 units; read from the annotation's private key /KitionMentions where the body still says them, left out when none. |
| `name` | string |  | optional, "author's name" |

### `CommentThread`

read-only (kept as read); tool id `thread:` + `id`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `anchor` | json | [`kdm.CommentAnchor`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmcommentanchor) | "where it is: page (its id), point (view space: points from the top-left of the displayed page, y down) and label", `page` is the page's id (`page:…`), `point` the top-left corner of the annotation's frame in view space (points from the top-left corner of the displayed page, y down, after the page's rotation), `label` `Page <number>`. |
| `annotation` | string |  | optional, read-only, "its annotation's id (`comment:…`), which the comment commands take" |
| `comments` | list | `Comment` | "comments" |
| `id` | string |  | optional, read-only |
| `resolved` | boolean |  | optional, "resolved" |

### `Field`

read-only (kept as read); tool id `field:` + `id`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `actions` | string |  | "actions" |
| `align` | enum | one of `left`, `center`, `right` | "alignment" |
| `appearance` | string |  | "default appearance" |
| `comb` | boolean |  | optional, "a text field spreads its characters over equal boxes" |
| `commitImmediately` | boolean |  | optional, "a choice field's value is set as soon as one is picked" |
| `default` | json | array of string | "default value", The value a reset gives back, as `value` holds one. |
| `editable` | boolean |  | optional, "a combo box takes text of its own" |
| `fileSelect` | boolean |  | optional, "a text field takes a file's path" |
| `id` | string |  | read-only |
| `kind` | enum | one of `text`, `checkbox`, `radio`, `comboBox`, `listBox`, `button`, `signature`, `date`, `image` | "the control the field is", `date` is a text field with the standard date format, `image` a push button that takes a picture when clicked. |
| `label` | string |  | optional, "what a person knows the field by", The field's alternate name (`/TU`), which a viewer also shows as its tooltip. |
| `maxLength` | integer |  | optional, "maximum length", ≥ 0 |
| `multiSelect` | boolean |  | optional, "a list box takes several options" |
| `multiline` | boolean |  | optional, "a text field's text wraps onto several lines" |
| `name` | string |  | read-only |
| `options` | json | array of object: `value`, `label` | "choices", A choice field's choices, and a check box's or radio group's export values, in the file's order. |
| `password` | boolean |  | optional, "a text field hides what is typed" |
| `radiosInUnison` | boolean |  | optional, "radio buttons of the same export value turn on together" |
| `readOnly` | boolean |  | "read-only" |
| `required` | boolean |  | "required" |
| `richText` | boolean |  | optional, "a text field holds rich text" |
| `scroll` | boolean |  | optional, "a text field scrolls to take more text than it shows" |
| `sort` | boolean |  | optional, "a choice field's options are sorted" |
| `spellCheck` | boolean |  | optional, "a text or choice field's text is spell-checked" |
| `value` | json | array of string | "value", A text field's text; a check box's or radio group's selected appearance state (none when off); a choice field's selected export values. |
| `widgets` | json | array of [`Widget`](#widget) | "widgets", Where the field shows, one widget after another. |

`Field.options[]` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `value` | string |  | required | The export value a choice stores. |
| `label` | string |  | required | The text shown for it. |

### `Link`

read-only (kept as read); tool id `link:` + `id`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `border` | boolean |  | "draws its border rectangle" |
| `color` | json | [`kdm.Color`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmcolor) | optional, "border colour: {rgb: "#RRGGBB"}, {gray: g} or {cmyk: [c, m, y, k]} (fractions 0 to 1)" |
| `frame` | json | [`office.Frame`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#officeframe) | optional, "position and size on its page: {x, y, width, height}, points from the top-left corner of the page, y down" |
| `highlight` | enum | one of `none`, `invert`, `outline`, `inset` | "how it shows when clicked" |
| `id` | string |  | read-only |
| `other` | string |  | optional, "another action" |
| `strokeWidth` | number | points | optional, "border width in points", ≥ 0 |
| `toPage` | string |  | optional, "the page it goes to" |
| `url` | string |  | optional, "web address (a link has one of url, toPage and other)" |

### `Page`

read-only (kept as read); tool id `page:` + `id`.

| Field | Kind | Value | Notes |
| --- | --- | --- | --- |
| `annotations` | list | `Annotation` | "annotations" |
| `boxes` | json | members `media`, `crop`, `bleed`, `trim`, `art` | "page boxes (media, crop, bleed, trim, art), each a frame: points from the top-left corner of the page, y down" |
| `height` | number |  | "displayed height in points (after rotation and the page's user unit)", ≥ 0 |
| `id` | string |  | read-only |
| `label` | string |  | optional, "page label" |
| `links` | list | `Link` | "links" |
| `rotation` | integer | degrees | "rotation in degrees, clockwise", ≥ 0, ≤ 270 |
| `width` | number |  | "displayed width in points (after rotation and the page's user unit)", ≥ 0 |

`Page.boxes` members:

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `media` | [`office.Frame`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#officeframe) |  | required | The media box. |
| `crop` | [`office.Frame`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#officeframe) |  | required | The crop box (the media box when the file gives none). |
| `bleed` | [`office.Frame`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#officeframe) |  | required | The bleed box (the crop box when the file gives none). |
| `trim` | [`office.Frame`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#officeframe) |  | required | The trim box (the crop box when the file gives none). |
| `art` | [`office.Frame`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#officeframe) |  | required | The art box (the crop box when the file gives none). |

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

### `Widget`

One place a form field shows (a widget annotation).

| Member | Value | Unit | Default | Meaning |
| --- | --- | --- | --- | --- |
| `page` | string |  |  | The page it is on, by tool id (`page:<id>`); left out when it is on none. |
| `frame` | [`office.Frame`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#officeframe) |  |  | Its position and size on its page. |
| `state` | string |  |  | A check box's or radio button's current appearance state (`/AS`), as the file names it. |
| `onState` | string |  |  | The appearance state that shows it on, as the file names it. |
| `locked` | boolean |  | required | Its properties cannot be changed. |
| `hidden` | boolean |  | required | It is not shown and takes no input. |
| `rotation` | integer (≥ 0, ≤ 270, multiple of 90) | degrees | required | How far its content is turned, clockwise. |

## Shared types

The shared types this format stores, defined in kition-base:

- [`kdm.AssetRef`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmassetref)
- [`kdm.Color`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmcolor)
- [`kdm.CommentAnchor`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmcommentanchor)
- [`kdm.CommentMentions`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#kdmcommentmentions)
- [`office.Frame`](https://github.com/KitionPkg/kition-base/blob/main/docs/platform/shared-types.md#officeframe)

## Not yet described

The schema describes every value.

<!-- kition-format:end -->

## A minimal file

The KDM state's content of a one-page PDF (one Letter page, no annotations, fields or bookmarks) just
opened, as the kit stores it; the kit mints a new epoch and new object ids for every KDM state, and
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
        "art": { "height": 792, "width": 612, "x": 0, "y": 0 },
        "bleed": { "height": 792, "width": 612, "x": 0, "y": 0 },
        "crop": { "height": 792, "width": 612, "x": 0, "y": 0 },
        "media": { "height": 792, "width": 612, "x": 0, "y": 0 },
        "trim": { "height": 792, "width": 612, "x": 0, "y": 0 }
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
