// The page layouts by hand: node tests/hand/layouts.mjs [chromium|webkit]
// Real pointer and keys only, on the hand fixture with its marks (page 8 is turned a quarter, so
// it is wider). The page layout's switches in the status bar and the ribbon,
// and Show Gaps: Two Page puts pages side by side, Separate
// Cover puts page 1 alone, Continuous off shows a page at a time, where a wheel's turn, PageDown,
// the arrows, Home and End turn pages and the fits fit the page in view again after each turn;
// a link still goes to its page; none of it changes the file
// (pdf.editor.page-layout/by-hand). Prints PASS or FAIL per step.
import { MARKS, PAGES, handPdf } from './fixture.mjs'
import { openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-layouts', which)
const { page, kit, step, until, part, finish, mod, openFixture, inspect, view, pages, surface, settle, press, status, toScreen } = hand

const layout = async () => (await inspect()).layout ?? {}
const dirty = () => page.evaluate(async () => { const answer = await window.devHost.connection().ai.inspect(); return answer.dirty ?? answer.details?.dirty })
const near = (a, b, within = 1) => Math.abs(a - b) <= within
/** Whether page `index` (0-based) is all in the view. */
const whole = async (index) => {
  const [v, area] = [await view(), (await pages())[index].area]
  return area.x >= v.x - 1 && area.y >= v.y - 1 && area.x + area.width <= v.x + v.width / v.zoom + 1 && area.y + area.height <= v.y + v.height / v.zoom + 1
}
/** Whether page `index` shows in the view at all. */
const shows = async (index) => {
  const [v, area] = [await view(), (await pages())[index].area]
  return area.y < v.y + v.height / v.zoom && area.y + area.height > v.y && area.x < v.x + v.width / v.zoom && area.x + area.width > v.x
}
const wheel = async (dy) => {
  const box = await surface()
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
  await page.mouse.wheel(0, dy)
  await settle(400)
}

try {
  await openFixture(handPdf({ marks: true }))
  const wasDirty = await dirty()

  await part('two page', async () => {
    await kit.getByTestId('pdf-status-two-page').click()
    await until(async () => (await layout()).spread === 'two', 40)
    await settle(500)
    const list = await pages()
    await step('the status bar\'s Two Page puts pages 1 and 2 side by side', (await layout()).spread === 'two' && list[1].area.y === list[0].area.y && list[1].area.x > list[0].area.x + list[0].area.width, JSON.stringify([list[0].area, list[1].area]))
    await step('pages 3 and 4 are the next row', list[2].area.y > list[0].area.y && list[3].area.y === list[2].area.y)
    await step('the page stays 1', (await status()) === `Page 1 of ${PAGES}`, await status())
    // A link on page 1 (line 3) still goes to its page.
    const [x, y] = [120, 792 - (MARKS.pageLink.rect[1] + MARKS.pageLink.rect[3]) / 2]
    await press(`${mod}+0`)
    const at = await toScreen(0, x, y)
    await page.mouse.click(at.x, at.y)
    await until(async () => (await status()) === `Page ${MARKS.pageLink.to} of ${PAGES}`, 40)
    await step('a link on the left page goes to its page', (await status()) === `Page ${MARKS.pageLink.to} of ${PAGES}`, await status())
  })

  await part('separate cover', async () => {
    await kit.getByTestId('ribbon-tab-home').click()
    await kit.getByTestId('pdf-layout-cover').click()
    await until(async () => (await layout()).spread === 'cover', 40)
    await settle(500)
    const list = await pages()
    await step('Separate Cover puts page 1 alone', list[1].area.y > list[0].area.y && list[2].area.y === list[1].area.y, JSON.stringify(list.slice(0, 3).map((item) => [item.area.x, item.area.y])))
    await step('and on the right, where a book\'s cover is', near(list[0].area.x, list[2].area.x, 0.5))
    await kit.getByTestId('pdf-layout-one').click()
    await until(async () => (await layout()).spread === 'single', 40)
    await step('One Page goes back to a page a row', (await layout()).spread === 'single')
  })

  await part('a page at a time', async () => {
    await press('Home')
    await kit.getByTestId('pdf-status-continuous').click()
    await until(async () => (await layout()).continuous === false, 40)
    await press(`${mod}+0`)
    await settle(500)
    await step('Continuous off shows page 1 alone, whole', (await whole(0)) && !(await shows(1)), await status())
    await wheel(100)
    await until(async () => (await status()) === `Page 2 of ${PAGES}`, 40)
    await step('a wheel\'s turn goes to page 2', (await status()) === `Page 2 of ${PAGES}` && (await whole(1)) && !(await shows(0)), await status())
    await wheel(-100)
    await until(async () => (await status()) === `Page 1 of ${PAGES}`, 40)
    await step('and back', (await status()) === `Page 1 of ${PAGES}`, await status())
    await press('PageDown')
    await step('PageDown turns a page', (await status()) === `Page 2 of ${PAGES}`, await status())
    await press('ArrowRight')
    await step('Right turns a page', (await status()) === `Page 3 of ${PAGES}`, await status())
    await press('ArrowLeft')
    await step('Left turns back', (await status()) === `Page 2 of ${PAGES}`, await status())
    await press('End')
    await step('End goes to the last page', (await status()) === `Page ${PAGES} of ${PAGES}` && (await whole(PAGES - 1)), await status())
    await press('Home')
    await step('Home goes to the first', (await status()) === `Page 1 of ${PAGES}` && (await whole(0)), await status())
  })

  await part('fits a page at a time', async () => {
    // Page 7 is a Letter page; page 8 is turned, 792 wide: Fit Width fits each as it comes.
    await press(`${mod}+Shift+n`)
    await page.keyboard.type('7')
    await press('Enter')
    await press(`${mod}+2`)
    await settle(500)
    const v7 = await view()
    const area7 = (await pages())[6].area
    await step('Fit Width fits page 7', near(v7.width / v7.zoom, area7.width + 48, 2), `${(v7.width / v7.zoom).toFixed(1)} vs ${area7.width + 48}`)
    // At Fit Width page 7 is taller than the view: PageDown scrolls it first; Right turns.
    await press('PageDown')
    const scrolled = await view()
    await step('PageDown scrolls a page taller than the view before it turns', (await status()) === 'Page 7 of 8' && scrolled.y > v7.y + 100, `${v7.y.toFixed(1)} -> ${scrolled.y.toFixed(1)}`)
    await press('ArrowRight')
    await settle(500)
    const v8 = await view()
    const area8 = (await pages())[7].area
    await step('turned to page 8, it fits page 8\'s width', (await status()) === `Page ${PAGES} of ${PAGES}` && near(v8.width / v8.zoom, area8.width + 48, 2), `${(v8.width / v8.zoom).toFixed(1)} vs ${area8.width + 48}`)
  })

  await part('continuous again and gaps', async () => {
    await kit.getByTestId('pdf-status-continuous').click()
    await until(async () => (await layout()).continuous === true, 40)
    await settle(500)
    await step('Continuous on scrolls the pages again, the page kept', (await status()) === `Page ${PAGES} of ${PAGES}`, await status())
    await kit.getByTestId('pdf-layout-gaps').click()
    await until(async () => (await layout()).gaps === false, 40)
    const list = await pages()
    await step('Show Gaps off: the pages touch', near(list[1].area.y, list[0].area.y + list[0].area.height, 0.01), JSON.stringify([list[0].area, list[1].area]))
    await kit.getByTestId('pdf-layout-gaps').click()
    await until(async () => (await layout()).gaps === true, 40)
    await step('none of it changed the file', (await dirty()) === wasDirty)
  })
} catch (error) {
  await step('ran to the end', false, error instanceof Error ? error.message.split('\n').slice(0, 6).join(' / ') : String(error))
}
await finish()
