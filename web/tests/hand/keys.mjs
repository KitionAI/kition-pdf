// The keyboard always works:
// node tests/hand/keys.mjs [chromium|webkit]
// Real keys and pointer only, and no focus() before a key: right after a file opens PageDown and
// Cmd+F work; after a parameters dialog ran, after Enter in the form fields panel and after
// Enter in the page field, Cmd+Z and PageDown work; a key that finds the body holding
// the keyboard still works; the arrows, Space, PageDown, Home, End, Cmd+arrows scroll as a
// reader's do; a page field that names no page shows the current one again;
// Cmd+A selects every page's text and Cmd+C copies it with the pages or a ribbon button holding the
// keyboard; with the find bar open an edit leaves the count and the view alone, Cmd+G steps,
// Escape closes it wherever the keyboard is, and Cmd+F takes the selected text.
// Prints PASS or FAIL per step.
import { AURORA_PAGES, AURORA_PER_PAGE, PAGES } from './fixture.mjs'
import { openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-keys', which)
const { page, kit, frame, step, until, part, finish, mod, status, openFixture, ask, pages, view, focused, settle, press } = hand

const near = (a, b, within = 1) => Math.abs(a - b) <= within
/** The pages' scroll bounds (every page, 24 pt round them), as the editor stops scrolling. */
const bounds = async () => {
  const list = (await pages()).map((item) => item.area)
  return { y0: Math.min(...list.map((a) => a.y)) - 24, y1: Math.max(...list.map((a) => a.y + a.height)) + 24 }
}
const comments = async () => (await ask('comment.list')).threads?.length ?? 0
/** The screen pixels the view moved down by since `before`. */
const moved = (before, after) => (after.y - before.y) * after.zoom

try {
  await openFixture()

  await part('first key', async () => {
    await step('the pages have the keyboard as soon as the file opens', (await focused()) === 'pages', await focused())
    const before = await view()
    await press('PageDown')
    const after = await view()
    await step('PageDown works before anything is clicked', moved(before, after) > 100, `${before.y.toFixed(1)} -> ${after.y.toFixed(1)}`)
    await page.keyboard.press(`${mod}+f`)
    const opened = await until(async () => (await kit.getByTestId('pdf-find-bar').count()) === 1, 40)
    await step('Cmd+F opens the find bar before anything is clicked', opened && (await focused()) === 'pdf-find-bar-input', await focused())
    await press('Escape')
    await step('Escape in the find field closes it and the pages have the keyboard', (await kit.getByTestId('pdf-find-bar').count()) === 0 && (await focused()) === 'pages', await focused())
  })

  await part('scroll keys', async () => {
    // (setup) The places below were measured at Fit Width, the view the editor opened at
    // before (it opens at Fit Page now): that view first. At
    // the smaller Fit Page zoom the view's top lands on a whole device pixel more than half a
    // point away from the pages' top.
    await press(`${mod}+2`)
    const { y0, y1 } = await bounds()
    await press('Home')
    let v = await view()
    await step('Home goes to the top of the first page', near(v.y, y0, 0.5) && /^Page 1 of/.test(await status()), `${v.y.toFixed(1)} vs ${y0}`)
    let before = v
    await press('ArrowDown')
    v = await view()
    await step('Down scrolls 20 px', near(moved(before, v), 20), moved(before, v).toFixed(1))
    before = v
    await press('ArrowUp')
    v = await view()
    await step('Up scrolls 20 px back', near(moved(before, v), -20), moved(before, v).toFixed(1))
    before = v
    await press(' ')
    v = await view()
    await step('Space scrolls a screen less a line', near(moved(before, v), v.height - 40), `${moved(before, v).toFixed(1)} of a ${v.height} px view`)
    before = v
    await press('Shift+ ')
    v = await view()
    await step('Shift+Space scrolls a screen back', near(moved(before, v), -(v.height - 40)), moved(before, v).toFixed(1))
    await press('End')
    v = await view()
    await step('End goes to the bottom of the last page', near(v.y + v.height / v.zoom, y1, 0.5) && (await status()) === `Page ${PAGES} of ${PAGES}`, `${(v.y + v.height / v.zoom).toFixed(1)} vs ${y1}, ${await status()}`)
    await press(`${mod}+ArrowUp`)
    v = await view()
    await step('Cmd+Up goes to the top', near(v.y, y0, 0.5), v.y.toFixed(1))
    await press(`${mod}+ArrowDown`)
    v = await view()
    await step('Cmd+Down goes to the bottom', near(v.y + v.height / v.zoom, y1, 0.5), v.y.toFixed(1))
    await press('Home')
    // The pages fit the view's width: Right and Left turn the page.
    await press('ArrowRight')
    await step('Right turns to the next page when the page fits the width', (await status()) === `Page 2 of ${PAGES}`, await status())
    await press('ArrowLeft')
    await step('Left turns back', (await status()) === `Page 1 of ${PAGES}`, await status())
  })

  await part('page keys', async () => {
    await press('Home')
    const before = await view()
    await press('PageDown')
    const after = await view()
    await step('PageDown scrolls a whole screen, not to the next page\'s top', near(moved(before, after), after.height), `${moved(before, after).toFixed(1)} of ${after.height}`)
    await press('PageUp')
    await step('PageUp scrolls it back', near((await view()).y, before.y, 0.5))
  })

  await part('focus after dialog', async () => {
    // The parameters dialog of a sticky note is under the Comment group's More (Sticky Note is the note tool).
    await kit.getByTestId('pdf-comment-more').click()
    await kit.getByTestId('pdf-note-dialog').click()
    await kit.locator('#param-body').waitFor({ timeout: 10_000 })
    await kit.locator('#param-body').click()
    await page.keyboard.type('Hand note')
    const count = await comments()
    await kit.getByTestId('command-dialog-run').click()
    await until(async () => (await comments()) === count + 1, 60)
    await until(async () => (await focused()) === 'pages', 20)
    await step('after a parameters dialog ran, the pages have the keyboard', (await focused()) === 'pages', await focused())
    // The editor offers Undo once the step is in its history (the Undo button is enabled then).
    await until(async () => kit.getByTestId('pdf-undo').isEnabled(), 40)
    await page.keyboard.press(`${mod}+z`)
    const undone = await until(async () => (await comments()) === count, 60)
    await step('Cmd+Z after the dialog takes the note back', undone, `${await comments()} comments`)
    const before = await view()
    await press('PageDown')
    await step('PageDown after the dialog scrolls', moved(before, await view()) > 100)
    // Escape closes a dialog; the keyboard is the editor's after it.
    // The parameters dialog of a sticky note is under the Comment group's More (Sticky Note is the note tool).
    await kit.getByTestId('pdf-comment-more').click()
    await kit.getByTestId('pdf-note-dialog').click()
    await kit.locator('#param-body').waitFor({ timeout: 10_000 })
    await page.keyboard.press('Escape')
    await until(async () => (await kit.locator('#param-body').count()) === 0, 30)
    await page.waitForTimeout(200)
    const where = await focused()
    await step('after Escape closed a dialog, the editor has the keyboard', where !== 'body', where)
  })

  await part('focus after field', async () => {
    await kit.getByTestId('pdf-panel-fields').click()
    const field = kit.getByTestId('pdf-field-observer')
    await field.waitFor({ timeout: 10_000 })
    await field.click()
    await page.keyboard.type('Ada')
    await page.keyboard.press('Enter')
    const value = async () => (await ask('form.listFields')).fields?.find((item) => item.name === 'observer')?.value ?? null
    const filled = await until(async () => (await value()) === 'Ada', 60)
    await step('Enter in the fields panel fills the field', filled, String(await value()))
    await until(async () => (await focused()) === 'pages', 20)
    await step('after Enter in the fields panel, the pages have the keyboard', (await focused()) === 'pages', await focused())
    // The editor offers Undo once the step is in its history (the Undo button is enabled then).
    await until(async () => kit.getByTestId('pdf-undo').isEnabled(), 40)
    await page.keyboard.press(`${mod}+z`)
    const undone = await until(async () => (await value()) !== 'Ada', 60)
    await step('Cmd+Z after the fields panel takes the value back', undone, String(await value()))
    await kit.getByTestId('pdf-panel-pages').click()
  })

  await part('focus after page field', async () => {
    await press('Home')
    const field = kit.getByTestId('pdf-page-field')
    await field.click()
    await page.keyboard.type('5')
    await press('Enter')
    await step('the page field goes to page 5', (await status()) === `Page 5 of ${PAGES}`, await status())
    await step('after Enter in the page field, the pages have the keyboard', (await focused()) === 'pages', await focused())
    const before = await view()
    await press('PageDown')
    await step('PageDown after the page field scrolls', moved(before, await view()) > 100)
    await press('PageUp')
    // Text that names no page.
    await field.click()
    await page.keyboard.type('abc')
    await press('Enter')
    await step('Enter on text that names no page shows the current page again', (await field.inputValue()) === '5' && (await status()) === `Page 5 of ${PAGES}`, `${await field.inputValue()}, ${await status()}`)
    await page.keyboard.type('xyz')
    await press('Escape')
    await step('Escape in the page field shows the current page and gives the pages the keyboard', (await field.inputValue()) === '5' && (await focused()) === 'pages', `${await field.inputValue()}, ${await focused()}`)
  })

  await part('focus on the body', async () => {
    // Setup: the keyboard lost to the body in a way nobody thought of.
    await frame().evaluate(() => { if (document.activeElement instanceof HTMLElement) document.activeElement.blur() })
    await step('(setup) the body has the keyboard', (await focused()) === 'body')
    const before = await view()
    await press('PageDown')
    await step('a key that finds the body still scrolls the pages', moved(before, await view()) > 100 && (await focused()) === 'pages', await focused())
  })

  await part('select all and copy', async () => {
    await press('Home')
    await page.keyboard.press(`${mod}+a`)
    const shown = await until(async () => (await kit.getByTestId('pdf-selection-highlight').count()) > 0, 80)
    const onPages = await frame().evaluate(() => new Set([...document.querySelectorAll('[data-testid="pdf-selection-highlight"]')].map((item) => item.getAttribute('data-page'))).size)
    await step('Cmd+A selects text', shown, `${onPages} pages highlighted in view`)
    await frame().evaluate(() => {
      window.__handCopied = null
      window.addEventListener('copy', (event) => { window.__handCopied = { text: event.clipboardData?.getData('text/plain') ?? '', prevented: event.defaultPrevented } })
    })
    const onto = await focused()
    await page.keyboard.press(`${mod}+c`)
    await until(async () => (await frame().evaluate(() => window.__handCopied)) != null, 30)
    const taken = await frame().evaluate(() => window.__handCopied)
    await step('Cmd+C with the pages holding the keyboard copies the selection', onto === 'pages' && taken?.prevented === true && taken.text.includes('1.1 A quiet display'), `${onto}, ${JSON.stringify(taken?.text.slice(0, 60) ?? null)}`)
    // The keyboard on a ribbon button, then Cmd+C: the selection is what is copied.
    await frame().evaluate(() => { window.__handCopied = null })
    // A click on a side panel button takes the keyboard off the pages (to the button; in WebKit,
    // where a click focuses no button, to the editor's frame).
    await kit.getByTestId('pdf-panel-pages').click()
    const where = await focused()
    await step('(setup) the keyboard is off the pages', where !== 'pages' && where !== 'body', where)
    await page.keyboard.press(`${mod}+c`)
    await until(async () => (await frame().evaluate(() => window.__handCopied)) != null, 30)
    const copied = await frame().evaluate(() => window.__handCopied)
    const text = copied?.text ?? ''
    await step('Cmd+C with a button holding the keyboard copies the selection', copied?.prevented === true && text.includes('1.1 A quiet display'), JSON.stringify(text.slice(0, 60)))
    await step('Select All took every page', text.includes(`${PAGES}.40 A quiet`) && text.includes('Page 1 heading'), `${text.length} characters`)
    /** Whether Cmd+C was left to what has the keyboard: the pages gave nothing to the clipboard. */
    const leftAlone = async () => {
      await frame().evaluate(() => { window.__handCopied = null })
      await page.keyboard.press(`${mod}+c`)
      await page.waitForTimeout(300)
      return (await frame().evaluate(() => window.__handCopied))?.prevented !== true
    }
    await kit.getByTestId('pdf-page-field').click()
    const kept = (await kit.getByTestId('pdf-selection-highlight').count()) > 0
    await step('Cmd+C in a field is the field\'s, also while text of the pages is selected', kept && (await leftAlone()), kept ? '' : 'the selection was gone')
    await press('Escape')
    await press('Escape')
    await step('Escape clears the selection', (await kit.getByTestId('pdf-selection-highlight').count()) === 0)
    await step('Cmd+C with nothing selected copies nothing', await leftAlone())
  })

  await part('edit while finding', async () => {
    await press('Home')
    await page.keyboard.press(`${mod}+f`)
    await kit.getByTestId('pdf-find-bar-input').waitFor({ timeout: 5000 })
    await page.keyboard.type('aurora')
    const total = AURORA_PAGES.length * AURORA_PER_PAGE
    const count = () => kit.getByTestId('pdf-find-bar-count').textContent()
    await until(async () => (await count()) === `1 of ${total}`, 80)
    for (let i = 0; i < 4; i += 1) await press('Enter')
    await until(async () => (await count()) === `5 of ${total}`, 40)
    await step('(setup) the fifth match is current', (await count()) === `5 of ${total}`, await count())
    const before = await view()
    const at = await status()
    const notes = await comments()
    // The parameters dialog of a sticky note is under the Comment group's More (Sticky Note is the note tool).
    await kit.getByTestId('pdf-comment-more').click()
    await kit.getByTestId('pdf-note-dialog').click()
    await kit.locator('#param-body').waitFor({ timeout: 10_000 })
    await kit.locator('#param-body').click()
    await page.keyboard.type('While finding')
    await kit.getByTestId('command-dialog-run').click()
    await until(async () => (await comments()) === notes + 1, 60)
    await page.waitForTimeout(1200)
    await settle()
    const after = await view()
    await step('an edit while finding keeps the current match', (await count()) === `5 of ${total}`, await count())
    await step('an edit while finding leaves the view where it was', near(after.y, before.y, 0.5) && (await status()) === at, `${before.y.toFixed(1)} -> ${after.y.toFixed(1)}, ${at} -> ${await status()}`)
    // Cmd+G and Shift+Cmd+G with the pages holding the keyboard.
    await step('(setup) the pages have the keyboard after the dialog', (await focused()) === 'pages', await focused())
    await press(`${mod}+g`)
    await step('Cmd+G goes to the next match', (await count()) === `6 of ${total}`, await count())
    await press(`${mod}+Shift+g`)
    await step('Shift+Cmd+G goes back', (await count()) === `5 of ${total}`, await count())
    await press('Escape')
    await step('Escape with the pages holding the keyboard closes the find bar', (await kit.getByTestId('pdf-find-bar').count()) === 0)
  })

  await part('find selected text', async () => {
    await press('Home')
    // Drag over the fifth line of page 1 (it says "aurora").
    const top = 792 - (690 - 15 * 4) - 4
    const from = await hand.toScreen(0, 70, top)
    const to = await hand.toScreen(0, 420, top)
    await page.mouse.move(from.x, from.y)
    await page.mouse.down()
    await page.mouse.move(to.x, to.y, { steps: 8 })
    await page.mouse.up()
    await until(async () => (await kit.getByTestId('pdf-selection-highlight').count()) > 0, 60)
    await page.keyboard.press(`${mod}+f`)
    await kit.getByTestId('pdf-find-bar-input').waitFor({ timeout: 5000 })
    const seeded = await kit.getByTestId('pdf-find-bar-input').inputValue()
    await step('Cmd+F with text selected looks for that text', seeded.includes('1.5 A quiet aurora'), JSON.stringify(seeded))
    await until(async () => (await kit.getByTestId('pdf-find-bar-count').textContent()) === '1 of 1', 60)
    await step('the selected text is found', (await kit.getByTestId('pdf-find-bar-count').textContent()) === '1 of 1', await kit.getByTestId('pdf-find-bar-count').textContent())
    await press('Escape')
  })
} catch (error) {
  await step('ran to the end', false, error instanceof Error ? error.message.split('\n').slice(0, 6).join(' / ') : String(error))
}
await finish()
