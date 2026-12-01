// Finding, highlighting and the page menu by hand: node tests/hand/find-highlight-menu.mjs [chromium|webkit]
// Real pointer and keys only, on the hand fixture. A drag on the text keeps the find bar and its
// current match, and Cmd+G goes on (regressions/issue-hand-find-kept-on-drag). A highlight the
// highlighter makes opens nothing; a selected highlight shows a bar with Copy, Delete and
// five colours; a drag on the blank page highlights the box (regressions/issue-hand-highlight-note).
// The page menu has the Select and Hand tools, Flatten comments and Add text here
// (regressions/issue-hand-page-menu). The Home
// tab's buttons name themselves with the kit's tooltip, and First and Last page are in the row
// (regressions/issue-hand-ribbon-tips). The thumbnail list is one Tab stop
// (regressions/issue-hand-thumbs-tab-stop). In the Chinese editor a fill's Undo names the field
// in Chinese (regressions/issue-hand-fill-step-name). Prints PASS or FAIL per step.
import { AURORA_PAGES, AURORA_PER_PAGE, handPdf } from './fixture.mjs'
import { FILE, openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-find-highlight-menu', which)
const { page, kit, step, until, part, finish, mod, openFixture, ask, focused, toScreen, settle, press } = hand

/** The middle of line `i` (1-based) of a fixture page, page-local points from the top-left. */
const lineMiddle = (i) => 792 - (690 - 15 * (i - 1)) - 4
const comments = async () => (await ask('comment.list')).threads ?? []
const added = async (before) => (await comments()).filter((item) => !before.some((old) => old.id === item.id))
const pressed = async (id) => (await kit.getByTestId(`pdf-tool-${id}`).getAttribute('aria-pressed')) === 'true'
const count = () => kit.getByTestId('pdf-find-bar-count').textContent({ timeout: 2000 }).catch(() => null)
const TOTAL = AURORA_PAGES.length * AURORA_PER_PAGE
async function dragLine(index, line) {
  const from = await toScreen(index, 80, lineMiddle(line))
  const to = await toScreen(index, 400, lineMiddle(line))
  await page.mouse.move(from.x, from.y)
  await page.mouse.down()
  await page.mouse.move(to.x, to.y, { steps: 8 })
  await page.mouse.up()
}

try {
  await openFixture()
  // The whole of page 1 in view.
  await press(`${mod}+0`)

  await part('drag keeps the find bar', async () => {
    await press(`${mod}+f`)
    await kit.getByTestId('pdf-find-bar-input').waitFor({ timeout: 5000 })
    await page.keyboard.type('aurora')
    await until(async () => (await count()) === `1 of ${TOTAL}`, 80)
    await press(`${mod}+0`)
    await step('(setup) the find bar is on its first match', (await count()) === `1 of ${TOTAL}`, await count())
    await dragLine(0, 5)
    await until(async () => (await kit.getByTestId('pdf-selection-highlight').count()) > 0, 60)
    await settle()
    await step('the drag selects the line', (await kit.getByTestId('pdf-selection-highlight').count()) > 0)
    await step('a drag on the text keeps the find bar and its current match', (await kit.getByTestId('pdf-find-bar').count()) === 1 && (await count()) === `1 of ${TOTAL}` && (await kit.getByTestId('pdf-search-highlight').count()) > 0, await count())
    await press(`${mod}+g`)
    await until(async () => (await count()) === `2/${TOTAL}`, 40)
    await step('Cmd+G goes on to the next match', (await count()) === `2/${TOTAL}`, await count())
    await press('Escape')
    await until(async () => (await kit.getByTestId('pdf-find-bar').count()) === 0, 30)
    // The next Escape lets the selection go.
    await press('Escape')
    await step('Escape after the find bar lets the selection go', (await kit.getByTestId('pdf-selection-highlight').count()) === 0)
    await press(`${mod}+0`)
  })

  await part('highlight bar', async () => {
    await press('Home')
    const before = await comments()
    await kit.getByTestId('pdf-tool-highlight').click()
    await until(() => pressed('highlight'), 20)
    await dragLine(0, 9)
    await until(async () => (await added(before)).length === 1, 60)
    await settle(400)
    // A new highlight opens nothing.
    await step('a new highlight opens nothing; the pages keep the keyboard', (await focused()) === 'pages' && (await kit.getByTestId('pdf-comments-panel-thread-editor').count()) === 0, await focused())
    await step('the highlighter stays on', await pressed('highlight'))
    // The highlighter dragged on the blank page highlights the box.
    const third = await comments()
    const a = await toScreen(0, 100, 720)
    const b = await toScreen(0, 300, 770)
    // Resting there first: the page layer reads the page's lines (the press is known to be off the text).
    await page.mouse.move(a.x, a.y)
    await page.waitForTimeout(500)
    await page.mouse.down()
    await page.mouse.move(b.x, b.y, { steps: 8 })
    await page.mouse.up()
    await until(async () => (await added(third)).length === 1, 60)
    const box = (await added(third))[0]
    await step('area highlight: a drag on the blank page highlights the box', box?.type === 'Highlight' && box.rect[1] >= 715 && box.rect[3] <= 775 && box.rect[0] >= 95 && box.rect[2] <= 305, JSON.stringify(box?.rect))
    await press('Escape')
    await step('Escape goes back to Select', await pressed('select'))
    // A click on the highlight with Select: the bar under it (Copy, Delete, five colours).
    const made = (await added(before))[0]
    const on = await toScreen(0, 200, lineMiddle(9))
    await page.mouse.click(on.x, on.y)
    await until(async () => (await kit.getByTestId('pdf-markup-bar').count()) === 1, 30)
    await step('a selected highlight shows its bar', (await kit.getByTestId('pdf-markup-bar').count()) === 1 && (await kit.getByTestId('pdf-markup-color').count()) === 5)
    await kit.getByTestId('pdf-markup-color').nth(1).click()
    await until(async () => (await comments()).find((item) => item.id === made.id)?.color?.toUpperCase() === '#7FE07F', 60)
    await step('a colour of the bar recolours it', (await comments()).find((item) => item.id === made.id)?.color?.toUpperCase() === '#7FE07F', String((await comments()).find((item) => item.id === made.id)?.color))
    await kit.getByTestId('pdf-markup-delete').click()
    await until(async () => !(await comments()).some((item) => item.id === made.id), 60)
    await step('the bar\'s Delete deletes it', !(await comments()).some((item) => item.id === made.id))
    await press(`${mod}+z`)
    await until(async () => (await comments()).some((item) => item.id === made.id), 60)
  })

  await part('page menu', async () => {
    const blank = async () => toScreen(0, 480, 770)
    let at = await blank()
    await page.mouse.click(at.x, at.y, { button: 'right' })
    await kit.getByTestId('pdf-menu-page').waitFor({ timeout: 3000 })
    const rows = ['pdf-menu-tool-select', 'pdf-menu-tool-hand', 'pdf-menu-flatten-comments', 'pdf-menu-add-text', 'pdf-menu-add-note', 'pdf-menu-add-bookmark', 'pdf-menu-rotate-page-left', 'pdf-menu-rotate-page', 'pdf-menu-delete-page', 'pdf-menu-find']
    const shown = []
    for (const id of rows) if (await kit.getByTestId(id).count()) shown.push(id)
    await step('the page menu has the tools, Flatten comments and Add text', shown.length === rows.length, JSON.stringify(rows.filter((id) => !shown.includes(id))))
    await kit.getByTestId('pdf-menu-tool-hand').click()
    await until(() => pressed('hand'), 20)
    await step('the menu\'s Hand turns the hand on', await pressed('hand'))
    await press('v')
    at = await blank()
    await page.mouse.click(at.x, at.y, { button: 'right' })
    await kit.getByTestId('pdf-menu-page').waitFor({ timeout: 3000 })
    await kit.getByTestId('pdf-menu-add-text').click()
    await kit.getByTestId('pdf-note-text').waitFor({ timeout: 5000 })
    await page.keyboard.type('From the menu')
    await page.keyboard.press(`${mod}+Enter`)
    await until(async () => JSON.stringify(await ask('text.extract', { pages: [1] })).includes('From the menu'), 60)
    await step('the menu\'s Add text puts text where the menu was asked for', JSON.stringify(await ask('text.extract', { pages: [1] })).includes('From the menu'))
  })

  await part('tooltips', async () => {
    // The ribbon opens in Classic (labels under the icons): the row of
    // icons and its tooltips are Single line's, chosen as a person does from the mode button.
    await kit.getByTestId('pdf-mode').click()
    await kit.getByTestId('pdf-mode-line').click()
    await settle(400)
    await kit.getByTestId('ribbon-tab-home').click()
    const fit = kit.getByTestId('pdf-fit-width')
    await step('the Home tab\'s buttons have no browser title', (await fit.getAttribute('title')) === null, String(await fit.getAttribute('title')))
    const box = await fit.boundingBox()
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
    await until(async () => (await kit.getByTestId('pdf-ribbon-tip').count()) > 0, 30)
    const tip = await kit.getByTestId('pdf-ribbon-tip').first().textContent().catch(() => 'none')
    await step('resting on one shows its name in the kit\'s tooltip', /fit width/i.test(tip ?? ''), tip)
    await step('First page and Last page are in the row', (await kit.getByTestId('pdf-first-page').isVisible()) && (await kit.getByTestId('pdf-last-page').isVisible()))
    await page.mouse.move(10, 10)
  })

  await part('thumbnails tab stop', async () => {
    await kit.getByTestId('pdf-panel-pages').click()
    await kit.getByTestId('pdf-thumb-1').waitFor({ timeout: 10_000 })
    const stops = await hand.frame().evaluate(() => document.querySelectorAll('.pdf-thumb[tabindex="0"]').length)
    await step('the thumbnail list is one Tab stop', stops === 1, `${stops} thumbnails take Tab`)
    await kit.getByTestId('pdf-thumb-1').click()
    if ((await focused()).startsWith('pdf-thumb-')) {
      await page.keyboard.press('Tab')
      await settle(150)
      await step('Tab from a thumbnail leaves the list', !(await focused()).startsWith('pdf-thumb-'), await focused())
    }
  })

  await part('fill step name', async () => {
    const zh = await page.context().newPage()
    await zh.goto(page.url().replace(/\?.*$/, '?locale=zh-CN'))
    await zh.waitForFunction(() => document.getElementById('status')?.textContent?.includes(' open in '), null, { timeout: 90_000 })
    await zh.setInputFiles('#file', { name: FILE, mimeType: 'application/pdf', buffer: handPdf() })
    await zh.waitForFunction((name) => document.getElementById('status')?.textContent?.includes(`${name} open in`), FILE, { timeout: 90_000 })
    const kitZh = zh.frameLocator('#kit')
    await kitZh.getByTestId('pdf-status').waitFor({ timeout: 30_000 })
    await kitZh.getByTestId('pdf-panel-fields').click()
    const city = kitZh.getByTestId('pdf-field-city')
    await city.waitFor({ timeout: 10_000 })
    await city.click()
    await zh.keyboard.type('Oslo')
    await zh.keyboard.press('Enter')
    const undo = kitZh.getByTestId('pdf-undo')
    await until(async () => ((await undo.getAttribute('aria-label')) ?? '').includes('填写'), 60)
    const label = (await undo.getAttribute('aria-label')) ?? ''
    await step('the Undo of a fill names the field in Chinese', label.includes('填写“City”') && !label.includes('Fill in'), label)
    await zh.close()
  })
} catch (error) {
  await step('ran to the end', false, error instanceof Error ? error.message.split('\n').slice(0, 6).join(' / ') : String(error))
}
await finish()
