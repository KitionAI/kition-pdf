// File › Export… by hand (KitCommon CM-F): the export dialog of `file.export` in a real browser,
// through the development host, on the hand tests' eight-page PDF.
// node tests/export.mjs [chromium|webkit]
// Pictures are a file a page, the current page alone names its number in a longer document, a range
// names its pages, and text, Word and web page are one file of the whole document. A range the
// document lacks is refused in the dialog and writes nothing.
import { openHand } from './hand/harness.mjs'

const which = process.argv[2] ?? 'chromium'
const { page, kit, step, until, part, finish, mod, openFixture } = await openHand('export', which)
await openFixture()

const names = () => page.evaluate(() => [...window.devHost.files.keys()])
/** The first bytes of a workspace file, whether it holds `text`, and a PNG's size in pixels. */
const read = (name, text = '') => page.evaluate(([file, wanted]) => {
  const found = window.devHost.files.get(file)
  if (!found) return null
  const bytes = new Uint8Array(found.bytes)
  const at = (offset) => new DataView(bytes.buffer, bytes.byteOffset).getUint32(offset)
  return { head: String.fromCharCode(...bytes.slice(0, 4)), holds: new TextDecoder().decode(bytes).includes(wanted), pixels: file.endsWith('.png') ? `${at(16)}x${at(20)}` : '' }
}, [name, text])
const dialog = kit.getByTestId('pdf-export-dialog')
const field = (name) => kit.getByTestId(`pdf-export-dialog-${name}`)
const open = async () => {
  await page.keyboard.press(`${mod}+Shift+E`)
  await dialog.waitFor({ state: 'visible', timeout: 8000 })
}
/** Picks `value` in a row of the dialog, a row of buttons or, with many choices, a list. */
const pick = async (row, value) => {
  const button = field(`${row}-${value}`)
  await until(async () => (await button.count()) + (await field(row).count()) > 0)
  if (await button.count()) await button.click()
  else await field(row).selectOption(value)
}
/** Exports as a person does and answers the names of the files it wrote. */
const exported = async (format, scope, pages) => {
  const before = await names()
  await open()
  await pick('format', format)
  await pick('scope', scope)
  if (pages) await field('pages').fill(pages)
  await field('export').click()
  await dialog.waitFor({ state: 'hidden', timeout: 60_000 })
  return (await names()).filter((name) => !before.includes(name)).sort()
}
const PNG = '\u0089PNG'
const JPEG = '\u00ff\u00d8\u00ff'

await part('pictures', async () => {
  const one = await exported('png', 'current')
  await step('the current page as PNG is one picture named by its page', one.join() === 'hand 1.png' && (await read('hand 1.png')).head === PNG, one.join())
  const { pixels } = await read('hand 1.png')
  await step('at 2×, the scale the dialog opens with, it has two pixels a point of the 612 by 792 page', pixels === '1224x1584', pixels)
  const all = await exported('jpg', 'allPictures')
  const wanted = Array.from({ length: 8 }, (_, index) => `hand ${index + 1}.jpg`)
  await step('all pages as JPEG are a picture a page', all.join() === wanted.join(), all.join())
  await step('each is a JPEG', (await Promise.all(wanted.map((name) => read(name)))).every((file) => file?.head.startsWith(JPEG)))
  const range = await exported('png', 'range', '2-3, 5')
  await step('a range writes the pages it names', range.join() === 'hand 2.png,hand 3.png,hand 5.png', range.join())
})

await part('documents', async () => {
  const text = await exported('txt', 'all')
  await step('the text of the whole document is one file', text.join() === 'hand.txt' && (await read('hand.txt', 'aurora')).holds, text.join())
  const word = await exported('docx', 'all')
  await step('a Word document is one file', word.join() === 'hand.docx' && (await read('hand.docx')).head.startsWith('PK'), word.join())
  const web = await exported('html', 'all')
  await step('a web page is one file', web.join() === 'hand.html' && (await read('hand.html', 'aurora')).holds, web.join())
})

await part('a range the document lacks', async () => {
  const before = await names()
  await open()
  await pick('format', 'png')
  await pick('scope', 'range')
  await field('pages').fill('7-9')
  await field('export').click()
  await step('is refused in the dialog', await until(async () => ((await field('error').textContent()) ?? '').trim() !== ''), await field('error').textContent().catch(() => 'no error shown'))
  await step('and writes nothing', (await names()).length === before.length, (await names()).filter((name) => !before.includes(name)).join())
  await field('cancel').click()
  await dialog.waitFor({ state: 'hidden', timeout: 8000 })
})

await finish()
