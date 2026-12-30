// The form fields bar, text boxes, Undo and the Comments panel by hand:
// node tests/hand/fields-bar-and-comment-rows.mjs [chromium|webkit]
// Real pointer and keys only, on the hand fixture. The bar a document with form fields opens with
// sits above the pages, not over them: it covers no part of the page view, a drag that starts on
// page 1's top line at 100 % right where the bar used to float selects that line, its close button
// still puts it away, and a fitted page stays fitted when the view grows
// (regressions/issue-hand-fields-bar). Chinese typed into a text box is drawn as itself, not as
// "???": its pixels are compared with a text box that holds "???" (regressions/issue-hand-freetext-cjk).
// The Undo and Redo buttons name their step, and an undo of a change on a page out of view brings
// that page into view (regressions/issue-hand-undo-step). In the Comments panel a row's
// right-click opens the comment's menu, a double-click edits it even when choosing it moved the
// rows, and Delete deletes it; the find bar closed with Escape from the pages remembers its word;
// 30 px of the zoom slider do not multiply the zoom by 3 or more
// (regressions/issue-hand-find-and-zoom). Prints PASS or FAIL per step.
import { dispatchCopy } from '../selection-probe.mjs'
import { openHand, withCorners } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-fields-bar-and-comment-rows', which)
const { page, kit, frame, step, until, part, finish, mod, openFixture, ask, pages, view, surface, toScreen, settle, press } = hand

const near = (a, b, tolerance = 1.5) => Math.abs(a - b) <= tolerance
const comments = async () => ((await ask('comment.list')).threads ?? []).map(withCorners)
const pressed = async (id) => (await kit.getByTestId(`pdf-tool-${id}`).getAttribute('aria-pressed')) === 'true'
const tool = async (id) => {
  await kit.getByTestId(`pdf-tool-${id}`).click()
  await until(() => pressed(id), 20)
}
const at = (point) => toScreen(0, point[0], point[1])
/** The text the editor would copy now (a copy event sent to the pages). */
const copied = async () => (await frame().evaluate(dispatchCopy)).text ?? ''

/** How many dark pixels the editor drew in a page-local rectangle of page 1. */
async function ink(rect) {
  const a = await at([rect[0], rect[1]])
  const b = await at([rect[2], rect[3]])
  const shot = await page.screenshot({ clip: { x: a.x, y: a.y, width: b.x - a.x, height: b.y - a.y } })
  return frame().evaluate(async (b64) => {
    const image = await createImageBitmap(await (await fetch(`data:image/png;base64,${b64}`)).blob())
    const canvas = new OffscreenCanvas(image.width, image.height)
    const context = canvas.getContext('2d')
    context.drawImage(image, 0, 0)
    const data = context.getImageData(0, 0, image.width, image.height).data
    let dark = 0
    for (let i = 0; i < data.length; i += 4) if (data[i] + data[i + 1] + data[i + 2] < 384) dark += 1
    return dark
  }, shot.toString('base64'))
}

try {
  await openFixture()

  await part('the form fields bar', async () => {
    const bar = kit.getByTestId('pdf-form-bar')
    await bar.waitFor({ timeout: 10_000 })
    const [barBox, canvasBox] = [await bar.boundingBox(), await surface()]
    await step('the bar sits above the page view, not over it', !!barBox && !!canvasBox && barBox.y + barBox.height <= canvasBox.y + 1, JSON.stringify([barBox, canvasBox]))
    await settle(600)
    // The bar's coming changes the view's height; the view stays put once it has (two reads apart).
    for (let i = 0, last = ''; i < 20; i += 1) {
      const now = JSON.stringify(await view())
      if (now === last) break
      last = now
      await page.waitForTimeout(250)
    }
    const opened = await view()
    const first = (await pages())[0].area
    // The document opens at Fit Page: the page box whole in
    // view, page 1's top near the view's top, not pushed down by the bar.
    await step('the bar coming leaves page 1\'s top at the view\'s top', opened.y <= first.y && first.y - opened.y <= 40, `${opened.y.toFixed(1)} vs ${first.y}`)

    // 100 %, page 1's heading (its top line) scrolled up to just under the view's top edge,
    // where the bar used to float.
    await press(`${mod}+1`)
    await press('Home')
    const heading = 65 // page-local points from the top: "Page 1 heading", 20 pt bold
    const box = await surface()
    for (let i = 0; i < 6; i += 1) {
      const y = (await at([100, heading])).y - box.y
      if (y > 24 && y < 44) break
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
      await page.mouse.wheel(0, y - 34)
      await settle(400)
    }
    const from = await at([90, heading])
    const to = await at([240, heading])
    await step('(setup) the heading is just under the view\'s top edge', from.y - box.y > 16 && from.y - box.y < 52, `${(from.y - box.y).toFixed(1)} px down`)
    await page.mouse.move(from.x, from.y)
    await page.mouse.down()
    await page.mouse.move((from.x + to.x) / 2, from.y, { steps: 5 })
    await page.mouse.move(to.x, to.y, { steps: 5 })
    await page.mouse.up()
    let text = ''
    await until(async () => (text = await copied()).includes('heading'), 40)
    await step('a drag on the top line selects it, the bar showing', text.includes('heading'), JSON.stringify(text))
    await press('Escape')

    // A fitted page stays fitted when the bar goes and the view grows.
    await press(`${mod}+0`)
    const before = await view()
    await kit.getByTestId('pdf-form-bar-close').click()
    await until(async () => (await kit.getByTestId('pdf-form-bar').count()) === 0, 20)
    await step('the close button puts the bar away', (await kit.getByTestId('pdf-form-bar').count()) === 0)
    await settle(600)
    const v = await view()
    const area = (await pages())[0].area
    const fit = Math.min((v.width - 64) / (area.width + 32), (v.height - 64) / (area.height + 32))
    await step('the view grows by the bar', v.height > before.height + 10, `${before.height} -> ${v.height}`)
    await step('the page is still fitted in the taller view', near(v.zoom, fit, fit * 0.03), `${v.zoom.toFixed(3)} vs ${fit.toFixed(3)}`)
  })

  await part('Chinese in a text box', async () => {
    // Two text boxes side by side under page 1's last line: one in Chinese, one with "???" where
    // the Chinese is.
    const boxes = [
      { from: [80, 705], to: [300, 745], text: '文本框 Text box 测试' },
      { from: [320, 705], to: [540, 745], text: '??? Text box ??' },
    ]
    for (const item of boxes) {
      const before = await comments()
      await tool('textbox')
      // The options bar of the tool, and that of the text box made before, move the page as they come and go.
      await settle()
      const a = await at(item.from)
      const b = await at(item.to)
      await page.mouse.move(a.x, a.y)
      await page.mouse.down()
      await page.mouse.move(b.x, b.y, { steps: 8 })
      await page.mouse.up()
      await kit.getByTestId('pdf-note-text').waitFor({ timeout: 5000 })
      await page.keyboard.insertText(item.text)
      await page.keyboard.press(`${mod}+Enter`)
      await until(async () => (await comments()).length > before.length, 60)
      const made = (await comments()).find((comment) => !before.some((old) => old.id === comment.id))
      await step(`the text box holds "${item.text}"`, made?.kind === 'textbox' && made.comments[0].body === item.text, JSON.stringify(made && [made.kind, made.comments[0].body]))
      await press('Escape')
    }
    await page.mouse.move(2, 2)
    await settle(800)
    // The first line of each box, inside its border.
    const line = (item) => [item.from[0] + 4, item.from[1] + 3, item.to[0] - 4, item.from[1] + 20]
    const chinese = await ink(line(boxes[0]))
    const marks = await ink(line(boxes[1]))
    await step('(setup) the "???" box draws its text', marks > 20, String(marks))
    await step('the Chinese box is not drawn as "???"', chinese > marks * 1.4, `${chinese} dark pixels vs ${marks}`)
  })

  await part('Undo names its step and shows its page', async () => {
    const undo = kit.getByTestId('pdf-undo')
    await until(async () => (await undo.getAttribute('aria-label')) === 'Undo Add text box', 40)
    await step('the Undo button names the step it undoes', (await undo.getAttribute('aria-label')) === 'Undo Add text box', String(await undo.getAttribute('aria-label')))
    const title = await undo.getAttribute('title')
    await step('its title too, if it has one', title == null || title === 'Undo Add text box', String(title))
    const count = (await comments()).length
    // Page 1 out of view: the end of the document.
    await press('End')
    await step('(setup) page 1 is out of view', (await at([0, 792])).y < (await surface()).y, String((await at([0, 792])).y))
    await press(`${mod}+z`)
    await until(async () => (await comments()).length === count - 1, 60)
    await settle(600)
    const box = await surface()
    const top = await at([300, 0])
    const bottom = await at([300, 792])
    await step('the undo took the text box back', (await comments()).length === count - 1)
    await step('the undo brought page 1 into view', top.y < box.y + box.height && bottom.y > box.y, `${top.y.toFixed(0)}..${bottom.y.toFixed(0)} in ${box.y.toFixed(0)}..${(box.y + box.height).toFixed(0)}`)
    const redo = kit.getByTestId('pdf-redo')
    await until(async () => (await redo.getAttribute('aria-label')) === 'Redo Add text box', 40)
    await step('the Redo button names the step it redoes', (await redo.getAttribute('aria-label')) === 'Redo Add text box', String(await redo.getAttribute('aria-label')))
  })

  await part('the Comments panel', async () => {
    // The frame's Comments panel (the top bar's comments button): a thread a row.
    if ((await kit.getByTestId('pdf-comments').getAttribute('aria-pressed')) !== 'true') await kit.getByTestId('pdf-comments').click()
    const rows = kit.getByTestId('pdf-comments-panel-thread')
    await until(async () => (await rows.count()) >= 2, 40)
    const list = await comments()
    const row = (contents) => rows.filter({ hasText: contents })
    const boxRow = row('文本框 Text box 测试')
    await boxRow.click({ button: 'right' })
    await until(async () => (await kit.getByTestId('pdf-menu-edit-text').count()) > 0, 20)
    await step('a right-click on a row opens the comment\'s menu', (await kit.getByTestId('pdf-menu-edit-text').count()) > 0)
    await press('Escape')
    // The text box chosen (its row opens up), then a double-click on the note's row below it.
    await boxRow.click()
    await settle(500)
    const note = list.find((item) => item.comments[0].body === 'Fixture note')
    const noteBox = await row('Fixture note').boundingBox()
    await page.mouse.dblclick(noteBox.x + noteBox.width / 2, noteBox.y + noteBox.height / 2)
    const editor = kit.getByTestId('pdf-comment-edit-input')
    await until(async () => (await editor.count()) > 0, 20)
    await step('a double-click edits the row\'s comment, even after another one was chosen', (await editor.count()) > 0 && (await editor.inputValue()) === note?.comments[0].body, (await editor.count()) ? await editor.inputValue() : 'no editor')
    await press('Escape')
    const before = (await comments()).length
    await boxRow.click()
    await press('Delete')
    await until(async () => (await comments()).length === before - 1, 40)
    await step('Delete on a row deletes its comment', (await comments()).length === before - 1 && !(await comments()).some((item) => item.comments[0].body === '文本框 Text box 测试'))
  })

  await part('find: Escape from the pages', async () => {
    await press(`${mod}+f`)
    await kit.getByTestId('pdf-find-bar-input').waitFor({ timeout: 5000 })
    await page.keyboard.type('aurora')
    await page.keyboard.press('Enter')
    await settle(400)
    // The keyboard back on the pages (a click on page 1's margin keeps the find bar), then Escape.
    const margin = await at([20, 400])
    await page.mouse.click(margin.x, margin.y)
    await press('Escape')
    await until(async () => (await kit.getByTestId('pdf-find-bar').count()) === 0, 20)
    await step('(setup) Escape on the pages closes the find bar', (await kit.getByTestId('pdf-find-bar').count()) === 0)
    await press(`${mod}+f`)
    await kit.getByTestId('pdf-find-bar-input').waitFor({ timeout: 5000 })
    await press('ArrowUp')
    await step('Up in the find field brings back the word', (await kit.getByTestId('pdf-find-bar-input').inputValue()) === 'aurora', await kit.getByTestId('pdf-find-bar-input').inputValue())
    await press('Escape')
  })

  await part('the zoom slider', async () => {
    await press(`${mod}+1`)
    // The frame's zoom control at the status bar's right end: its slider.
    const slider = kit.locator('.kui-status-bar .kui-zoom input[type="range"]')
    const box = await slider.boundingBox()
    const value = Number(await slider.inputValue())
    // The thumb, then 30 px to the right.
    const x = box.x + 8 + value * (box.width - 16)
    const y = box.y + box.height / 2
    await page.mouse.move(x, y)
    await page.mouse.down()
    await settle(300)
    // From where the press put the thumb (a press off its middle moves it a little).
    const before = (await view()).zoom
    await page.mouse.move(x + 30, y, { steps: 6 })
    await page.mouse.up()
    await settle(500)
    const after = (await view()).zoom
    await step('30 px of the zoom slider change the zoom by less than 3 times', after > before && after / before < 3, `${before.toFixed(2)} -> ${after.toFixed(2)}`)
  })
} finally {
  await finish()
}
