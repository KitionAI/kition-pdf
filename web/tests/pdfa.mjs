// What pdfa.convert calls compliant is PDF/A for a checker that is not ours either: veraPDF reads
// the saved files, and the two have to agree on each, a file that cannot conform included.
// Runs the built engine in Node, without a browser: node tests/pdfa.mjs [engine folder].
//
// veraPDF and, where there is no `java`, a Java runtime are downloaded once per run, each checked
// against its hash. VERAPDF_JAR names a jar that is here already.
import assert from 'node:assert/strict'
import { execFile, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { basename, join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { promisify } from 'node:util'

const run = promisify(execFile)
const VERAPDF = {
  url: 'https://repo1.maven.org/maven2/org/verapdf/apps/greenfield-apps/1.28.2/greenfield-apps-1.28.2.jar',
  sha256: '687d4d8bcfec48c9f7e931cf78ed061f1eeccfba55d4cdc000ba9b4d8aa46ce6',
}
const JAVA_LINUX_X64 = {
  url: 'https://github.com/adoptium/temurin21-binaries/releases/download/jdk-21.0.13.1%2B2/OpenJDK21U-jre_x64_linux_hotspot_21.0.13.1_2.tar.gz',
  sha256: '18f44fab9065217f3ba61d0eef8a7b5f3c3713aa7293001b0d4ac10ede3850f0',
}

const web = fileURLToPath(new URL('..', import.meta.url))
const engine = resolve(process.argv[2] ?? join(web, 'public/engine'))
const work = await mkdtemp(join(tmpdir(), 'kition-pdfa-'))
const kept = join(web, 'test-results/pdfa')

async function download({ url, sha256 }, to) {
  for (let attempt = 1; ; attempt++) {
    try {
      const answer = await fetch(url, { signal: AbortSignal.timeout(120_000) })
      if (!answer.ok) throw new Error(`${url}: ${answer.status}`)
      const bytes = Buffer.from(await answer.arrayBuffer())
      assert.equal(createHash('sha256').update(bytes).digest('hex'), sha256, `${url} is another file`)
      await writeFile(to, bytes)
      return to
    } catch (error) {
      if (attempt === 3 || error instanceof assert.AssertionError) throw error
    }
  }
}

async function java() {
  if (spawnSync('java', ['-version'], { stdio: 'ignore' }).status === 0) return 'java'
  assert.equal(`${process.platform} ${process.arch}`, 'linux x64', 'no java here, and no runtime to download for this system')
  const archive = await download(JAVA_LINUX_X64, join(work, 'java.tar.gz'))
  const folder = join(work, 'java')
  await mkdir(folder)
  await run('tar', ['-xzf', archive, '--strip-components=1', '-C', folder])
  return join(folder, 'bin/java')
}

/** What veraPDF says of each file: `[]` when it conforms, else the rules it breaks. */
async function checked(files) {
  const jar = process.env.VERAPDF_JAR ?? (await download(VERAPDF, join(work, 'verapdf.jar')))
  const args = ['-cp', jar, 'org.verapdf.apps.GreenfieldCliWrapper', '--flavour', '2b', '--format', 'text', '-v', ...files]
  // It ends with an error when a file does not conform; what it prints says which.
  const { stdout } = await run(await java(), args, { maxBuffer: 1 << 26 }).catch((error) => (error.stdout ? error : Promise.reject(error)))
  const said = new Map()
  let broken
  for (const line of stdout.split('\n')) {
    const verdict = /^(PASS|FAIL) (.+) 2b\s*$/.exec(line)
    if (verdict) said.set(basename(verdict[2]), (broken = verdict[1] === 'PASS' ? [] : ['FAIL']))
    else if (/^\s+FAIL /.test(line)) broken?.push(line.trim().slice('FAIL '.length))
  }
  return said
}

/** A PDF file of `objects`, the first its catalogue. */
function file(objects) {
  const parts = [Buffer.from('%PDF-1.7\n')]
  const offsets = []
  let length = parts[0].length
  const add = (part) => {
    parts.push(part)
    length += part.length
  }
  objects.forEach((object, at) => {
    offsets.push(length)
    add(Buffer.concat([Buffer.from(`${at + 1} 0 obj\n`), Buffer.from(object, 'latin1'), Buffer.from('\nendobj\n')]))
  })
  const table = offsets.map((offset) => `${String(offset).padStart(10, '0')} 00000 n \n`).join('')
  const size = objects.length + 1
  add(Buffer.from(`xref\n0 ${size}\n0000000000 65535 f \n${table}trailer\n<< /Size ${size} /Root 1 0 R >>\nstartxref\n${length}\n%%EOF\n`))
  return new Uint8Array(Buffer.concat(parts))
}

const page = (fonts, content, more = []) =>
  file([
    '<< /Type /Catalog /Pages 2 0 R >>',
    '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
    `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << ${fonts} >> >> >>`,
    `<< /Length ${content.length} >>\nstream\n${content}\nendstream`,
    ...more,
  ])

const STANDARD = [
  ...['Helvetica', 'Helvetica-Bold', 'Helvetica-Oblique', 'Helvetica-BoldOblique'],
  ...['Times-Roman', 'Times-Bold', 'Times-Italic', 'Times-BoldItalic'],
  ...['Courier', 'Courier-Bold', 'Courier-Oblique', 'Courier-BoldOblique'],
]

/** A line in each of the fonts every reader has, with the characters whose widths differ from face to face. */
function standardFonts() {
  const lines = [...STANDARD, 'Symbol', 'ZapfDingbats'].map((name, at) => {
    const latin = STANDARD.includes(name)
    const text = `ABC abc 0123456789 @%&${latin ? ' \x80 \xAB\xBB \xD8\xF8 \xE9' : ''}`
    return {
      font: `/F${at} << /Type /Font /Subtype /Type1 /BaseFont /${name}${latin ? ' /Encoding /WinAnsiEncoding' : ''} >>`,
      line: `BT /F${at} 18 Tf 20 ${760 - 40 * at} Td (${text}) Tj ET`,
    }
  })
  return page(lines.map(({ font }) => font).join(' '), lines.map(({ line }) => line).join('\n'))
}

/** Chinese text in a font the file names and does not hold: nothing here can write it in. */
const compositeFont = () =>
  page('/F1 5 0 R', 'BT /F1 18 Tf 20 700 Td <4F60597D> Tj ET', [
    '<< /Type /Font /Subtype /Type0 /BaseFont /SimSun /Encoding /UniGB-UCS2-H /DescendantFonts [6 0 R] >>',
    '<< /Type /Font /Subtype /CIDFontType2 /BaseFont /SimSun /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 2 >> /FontDescriptor 7 0 R /DW 1000 >>',
    '<< /Type /FontDescriptor /FontName /SimSun /Flags 4 /FontBBox [0 -200 1000 900] /ItalicAngle 0 /Ascent 900 /Descent -200 /CapHeight 700 /StemV 80 >>',
  ])

const sdk = await import(pathToFileURL(join(engine, 'kition_pdf_kit.js')).href)
await sdk.default({ module_or_path: await readFile(join(engine, 'kition_pdf_kit_bg.wasm')) })
const execute = (doc, name, params = {}) => JSON.parse(doc.execute(name, JSON.stringify(params)))
const created = (edit = () => {}) => {
  const doc = sdk.PdfDocument.create('New.pdf', 612, 792)
  edit(doc)
  return doc
}

const SAMPLES = {
  empty: () => created(),
  'text-on-a-page': () => created((doc) => execute(doc, 'page.addText', { page: 1, at: [72, 72], text: 'Hello €100 «guillemets» 555 é' })),
  'text-box': () =>
    created((doc) => execute(doc, 'comment.add', { page: 1, kind: 'textbox', frame: { x: 72, y: 200, width: 150, height: 40 }, body: 'A text box', name: 'Ann' })),
  form: () =>
    created((doc) => {
      const { id } = execute(doc, 'form.addField', { page: 1, kind: 'text', frame: { x: 72, y: 72, width: 200, height: 24 } })
      execute(doc, 'form.fill', { values: { [id]: 'Filled in' } })
      execute(doc, 'form.addField', { page: 1, kind: 'checkbox', frame: { x: 72, y: 120, width: 16, height: 16 } })
    }),
  'standard-fonts': () => sdk.PdfDocument.open('Fonts.pdf', standardFonts()),
  'composite-font': () => sdk.PdfDocument.open('Composite.pdf', compositeFont()),
}

let failed = 0
try {
  const ours = new Map()
  for (const [name, make] of Object.entries(SAMPLES)) {
    const doc = make()
    const answer = execute(doc, 'pdfa.convert', { level: '2b' })
    ours.set(`${name}.pdf`, answer)
    await writeFile(join(work, `${name}.pdf`), doc.save())
    doc.free()
  }
  const theirs = await checked([...ours.keys()].map((name) => join(work, name)))
  for (const [name, answer] of ours) {
    const rules = theirs.get(name)
    // The one file that cannot conform says so, for the one reason.
    const wanted = name !== 'composite-font.pdf'
    const right = answer.compliant === wanted && rules !== undefined && (rules.length === 0) === wanted
    const broken = rules?.filter((rule) => rule !== 'FAIL') ?? []
    const reason = wanted || (broken.length > 0 && broken.every((rule) => rule.startsWith('6.2.11.4.1')))
    if (!right || !reason) failed++
    const said = `pdfa.convert: ${answer.compliant ? 'compliant' : JSON.stringify(answer.issues.map((issue) => issue.message))}; veraPDF: ${rules === undefined ? 'nothing' : rules.length ? rules.join(' ') : 'conforms'}`
    console.log(`${right && reason ? 'ok' : 'FAILED'} ${name}: ${said}`)
    if (!right || !reason) {
      await mkdir(kept, { recursive: true })
      await writeFile(join(kept, name), await readFile(join(work, name)))
    }
  }
} finally {
  await rm(work, { recursive: true, force: true })
}
if (failed) {
  console.error(`${failed} of ${Object.keys(SAMPLES).length} files are not what was said of them (kept in test-results/pdfa)`)
  process.exit(1)
}
