// What an export tells of a damaged page, by hand: node tests/hand/export-lacks.mjs [chromium|webkit]
// Page 2 of the PDF is cut off in the middle of its content. Exported from the editor in Chinese as a Word document and as
// text, the file is made all the same, and the person is told once: in the editor's language, naming the page, without the
// engine's words for the stream and its filter. The browser's console gets the page and the kind of reason, and nothing of
// the document. An agent's answer keeps its `warnings`.
// Real pointer and keys only. Prints PASS or FAIL per step.
import { deflateSync } from 'node:zlib'
import { openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-export-lacks', which, { query: 'locale=zh-CN' })
const { page, kit, frame, step, until, part, finish, mod, ask, view, press } = hand

/** Three pages; the compressed content of the second ends after six tenths of it. */
function cutShort() {
  const objects = []
  const add = (body) => objects.push(Buffer.isBuffer(body) ? body : Buffer.from(body, 'latin1'))
  const stream = (data, filter = '') => Buffer.concat([Buffer.from(`<< /Length ${data.length} ${filter} >>\nstream\n`, 'latin1'), data, Buffer.from('\nendstream', 'latin1')])
  const lines = (title, count) => Buffer.from(`BT /F1 20 Tf 72 720 Td (${title}) Tj /F1 11 Tf ${Array.from({ length: count }, (_, i) => `0 -18 Td (Line ${i + 1} of the yearly report, ${Math.sin(i).toFixed(6)}) Tj`).join(' ')} ET`)
  add('<< /Type /Catalog /Pages 2 0 R >>')
  add('<< /Type /Pages /Count 3 /Kids [7 0 R 8 0 R 9 0 R] >>')
  add('<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>')
  const packed = deflateSync(lines('Costs', 30))
  for (const content of [stream(lines('Summary', 12)), stream(packed.subarray(0, Math.floor(packed.length * 0.6)), '/Filter /FlateDecode'), stream(lines('Outlook', 8))]) add(content)
  for (const content of [4, 5, 6]) add(`<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents ${content} 0 R >>`)
  let file = Buffer.from('%PDF-1.7\n', 'latin1')
  const at = objects.map((body, i) => {
    const start = file.length
    file = Buffer.concat([file, Buffer.from(`${i + 1} 0 obj\n`), body, Buffer.from('\nendobj\n')])
    return start
  })
  return Buffer.concat([file, Buffer.from(`xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${at.map((start) => `${String(start).padStart(10, '0')} 00000 n \n`).join('')}trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${file.length}\n%%EOF\n`)])
}

const consoled = []
page.on('console', (message) => consoled.push(message.text()))
/** The notices on screen. */
const notices = () => frame().evaluate(() => [...document.querySelectorAll('.kui-toast')].map((toast) => toast.innerText.replace(/\s+/g, ' ').trim()))
const field = (name) => kit.getByTestId(`pdf-export-dialog-${name}`)

async function exportAs(format) {
  for (const close of await kit.locator('.kui-toast button').all()) await close.click().catch(() => undefined)
  await until(async () => (await notices()).length === 0)
  await page.keyboard.press(`${mod}+Shift+E`)
  await field(`format-${format}`).click()
  await field('scope-all').click()
  await field('export').click()
  await until(async () => (await notices()).length > 0)
  // Anything else that would be said comes with the file.
  await page.waitForTimeout(600)
  return notices()
}

try {
  await page.setInputFiles('#file', { name: 'report.pdf', mimeType: 'application/pdf', buffer: cutShort() })
  await page.waitForFunction(() => document.getElementById('status')?.textContent?.includes('report.pdf open in'), null, { timeout: 90_000 })
  await until(async () => (await view()) != null)
  await page.waitForTimeout(600)
  await press('PageDown')

  for (const [format, file] of [['docx', 'report.docx'], ['txt', 'report.txt']]) {
    await part(format, async () => {
      const told = await exportAs(format)
      const of = JSON.stringify(told)
      await step(`${format}: one notice tells of the file and of the page it may lack some of`, told.length === 1 && told[0].includes(file) && told[0].split('第 2 页').length === 2, of)
      await step(`${format}: nothing in it is for a programmer`, !/stream|FlateDecode|deflate|object|could not/i.test(of), of)
    })
  }
  const warned = consoled.filter((text) => /could not be read in full/.test(text))
  await step('the console names the page, and nothing of the document', warned.length > 0 && warned.every((text) => /page 2 could not be read in full/.test(text) && !/stream|FlateDecode|report|Costs/.test(text)), JSON.stringify(warned))
  const { warnings } = await ask('file.export', { format: 'docx' })
  await step('an agent\'s answer names the page and the stream', warnings?.length === 1 && /^page 2 could not be read in full.*FlateDecode/.test(warnings[0]), JSON.stringify(warnings))
} finally {
  await finish()
}
