# Development

How to build Kition PDF from source, run its tests, take the README's pictures and publish the
kit's package. To use PDF, start with the [README](../README.md).

## Repository layout

| Path | Contents |
| --- | --- |
| `crates/` | The engine (Rust), in groups: `kdm`, `engine`, `formats`, `render`, `support`; compiled to WebAssembly for the editor |
| `bindings/` | The engine's two outlets: `wasm` (the in-page editor's engine, behind Kition's `KitDocument` contract) and `headless` (the `kition-pdf` program for Kition's agent and `kition mcp`) |
| `web/` | The kit's editor (React, on kition-sdk's `@kition/sdk/editor`) |
| `agent/` | The agent guide and checks (KHP) |
| `conformance/` | The sample PDFs the conformance checks open (KHP) |
| `kit.json` | The kit manifest (KHP) |
| `features.yaml`, `cases/` | The feature catalogue and its cases ([quality.md](quality.md)) |
| `docs/` | Documents: entry documents at the first level, parity documents in `docs/parity/`, feature documents in `docs/features/` |
| `assets/` | Fonts and demo data the engine and its tools use; `readme/`: the README's pictures |
| `tools/` | The repository's own tools: `tools/xtask` (`cargo xtask`) and `tools/parity` (the Acrobat feature list `cargo xtask parity` checks) |
| `vendor/` | Patched third-party crates the workspace uses in place of the published ones ([vendor/README.md](../vendor/README.md)) |

Three rules must never be broken and override everything else:
[Never crash](architecture.md#never-crash), the [Asset policy](#asset-policy) and
[Other vendors' products](#other-vendors-products).

## Build and test

Clone [kition-fonts](https://github.com/KitionAI/kition-fonts) next to this repository first
(`git clone https://github.com/KitionAI/kition-fonts ../kition-fonts`): some tests add its fonts
the way a host does, and `pnpm engine` copies a font from it. Keep `KITION_FONTS_DIR` unset. Set
at build time, it builds in the Japanese and Arabic faces of the checkout it names, and a test that
needs a face the checkout lacks fails and names it
([crates/support/fonts/README.md](../crates/support/fonts/README.md)).

```sh
cargo test --workspace
cargo build --release -p kition-pdf                    # the headless kit: target/release/kition-pdf
cd web && pnpm install && pnpm engine && pnpm test:flow
```

`pnpm engine` builds `bindings/wasm` into `web/public/engine`. `pnpm dev` serves `dev.html`, the
editor in a development host; `web/package.json` lists the other browser tests (`test:modes`,
`test:search`, `test:selection`, `test:save`, …).

The check every change passes is `cargo xtask ci` ([quality.md](quality.md)), which runs in the kit's
CI run; `cargo xtask --help` lists the other tasks.

Kition's kit CI runs on GitHub on every push to `ci/**`: the Rust checks, `cargo xtask ci`, and
each `test:*` script of `web/` as its own job, except the scripts `.github/kit-ci.json` excludes.
`test:performance` is excluded because it needs a private corpus: a manifest of local PDFs that
are never committed or uploaded ([web/tests/performance.md](../web/tests/performance.md)). Run
it on a machine that has the corpus, one benchmark at a time after the other tests:

```sh
cd web && pnpm engine
node tests/performance.mjs --manifest <corpus-manifest.json> --out <report.json> --browser chromium
```

`test:search` and `test:selection` are excluded because their probe (`web/tests/search-probe.mjs`)
patches the editor's `RasterViewport` to read the view it shows, and `@kition/sdk/editor` does not
export that class (only its types), so they cannot find it in the package, installed or linked,
until it does. The other browser harnesses observe the live editor
through `KitEngine` (`@kition/sdk/editor`) and `KitPeer` (`@kition/sdk/protocol`), which
`web/tests/sdk-editor.mjs` and `web/tests/sdk-protocol.mjs` import through Vite.

Two files under `docs/` are read by `cargo xtask assets`: [attribution.toml](attribution.toml), the
list of every asset with its source, license and SHA-256, and [attribution.md](attribution.md),
generated from it by `cargo xtask assets --write`.

### The headless kit for an agent

`kition mcp`, a command of the Kition command line (`npm install -g @kition/cli`), serves
`kition-pdf` as MCP tools (`pdf_inspect`, `pdf_run`, `pdf_check`, …) on a folder of PDFs, for any
MCP client. `--kit` names a kit executable built here instead of the installed kit; it finds
`kit.json` above the executable:

```sh
cargo build --release -p kition-pdf
kition mcp --workspace <folder> --kit target/release/kition-pdf
```

[agent/guide.md](../agent/guide.md) is the guide a model reads first, and
[writing-format.md](writing-format.md) lists every command.

### The editor's dependencies

The editor uses two packages: kition-sdk's `@kition/sdk` (its subpaths `/editor`, `/host`,
`/protocol` and `/dev-host`) and Kition Tessera's `@kition/tessera` (`/ui`). By default
`pnpm install` in `web/` installs them from npm, at the versions the committed
`web/pnpm-lock.yaml` pins, so the editor needs no other checkout. Until their first release they
come from the rehearsal copies, `@kitionstage/sdk` and `@kitionstage/tessera`, which
`web/package.json` installs under the final names by npm alias. To develop against local
checkouts instead, run `KITION_LINK=1 pnpm install` in `web/`: `web/.pnpmfile.cjs` then links
kition-sdk's `packages/sdk` and kition-tessera's `packages/tessera` from the checkouts next to this
repository (or the ones `KITION_SDK` and `KITION_TESSERA` name). Both packages' exports point at
their built `dist/`, so build them first (`pnpm --filter @kition/sdk build` in kition-sdk,
`pnpm build` in kition-tessera's `packages/tessera`). The linked install rewrites
`web/pnpm-lock.yaml`; do not commit a lockfile changed that way.

## Take the README pictures

[`web/scripts/readme-shots.mjs`](../web/scripts/readme-shots.mjs) takes the editor pictures in
`assets/readme/` with kition-sdk's shared runner (`tools/readme-shots/` there): the development
host in Classic mode, light theme, English, 1440 × 900 at device scale 2, on the kition-showcase
samples `reviewed-quarterly-report`, `confidential-exhibit-bates`, `volunteer-handbook-outline`,
`swim-club-registration-form` and `redacted-incident-memo`. It needs kition-sdk and
kition-showcase checkouts next to this repository (or `KITION_SDK` and `KITION_SHOWCASE`), the
engine in `web/public/` (`pnpm engine`), and no HTTP proxy set:

```sh
cd web
node scripts/readme-shots.mjs                 # every picture, or name some: hero forms
cd ../assets/readme
pngquant --quality 70-90 --force --ext .png hero.png pages.png bookmarks.png forms.png redaction.png
```

Each picture stays under 400 KB. The `made-*.png` pictures are copies of kition-showcase samples'
`thumb.png`. Every file in `assets/readme/` has an entry in [attribution.toml](attribution.toml)
with its SHA-256: after retaking a picture, update its `sha256` there and run
`cargo xtask assets --write`, then `cargo xtask assets`.

## Publish

Kition PDF is published on npm, as `@kition/pdf` (the editor, the engine and its fonts: the
`pdf-ui/` folder) and `@kition/pdf-<platform>` (`kit.json` and the headless executable
`kition-pdf` for one platform). They are built on GitHub, never on a developer machine: the Package
workflow (`.github/workflows/package.yml`, which calls Kition's reusable `kit-package.yml`) builds
the commit it is started on, with `gh workflow run package.yml -R KitionAI/kition-pdf`, and
publishes what npm lacks of the version in `kit.json`. A version on npm is never replaced: bump
`version` in `kit.json` to publish a change. Releasing is the maintainers' step.

## Asset policy

This policy has no exceptions beyond the ones it names. An **asset** is any non-code material that
the kit includes, ships, embeds, generates for publication, or shows in its documentation:

- icons, images, illustrations, screenshots and logos;
- fonts;
- colour profiles and other binary data files;
- sounds and video;
- sample, demo and test documents that are committed or published;
- anything the kit renders from those.

### Nothing from Adobe products

- No icons, images, artwork, logos, UI graphics, fonts, stamps, cursors, sample documents or any
  other asset taken from an Adobe product, installer, website, document or package.
  - "Adobe product" includes Acrobat, Reader, Photoshop, Illustrator, Premiere, Lightroom and
    Creative Cloud, including the fonts they install (for example Minion, Myriad, Kozuka and the
    Adobe CJK families).
  - This holds even when Adobe publishes the material under an open licence, if it is **visual
    design**: Source Han, Source Serif, Source Sans and Noto CJK (Source Han rebranded) are not
    used.
  - **One exception: Shippori Mincho** (OFL-1.1, no Reserved Font Name), the serif face for
    Japanese document text. Its kana are FONTDASU's own, but its kanji come from Genryu Mincho, a
    derivative of Source Han Serif. It comes only from kition-fonts
    ([Fonts live in kition-fonts](#fonts-live-in-kition-fonts)), whose `ATTRIBUTION.md` states that
    lineage; the build's barred families (`crates/support/fonts/build.rs`) still bar Source Han
    itself. No other Source Han derivative is allowed; adding one needs a maintainer's approval.
- No Adobe icon or graphic is recreated, traced, redrawn or closely imitated. The kit's visual
  design is its own, and its icons come from `@kition/tessera`.
- Screenshots of Adobe software are never committed, published, linked, shown in docs, used as a
  design source to trace, or placed anywhere in the repository or its outputs.
- The only Adobe-authored material allowed is **non-visual technical data** that is openly licensed
  and required for PDF compatibility. Each item has its own entry in `docs/attribution.toml` with
  `adobe_data = true`, and the list is closed (adding to it needs a maintainer's approval):
  - the CMap resources (BSD-3-Clause), bundled inside the `hayro-cmap` dependency;
  - the standard-14 font metrics and encoding tables of the PDF specification. They are data, not
    typefaces, and are embedded as code in hayro.

### Only open, provable licences

Every asset is one of:

- **Open source:** ISC, MIT, BSD-2-Clause, BSD-3-Clause, Apache-2.0, OFL-1.1, Ubuntu-Font-1.0 or
  Bitstream-Vera.
- **Creative Commons:** CC0-1.0, CC-BY-4.0 or CC-BY-SA-4.0.
- **Public domain.**
- **Contributor-original:** created, photographed or generated by a contributor who owns it and
  licenses it under the project licence (`Apache-2.0`).

Anything else is forbidden, including assets whose licence cannot be proved from the source: system
fonts that are not openly licensed (Apple, Microsoft, Google Android system UI fonts), emoji artwork
from Apple, Microsoft or Samsung, stock photos, "free for personal use" material, and screenshots of
other people's software.

**Screenshots of Kition PDF** are contributor-original. Everything visible in them must itself be
allowed: the kit's UI and icons, OFL fonts, and demo documents built only from allowed assets. A
document that uses proprietary fonts or images is never screenshotted.

### Every asset is attributed

- **`docs/attribution.toml`** is the single source of truth. It has one entry per asset file,
  whether committed, vendored, fetched at build time or bundled through a Cargo dependency. Each
  entry records the path or URL, title and author; the source (URL, with version or commit); the
  SPDX licence and the licence file in the repository; the SHA-256; and how it is used.
- **`docs/attribution.md`** is generated from it (`cargo xtask assets --write`); it is never edited
  by hand.
- **`NOTICE`** keeps the licence notices that the licences require.
- **`cargo xtask assets`** runs in `cargo xtask ci`. It fails if an asset file in the repository has
  no entry, an entry's hash does not match, a licence is not on the allowlist, a licence file is
  missing, or an image, icon or font names Adobe as author or source.
- **`cargo xtask demo-pdf`** downloads its fonts only from `docs/attribution.toml` entries, pinned
  by SHA-256. Afterwards it fails if the PDF embeds any font not in its allowlist, which catches the
  browser silently falling back to a system font.

### Fonts live in kition-fonts

- Font assets, including every Japanese font, live in
  [KitionAI/kition-fonts](https://github.com/KitionAI/kition-fonts), not here. No font file is
  committed to this repository; adding a font means adding it to kition-fonts. (The Latin UI fonts
  in `assets/fonts/`, Inter, JetBrains Mono and Dancing Script, are the exception.)
- kition-fonts is an optional build input, never a Cargo dependency: `KITION_FONTS_DIR=<checkout>
  cargo build` makes `crates/support/fonts/build.rs` embed its fonts as
  `kition_pdf_fonts::KITION_FONTS`. Without it Kition PDF builds, tests and runs, but has no
  Japanese face (Japanese UI text shows replacement boxes, and writing Japanese into a PDF returns a
  clear error); code using `KITION_FONTS` works when it is empty. `docs/attribution.toml` lists it
  as a `[[build_input]]`.

### Adding or changing an asset

Fonts go to kition-fonts instead.

1. Find an asset under an allowed licence from its **original source**: the author's repository or
   a release, not a random mirror. Record the exact version or commit.
2. Confirm the authorship. It must not be Adobe. Keep the licence text.
3. Add the file together with its licence file, plus a `docs/attribution.toml` entry. Run
   `cargo xtask assets --write`, then `cargo xtask assets`.
4. If an asset's origin or licence is unclear, it does not go in; ask a maintainer.

An asset found to break these rules is removed from the repository and every output, including
docs, screenshots and generated PDFs, and a maintainer is told at once.

## Other vendors' products

- Nothing is read, disassembled or copied from Acrobat or any other vendor's product.
- Behaviour comes only from public specifications (ISO 32000-2, the Arlington model) and public
  documentation. The repository holds no measurements of another product: no values, timings or
  outputs recorded from it, and no "as <product> does" in code, tests or docs; the behaviour itself
  is stated.
- No GPL, AGPL or LGPL code is copied. Copyleft tools run only as external oracle processes.
- Another product's outputs, corpus files and personal data are never committed.
- Large binary test-oracle fixtures are not committed; they are fetched, pinned by commit and
  checked against their SHA-256.
- Code dependencies follow the same rule as assets: permissive licences only (`deny.toml`,
  `cargo xtask deny`).
