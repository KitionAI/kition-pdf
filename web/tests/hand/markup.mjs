// Marking text and working with comments by hand:
// node tests/hand/markup.mjs [chromium|webkit]
// Real pointer and keys only. A line dragged over and the Home tab's Highlight makes a highlight on
// that line at once, no dialog; the bar beside a selection shows once the drag is let go and
// underlines, strikes out, adds a highlight with a note, and copies; a selection across
// two pages marks each; with the find bar open Highlight marks the current match; the Comments
// panel chooses a comment (the view goes to it, it is framed), edits its text, replies, sets its
// status, and the Comments tab's Delete acts on it (disabled with none chosen), as Delete does.
// Results are read back with comment.list. Prints PASS or FAIL per step.
import { AURORA_PAGES, AURORA_PER_PAGE, NOTE } from './fixture.mjs'
import { openHand, withCorners } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-markup', which)
const { page, kit, step, until, part, finish, mod, status, openFixture, ask, toScreen, settle, press } = hand

/** The middle of line `i` (1-based) of a fixture page, page-local points from the top-left. */
const lineMiddle = (i) => 792 - (690 - 15 * (i - 1)) - 4
// A read through the host's agent connection refreshes the editor (its selection and the find
// bar's match start again), so the steps read before they select, never between.
const comments = async () => ((await ask('comment.list')).threads ?? []).map(withCorners)
const added = async (before) => (await comments()).filter((item) => !before.some((old) => old.id === item.id))
/** Whether a comment's rectangle lies on line `i` (within its height) from about x = 72. */
const onLine = (rect, i) => rect && rect[1] >= lineMiddle(i) - 10 && rect[3] <= lineMiddle(i) + 8 && rect[0] >= 68 && rect[0] <= 80
const bar = () => kit.getByTestId('pdf-selection-bar')
const dialogs = () => kit.getByTestId('pdf-params-dialog').count()

/** Drags over line `i` of page `index` (0-based) from x = 70 to x = 400 and waits for the selection. */
async function selectLine(index, i, { release = true } = {}) {
  const from = await toScreen(index, 70, lineMiddle(i))
  const to = await toScreen(index, 400, lineMiddle(i))
  await page.mouse.move(from.x, from.y)
  await page.mouse.down()
  await page.mouse.move(to.x, to.y, { steps: 8 })
  await until(async () => (await kit.getByTestId('pdf-selection-highlight').count()) > 0, 60)
  if (release) {
    await page.mouse.up()
    await until(async () => (await bar().count()) === 1, 40)
  }
}

try {
  await openFixture()
  // The whole of page 1 in view.
  await press(`${mod}+0`)

  await part('highlight from the ribbon', async () => {
    const before = await comments()
    await selectLine(0, 5)
    await kit.getByTestId('pdf-highlight').click()
    await until(async () => (await added(before)).length === 1, 60)
    const made = await added(before)
    await step('Highlight with a line selected opens no dialog', (await dialogs()) === 0)
    await step('Highlight with a line selected highlights it', made.length === 1 && made[0].kind === 'highlight' && made[0].page === 1 && onLine(made[0].rect, 5), JSON.stringify(made.map((item) => [item.kind, item.page, item.rect])))
    await step('the selection is cleared after marking', (await kit.getByTestId('pdf-selection-highlight').count()) === 0)
  })

  await part('markup bar', async () => {
    let before = await comments()
    await selectLine(0, 9, { release: false })
    await step('the selection bar waits while the mouse is held', (await bar().count()) === 0)
    await page.mouse.up()
    await until(async () => (await bar().count()) === 1, 40)
    await step('the selection bar shows once the drag is let go', (await bar().count()) === 1)
    for (const [name, kind, line] of [['underline', 'underline', 9], ['strikeout', 'strikeout', 11]]) {
      if (line !== 9) {
        before = await comments()
        await selectLine(0, line)
      }
      await kit.getByTestId(`pdf-bar-${name}`).click()
      await until(async () => (await added(before)).length === 1, 60)
      const made = await added(before)
      await step(`the bar's ${name} marks the selected line`, made.length === 1 && made[0].kind === kind && onLine(made[0].rect, line), JSON.stringify(made.map((item) => [item.kind, item.rect])))
    }
    // Add comment: a highlight with a note.
    before = await comments()
    await selectLine(0, 13)
    await kit.getByTestId('pdf-bar-comment').click()
    await kit.getByTestId('pdf-selection-note').waitFor({ timeout: 5000 })
    await page.keyboard.type('Bar note')
    await kit.getByTestId('pdf-selection-post').click()
    await until(async () => (await added(before)).length === 1, 60)
    const made = await added(before)
    await step('the bar\'s Add comment makes a highlight with the note', made.length === 1 && made[0].kind === 'highlight' && made[0].comments[0].body === 'Bar note' && onLine(made[0].rect, 13), JSON.stringify(made.map((item) => [item.kind, item.comments[0].body])))
    // Copy puts the bar away and keeps the selection.
    await selectLine(0, 15)
    await kit.getByTestId('pdf-bar-copy').click()
    await until(async () => (await bar().count()) === 0, 30)
    await step('the bar\'s Copy puts it away and keeps the selection', (await bar().count()) === 0 && (await kit.getByTestId('pdf-selection-highlight').count()) > 0)
    await press('Escape')
  })

  await part('highlight across pages', async () => {
    // Small enough for the end of page 1 and the top of page 2 to be in view together.
    await kit.getByTestId('kit-zoom').click()
    await page.keyboard.type('40')
    await press('Enter')
    await press('Home')
    const from = await toScreen(0, 70, lineMiddle(39))
    const to = await toScreen(1, 300, lineMiddle(2))
    const before = await comments()
    await page.mouse.move(from.x, from.y)
    await page.mouse.down()
    await page.mouse.move(to.x, to.y, { steps: 12 })
    await page.mouse.up()
    await until(async () => (await kit.getByTestId('pdf-selection-highlight').count()) > 0, 60)
    await until(async () => (await bar().count()) === 1, 40)
    await step('(setup) the selection spans two pages', await hand.frame().evaluate(() => new Set([...document.querySelectorAll('[data-testid="pdf-selection-highlight"]')].map((item) => item.getAttribute('data-page'))).size === 2))
    await step('Add comment is off for a selection across pages', await kit.getByTestId('pdf-bar-comment').isDisabled())
    await kit.getByTestId('pdf-highlight').click()
    await until(async () => (await added(before)).length === 2, 60)
    const made = await added(before)
    await step('a selection across two pages highlights each page', made.length === 2 && made.some((item) => item.page === 1) && made.some((item) => item.page === 2) && made.every((item) => item.kind === 'highlight'), JSON.stringify(made.map((item) => [item.page, item.rect])))
    await press(`${mod}+0`)
  })

  await part('highlight a match', async () => {
    await press('Home')
    const before = await comments()
    await page.keyboard.press(`${mod}+f`)
    await kit.getByTestId('pdf-find-bar-input').waitFor({ timeout: 5000 })
    await page.keyboard.type('aurora')
    const total = AURORA_PAGES.length * AURORA_PER_PAGE
    const count = () => kit.getByTestId('pdf-find-bar-count').textContent()
    await until(async () => (await count()) === `1 of ${total}`, 80)
    await settle(600)
    // Highlight, Cmd+G, Highlight: no reads in between (each would start the find bar's match again).
    for (const index of [1, 2]) {
      await kit.getByTestId('pdf-highlight').click()
      await settle(1200)
      await step(`Highlight with the find bar open opens no dialog (${index})`, (await dialogs()) === 0)
      await step(`marking a match keeps it current (${index})`, (await count()) === `${index} of ${total}`, await count())
      await page.keyboard.press(`${mod}+g`)
      await until(async () => (await count()) === `${index + 1} of ${total}`, 40)
    }
    await until(async () => (await added(before)).length === 2, 60)
    const made = await added(before)
    // The fifth and the seventeenth lines of page 1 say "aurora", after "1.5 A quiet " (x about 128).
    const onWord = (item, line) => item.page === 1 && item.kind === 'highlight' && item.rect[1] >= lineMiddle(line) - 10 && item.rect[3] <= lineMiddle(line) + 8 && item.rect[0] > 120 && item.rect[2] - item.rect[0] < 45
    await step('Highlight with the find bar open marks the current match, each time', made.length === 2 && onWord(made[0], 5) && onWord(made[1], 17), JSON.stringify(made.map((item) => [item.page, item.rect])))
    await press('Escape')
  })

  await part('comments panel', async () => {
    await kit.getByTestId('ribbon-tab-comment').click()
    const remove = kit.getByTestId('pdf-cmd-comment.delete')
    await step('the Comments tab\'s Delete is off with no comment chosen', await remove.isDisabled())
    // The frame's Comments panel (the top bar's comments button): a thread a row.
    if ((await kit.getByTestId('pdf-comments').getAttribute('aria-pressed')) !== 'true') await kit.getByTestId('pdf-comments').click()
    const row = kit.getByTestId('pdf-comments-panel-thread').filter({ hasText: NOTE.contents })
    await row.waitFor({ timeout: 10_000 })
    await step('the panel shows the author', (await row.textContent()).includes(NOTE.author), await row.textContent())
    await row.click()
    await until(async () => (await status()) === 'Page 6 of 8', 40)
    await settle()
    await step('choosing a comment goes to its page', (await status()) === 'Page 6 of 8', await status())
    // The frame goes with the painted page, which comes after the view it was asked for.
    const framed = async () => {
      const outline = await kit.getByTestId('pdf-comment-outline').boundingBox()
      const at = await toScreen(NOTE.page - 1, 510, 82)
      return { outline, at, holds: !!outline && at.x > outline.x && at.x < outline.x + outline.width && at.y > outline.y && at.y < outline.y + outline.height }
    }
    await until(async () => (await framed()).holds, 40)
    const { outline, at, holds } = await framed()
    await step('the chosen comment is framed where it is on the page', holds, JSON.stringify([outline, at]))
    await step('the Comments tab\'s Delete is on with a comment chosen', await remove.isEnabled())
    const note = async () => (await comments()).find((item) => item.id === 'thread:fixture-note' || item.comments[0].body?.startsWith('Fixture'))
    // The fixture's note is another person's (its author is "Fixture author"): only its author
    // changes its text (KitCommon CM-C12), so the panel offers no Edit on it.
    await step('the panel offers no Edit on another person\'s comment', (await row.getByTestId('pdf-comments-panel-thread-edit').count()) === 0)
    // Reply.
    await kit.getByTestId('pdf-comments-panel-thread-reply-input').click()
    await page.keyboard.type('A reply')
    await page.keyboard.press(`${mod}+Enter`)
    await until(async () => ((await note())?.comments.slice(1) ?? []).some((item) => item.body === 'A reply'), 60)
    await step('the panel replies to the comment', ((await note())?.comments.slice(1) ?? []).some((item) => item.body === 'A reply'))
    // The chosen thread shows every comment, the replies after the first.
    await until(async () => (await kit.getByTestId('pdf-comments-panel-thread-comment').count()) > 1, 30)
    await step('the reply shows under it', (await kit.getByTestId('pdf-comments-panel-thread-comment').filter({ hasText: 'A reply' }).count()) === 1)
    // Edit in place: the reply is the person's own, the one comment of the thread with an Edit.
    await row.getByTestId('pdf-comments-panel-thread-edit').first().click()
    const text = kit.getByTestId('pdf-comments-panel-thread-editor-input')
    await text.waitFor({ timeout: 5000 })
    await page.keyboard.press(`${mod}+a`)
    await page.keyboard.type('Edited reply')
    await kit.getByTestId('pdf-comments-panel-thread-editor-send').click()
    const edited = async () => ((await note())?.comments.slice(1) ?? []).some((item) => item.body === 'Edited reply')
    await until(edited, 60)
    await step('the panel edits the comment\'s text', await edited(), JSON.stringify(await note()))
    // Status (a list a person picks from).
    await kit.getByTestId('pdf-comment-set-status').selectOption('accepted')
    await until(async () => (await note())?.reviewState === 'accepted', 60)
    await step('the panel sets the comment\'s status', (await note())?.reviewState === 'accepted', String((await note())?.reviewState))
    // The ribbon's Delete acts on the chosen comment.
    const count = (await comments()).length
    await until(() => remove.isEnabled(), 30)
    await remove.click()
    await until(async () => (await comments()).length === count - 1, 60)
    await step('the Comments tab\'s Delete deletes the chosen comment, no dialog', (await comments()).length === count - 1 && !(await note()) && (await dialogs()) === 0, `${count} -> ${(await comments()).length}`)
    await step('nothing is chosen after the delete', (await kit.getByTestId('pdf-comment-outline').count()) === 0 && (await remove.isDisabled()))
    // Delete with a row holding the keyboard.
    const first = kit.getByTestId('pdf-comments-panel-thread').first()
    await first.click()
    const left = (await comments()).length
    await page.keyboard.press('Delete')
    await until(async () => (await comments()).length === left - 1, 60)
    await step('Delete deletes the chosen comment', (await comments()).length === left - 1, `${left} -> ${(await comments()).length}`)
    await kit.getByTestId('ribbon-tab-home').click()
  })

  await part('a discussion spanning two lines', async () => {
    if ((await kit.getByTestId('pdf-comments').getAttribute('aria-pressed')) === 'true') await kit.getByTestId('pdf-comments').click()
    await press(`${mod}+0`)
    await press('Home')
    const from = await toScreen(0, 110, lineMiddle(21))
    const to = await toScreen(0, 200, lineMiddle(22))
    await page.mouse.move(from.x, from.y)
    await page.mouse.down()
    await page.mouse.move(to.x, to.y, { steps: 8 })
    await page.mouse.up()
    await kit.getByTestId('pdf-bar-comment').click()
    await kit.getByTestId('pdf-selection-note').fill('Across both lines')
    await kit.getByTestId('pdf-selection-post').click()
    let thread
    await until(async () => {
      thread = (await comments()).find((item) => item.comments[0].body === 'Across both lines')
      return thread != null
    })
    const marker = kit.locator('.kui-comment-marker[data-rects="true"]').and(kit.getByTestId(`pdf-comment-marker-${thread.id}`))
    await marker.waitFor()
    const rects = marker.locator('.kui-comment-rect')
    await step('the range marks each line separately', (await rects.count()) === 2)
    await rects.last().click()
    const popover = kit.locator('.kui-comment-popover')
    await popover.waitFor()
    await step('pressing the second line opens its thread and leaves the panel closed',
      (await popover.textContent()).includes('Across both lines') && (await kit.getByTestId('pdf-comments').getAttribute('aria-pressed')) === 'false')
  })
} catch (error) {
  await step('ran to the end', false, error instanceof Error ? error.message.split('\n').slice(0, 6).join(' / ') : String(error))
}
await finish()
