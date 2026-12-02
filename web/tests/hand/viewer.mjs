// A viewer's screen by hand: node tests/hand/viewer.mjs [chromium|webkit]
// The development host opens the hand fixture read-only (`role=viewer`: `document.readOnly`, Kit UI
// protocol rule UI-K7), as a customer's embedded viewer does. Nothing on screen invites editing: no
// tool options bar and no Page or Comment editing groups; the page's menus hold only what reads
// (the Select and Hand tools, Copy with a selection, Select All, the fit and view-turn rows, Find),
// with none of the rows that edit (regressions/issue-viewer-menus); a comment's menu has Copy text
// only, a chosen comment has no resize handles and a double-click opens no card to edit it; the
// thumbnails and the bookmarks have no editing menu and no New Bookmark button
// (regressions/issue-viewer-panels); the pages draw no focus ring when they have the keyboard
// (regressions/issue-viewer-focus-ring); and nothing is written. Real pointer and keys only; the
// helpers read the editor back. Prints PASS or FAIL per step.
import { MARKS, handPdf } from './fixture.mjs'
import { FILE, openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-viewer', which, { query: 'locale=en-US&role=viewer' })
const { page, kit, frame, step, until, part, finish, mod, openFixture, focused, toScreen, settle, press } = hand

/** The middle of line `i` (1-based) of a fixture page, page-local points from the top-left. */
const lineMiddle = (i) => 792 - (690 - 15 * (i - 1)) - 4
const count = (id) => kit.getByTestId(id).count()
/** Whether none of the test ids is on screen. */
const noneOf = async (ids) => {
  const shown = []
  for (const id of ids) if ((await count(id)) > 0) shown.push(id)
  return shown
}
const version = () => page.evaluate((name) => window.devHost.files.get(name)?.version ?? null, FILE)

async function rightClick(index, x, y, menu) {
  const at = await toScreen(index, x, y)
  await page.mouse.click(at.x, at.y, { button: 'right' })
  await until(async () => (await count(menu)) === 1, 30)
  await settle(150)
}

async function closeMenu(menu) {
  await page.keyboard.press('Escape')
  await until(async () => (await count(menu)) === 0, 30)
}

try {
  await openFixture(handPdf({ marks: true, outline: true }))
  const before = await version()
  // The whole of page 1 in view.
  await press(`${mod}+0`)

  await part('no editing chrome', async () => {
    await step('no tool options bar (colours, opacity, line width)', (await count('pdf-options')) === 0)
    const shown = await noneOf(['pdf-sticky-note', 'pdf-highlight', 'pdf-add-text', 'pdf-rotate-left', 'pdf-insert-page', 'pdf-delete-page', 'pdf-comment-more'])
    await step('no editing buttons in the Home tab', shown.length === 0, shown.join(', '))
  })

  await part('page menu', async () => {
    // A right-click on the blank margin of page 1.
    await rightClick(0, 30, 30, 'pdf-menu-page')
    await step('a right-click on the page opens the page menu', (await count('pdf-menu-page')) === 1)
    const editing = await noneOf([
      'pdf-menu-rotate-page', 'pdf-menu-rotate-page-left', 'pdf-menu-new-comment', 'pdf-menu-add-note', 'pdf-menu-flatten-comments',
      'pdf-menu-add-bookmark', 'pdf-menu-add-text', 'pdf-menu-delete-page', 'pdf-menu-copy',
    ])
    await step('the page menu has no row that edits (and no Copy without a selection)', editing.length === 0, editing.join(', '))
    const reading = ['pdf-menu-tool-select', 'pdf-menu-tool-hand', 'pdf-menu-select-all', 'pdf-menu-fit-page', 'pdf-menu-fit-width', 'pdf-menu-rotate-view-left', 'pdf-menu-rotate-view-right', 'pdf-menu-find']
    const missing = []
    for (const id of reading) if ((await count(id)) !== 1) missing.push(id)
    await step('the page menu keeps the tools, Select All, the fits, the view turns and Find', missing.length === 0, missing.join(', '))
    await kit.getByTestId('pdf-menu-select-all').click()
    await until(async () => (await count('pdf-selection-highlight')) > 0, 60)
    await settle()
    await step('Select All selects the text', (await count('pdf-selection-highlight')) > 0)
    await step('no floating bar over the selection', (await count('pdf-selection-bar')) === 0)

    // A right-click on the selected text: Copy, Select All and Find, nothing that marks it.
    await rightClick(0, 100, lineMiddle(5), 'pdf-menu-selection')
    await step('a right-click on the selection opens its menu', (await count('pdf-menu-selection')) === 1)
    const marks = await noneOf(['pdf-menu-highlight', 'pdf-menu-underline', 'pdf-menu-strikeout', 'pdf-menu-redact', 'pdf-menu-new-comment'])
    await step('the selection menu has no row that marks the text', marks.length === 0, marks.join(', '))
    await step('the selection menu has Copy and Find', (await count('pdf-menu-copy')) === 1 && (await count('pdf-menu-find-selection')) === 1)
    await closeMenu('pdf-menu-selection')
    await press('Escape')

    // With a selection the page menu offers Copy too.
    await press(`${mod}+a`)
    await until(async () => (await count('pdf-selection-highlight')) > 0, 60)
    await rightClick(0, 30, 30, 'pdf-menu-page')
    await step('with a selection the page menu has Copy', (await count('pdf-menu-copy')) === 1)
    await closeMenu('pdf-menu-page')
    await press('Escape')
  })

  await part('focus ring', async () => {
    const at = await toScreen(0, 30, 30)
    await page.mouse.click(at.x, at.y)
    await page.keyboard.press('ArrowDown')
    await settle()
    await step('(setup) the pages have the keyboard', (await focused()) === 'pages', await focused())
    // Whether the browser counts the focus as visible depends on its heuristics, so the rule that
    // would draw the ring is checked too: on the read-only pages, focus-visible draws no outline.
    const ring = await frame().evaluate(() => {
      const pages = document.querySelector('.pdf-pages')
      if (!pages) return { error: 'no pages' }
      const style = getComputedStyle(pages)
      // The pages' own focus-visible rules (the global ring is `:focus-visible` alone, less specific).
      const own = []
      for (const sheet of Array.from(document.styleSheets)) {
        let list = []
        try { list = Array.from(sheet.cssRules) } catch { continue }
        for (const rule of list) {
          if (!(rule instanceof CSSStyleRule) || !rule.selectorText.includes('.pdf-pages') || !rule.selectorText.includes(':focus-visible')) continue
          const base = rule.selectorText.replace(/:focus-visible/g, '').trim()
          if (base && pages.matches(base)) own.push({ selector: rule.selectorText, outline: rule.style.outlineStyle || rule.style.outline })
        }
      }
      return { readOnly: pages.hasAttribute('data-read-only'), visible: pages.matches(':focus-visible'), outline: `${style.outlineStyle} ${style.outlineWidth}`, own }
    })
    const detail = JSON.stringify(ring)
    await step('the pages are marked read-only', ring.readOnly === true, detail)
    await step('a rule takes the focus ring off the read-only pages', ring.own?.some((rule) => rule.outline === 'none') === true, detail)
    await step('the pages draw no focus ring', !ring.visible || ring.outline.startsWith('none') || ring.outline.endsWith(' 0px'), detail)
  })

  await part('comment', async () => {
    await kit.getByTestId('pdf-panel-pages').click()
    await kit.getByTestId('pdf-thumb-1').click()
    await settle(600)
    const { rect } = MARKS.square
    const middle = [(rect[0] + rect[2]) / 2, 792 - (rect[1] + rect[3]) / 2]
    await rightClick(1, ...middle, 'pdf-menu-comment')
    await step('a right-click on a comment opens its menu', (await count('pdf-menu-comment')) === 1)
    const editing = await noneOf(['pdf-menu-edit-text', 'pdf-menu-reply', 'pdf-menu-status', 'pdf-menu-colors', 'pdf-menu-delete', 'pdf-menu-properties'])
    await step('the comment menu has no row that edits', editing.length === 0, editing.join(', '))
    await step('the comment menu has Copy text', (await count('pdf-menu-copy-text')) === 1)
    await closeMenu('pdf-menu-comment')
    await step('the chosen comment has no resize handles', (await count('pdf-comment-handle')) === 0)
    const at = await toScreen(1, ...middle)
    await page.mouse.dblclick(at.x, at.y)
    await settle()
    await step('a double-click opens no card to edit the comment', (await count('pdf-note-card')) === 0)
    await press('Escape')
  })

  await part('panels', async () => {
    await kit.getByTestId('pdf-panel-pages').click()
    const thumb = kit.getByTestId('pdf-thumb-0')
    await thumb.click({ button: 'right' })
    await settle()
    await step('a right-click on a thumbnail opens no page menu', (await count('pdf-thumb-menu')) === 0)
    await press('Escape')
    await kit.getByTestId('pdf-panel-bookmarks').click()
    await until(async () => (await count('pdf-bookmark')) > 0, 30)
    await step('no New Bookmark button', (await count('pdf-bookmark-new')) === 0)
    await kit.getByTestId('pdf-bookmark').first().click({ button: 'right' })
    await settle()
    await step('a right-click on a bookmark opens no editing menu', (await count('pdf-bookmark-menu')) === 0)
    await press('Escape')
  })

  await step('nothing was written', (await version()) === before, `${before} -> ${await version()}`)
} catch (error) {
  await step('ran to the end', false, error instanceof Error ? error.message.split('\n')[0] : String(error))
}
await finish()
