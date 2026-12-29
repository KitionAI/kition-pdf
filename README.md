<div align="center">

# Kition PDF

**Kition PDF: read and edit PDF files, for people and AI agents**

Pages · Comments and replies · Forms · Bookmarks and links · Redaction · Agent tools with checks

[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-5645d4)](LICENSE)
[![npm: @kition/sdk](https://img.shields.io/npm/v/@kition/sdk?label=%40kition%2Fsdk&color=5645d4)](https://www.npmjs.com/package/@kition/sdk)
[![KHP 202612](https://img.shields.io/badge/KHP-202612-5645d4)](https://github.com/kitharness/kitharness)
[![Engine: Rust](https://img.shields.io/badge/engine-Rust%20%2B%20WebAssembly-5645d4)](bindings/wasm)

[Use it in Kition](https://kition.ai) · [Embed it](#embed-it-in-your-app) · [Give it to your agent](#give-it-to-your-agent) · [Showcase](https://github.com/KitionAI/kition-showcase/tree/main/pdf) · [Developer docs](https://developer.kition.ai) · [KHP](https://github.com/kitharness/kitharness)

</div>

A PDF is where documents end up: the signed contract, the form to fill in, the report with
everyone's comments. Many tools only show it. Others change it in ways you cannot see, and a
black box drawn over a name still leaves the name in the file. An AI agent has it worse: it gets
the text out, but cannot answer a comment or fill a field.

Kition PDF reads and edits the PDF itself. You work with page thumbnails, a ribbon and a side
panel of bookmarks, comments and form fields. An AI agent works on the same file through tools
that run the same engine and the same commands. It lists the comments, replies to them, fills in
the form, and asks the kit's check what is wrong.

<img src="assets/readme/hero.png" alt="The PDF editor on a quarterly report reviewed by two people: highlights, a strikeout, sticky notes, a cloud, a callout and a stamp on the page, and the comments listed in the side panel." width="100%" />

## What it does

### Why PDF

- **Changes that last.** Pages you insert, duplicate, rotate or move, crop boxes and page labels,
  bookmarks, links, form values, comments and the text you add all have tests that save the file,
  open it again and find them there.
- **Review together.** Add sticky notes and highlights, reply in threads, and set a review status.
  The side panel lists every comment on every page.
- **Forms that get filled.** Type into text fields, tick check boxes and pick from drop-down lists.
  The side panel shows every field with its value.
- **Redaction that removes.** Applied redactions take the text out of the page and out of the
  saved file, not only out of sight.
- **An agent works on the same PDF.** It reads the pages, lists the comments and the fields, makes
  its change, and fixes what the check reports, such as an empty required field or a dead link.
  Its edits can go to a draft that you review and merge.
- **Open source, in Rust.** Apache-2.0, engine and editor. The engine is compiled to WebAssembly
  and runs in a Web Worker, off your page's main thread.

### See it

<table>
<tr>
<td width="50%"><img src="assets/readme/pages.png" alt="A three-page exhibit with a diagonal CONFIDENTIAL watermark, its page thumbnails beside it and the second page chosen." /><br /><b>Pages</b>: insert, duplicate, rotate and move pages, and find your way with thumbnails.</td>
<td width="50%"><img src="assets/readme/bookmarks.png" alt="A handbook's nested bookmarks in the side panel, with Contents chosen and its page in view." /><br /><b>Bookmarks</b>: nested bookmarks take you to their page; add your own, and they stay in the file.</td>
</tr>
<tr>
<td width="50%"><img src="assets/readme/forms.png" alt="A filled-in swim club membership form beside the list of its form fields and their values." /><br /><b>Forms</b>: fill in text fields, check boxes and drop-down lists, and see every field's value in one list.</td>
<td width="50%"><img src="assets/readme/redaction.png" alt="A council memo with names, a phone number and an email address blacked out and labelled, and the Protect tab with its redaction commands." /><br /><b>Redaction</b>: mark what must go, apply it, and the text is gone from the saved file.</td>
</tr>
</table>

### Made with PDF

<table>
<tr>
<td width="25%"><a href="https://github.com/KitionAI/kition-showcase/tree/main/pdf/course-completion-certificate"><img src="assets/readme/made-1.png" alt="A course completion certificate with a double border, a gold seal and a signed line." /></a></td>
<td width="25%"><a href="https://github.com/KitionAI/kition-showcase/tree/main/pdf/library-winter-hours-notice"><img src="assets/readme/made-2.png" alt="A large-print notice of a library's winter opening hours." /></a></td>
<td width="25%"><a href="https://github.com/KitionAI/kition-showcase/tree/main/pdf/symposium-programme-links"><img src="assets/readme/made-3.png" alt="A one-day symposium programme whose sessions link to their abstracts." /></a></td>
<td width="25%"><a href="https://github.com/KitionAI/kition-showcase/tree/main/pdf/allotment-plot-measurements"><img src="assets/readme/made-4.png" alt="A scaled plan of an allotment plot with its beds, a pond and measured distances." /></a></td>
</tr>
</table>

Every sample is built with PDF's own commands. [See all of them](https://github.com/KitionAI/kition-showcase/tree/main/pdf).

### Formats

| Opens | Creates | Exports |
| --- | --- | --- |
| `.pdf` (edits and saves it) | `.pdf` | `.docx`, `.html`, `.txt`, `.png`, `.jpg` |

A `.docx` export holds the document's paragraphs and pictures, `.txt` its words in reading order,
and `.png` and `.jpg` are pictures of its pages.

## Quick start

### Use it in Kition

In Kition, a `.pdf` file opens in this editor. Kition's agent edits the same file with the kit's
`pdf_*` tools. [Download Kition](https://github.com/KitionAI/kition/releases/latest).

### Embed it in your app

PDF's editor is a static package you host yourself, mounted into your page with
[`@kition/sdk/embed`](https://www.npmjs.com/package/@kition/sdk). You keep the files and the users;
the editor reads and writes through the functions you give it.

1. Get the editor package from npm, `@kition/pdf` (`npm pack @kition/pdf`), and serve its `pdf-ui/`
   folder as static files on its own origin, with the headers in the
   [embed reference](https://github.com/KitionAI/kition-sdk/blob/main/docs/platform/reference/embed.md).
2. Install the SDK and mount the editor:

```sh
npm install @kition/sdk
```

```ts
import { KitionEmbed } from '@kition/sdk/embed'

const editor = await KitionEmbed.mount(document.getElementById('pdf')!, {
  kit: { id: 'kit.pdf', url: 'https://kits.example.com/pdf-ui/' }, // the package you host
  file: { id: 'q3-report', name: 'Q3 report.pdf' },
  storage: {
    read: async (id) => api.read(id),                    // { bytes, version }
    write: async (id, bytes, { expectedVersion }) =>     // refuse a stale version
      api.write(id, bytes, expectedVersion),             // { version }
  },
})
```

Every save carries the version it read, so an edit made elsewhere is never written over. Identity
and permissions, co-editing, and an agent's draft reviewed in your page are in the
[embed guide](https://github.com/KitionAI/kition-sdk/blob/main/docs/sdk/embed.md).

### Give it to your agent

The engine also runs headless, and `kition`, the Kition SDK's command line, serves it as MCP tools
(`pdf_inspect`, `pdf_run`, `pdf_check`, …) on a folder of PDFs, for any MCP client. Nothing is
compiled: you need neither Rust nor the Kition app. Install `kition`, then connect your agent in the
folder:

```sh
npm install -g @kition/cli        # Node.js 20 or later; gives the kition command
kition agent add claude           # or codex, cursor: registers kition's MCP server
```

Without installing it:
`claude mcp add kition -- npx -y @kition/cli mcp --workspace "$PWD"`. Without Node.js, install
`kition` with `curl -fsSL https://github.com/KitionPkg/kition-base/releases/latest/download/install.sh | sh`
(Windows: `irm https://github.com/KitionPkg/kition-base/releases/latest/download/install.ps1 | iex`)
and run the same `kition agent add`.

`kition` holds no kit. The first time the agent opens a `.pdf` file, through the `kit_inspect` tool
the server offers until PDF is installed, `kition` downloads PDF's headless executable into
`~/.kition/kits` and the pdf tools appear. `kition kit install pdf` downloads it ahead of time, and
`kition kit upgrade` moves it to the newest version. Claude Desktop, Cursor, Codex and the other
commands are in the SDK's
[agent guide](https://github.com/KitionAI/kition-sdk/blob/main/docs/sdk/agent.md#connect-your-agent)
and [`kition` guide](https://github.com/KitionAI/kition-sdk/blob/main/docs/sdk/cli.md). To run a
build of your own (working on the kit itself), see
[docs/development.md](docs/development.md#the-headless-kit-for-an-agent).

A real session on a copy of the showcase's reviewed quarterly report, abridged:

```text
> pdf_inspect {"path":"report.pdf","preview":false}
Opened `report.pdf`: 692 × 872
{…,"details":{"editable":true,"formFields":0,"name":"report.pdf","pages":[{…,"index":0,"label":"1"}],…},"revision":"wja0",…}

> pdf_run {"path":"report.pdf","basis":"wja0","steps":[{"command":"comment.list","params":{"page":1}}]}
Ran 1 commands on `report.pdf` (saved): 692 × 872 Changes: no object changed.
{"count":9,"threads":[…,{"id":"3173ca78-99bf-4a3b-8384-ef4acf67217a","anchor":{"label":"Page 1","page":"1",…},
  "comments":[{"author":"Tomas Bekele","body":"Say how many days the recall cost in total, not per bike.",…}],
  "resolved":false,"kind":"note",…}, …]}

> pdf_run {"path":"report.pdf","basis":"wja0","steps":[
    {"command":"comment.reply","params":{"id":"3173ca78-99bf-4a3b-8384-ef4acf67217a","author":"Assistant",
      "body":"Forty bikes for nine days: 360 bike-days in total."}},
    {"command":"comment.resolve","params":{"id":"3173ca78-99bf-4a3b-8384-ef4acf67217a","author":"Assistant"}}]}
Ran 2 commands on `report.pdf` (saved): 692 × 872 Changes: objects 2 created, 2 changed.

> pdf_run {"path":"report.pdf","steps":[{"command":"comment.list","params":{"page":1}}]}
{…{"id":"3173ca78-99bf-4a3b-8384-ef4acf67217a",…,"comments":[{"author":"Tomas Bekele","body":"Say how many days the recall cost in total, not per bike.",…},
  {"author":"Assistant","body":"Forty bikes for nine days: 360 bike-days in total.",…}],"resolved":true,"reviewState":"completed",…}…}

> pdf_check {"path":"report.pdf"}
Checked `report.pdf`: the kit found nothing wrong.
{"diagnostics":[]}
```

The agent answered a reviewer's note in its thread and marked it accepted; both are saved in the
PDF, where any reader that shows comments sees them. The agent's guide is
[agent/guide.md](agent/guide.md).

## Maturity

Version 0.2.2026122913 · KHP 202612, conformance level `agent-ready`.

| Works today | Partly there | Not yet |
| --- | --- | --- |
| Pages: insert, duplicate, rotate, move, crop and label<br />Comments: notes, highlights, replies and status<br />Filling text fields, check boxes and drop-down lists<br />Bookmarks, links, and text you add to a page<br />Exporting pages as pictures or text<br />Applying redactions; finding text; agent tools with drafts | Editing text the kit did not write<br />Building forms, with standard formats and calculations (no scripts are run)<br />Watermarks, headers and footers<br />Measuring, comparing two files, PDF/A<br />Word and web page exports (paragraphs and pictures, not the layout)<br />Recognising text in scans (unaccented Latin only) | Printing on Windows and in the browser<br />Encrypted files that open in every reader<br />Tagging tools for accessibility |

Known gaps: [docs/gaps.md](docs/gaps.md). What's next: [docs/roadmap.md](docs/roadmap.md).

## Build and contribute

Build and test instructions are in [docs/development.md](docs/development.md). Read
[CONTRIBUTING.md](.github/CONTRIBUTING.md) before opening a pull request, and ask questions in
[Discussions](https://github.com/KitionAI/kition/discussions) or on [Discord](https://discord.gg/xKu4UZp3q8).

<!-- kition-family:begin (generated by kition-base from templates/community/repositories.json, its family; edit the data there, not this text) -->
## The Kition family

Kition is the open pro suite for AI: 16 kits, editors that people and AI agents use on the same files, and the products around them ([all repositories](https://github.com/KitionAI)).

| Product | What it is | Links |
| --- | --- | --- |
| Kition Desktop | The open pro suite for AI: 16 editors and an agent in one desktop app | [GitHub](https://github.com/KitionAI/kition) · [kition.ai](https://kition.ai) |
| Kition Showcase | Sample files for every kit | [GitHub](https://github.com/KitionAI/kition-showcase) · [kition.ai/showcase](https://kition.ai/showcase) |
| Kition SDK | Put Kition's editors in your product, and give the same files to your AI agent | [GitHub](https://github.com/KitionAI/kition-sdk) · [developer.kition.ai](https://developer.kition.ai) |
| `kition` command line | Install kits on demand and run them for your agent: `npx @kition/cli` | [developer.kition.ai](https://developer.kition.ai) · [Guide](https://github.com/KitionAI/kition-sdk/blob/main/docs/sdk/cli.md) |
| Kition One | A self-hosted team workspace built on Kition's kits, with real-time co-editing; in development | [one.kition.ai](https://one.kition.ai) |
| Kit Harness Protocol (KHP) | The open protocol by which an AI agent uses a kit | [GitHub](https://github.com/kitharness/kitharness) · [kitharness.org](https://kitharness.org) |
| Kition Base | What Kition's kits are built on: the engine contract, the data model, the protocols and the editor | [GitHub](https://github.com/KitionPkg/kition-base) |
| Kition Tessera | The design system for kits | [GitHub](https://github.com/KitionAI/kition-tessera) · [tessera.kition.ai](https://tessera.kition.ai) |
| Kition Universe | A 3D map of the kits and what they make | [GitHub](https://github.com/KitionAI/kition-universe) · [universe.kition.ai](https://universe.kition.ai) |
| Kition Resources | The open fonts and the recordings of instruments the editors use | [GitHub](https://github.com/KitionAI/kition-resources) |

| Product line | Kits |
| --- | --- |
| Office | [Note](https://github.com/KitionAI/kition-note) · [Table](https://github.com/KitionAI/kition-table) · [Board](https://github.com/KitionAI/kition-board) · [Doc](https://github.com/KitionAI/kition-doc) · [Sheet](https://github.com/KitionAI/kition-sheet) · [Slide](https://github.com/KitionAI/kition-slide) · **PDF** · [HTML](https://github.com/KitionAI/kition-html) |
| Design | [Photo](https://github.com/KitionAI/kition-photo) · [Vector](https://github.com/KitionAI/kition-vector) · [Layout](https://github.com/KitionAI/kition-layout) · [Design](https://github.com/KitionAI/kition-design) |
| Media | [Film](https://github.com/KitionAI/kition-film) · [Motion](https://github.com/KitionAI/kition-motion) |
| Engineering | [CAD](https://github.com/KitionAI/kition-cad) · [Scene](https://github.com/KitionAI/kition-scene) |
<!-- kition-family:end -->

## License

Apache-2.0 ([LICENSE](LICENSE)). Third-party licenses and notices are listed in [NOTICE](NOTICE)
and [docs/attribution.md](docs/attribution.md).

Portions of this kit are derived from a project dual-licensed under MIT or Apache-2.0, used here
under the MIT License and credited in [NOTICE](NOTICE).
