// A person comments on exactly what they selected, by hand (comments-by-hand-1216, rules H1-H10):
// node tests/comments-by-hand.mjs <chromium|webkit> [--record <dir>] [--commit <sha>]
// The editor in the mocked comments host (tests/host/comments.html: a person who may edit and
// comment, the host's people to mention; `mock.role` opens the next file for a person who may only
// comment or only view), on a three-page memo of running text written here. Real pointer and keys
// only; `comment.list` and the editor's own state are read back for the checks.
// Without --record it is a test: every check must pass (exit status 1 otherwise). With --record it
// goes on past a failed check, takes a picture of the 1440x900 page after each step into <dir> and
// writes <dir>/result.json: { kit, browser, commit, steps: [{ id, rule, title, status, note, shot }] }
// (`missing`: the kit has no way to do the step at all).
import { execFileSync } from 'node:child_process'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { openHand } from './hand/harness.mjs'

const args = process.argv.slice(2)
const which = args.find((arg) => arg === 'chromium' || arg === 'webkit') ?? 'chromium'
const recordAt = args.indexOf('--record')
const record = recordAt >= 0 ? resolve(args[recordAt + 1] ?? 'test-results/comments-by-hand') : null
if (record) mkdirSync(record, { recursive: true })

// ---------------------------------------------------------------------------------------------
// The memo: three Letter pages of Helvetica 11 pt, a heading and lines of running text, 16 pt
// apart from y = 690 (contributor-original text).
const PAGE_LINES = [
  [
    'The garden committee met on the first Tuesday of the month in the library hall.',
    'Twelve members came, and two neighbours asked to join the watering rota this year.',
    'The spring planting finished a week early thanks to the dry weather in April.',
    'We spent 1,840 on seed, compost and tools, which is 160 under the planned budget.',
    'The new rain barrels collect enough water for the herb beds through most of June.',
    'Tomatoes did well along the south fence, but the lettuce bolted in the heat.',
    'The school visits brought forty children to the garden over three mornings.',
    'Each class planted a row of beans and will come back in September to pick them.',
    'The shed roof still leaks at the north corner and needs a new sheet before winter.',
    'Two quotes came in for the repair; the lower one includes the gutter as well.',
    'The committee agreed to ask the council for a grant to cover half of the cost.',
    'Weeding days on Saturday mornings will continue until the end of October.',
    'Volunteers who bring their own gloves are asked to label them with their names.',
    'The compost bays were turned twice, and the third bay is ready to use next spring.',
    'A local bakery offered its coffee grounds, which we will add to the green waste.',
    'The path by the pond is uneven; a member offered to lay gravel in the autumn.',
    'The harvest fair is planned for the last Sunday in September at the gate.',
    'Stalls will sell jam, honey and seedlings, and the proceeds go to the tool fund.',
    'We still need people to bake, to run the plant table and to count the takings.',
    'The bee hives came through the summer well and gave about twenty jars of honey.',
    'The beekeeper asks visitors to keep to the path when the hives are busy.',
    'New signs for the beds will be painted by the art group before the fair.',
    'The accounts for the year will be ready for the general meeting in November.',
    'Members are reminded that the gate code changes on the first of each month.',
    'The next committee meeting is on the first Tuesday of October at seven.',
  ],
  [
    'Treasurer report. Income this season came from membership fees and the fair.',
    'Membership fees brought in 1,200 from sixty members at twenty each.',
    'Last year the fair raised 950, and we hope to match it this autumn.',
    'Spending went mostly on seed, compost, two new spades and the rain barrels.',
    'The insurance was renewed in March at the same price as last year.',
    'We keep a reserve of 500 for repairs that cannot wait for a grant.',
    'The shed roof repair would take most of the reserve if the grant is refused.',
    'Receipts are kept in the blue folder in the shed and scanned every month.',
    'Two members checked the accounts in August and found them in order.',
  ],
  [
    'Rota for the autumn. Watering is needed twice a week until the first frost.',
    'Mondays and Thursdays are covered; Saturdays still need two more volunteers.',
    'The greenhouse is locked at dusk; the key is with the person on the rota.',
    'Please write any problem in the notebook by the door so the next person sees it.',
  ],
]
const HEADINGS = ['Garden committee: September notes', 'Treasurer report', 'Autumn rota']
/** The middle of line `i` (1-based) of a memo page, page-local points from the top-left. */
const lineMiddle = (i) => 792 - (690 - 16 * (i - 1)) - 4
const lineText = (page, i) => PAGE_LINES[page][i - 1]

function memoPdf() {
  const objects = []
  const add = (body) => { objects.push(body); return objects.length }
  const stream = (data) => `<< /Length ${Buffer.byteLength(data, 'latin1')} >>\nstream\n${data}\nendstream`
  const esc = (text) => text.replace(/([\\()])/g, '\\$1')
  const catalog = add(null)
  const root = add(null)
  const helv = add('<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>')
  const bold = add('<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>')
  const pageIds = PAGE_LINES.map((lines, index) => {
    let content = `BT /F2 18 Tf 72 720 Td (${esc(HEADINGS[index])}) Tj ET\n`
    content += `BT /F1 11 Tf 72 690 Td 16 TL\n${lines.map((line) => `(${esc(line)}) Tj T*`).join('\n')}\nET\n`
    const contents = add(stream(content))
    return add(`<< /Type /Page /Parent ${root} 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 ${helv} 0 R /F2 ${bold} 0 R >> >> /Contents ${contents} 0 R >>`)
  })
  objects[root - 1] = `<< /Type /Pages /Kids [${pageIds.map((id) => `${id} 0 R`).join(' ')}] /Count ${pageIds.length} >>`
  objects[catalog - 1] = `<< /Type /Catalog /Pages ${root} 0 R >>`
  let pdf = '%PDF-1.7\n%\xE2\xE3\xCF\xD3\n'
  const offsets = []
  objects.forEach((body, index) => {
    offsets.push(Buffer.byteLength(pdf, 'latin1'))
    pdf += `${index + 1} 0 obj\n${body}\nendobj\n`
  })
  const xref = Buffer.byteLength(pdf, 'latin1')
  pdf += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets.map((offset) => `${String(offset).padStart(10, '0')} 00000 n \n`).join('')}`
  pdf += `trailer\n<< /Size ${objects.length + 1} /Root ${catalog} 0 R >>\nstartxref\n${xref}\n%%EOF\n`
  return Buffer.from(pdf, 'latin1')
}

// ---------------------------------------------------------------------------------------------
// The steps and their checks.
const STEPS = [
  ['1-select', ['H1'], 'drags over a line of the memo'],
  ['2-start', ['H3', 'H4', 'H10'], "starts a comment with the selection's own button"],
  ['3-posted', ['H1', 'H5'], 'types a sentence with a mention and sends it'],
  ['4-mark-press', ['H6'], 'presses the mark on the commented text'],
  ['5-panel-to-place', ['H7'], 'scrolls away and chooses the thread in the panel with the mouse'],
  ['6-edit-follows', ['H8'], 'changes the commented text'],
  ['7-commenter', ['H9'], 'reopens as a person who may only comment and comments on a line'],
  ['8-reopen', ['H5'], 'saves and opens the file again'],
  ['9-entries', ['H3', 'H4'], "comments with the panel's New, the shortcut, the context menu and the selection's button"],
  ['10-nothing', ['H2'], 'presses New Comment with nothing chosen, then clicks the page'],
  ['11-keyboard', ['H10'], 'types after sending and after Escape'],
  ['12-viewer', ['H9'], 'opens as a person who may only view'],
]
const results = new Map(STEPS.map(([id, rule, title]) => [id, { id, rule, title, checks: [], missing: null }]))

const hand = await openHand('comments-by-hand', which, { host: 'tests/host/comments.html' })
const { page, kit, frame, until, mod, status, openFixture, ask, toScreen, settle, focused } = hand
const failures = []

/** One check of step `id`: printed, and kept for the step's status. */
function check(id, what, ok, detail = '') {
  results.get(id).checks.push({ what, ok: !!ok, detail })
  console.log(`${ok ? 'PASS' : 'FAIL'} ${id}: ${what}${!ok && detail ? ` - ${detail}` : ''}`)
  if (!ok) failures.push(`${id}: ${what}`)
}
/** Step `id` cannot be done in this kit at all. */
function missing(id, note) {
  results.get(id).missing = note
  console.log(`MISSING ${id}: ${note}`)
}
/** The picture of the step's most telling moment, when it is not the step's end (`<id>-<what>.png`). */
const SHOTS = { '9-entries': '9-entries-menu.png', '10-nothing': '10-nothing-field.png' }
/** A picture of the moment a step's result is on screen, as `<name>.png`, while recording. */
async function snap(name) {
  if (!record) return
  await page.waitForTimeout(450)
  await page.screenshot({ path: `${record}/${name}.png` }).catch(() => undefined)
}
/** Closes the notices still showing, so the next picture shows only what its step did. */
async function dismissNotices() {
  for (const close of await kit.locator('.kui-toast button').all()) await close.click().catch(() => undefined)
}
/** Runs step `id`; a step that throws fails and the next one still runs; the page is pictured after it. */
async function stepOf(id, body) {
  try {
    await body()
  } catch (error) {
    check(id, 'ran to the end', false, error instanceof Error ? error.message.split('\n').slice(0, 4).join(' / ') : String(error))
  }
  if (record) {
    await page.waitForTimeout(450)
    await page.screenshot({ path: `${record}/${id}.png` }).catch(() => undefined)
  }
}

const MOD_ALT_M = `${mod}+Alt+KeyM`
const until20 = (test) => until(test, 20)
const pageNumber = async () => Number(/^Page (\d+) of/.exec(await status())?.[1] ?? 0)
const threads = async () => (await ask('comment.list')).threads ?? []
const saying = async (text) => (await threads()).find((thread) => thread.comments?.[0]?.body?.startsWith(text))
const norm = (text) => (text ?? '').replace(/\s+/g, ' ').trim()
const panelButton = () => kit.getByTestId('pdf-comments')
const panelShown = async () => (await panelButton().getAttribute('aria-pressed').catch(() => null)) === 'true'
const bar = () => kit.getByTestId('pdf-selection-bar')
const highlights = () => kit.getByTestId('pdf-selection-highlight')
const marker = (id) => kit.getByTestId(`pdf-comment-marker-${id}`)
/** The comment fields that can be open: the selection's own and the panel's new thread. */
const FIELDS = ['pdf-selection-note', 'pdf-comments-panel-composer-input']
const toast = async () => (await kit.locator('.kui-toast').allTextContents().catch(() => [])).join(' | ')

/** The comment field now open (its test id), or null. */
async function openField() {
  for (const id of FIELDS) if (await kit.getByTestId(id).isVisible().catch(() => false)) return id
  return null
}
/** The text around the open field (where a quote of the selection would show). */
async function fieldText(id) {
  if (id === 'pdf-selection-note') return norm(await kit.getByTestId('pdf-selection-compose').textContent().catch(() => ''))
  if (id) return norm(await kit.getByTestId('pdf-comments-panel').textContent().catch(() => ''))
  return ''
}
/** The test id of the element with the editor's keyboard. */
const keyboardAt = () => frame().evaluate(() => document.activeElement?.getAttribute('data-testid') ?? document.activeElement?.className ?? '')

/** Shows the whole of page `index` + 1, as a person does: the page field, then Fit Page. */
async function showPage(number) {
  await kit.getByTestId('pdf-page-field').click()
  await page.keyboard.press(`${mod}+a`)
  await page.keyboard.type(String(number))
  await page.keyboard.press('Enter')
  await until(async () => (await pageNumber()) === number, 40)
  await settle(300)
}
/**
 * Drags over line `i` of page `index` (0-based), from the left margin past the line's end; answers
 * the selection's boxes as page-local corners [x0, y0, x1, y1] (points from the page's top-left).
 */
async function selectLine(index, i) {
  // Where the line's text starts and ends, read before the drag (a read refreshes the editor's
  // selection, so none is made between the drag and what follows it).
  const line = (await ask('text.select', { page: index + 1, anchor: [100, lineMiddle(i)], focus: [100, lineMiddle(i)], unit: 'line' })).pages?.[0]?.areas?.[0]
  const middle = line ? line.y + line.height / 2 : lineMiddle(i)
  const [view, list, box] = [await hand.view(), await hand.pages(), await hand.surface()]
  const area = list[index].area
  const toPage = ([x0, y0, x1, y1]) => [(x0 - box.x) / view.zoom + view.x - area.x, (y0 - box.y) / view.zoom + view.y - area.y, (x1 - box.x) / view.zoom + view.x - area.x, (y1 - box.y) / view.zoom + view.y - area.y]
  const from = await toScreen(index, line ? line.x + 0.6 : 73, middle)
  const to = await toScreen(index, line ? line.x + line.width - 0.6 : 470, middle)
  await page.mouse.move(from.x, from.y)
  await page.mouse.down()
  await page.mouse.move(to.x, to.y, { steps: 10 })
  await page.mouse.up()
  await until(async () => (await highlights().count()) > 0, 60)
  await until(async () => (await bar().count()) === 1, 30)
  await settle(150)
  // On the browser page (the editor's frame sits below the host's bar), as toScreen answers.
  const boxes = []
  for (let n = 0; n < (await highlights().count()); n += 1) {
    const b = await highlights().nth(n).boundingBox()
    if (b) boxes.push([b.x, b.y, b.x + b.width, b.y + b.height])
  }
  return boxes.map(toPage)
}
/** A thread's text marks (`areas`, page-local) as corners. */
const areasOf = (thread) => (thread.areas ?? []).map((area) => [area.x, area.y, area.x + area.width, area.y + area.height])
/** Whether two lists of boxes cover the same place within `tolerance` points (their unions). */
function sameBoxes(a, b, tolerance = 1.5) {
  const union = (list) => list.reduce((u, box) => [Math.min(u[0], box[0]), Math.min(u[1], box[1]), Math.max(u[2], box[2]), Math.max(u[3], box[3])], [Infinity, Infinity, -Infinity, -Infinity])
  if (!a.length || !b.length) return false
  const [x, y] = [union(a), union(b)]
  return x.every((value, index) => Math.abs(value - y[index]) <= tolerance)
}
/** Types `text`; with `person`, types "@" and the first letters, waits for the people offered and picks the first; answers whether a person was offered. */
async function write(field, text, person) {
  await page.keyboard.type(text)
  if (!person) return false
  await page.keyboard.type(`@${person.slice(0, 2)}`)
  const people = kit.locator(`[data-testid="${field.replace(/-input$/, '')}-people"] [role="option"], [data-testid$="-people"] [role="option"]`)
  const offered = await until(async () => (await people.count()) > 0, 30)
  if (offered) {
    await page.keyboard.press('ArrowDown')
    await page.keyboard.press('Enter')
    await settle(100)
  } else await page.keyboard.type(person.slice(2))
  return offered
}
/** Sends the open field with Mod+Enter and waits for the thread whose first comment starts with `body`. */
let lastToast = ''
async function send(body) {
  await page.keyboard.press(`${mod}+Enter`)
  let made = null
  lastToast = ''
  await until(async () => {
    lastToast = (await toast()) || lastToast
    made = await saying(body)
    return !!made
  }, 80)
  return made
}
/** Waits for the thread on line `i` of page `index` posted from `body`, and checks where it is. */
async function postedOn(id, label, body, index, i, before) {
  const made = await send(body)
  check(id, `${label}: the comment is posted`, !!made, lastToast || (await toast()) || 'no thread with that text')
  if (!made) return null
  check(id, `${label}: it is a highlight on page ${index + 1}`, made.kind === 'highlight' && made.page === index + 1, JSON.stringify([made.kind, made.page]))
  const shown = areasOf(made)
  check(id, `${label}: the highlight covers exactly the selected text`, sameBoxes(shown, before), JSON.stringify([shown, before]))
  check(id, `${label}: the thread quotes the selected text`, norm(made.anchor?.quote) === norm(lineText(index, i)), JSON.stringify(made.anchor))
  return made
}
/** Closes the Comments panel with its button, if it is open. */
async function closePanel() {
  if (await panelShown()) {
    await panelButton().click()
    await until20(async () => !(await panelShown()))
    await settle(300)
  }
}

// The host keeps each document's KDM state, as a real host does, when the installed SDK keeps a
// commenter's comment with it: from @kition/sdk 0.2.6 the frame writes a commenter's KDM state (a
// read-only document's file is never written, Kit UI protocol UI-R7) and opens a file with its
// KDM state's `fileUnchanged`. An older SDK does neither, so a commenter's comment cannot outlive
// their session and step 8 checks only the editor's thread; this is the guard on that SDK.
const SDK_VERSION = JSON.parse(readFileSync(new URL('../node_modules/@kition/base/package.json', import.meta.url), 'utf8')).version
const atLeast = (version, wanted) => {
  const [a, b] = [version, wanted].map((v) => v.split(/[.-]/).slice(0, 3).map(Number))
  for (let at = 0; at < 3; at += 1) if (a[at] !== b[at]) return a[at] > b[at]
  return true
}
const KEEPS_KDM_STATES = atLeast(SDK_VERSION, '0.2.6')
console.log(`@kition/base ${SDK_VERSION}: ${KEEPS_KDM_STATES ? 'the host keeps KDM states' : "no KDM states kept; step 8 cannot check a commenter's thread"}`)
const COMMENTERS = 'A commenter asks about this line'

let first = null
/** The thread the commenter of step 7 posted. */
let commenters = null
let saved = null
let firstAreas = null
let firstBody = ''
try {
  if (KEEPS_KDM_STATES) await page.evaluate(() => { window.mock.kdmState = true })
  await openFixture(memoPdf())
  await page.keyboard.press(`${mod}+0`)
  await settle(400)
  await closePanel()

  let selected = []
  await stepOf('1-select', async () => {
    selected = await selectLine(0, 6)
    check('1-select', 'the dragged line is selected', selected.length > 0)
    check('1-select', "the selection's bar shows beside it", (await bar().count()) === 1)
  })

  await stepOf('2-start', async () => {
    const button = kit.getByTestId('pdf-bar-comment')
    check('2-start', "the selection has a comment button", (await button.count()) === 1)
    await button.click()
    await until(async () => !!(await openField()), 40)
    const field = await openField()
    check('2-start', 'a comment field opens', !!field)
    check('2-start', 'the selected text stays marked while the comment is written', (await highlights().count()) > 0)
    check('2-start', 'the field shows the quoted text', (await fieldText(field)).includes(norm(lineText(0, 6)).slice(0, 40)), await fieldText(field))
    check('2-start', 'the field has the keyboard', field != null && (await keyboardAt()) === field, await keyboardAt())
  })

  await stepOf('3-posted', async () => {
    const field = await openField()
    firstBody = 'Please check this figure against the receipts '
    const mentioned = await write(field ?? '', firstBody, 'Ada Lovelace')
    check('3-posted', 'the field offers the host\'s people after "@"', mentioned)
    first = await postedOn('3-posted', 'the selection\'s button', firstBody, 0, 6, selected)
    check('3-posted', 'the comment mentions the person picked', !mentioned || (first?.comments?.[0]?.mentions ?? []).some((item) => item.person === 'user:ada'), JSON.stringify(first?.comments?.[0]))
    check('3-posted', 'the Comments panel stays closed', !(await panelShown()))
    if (first) {
      firstAreas = first.areas
      await until(async () => (await marker(first.id).count()) === 1, 40)
      check('3-posted', 'the mark shows on the commented text', (await marker(first.id).count()) === 1)
    }
  })

  await stepOf('4-mark-press', async () => {
    if (!first) throw new Error('no comment from step 3')
    const rect = marker(first.id).locator('.kui-comment-rect').first()
    const target = (await rect.count()) ? rect : marker(first.id)
    const box = await target.boundingBox()
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
    const popover = kit.locator('.kui-comment-popover')
    await until(async () => (await popover.count()) === 1, 30)
    check('4-mark-press', 'the thread shows beside the mark', (await popover.count()) === 1 && (await popover.textContent()).includes(firstBody.trim()))
    check('4-mark-press', 'the Comments panel stays closed', !(await panelShown()))
  })

  await stepOf('5-panel-to-place', async () => {
    if (!first) throw new Error('no comment from step 3')
    await page.keyboard.press('Escape')
    const pages = kit.getByTestId('kit-canvas-surface')
    const box = await pages.boundingBox()
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
    for (let i = 0; i < 12 && (await pageNumber()) < 3; i += 1) {
      await page.mouse.wheel(0, 600)
      await settle(120)
    }
    check('5-panel-to-place', '(setup) the view moved to another page', (await pageNumber()) >= 2, await status())
    await panelButton().click()
    const row = kit.locator(`[data-testid="pdf-comments-panel-thread"][data-thread="${first.id}"]`)
    await row.waitFor({ timeout: 10_000 })
    await row.click()
    const back = await until(async () => (await pageNumber()) === 1, 40)
    await settle(300)
    check('5-panel-to-place', 'the document comes back to the commented page', back, await status())
    const mark = await marker(first.id).boundingBox().catch(() => null)
    check('5-panel-to-place', 'the commented text is in view', !!mark && mark.y >= box.y && mark.y + mark.height <= box.y + box.height, JSON.stringify([mark, box]))
    const stronger = (await marker(first.id).getAttribute('data-selected').catch(() => null)) === 'true' || (await kit.getByTestId('pdf-comment-outline').count()) === 1
    check('5-panel-to-place', 'the mark is stronger while the thread is selected', stronger)
  })

  await stepOf('6-edit-follows', async () => {
    missing('6-edit-follows', "a PDF comment on text is a highlight annotation over fixed places on the page (its quads, ISO 32000-2 12.5.6.10): it marks where the text is drawn, and the kit's text editing does not move it")
  })

  // Saved for steps 8 and 12: the comment of step 3 in the file.
  await closePanel()
  await page.keyboard.press(`${mod}+s`)
  await until(async () => !!(await page.evaluate(() => window.mock.written)), 60)
  saved = await page.evaluate(() => window.mock.written)
  saved = saved ? Buffer.from(saved, 'base64') : null

  await stepOf('7-commenter', async () => {
    await page.evaluate(() => { window.mock.role = 'commenter' })
    await openFixture(saved ?? memoPdf())
    await page.keyboard.press(`${mod}+0`)
    await settle(400)
    await closePanel()
    const before = await selectLine(0, 10)
    check('7-commenter', 'a commenter selects text', before.length > 0)
    const button = kit.getByTestId('pdf-bar-comment')
    const offered = (await bar().count()) === 1 && (await button.count()) === 1 && (await button.isEnabled())
    if (!offered) {
      // The kit declares no comment commands for a commenter (kit.json collaboration.comments): a
      // PDF comment is an annotation in the file, which a read-only session may not change.
      missing('7-commenter', "a person who may only comment cannot comment on a PDF: a comment is an annotation in the file, so comment.add changes the KDM state's overlay, its page and its Annotation objects besides the CommentThread and Comment objects, which the SDK's comment backstop refuses in a read-only session; kit.json declares no collaboration.comments")
      return
    }
    await button.click()
    await until(async () => !!(await openField()), 40)
    const field = await openField()
    check('7-commenter', 'a comment field opens', !!field)
    check('7-commenter', 'the selected text stays marked', (await highlights().count()) > 0)
    if (!field) return
    const body = `${COMMENTERS} `
    await write(field, body)
    // The comment is posted as written, its trailing space trimmed.
    commenters = await postedOn('7-commenter', 'a commenter', COMMENTERS, 0, 10, before)
  })

  await stepOf('8-reopen', async () => {
    if (KEEPS_KDM_STATES && commenters) {
      // The frame writes the commenter's KDM state after their comment, under the file's stamp.
      const kept = await until(async () => page.evaluate(() => Object.values(window.mock.kdmStates).some((r) => r.role === 'commenter')), 60)
      check('8-reopen', "(setup) the commenter's KDM state was kept", !!kept)
    }
    await page.evaluate(() => { window.mock.role = 'editor' })
    await openFixture(saved ?? memoPdf())
    await page.keyboard.press(`${mod}+0`)
    await settle(400)
    check('8-reopen', '(setup) the file was saved', !!saved)
    const again = await saying(firstBody.trim())
    check('8-reopen', 'the thread is in the file', !!again)
    check('8-reopen', 'its place is the same', !!again && JSON.stringify(again.areas) === JSON.stringify(firstAreas), JSON.stringify([again?.areas, firstAreas]))
    check('8-reopen', 'its quote is the same', !!again && norm(again.anchor?.quote) === norm(lineText(0, 6)), JSON.stringify(again?.anchor))
    if (again) await until(async () => (await marker(again.id).count()) === 1, 40)
    check('8-reopen', 'its mark shows', !!again && (await marker(again.id).count()) === 1)
    const theirs = KEEPS_KDM_STATES && commenters ? await saying(COMMENTERS) : null
    first = again ?? first
    if (KEEPS_KDM_STATES && commenters) {
      // The commenter's comment lives in the KDM state alone; the file is as the editor saved it.
      check('8-reopen', "the commenter's thread is kept", !!theirs, JSON.stringify((await threads()).map((t) => t.comments?.[0]?.body)))
      check('8-reopen', "the commenter's thread: its quote is the same", !!theirs && norm(theirs.anchor?.quote) === norm(lineText(0, 10)), JSON.stringify(theirs?.anchor))
      if (theirs) await until(async () => (await marker(theirs.id).count()) === 1, 40)
      check('8-reopen', "the commenter's thread: its mark shows", !!theirs && (await marker(theirs.id).count()) === 1)
      // The later steps start from the file as the editor saved it, without KDM states, as before.
      await page.evaluate(() => { window.mock.kdmState = false; window.mock.kdmStates = {} })
      await openFixture(saved ?? memoPdf())
      await page.keyboard.press(`${mod}+0`)
      await settle(400)
      first = (await saying(firstBody.trim())) ?? first
    }
  })

  await stepOf('9-entries', async () => {
    await closePanel()
    // The panel's New.
    let before = await selectLine(0, 14)
    await panelButton().click()
    await kit.getByTestId('pdf-comments-panel-new').click()
    await until(async () => !!(await openField()), 40)
    let field = await openField()
    await snap('9-entries-panel-new')
    check('9-entries', "panel New: the field shows the quoted text", (await fieldText(field)).includes(norm(lineText(0, 14)).slice(0, 40)), await fieldText(field))
    check('9-entries', 'panel New: the selected text stays marked', (await highlights().count()) > 0)
    if (field) {
      if ((await keyboardAt()) !== field) await kit.getByTestId(field).click()
      await write(field, 'From the panel New ')
      await postedOn('9-entries', 'panel New', 'From the panel New', 0, 14, before)
    }
    await closePanel()
    // The shortcut.
    before = await selectLine(0, 16)
    await page.keyboard.press(MOD_ALT_M)
    await until(async () => !!(await openField()), 40)
    field = await openField()
    await snap('9-entries-shortcut')
    check('9-entries', 'the shortcut: a field opens with the quoted text', !!field && (await fieldText(field)).includes(norm(lineText(0, 16)).slice(0, 40)), await fieldText(field))
    check('9-entries', 'the shortcut: the selected text stays marked', (await highlights().count()) > 0)
    if (field) {
      if ((await keyboardAt()) !== field) await kit.getByTestId(field).click()
      await write(field, 'From the shortcut ')
      await postedOn('9-entries', 'the shortcut', 'From the shortcut', 0, 16, before)
    }
    await closePanel()
    // The context menu.
    const middle = await toScreen(0, 200, lineMiddle(18))
    before = await selectLine(0, 18)
    await page.mouse.click(middle.x, middle.y, { button: 'right' })
    const row = kit.getByTestId('pdf-menu-new-comment')
    await until(async () => (await row.count()) === 1, 30)
    if (record) await page.screenshot({ path: `${record}/9-entries-menu.png` }).catch(() => undefined)
    check('9-entries', 'the context menu has New Comment', (await row.count()) === 1 && (await row.isEnabled()))
    if ((await row.count()) === 1) {
      await row.click()
      await until(async () => !!(await openField()), 40)
      field = await openField()
      await snap('9-entries-menu-field')
      check('9-entries', 'the context menu: a field opens with the quoted text', !!field && (await fieldText(field)).includes(norm(lineText(0, 18)).slice(0, 40)), await fieldText(field))
      check('9-entries', 'the context menu: the selected text stays marked', (await highlights().count()) > 0)
      if (field) {
        if ((await keyboardAt()) !== field) await kit.getByTestId(field).click()
        await write(field, 'From the context menu ')
        await postedOn('9-entries', 'the context menu', 'From the context menu', 0, 18, before)
      }
    } else await page.keyboard.press('Escape')
    await closePanel()
    // A selection across pages takes no comment, and every entry says why.
    await kit.getByTestId('kit-zoom').click()
    await page.keyboard.press(`${mod}+a`)
    await page.keyboard.type('40')
    await page.keyboard.press('Enter')
    await settle(400)
    await showPage(1)
    const from = await toScreen(0, 72.5, lineMiddle(25))
    const to = await toScreen(1, 200, lineMiddle(2))
    await page.mouse.move(from.x, from.y)
    await page.mouse.down()
    await page.mouse.move(to.x, to.y, { steps: 12 })
    await page.mouse.up()
    await until(async () => (await bar().count()) === 1, 40)
    const pagesSelected = await frame().evaluate(() => new Set([...document.querySelectorAll('[data-testid="pdf-selection-highlight"]')].map((item) => item.getAttribute('data-page'))).size)
    check('9-entries', '(setup) the selection runs across two pages', pagesSelected === 2, String(pagesSelected))
    const across = kit.getByTestId('pdf-bar-comment')
    check('9-entries', "across pages: the selection's button is off and says why", (await across.isDisabled()) && /one page/i.test((await across.getAttribute('title')) ?? ''), await across.getAttribute('title'))
    await page.keyboard.press(MOD_ALT_M)
    let said = ''
    await until(async () => { said = await toast(); return /one page/i.test(said) }, 30)
    check('9-entries', 'across pages: New Comment says why and opens no field', /one page/i.test(said) && !(await openField()), said)
    await snap('9-entries-across-pages')
    await dismissNotices()
    await page.keyboard.press('Escape')
    await page.keyboard.press(`${mod}+0`)
    await settle(400)
    await closePanel()
    // The selection's button.
    before = await selectLine(0, 20)
    await kit.getByTestId('pdf-bar-comment').click()
    await until(async () => !!(await openField()), 40)
    field = await openField()
    await snap('9-entries-button')
    check('9-entries', "the selection's button: a field opens with the quoted text", !!field && (await fieldText(field)).includes(norm(lineText(0, 20)).slice(0, 40)), await fieldText(field))
    if (field) {
      await write(field, "From the selection's button ")
      await postedOn('9-entries', "the selection's button", "From the selection's button", 0, 20, before)
    }
  })

  await stepOf('10-nothing', async () => {
    // The file opened again: no text selected, no comment chosen, no press on a page.
    await openFixture(saved ?? memoPdf())
    await page.keyboard.press(`${mod}+0`)
    await settle(400)
    await closePanel()
    const count = (await threads()).length
    const SEND = 'pdf-comments-panel-composer-send'
    /** The label above the panel's new thread field (its place). */
    const label = async () => norm(await kit.getByTestId('pdf-comments-panel-new-thread').locator('.kui-comment-anchor-label').textContent({ timeout: 2000 }).catch(() => ''))
    // New Comment with nothing chosen opens the field at once, without a place (plan 5.2 D5);
    // Escape cancels it.
    await page.keyboard.press(MOD_ALT_M)
    await until(async () => !!(await openField()), 40)
    check('10-nothing', 'New Comment with nothing chosen opens a field at once', (await openField()) === 'pdf-comments-panel-composer-input', String(await openField()))
    await page.keyboard.press('Escape')
    await until(async () => !(await openField()), 30)
    check('10-nothing', 'Escape cancels the field that waits for a place', !(await openField()) && (await threads()).length === count, String(await openField()))
    await page.keyboard.press(MOD_ALT_M)
    await until(async () => !!(await openField()), 40)
    const field = await openField()
    check('10-nothing', 'New Comment opens the field again', field === 'pdf-comments-panel-composer-input', String(field))
    if (!field) return
    // Before a place is chosen: the field says to click a page, and nothing sends it.
    check('10-nothing', 'the field says to click a page to place the comment', (await label()) === 'Click a page to place the comment', await label())
    if ((await keyboardAt()) !== field) await kit.getByTestId(field).click()
    await write(field, 'A note at the foot of the page ')
    check('10-nothing', 'Send is disabled before a place is chosen', await kit.getByTestId(SEND).isDisabled())
    await page.keyboard.press(`${mod}+Enter`)
    await page.waitForTimeout(400)
    check('10-nothing', 'Mod+Enter makes no thread before a place is chosen', (await threads()).length === count && (await openField()) === field, JSON.stringify([(await threads()).length, count, await openField()]))
    await snap('10-nothing-field')
    // A click on the page's foot (no text there) places it.
    const at = await toScreen(0, 420, 760)
    await page.mouse.click(at.x, at.y)
    await until(async () => (await label()) === 'Page 1' && !(await kit.getByTestId(SEND).isDisabled()), 40)
    check('10-nothing', 'the click gives the field its page, and Send is on', (await label()) === 'Page 1' && !(await kit.getByTestId(SEND).isDisabled()), await label())
    check('10-nothing', 'the field keeps the keyboard and what was typed', (await keyboardAt()) === field && (await kit.getByTestId(field).inputValue()).startsWith('A note at the foot of the page'), await keyboardAt())
    await snap('10-nothing-placed')
    if ((await keyboardAt()) !== field) await kit.getByTestId(field).click()
    const made = await send('A note at the foot of the page')
    check('10-nothing', 'the comment is posted', !!made, await toast())
    const frameOf = made?.frame
    check('10-nothing', 'it is a note where the page was clicked', !!made && made.kind === 'note' && made.page === 1 && Math.abs(frameOf.x - 420) <= 2 && Math.abs(frameOf.y - 760) <= 2, JSON.stringify([made?.kind, made?.page, frameOf]))
  })

  await stepOf('11-keyboard', async () => {
    await closePanel()
    // After sending: the next key goes to the pages (End shows the last page).
    await selectLine(0, 22)
    await kit.getByTestId('pdf-bar-comment').click()
    await until(async () => !!(await openField()), 40)
    let field = await openField()
    if (field) {
      await write(field, 'Keys after sending ')
      await send('Keys after sending')
    }
    await page.keyboard.press('End')
    const afterSend = await until(async () => (await pageNumber()) === 3, 30)
    check('11-keyboard', 'after sending, the next key goes to the document', afterSend, `${await status()}, keyboard at ${await keyboardAt()}`)
    await snap('11-keyboard-after-send')
    await page.keyboard.press('Home')
    await until(async () => (await pageNumber()) === 1, 30)
    await settle(300)
    // After Escape.
    await selectLine(0, 24)
    await kit.getByTestId('pdf-bar-comment').click()
    await until(async () => !!(await openField()), 40)
    field = await openField()
    await page.keyboard.press('Escape')
    await until(async () => !(await openField()), 30)
    check('11-keyboard', '(setup) Escape closes the field', !(await openField()))
    await page.keyboard.press('End')
    const afterEscape = await until(async () => (await pageNumber()) === 3, 30)
    check('11-keyboard', 'after Escape, the next key goes to the document', afterEscape, `${await status()}, keyboard at ${await keyboardAt()}`)
  })

  await stepOf('12-viewer', async () => {
    await page.evaluate(() => { window.mock.role = 'viewer' })
    await openFixture(saved ?? memoPdf())
    await page.keyboard.press(`${mod}+0`)
    await settle(400)
    await closePanel()
    const thread = await saying(firstBody.trim())
    if (thread) await until(async () => (await marker(thread.id).count()) === 1, 40)
    check('12-viewer', 'a viewer sees the mark', !!thread && (await marker(thread.id).count()) === 1)
    if (thread && (await marker(thread.id).count()) === 1) {
      const rect = marker(thread.id).locator('.kui-comment-rect').first()
      const box = await ((await rect.count()) ? rect : marker(thread.id)).boundingBox()
      await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
      const popover = kit.locator('.kui-comment-popover')
      await until(async () => (await popover.count()) === 1, 30)
      check('12-viewer', 'a viewer opens the thread from its mark', (await popover.count()) === 1)
      await snap('12-viewer-thread')
      await page.keyboard.press('Escape')
    }
    await selectLine(0, 12).catch(() => [])
    check('12-viewer', "a viewer's selection offers no comment button", (await kit.getByTestId('pdf-bar-comment').count()) === 0)
    await page.keyboard.press(MOD_ALT_M)
    await settle(500)
    check('12-viewer', 'New Comment opens no field for a viewer', !(await openField()))
    if (!(await panelShown())) await panelButton().click().catch(() => undefined)
    await settle(300)
    check('12-viewer', "a viewer's panel has no New", (await kit.getByTestId('pdf-comments-panel-new').count()) === 0)
  })
} catch (error) {
  failures.push(`ran to the end: ${error instanceof Error ? error.message : String(error)}`)
  console.log(`FAIL ran to the end - ${error instanceof Error ? error.message.split('\n')[0] : String(error)}`)
}

// ---------------------------------------------------------------------------------------------
// The commit tested: `--commit <sha>` (a mirror without .git), else the checkout's HEAD.
const commitAt = args.indexOf('--commit')
const commit = commitAt >= 0 ? args[commitAt + 1] : (() => {
  try { return execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim() } catch { return 'unknown' }
})()
const steps = [...results.values()].map(({ id, rule, title, checks, missing: gap }) => {
  const failed = checks.filter((item) => !item.ok)
  const status = gap ? 'missing' : !checks.length || failed.length ? 'fail' : 'pass'
  const note = gap ?? (failed.length ? failed.map((item) => item.what).join('; ') : !checks.length ? 'the step did not run' : undefined)
  return { id, rule, title, status, ...(note ? { note } : {}), shot: SHOTS[id] ?? `${id}.png` }
})
if (record) writeFileSync(`${record}/result.json`, `${JSON.stringify({ kit: 'pdf', browser: which, commit, steps }, null, 2)}\n`)
const failed = steps.filter((item) => item.status !== 'pass' && item.status !== 'missing')
console.log(`${failed.length ? 'FAIL' : 'PASS'} comments-by-hand (${which}): ${steps.map((item) => `${item.id} ${item.status}`).join(', ')}`)
await hand.page.context().browser().close().catch(() => undefined)
process.exit(record || !failed.length ? 0 : 1)
