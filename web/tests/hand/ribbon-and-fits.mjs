// Selections across pages, the page menu, the ribbon and fits by hand: node tests/hand/ribbon-and-fits.mjs [chromium|webkit]
// Real pointer and keys only, on the hand fixture. A selection across two pages highlighted is
// one undo step (regressions/issue-hand-one-step-across-pages). The menu key (Shift+F10) on
// the pages opens the page menu, and Shift+Cmd+N gives the page field the keyboard
// (regressions/issue-hand-menu-keys). Shift+Cmd+P opens the command palette (the editor frame's), which finds a command by
// its name and runs it with Enter (regressions/issue-hand-command-palette). Shift+Cmd+F opens
// the search panel: every match with the words around it, by page, and a click goes to one
// (regressions/issue-hand-search-panel). A Home tab button's tooltip names its shortcut.
// Prints PASS or FAIL per step.
import { AURORA_PAGES, AURORA_PER_PAGE, MARKS, handPdf } from './fixture.mjs'
import { FILE, openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-ribbon-and-fits', which)
const { page, kit, step, until, part, finish, mod, openFixture, ask, focused, toScreen, settle, press, status, view, pages } = hand

/** The middle of line `i` (1-based) of a fixture page, page-local points from the top-left. */
const lineMiddle = (i) => 792 - (690 - 15 * (i - 1)) - 4
const comments = async () => (await ask('comment.list')).threads ?? []
const added = async (before) => (await comments()).filter((item) => !before.some((old) => old.id === item.id))

try {
  await openFixture()

  await part('classic ribbon', async () => {
    // The ribbon opens with labels under its icons.
    await step('the ribbon opens in Classic, labels under the icons', (await kit.locator('.kui-app').getAttribute('data-mode')) === 'classic', String(await kit.locator('.kui-app').getAttribute('data-mode')))
  })

  await part('one step across pages', async () => {
    // Small enough for the end of page 1 and the top of page 2 to be in view together.
    await kit.getByTestId('kit-zoom').click()
    await page.keyboard.type('40')
    await press('Enter')
    await press('Home')
    const from = await toScreen(0, 80, lineMiddle(39))
    const to = await toScreen(1, 300, lineMiddle(2))
    const before = await comments()
    await page.mouse.move(from.x, from.y)
    await page.mouse.down()
    await page.mouse.move(to.x, to.y, { steps: 12 })
    await page.mouse.up()
    await until(async () => (await kit.getByTestId('pdf-selection-highlight').count()) > 0, 60)
    await kit.getByTestId('pdf-highlight').click()
    await until(async () => (await added(before)).length === 2, 60)
    const made = await added(before)
    await step('a selection across two pages highlights each page', made.length === 2 && made.some((item) => item.page === 1) && made.some((item) => item.page === 2), JSON.stringify(made.map((item) => item.page)))
    await press(`${mod}+z`)
    await until(async () => (await added(before)).length === 0, 60)
    await step('one Cmd+Z takes both back', (await added(before)).length === 0, `${(await added(before)).length} left`)
    await press(`${mod}+Shift+z`)
    await until(async () => (await added(before)).length === 2, 60)
    await step('one Shift+Cmd+Z brings both', (await added(before)).length === 2)
    await press(`${mod}+0`)
  })

  await part('keys', async () => {
    await press('Escape')
    await press('Shift+F10')
    await until(async () => (await kit.getByTestId('pdf-menu-page').count()) === 1, 30)
    await step('Shift+F10 on the pages opens the page menu', (await kit.getByTestId('pdf-menu-page').count()) === 1)
    await press('Escape')
    await press(`${mod}+Shift+n`)
    await until(async () => (await focused()) === 'pdf-page-field', 20)
    await step('Shift+Cmd+N gives the page field the keyboard', (await focused()) === 'pdf-page-field', await focused())
    await page.keyboard.type('3')
    await press('Enter')
    await until(async () => /^Page 3 of/.test((await status()) ?? ''), 40)
    await step('and the page typed is shown', /^Page 3 of/.test((await status()) ?? ''), await status())
    await press('F4')
    await until(async () => (await kit.getByTestId('pdf-side').count()) === 0, 20)
    await step('F4 puts the side panels away', (await kit.getByTestId('pdf-side').count()) === 0)
    await press('F4')
    await until(async () => (await kit.getByTestId('pdf-side').count()) === 1, 20)
    await step('and F4 brings them back', (await kit.getByTestId('pdf-side').count()) === 1)
    await press('Shift+F4')
    await until(async () => (await kit.getByTestId('pdf-tool-select').count()) === 0, 20)
    await step('Shift+F4 puts the tool rail away', (await kit.getByTestId('pdf-tool-select').count()) === 0)
    await press('Shift+F4')
    await until(async () => (await kit.getByTestId('pdf-tool-select').count()) === 1, 20)
    await step('and back', (await kit.getByTestId('pdf-tool-select').count()) === 1)
  })

  await part('command palette', async () => {
    const zoom = (await view()).zoom
    await press(`${mod}+Shift+p`)
    await until(async () => (await kit.getByTestId('pdf-palette').count()) === 1, 30)
    await step('Shift+Cmd+P opens the command palette, its field holding the keyboard', (await kit.getByTestId('pdf-palette').count()) === 1 && (await focused()) === 'pdf-palette-field', await focused())
    await page.keyboard.type('rotate')
    await until(async () => (await kit.getByTestId('pdf-palette-item').count()) > 0, 20)
    const names = await kit.getByTestId('pdf-palette-item').allTextContents()
    await step('typing narrows the list to the commands named so', names.length > 0 && names.every((name) => /rotat/i.test(name)), JSON.stringify(names.slice(0, 6)))
    await page.keyboard.press('Escape')
    await until(async () => (await kit.getByTestId('pdf-palette').count()) === 0, 20)
    await step('Escape closes it, nothing run', (await kit.getByTestId('pdf-palette').count()) === 0 && (await view()).zoom === zoom)
  })

  await part('search panel', async () => {
    await press(`${mod}+Shift+f`)
    await until(async () => (await kit.getByTestId('pdf-search-panel').count()) === 1, 30)
    await step('Shift+Cmd+F opens the search panel, its field holding the keyboard', (await focused()) === 'pdf-search-panel-text', await focused())
    await page.keyboard.type('aurora')
    const total = AURORA_PAGES.length * AURORA_PER_PAGE
    await until(async () => (await kit.getByTestId('pdf-search-result').count()) === total, 80)
    await step('every match is listed', (await kit.getByTestId('pdf-search-result').count()) === total, String(await kit.getByTestId('pdf-search-result').count()))
    const first = (await kit.getByTestId('pdf-search-result').first().textContent()) ?? ''
    await step('each with the words around it', /quiet aurora grows/i.test(first), first)
    const onFive = kit.locator('[data-testid="pdf-search-result"][data-page="5"]').first()
    await onFive.click()
    await until(async () => /^Page 5 of/.test((await status()) ?? ''), 40)
    await settle()
    await step('a click goes to the match', /^Page 5 of/.test((await status()) ?? ''), await status())
    await step('and marks it', (await kit.getByTestId('pdf-search-highlight').count()) > 0)
  })

  await part('fit and open', async () => {
    // Left at page 5 by the search panel: the same file opened again comes back there.
    const left = await status()
    const leftZoom = (await view()).zoom
    await settle(800)
    await page.setInputFiles('#file', { name: FILE, mimeType: 'application/pdf', buffer: handPdf({ marks: true }) })
    await page.waitForFunction((name) => document.getElementById('status')?.textContent?.includes(`${name} open in`), FILE, { timeout: 90_000 })
    await until(async () => (await status()) === left, 100)
    await settle(600)
    await step('a file opened again shows the page it was left at', (await status()) === left, `${await status()} (left at ${left})`)
    await step('at the zoom it was left at', Math.abs((await view()).zoom - leftZoom) <= leftZoom * 0.02, `${(await view()).zoom.toFixed(3)} vs ${leftZoom.toFixed(3)}`)
    // Fit Width takes the widest page (page 8 is turned to landscape) and holds still.
    await press('Home')
    await press(`${mod}+2`)
    const fitted = await view()
    const all = (await pages()).map((item) => item.area)
    const widest = Math.max(...all.map((item) => item.width))
    await step('Fit Width fits the widest page', Math.abs(fitted.width / fitted.zoom - (widest + 48)) <= (widest + 48) * 0.03, `${(fitted.width / fitted.zoom).toFixed(1)} pt across, widest ${widest}`)
    await press('End')
    const end = await view()
    const landscape = all[all.length - 1]
    await step('the zoom holds still at the landscape page', end.zoom === fitted.zoom, `${fitted.zoom} -> ${end.zoom}`)
    await step('and the landscape page fits the window', landscape.x >= end.x - 0.5 && landscape.x + landscape.width <= end.x + end.width / end.zoom + 0.5, JSON.stringify([landscape.x, landscape.width, end.x, end.width / end.zoom]))
    await press(`${mod}+2`)
    await step('Fit Width there again keeps the zoom', (await view()).zoom === fitted.zoom, String((await view()).zoom))
  })

  await part('back to page', async () => {
    await press('Home')
    await settle()
    // Page 1's link over line 3 goes to page 7 (MARKS.pageLink).
    const [x0, y0, x1, y1] = MARKS.pageLink.rect
    const on = await toScreen(0, (x0 + x1) / 2, 792 - (y0 + y1) / 2)
    await page.mouse.click(on.x, on.y)
    await until(async () => /^Page 7 of/.test((await status()) ?? ''), 40)
    await until(async () => (await kit.getByTestId('pdf-history-back').count()) === 1, 20)
    await step('after a link the status bar offers Back to page 1', ((await kit.getByTestId('pdf-history-back').textContent()) ?? '').includes('1'), await kit.getByTestId('pdf-history-back').textContent().catch(() => 'none'))
    await kit.getByTestId('pdf-history-back').click()
    await until(async () => /^Page 1 of/.test((await status()) ?? ''), 40)
    await step('and it goes back', /^Page 1 of/.test((await status()) ?? ''), await status())
    await step('then Go to page 7 is offered', ((await kit.getByTestId('pdf-history-forward').textContent().catch(() => '')) ?? '').includes('7'))
  })

  await part('tooltip keys', async () => {
    // The ribbon opens in Classic (labels under the icons): the row of
    // icons and its tooltips are Single line's, chosen as a person does from the mode button.
    await kit.getByTestId('pdf-mode').click()
    await kit.getByTestId('pdf-mode-line').click()
    await settle(400)
    await kit.getByTestId('ribbon-tab-home').click()
    const box = await kit.getByTestId('pdf-fit-width').boundingBox()
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
    await until(async () => (await kit.getByTestId('pdf-ribbon-tip').count()) > 0, 30)
    const tip = (await kit.getByTestId('pdf-ribbon-tip').first().textContent().catch(() => '')) ?? ''
    await step('a button\'s tooltip names its shortcut', /\((⌘|Ctrl\+)2\)/.test(tip), tip)
    await page.mouse.move(10, 10)
  })
} catch (error) {
  await step('ran to the end', false, error instanceof Error ? error.message.split('\n').slice(0, 6).join(' / ') : String(error))
}
await finish()
