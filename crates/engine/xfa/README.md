# kition-pdf-xfa

XFA forms (XFA 3.3, the template and layout parts). Layer L3; depends on `kition-pdf-cos` and
`kition-pdf-fonts` only.

A dynamic XFA form is a PDF shell around an XML template (`/AcroForm /XFA`): one placeholder page
("requires Adobe Reader") and `/NeedsRendering true`. Viewers without an XFA engine show the
placeholder. This crate reads the template, lays it out, and writes ordinary pages and AcroForm
fields into the document, so everything else in Kition PDF (rendering, filling, saving, printing,
the automation tools) works on it unchanged. The engine does this when it opens such a form.

## What it does

- **Packets** (`read_packets`): the XDP from one stream or the `(name, stream)` array; UTF-8
  and UTF-16; capped at 64 MB.
- **Template** (`parse`): subforms, areas, fields, draws, exclusion groups, page sets with
  page areas, content areas and media; measurements in mm, cm, in, pt and px; fonts, paragraphs,
  margins, borders (edge order rules), captions with reserves, check-button items, pictures,
  rich text (`exData` XHTML: paragraphs, `br`, bold/italic/underline/size spans, embedded fields),
  inline JPEG, PNG and GIF images, lines, rectangles, occurrences, `breakBefore`/`breakAfter`, overflow
  leaders, `columnWidths` and `colSpan`.
- **Layout** (`layout`): positioned, `tb`, `lr-tb`/`rl-tb`, `table` and `row` layouts; a
  container without a width is as wide as its content; flow across content areas and pages with
  page masters chosen by occurrence; a table's header row repeats after a break; presence
  `hidden` takes no space, `invisible` takes space; repeating subforms get their initial
  instances, in flowed content and in a top-to-bottom container inside positioned content (a
  table in an area) alike; fields that compute the page number or count on layout show the numbers.
- **PDF** (`pdf::write_form`): pages with content streams in the standard 14 fonts (Arial and
  friends → Helvetica, Courier New → Courier, serif faces → Times; nothing is embedded), JPEG
  XObjects, and widgets: text (multi-line, max length, alignment), date (`AFDate`
  format and keystroke actions from the picture clause), check boxes and radio groups (from
  `exclGroup`), push buttons with Reset / Print / Save As / URI actions recognised from their
  scripts. Appearance streams are left empty for the forms layer to generate. Each field keeps
  its SOM path in `/PCSom`; the AcroForm gets `/PCXfaLayout` so a saved form is not laid out
  twice. The XFA packets stay, so XFA viewers keep rendering the form from them.

- **Data** (`data`): the `datasets` packet. On layout, a field takes its value from the data
  node at its data path: its SOM path without areas, which are named in SOM expressions but are
  not data scopes (`data_path`, as XFA viewers bind) (dates in ISO form, check and radio states by their on values), and a
  repeating subform or row gets as many instances as the data has. `write_datasets` merges the
  AcroForm fields' values (by `/PCSom`, or by the Designer field names of a static form) into
  the existing `xfa:data`: only the bound nodes' text changes and missing nodes are added, so
  unbound data, other namespaces, attributes and comments stay byte for byte. Values it can't
  write (a node holding structured content, absurd SOM indices, a packet that is neither UTF-8
  nor UTF-16) come back as warnings; UTF-16 packets are written back as UTF-16. `read_values`
  goes the other way, so a form filled here shows its values in XFA viewers and a form
  filled there shows them here. The engine does both: values on open (recorded in the
  document's warnings), the packet after every form edit.

Layout measures each container once per (node, width): width-less containers would otherwise
be measured exponentially often in their nesting. A measurement budget backs this up.

- **Scripts are never run.** Kition runs no XFA script, JavaScript or FormCalc: the template
  keeps them as they are and they do nothing here. `script` reads the form as a script would
  see it (`form_tree`: the instance tree with values, presence and access, and the
  `ScriptEvent`s a template declares, built within `MAX_FORM_NODES` objects; `has_scripts`
  says whether a template has any), applies the presence and access overrides a file already
  holds (`/PCXfaOverrides`, below) before every layout, writes data operations
  (`write_data_ops`) and lays the form out again (`rerender`). No code in the workspace
  evaluates a script.

  Private keys Kition PDF writes (other viewers ignore them):

  | Key | Where | Holds |
  | --- | --- | --- |
  | `/PCSom` | generated fields | the field's SOM path, so values go back to the data |
  | `/PCXfaLayout` | AcroForm | what laying out produced, so a saved form is not laid out again |
  | `/PCXfaOverrides` | AcroForm | `<< /Presence << /som (hidden) … >> /Access << /som (readOnly) … >> >>`: presence and access by SOM path (instance 0 of a repeating subform stands for all), as earlier versions of Kition PDF wrote them when they ran a form's scripts; applied to the template before every layout. XFA viewers draw from the XFA packets and don't read it; at most 10 000 entries are read or written |
  | `/PCXfaClick` | generated push buttons | `true`: the template has a click script for this button. Such buttons carry no `/A`: an XFA script is never written as a `/S /JavaScript` action other viewers would run. Kition PDF does not run the script |

## API sketch

```rust
if kition_pdf_xfa::is_dynamic(&doc) {
    let report = kition_pdf_xfa::render_into(&mut doc)?;   // pages, fields, warnings
    for f in kition_pdf_forms::fields(&doc) { kition_pdf_forms::redraw_field(&mut doc, &f.name)?; }
}
let form = kition_pdf_xfa::layout_xml(template_xml)?;       // pages of items, for tests
```

## Deliberately not done (yet)

- **Data binding** is the default one only: explicit `bind ref` expressions, global binding and
  data descriptions are not followed, and no standalone XML or XDP data file is imported or
  exported.
- **Scripting.** None: Kition runs no script of a form (JavaScript or FormCalc), so values a
  script would set on open, on a change or on a click (initialize, calculate, validate, change,
  exit, click, ready) are not set, rows a script would add are not added, and presence a
  script would change stays as the template and data say. The scripts stay in the template.
- **Static XFA forms** (`/NeedsRendering` absent, AcroForm fields present) keep their AcroForm;
  only their data is read and written.
- **Field kinds.** Choice lists become combo boxes (editable with `textEntry`) or list boxes
  (`open="always"`, multi-select with `open="multiSelect"`), with the shown items and the saved
  values of `<items save="1">` as the options; the data holds saved values, several on
  separate lines. Password fields are password text fields. Signature fields are `/Sig` fields
  the app can sign. Image fields show the picture the data or template holds (JPEG, PNG, GIF)
  but a new picture can't be chosen; barcode fields show their value as text, not as bars.
- Missing: `keep` constraints, `subformSet` relations, `rl-tb` is mirrored `lr-tb`, font
  metrics are the approximate Helvetica ones, and line heights are 1.15 × size.
- Acrobat is not an oracle here (nothing is taken from it): layout follows the specification, and
  fidelity has been checked by eye on real government forms, not pixel-compared.
