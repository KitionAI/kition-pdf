// The built engine reads the page's clock and the browser's time zone (kition-sdk's clock, platform
// E24), with no browser: today's date in Fill & Sign, and the date and time on a dynamic stamp. The
// test sets both, so it does not depend on the day it runs
// (case regressions/issue-today-is-utc-in-the-editor). Needs `pnpm engine`.
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { fileURLToPath } from 'node:url'
import { inflateSync } from 'node:zlib'
import init, { PdfDocument } from '../public/engine/kition_pdf_kit.js'

await init({ module_or_path: await readFile(fileURLToPath(new URL('../public/engine/kition_pdf_kit_bg.wasm', import.meta.url))) })
const run = (doc, command, params = {}) => JSON.parse(doc.execute(command, JSON.stringify(params)))

/** The page's clock at `utc`, `west` minutes west of UTC as getTimezoneOffset answers it. */
function page(utc, west) {
  Date.now = () => Date.parse(utc)
  Date.prototype.getTimezoneOffset = () => west
}

/** Everything a saved file says: its objects, and its streams unpacked. */
function said(bytes) {
  const file = Buffer.from(bytes)
  const parts = [file.toString('latin1')]
  for (let at = file.indexOf('stream\n'); at >= 0; at = file.indexOf('stream\n', at + 7)) {
    try {
      parts.push(inflateSync(file.subarray(at + 7), { finishFlush: 2 }).toString('latin1'))
    } catch {
      // Not a packed stream, or the end of one.
    }
  }
  return parts.join('\n')
}

// Shanghai: already the next day there. New York: still the old year.
for (const [utc, west, today, stamped] of [
  ['2031-03-04T22:30:00Z', -480, '2031-03-05', 'at 6:30 am, Mar 05, 2031'],
  ['2032-01-01T03:00:00Z', 300, '2031-12-31', 'at 10:00 pm, Dec 31, 2031'],
  // A time zone whose offset counts seconds.
  ['2031-03-04T22:30:00Z', -116.93333333333334, '2031-03-05', 'at 12:26 am, Mar 05, 2031'],
]) {
  page(utc, west)
  const doc = PdfDocument.create('Clock.pdf', 612, 792)
  assert.equal(run(doc, 'fillSign.setDateFormat', { format: 'yyyy-mm-dd' }).today, today)
  run(doc, 'fillSign.add', { page: 1, kind: 'date', at: [72, 72] })
  run(doc, 'comment.add', { page: 1, kind: 'stamp', dynamic: true, at: [300, 300], name: 'Ann' })
  const file = said(doc.save())
  assert.ok(file.includes(`(${today})`), `no ${today} in the file`)
  assert.ok(file.includes(`By Ann ${stamped}`), `no "${stamped}" in the file: ${file.match(/By Ann [^)]*/g)}`)
  doc.free()
}

console.log("clock: the page's date and time, in its time zone")
