# Changelog

## Unreleased

- Version 0.2.0: Kition's vocabulary unification is an incompatible change, so every Kition
  package moves from 0.1.x to 0.2.0 together. Protocol and format versions stay 1.
- The person's view (page and camera) is kept by the host (`view-state`), not in the browser's
  storage.
- Comments are PDF annotations on every host; a comment written for a known person carries their
  identity in `/KitionAuthor` beside the name. The headless kit declares `model.liveStart` and
  `model.liveReceive`.
- A PDF carries its document id in `/Info /KitionDocId`, written by the kit's first save;
  `file.identity` reads it and `file.fork` writes a new one.
- A certified document refuses, before the edit, what its certification's DocMDP level does not
  allow, and says why.
- Co-editing: a writing command the lease table does not name locks the pages it names, or the whole
  document; a lease held from a press or a focus is confirmed before its commit writes.
- No document scripts: `script.run`, `script.list`, `script.set`, `script.enabled` and
  `form.setScript` are removed, with the editor's JavaScript console and document scripts entries.
  A script the file holds is kept as it is; `form.listActions` lists one as not run, and
  `form.setActions` refuses a script.

## 0.1.0

The first public version of Kition PDF.
