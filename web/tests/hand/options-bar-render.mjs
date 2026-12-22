// A render that lands as the options bar comes or goes: node tests/hand/options-bar-render.mjs [chromium|webkit]
// Choosing a comment brings the options bar above the pages, letting go of it takes the bar away,
// and the pages stay where they are on screen (tests/hand/annotation-tools.mjs, "options bar").
// Here the canvas also tells of its view after the page is laid out with or without the bar and
// before the canvas has heard of its new size, as it does when a render lands just then: the pages
// stay all the same, a double-click on a note still finds it, and a comment chosen in the Comments
// panel shows at the same place and zoom as without such a report. Prints PASS or FAIL per step.
import { MARKS, handPdf } from './fixture.mjs'
import { openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-options-bar-render', which)
const { page, kit, frame, step, until, part, finish, mod, openFixture, ask, view, status, toScreen, settle, press } = hand

const [x0, y0, x1, y1] = MARKS.note.rect
const note = () => toScreen(MARKS.note.page - 1, (x0 + x1) / 2, 792 - (y0 + y1) / 2)
const options = () => kit.getByTestId('pdf-options').count()
const body = async () => ((await ask('comment.list')).threads ?? []).find((item) => item.id === `thread:${MARKS.note.id}`)?.comments[0].body
const still = (a, b) => Math.abs(a.x - b.x) <= 2 && Math.abs(a.y - b.y) <= 2
const places = (a, b) => `${a.x.toFixed(1)},${a.y.toFixed(1)} -> ${b.x.toFixed(1)},${b.y.toFixed(1)}`

/**
 * Has the canvas tell of its view each time the options bar has come or gone, before the browser
 * tells it of its new size: a pan to where it is, which reports as a landing render does. Counts
 * the reports made with the new height, so a step knows its case happened.
 */
const reportEarly = () => frame().evaluate(() => {
  const element = document.querySelector('[data-testid="kit-canvas"]')
  const key = Object.keys(element).find((name) => name.startsWith('__reactFiber'))
  let handle = null
  for (let fiber = element[key], i = 0; fiber && i < 80 && !handle; fiber = fiber.return, i += 1) {
    const found = fiber.memoizedProps?.ref?.current ?? fiber.memoizedProps?.canvas?.current
    if (found && typeof found.view === 'function') handle = found
  }
  window.earlyReports = 0
  let shown = !!document.querySelector('[data-testid="pdf-options"]')
  let height = handle.view().height
  new ResizeObserver(() => { height = element.clientHeight }).observe(element)
  new MutationObserver(() => {
    const now = !!document.querySelector('[data-testid="pdf-options"]')
    if (now === shown) return
    shown = now
    const view = handle.view()
    if (view.height === height) return
    window.earlyReports += 1
    handle.panTo(view.x, view.y)
  }).observe(document.body, { childList: true, subtree: true })
})
const early = () => frame().evaluate(() => window.earlyReports)

/** Page `number` (1-based) whole in view, nothing chosen. */
async function showPage(number) {
  await kit.getByTestId('pdf-page-field').click()
  await page.keyboard.press(`${mod}+a`)
  await page.keyboard.type(String(number))
  await press('Enter')
  await press(`${mod}+0`)
  await settle(400)
}
/** Chooses the note in the Comments panel, from the page before it (so what it goes to is drawn already): where it shows, and the zoom. */
async function chooseInPanel() {
  if ((await kit.getByTestId('pdf-comments').getAttribute('aria-pressed')) !== 'true') await kit.getByTestId('pdf-comments').click()
  await settle(400)
  await showPage(MARKS.note.page - 1)
  await kit.getByTestId('pdf-comments-panel-thread').filter({ hasText: MARKS.note.contents }).click()
  await until(async () => (await status()) === `Page ${MARKS.note.page} of 8`, 40)
  await until(async () => (await options()) === 1, 40)
  await settle(600)
  return { ...(await note()), zoom: (await view()).zoom }
}

try {
  await openFixture(handPdf({ marks: true }))
  await showPage(MARKS.note.page)
  await reportEarly()

  await part('the bar comes and goes', async () => {
    const before = await note()
    await page.mouse.click(before.x, before.y)
    await until(async () => (await options()) === 1, 40)
    await settle(400)
    const shown = await note()
    await step('(setup) the canvas told of its view before its new size as the bar came', (await early()) === 1, String(await early()))
    await step('the bar coming leaves the pages where they were on screen', still(before, shown), places(before, shown))
    await press('Escape')
    await until(async () => (await options()) === 0, 40)
    await settle(400)
    const gone = await note()
    await step('(setup) and as it went', (await early()) === 2, String(await early()))
    await step('the bar going leaves them there too', still(before, gone), places(before, gone))
  })

  await part('double-clicks at one place', async () => {
    const p = await note()
    for (const [index, text] of [[1, ' edited'], [2, ' again']]) {
      await page.mouse.dblclick(p.x, p.y)
      await until(async () => (await kit.getByTestId('pdf-note-text').count()) === 1, 30)
      await step(`double-click ${index} on the note opens its text`, (await kit.getByTestId('pdf-note-text').count()) === 1)
      await page.keyboard.type(text)
      await page.keyboard.press(`${mod}+Enter`)
      await until(async () => (await body())?.endsWith(text), 60)
    }
    await step('both edits are in the note', (await body()) === `${MARKS.note.contents} edited again`, String(await body()))
  })

  await part('a comment chosen in the panel', async () => {
    // Opened again without the reports, for the place the comment has then.
    await openFixture(handPdf({ marks: true }))
    const plain = await chooseInPanel()
    await openFixture(handPdf({ marks: true }))
    await settle(400)
    await reportEarly()
    const reported = await chooseInPanel()
    await step('(setup) the canvas told of its view before its new size', (await early()) >= 1, String(await early()))
    await step('the comment shows where it does without that', still(plain, reported), places(plain, reported))
    await step('and at the same zoom', Math.abs(plain.zoom - reported.zoom) < 1e-3, `${plain.zoom} -> ${reported.zoom}`)
  })
} catch (error) {
  await step('ran to the end', false, error instanceof Error ? error.message.split('\n').slice(0, 6).join(' / ') : String(error))
}
await finish()
