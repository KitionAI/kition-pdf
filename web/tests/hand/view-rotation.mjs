// Turning the view by hand: node tests/hand/view-rotation.mjs [chromium|webkit]
// Real pointer and keys only, on the hand fixture with its marks. Shift+Cmd+plus turns the view a
// quarter clockwise and Shift+Cmd+minus back:
// the file is not changed (not unsaved, no undo step, no page rotated) and the page stays in view.
// On the turned pages everything is where the view shows it: a press on a comment chooses it, a
// drag moves it the way the pointer went (one undo step, and the undo leaves the view turned), a
// drag along a line of text selects it and highlights that line, a link is followed, and a form
// field's control lies over its field, turned with it, and takes typing. The Home tab, the page
// menu and the status bar turn it too (pdf.editor.view-rotation/by-hand). In the labelled ribbon on a
// short window the side panel ends at the status bar and its thumbnails scroll inside it.
// Prints PASS or FAIL per step.
import { MARKS, handPdf } from './fixture.mjs'
import { openHand, withCorners } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-view-rotation', which)
const { page, kit, frame, step, until, part, finish, mod, openFixture, ask, inspect, view, pages, surface, settle, press, status } = hand

/** The middle of line `i` (1-based) of a fixture page, page-local points from the top-left. */
const lineMiddle = (i) => 792 - (690 - 15 * (i - 1)) - 4
const comments = async () => ((await ask('comment.list')).threads ?? []).map(withCorners)
const rotation = async () => (await inspect()).viewRotation
const canUndo = async () => (await inspect()).canUndo
const dirty = () => frame().evaluate(async () => { const answer = await window.pdfEditor?.inspected(); return answer?.dirty ?? answer?.details?.dirty })
/** A user-space rectangle's middle as a page-local point (y down, a 792 pt tall page). */
const middleOf = (rect) => [(rect[0] + rect[2]) / 2, 792 - (rect[1] + rect[3]) / 2]

/**
 * A page-local point (PDF points from the page's top-left, as the file turns it) of page `index`
 * (0-based) on the browser page, through the view's turn: the page's area is the page as the view
 * shows it.
 */
const onScreen = async (index, px, py) => {
  const [v, list, box, degrees] = [await view(), await pages(), await surface(), await rotation()]
  const area = list[index].area
  const turns = (degrees / 90) % 4
  const [w, h] = turns % 2 ? [area.height, area.width] : [area.width, area.height]
  const [vx, vy] = turns === 1 ? [h - py, px] : turns === 2 ? [w - px, h - py] : turns === 3 ? [py, w - px] : [px, py]
  return { x: box.x + (area.x + vx - v.x) * v.zoom, y: box.y + (area.y + vy - v.y) * v.zoom }
}
const drag = async (from, to, steps = 10) => {
  await page.mouse.move(from.x, from.y)
  await page.mouse.down()
  await page.mouse.move(to.x, to.y, { steps })
  await page.mouse.up()
}
/** Goes to page `n` (1-based) with the page field's key. */
const toPage = async (n) => {
  await press(`${mod}+Shift+n`)
  await page.keyboard.type(String(n))
  await press('Enter')
  await until(async () => (await status()) === `Page ${n} of 8`, 40)
  await settle(400)
}

try {
  await openFixture(handPdf({ marks: true }))

  await part('keys', async () => {
    await toPage(2)
    const turnsOfFile = async () => JSON.stringify(((await ask('file.inspect')).pages ?? []).map((item) => item.rotation))
    const [wasDirty, wasUndo, before, fileTurns] = [await dirty(), await canUndo(), (await pages())[1].area, await turnsOfFile()]
    await press(`${mod}+Shift+Equal`)
    await until(async () => (await rotation()) === 90, 40)
    await settle(500)
    const turned = (await pages())[1].area
    await step('Shift+Cmd+plus turns the view a quarter clockwise', (await rotation()) === 90 && turned.width === before.height && turned.height === before.width, JSON.stringify(turned))
    await step('the file is not changed: not unsaved, no undo step', (await dirty()) === wasDirty && (await canUndo()) === wasUndo, `${await dirty()} ${await canUndo()}`)
    await step('no page of the file is rotated by it', (await turnsOfFile()) === fileTurns && fileTurns.length > 2, `${await turnsOfFile()} vs ${fileTurns}`)
    await step('the page stays in view', (await status()) === 'Page 2 of 8', await status())
    // The thumbnails show the pages turned too, drawn once each (not again and again).
    const thumb = () => frame().evaluate(() => { const canvas = document.querySelector('[data-testid="pdf-thumb-1"] canvas'); return canvas ? [canvas.width, canvas.height] : null })
    await until(async () => { const size = await thumb(); return !!size && size[0] > size[1] }, 60)
    await step('the thumbnails show the pages turned', ((await thumb()) ?? [0, 1])[0] > ((await thumb()) ?? [0, 1])[1], JSON.stringify(await thumb()))
    await settle(1200)
    const renders = await frame().evaluate(async () => {
      const { KitEngine } = await import('/tests/sdk-editor.mjs')
      let count = 0
      const render = KitEngine.prototype.render
      KitEngine.prototype.render = function (...args) {
        if (args[3] <= 132 && args[4] <= 180) count += 1
        return render.apply(this, args)
      }
      await new Promise((done) => setTimeout(done, 1500))
      KitEngine.prototype.render = render
      return count
    })
    await step('and once drawn, they are not drawn again', renders === 0, `${renders} thumbnail renders in 1.5 s`)
    await press(`${mod}+Shift+Minus`)
    await until(async () => (await rotation()) === 0, 40)
    await step('Shift+Cmd+minus turns it back', (await rotation()) === 0)
    await press(`${mod}+Shift+Minus`)
    await until(async () => (await rotation()) === 270, 40)
    await step('and on, counterclockwise', (await rotation()) === 270)
    await press(`${mod}+Shift+Equal`)
    await until(async () => (await rotation()) === 0, 40)
  })

  await part('comments on a turned page', async () => {
    await press(`${mod}+Shift+Equal`)
    await until(async () => (await rotation()) === 90, 40)
    await toPage(2)
    const square = (await comments()).find((item) => item.id === `thread:${MARKS.square.id}`)
    const at = await onScreen(1, ...middleOf(MARKS.square.rect))
    await page.mouse.click(at.x, at.y)
    await until(async () => (await kit.getByTestId('pdf-comment-outline').count()) === 1, 30)
    await step('a click on the turned square chooses it', (await kit.getByTestId('pdf-comment-outline').count()) === 1)
    const outline = await kit.getByTestId('pdf-comment-outline').boundingBox()
    // The square is 120 wide and 80 tall on its page: turned, its frame is taller than wide.
    await step('its frame is turned with the page', !!outline && outline.height > outline.width, JSON.stringify(outline))
    const zoom = (await view()).zoom
    await drag(at, { x: at.x + 40, y: at.y })
    await until(async () => JSON.stringify((await comments()).find((item) => item.id === `thread:${MARKS.square.id}`)?.rect) !== JSON.stringify(square.rect), 60)
    const moved = (await comments()).find((item) => item.id === `thread:${MARKS.square.id}`)
    const [dx, dy] = [moved.rect[0] - square.rect[0], moved.rect[1] - square.rect[1]]
    // 40 px right on the turned view is 40 px up the page.
    await step('a drag to the right moves it up its page, as the view shows', Math.abs(dx) < 1.5 && Math.abs(dy + 40 / zoom) < 2, `${dx.toFixed(1)}, ${dy.toFixed(1)} (zoom ${zoom.toFixed(3)})`)
    await press(`${mod}+z`)
    await until(async () => JSON.stringify((await comments()).find((item) => item.id === `thread:${MARKS.square.id}`)?.rect) === JSON.stringify(square.rect), 60)
    await step('one Cmd+Z takes the move back and the view stays turned', JSON.stringify((await comments()).find((item) => item.id === `thread:${MARKS.square.id}`)?.rect) === JSON.stringify(square.rect) && (await rotation()) === 90)
    await press('Escape')
  })

  await part('text on a turned page', async () => {
    await toPage(1)
    const before = await comments()
    const from = await onScreen(0, 74, lineMiddle(5))
    const to = await onScreen(0, 260, lineMiddle(5))
    await step('a line of a turned page runs down the screen', Math.abs(to.x - from.x) < 2 && to.y > from.y, `${JSON.stringify(from)} ${JSON.stringify(to)}`)
    await drag(from, to, 12)
    await until(async () => (await kit.getByTestId('pdf-selection-highlight').count()) > 0, 60)
    const tint = await kit.getByTestId('pdf-selection-highlight').first().boundingBox()
    await step('the selection is tinted along the turned line', !!tint && tint.height > tint.width, JSON.stringify(tint))
    await kit.getByTestId('pdf-highlight').click()
    await until(async () => (await comments()).length > before.length, 60)
    const made = (await comments()).find((item) => !before.some((old) => old.id === item.id))
    const middle = made?.rect ? (made.rect[1] + made.rect[3]) / 2 : NaN
    await step('the highlight lies on that line of the page', made?.kind === 'highlight' && made.page === 1 && Math.abs(middle - lineMiddle(5)) < 6, JSON.stringify(made?.rect))
    await press(`${mod}+z`)
    await until(async () => (await comments()).length === before.length, 60)
  })

  await part('a link on a turned page', async () => {
    await toPage(1)
    const at = await onScreen(0, 120, middleOf(MARKS.pageLink.rect)[1])
    await page.mouse.click(at.x, at.y)
    await until(async () => (await status()) === `Page ${MARKS.pageLink.to} of 8`, 40)
    await step('a click on the turned link goes to its page', (await status()) === `Page ${MARKS.pageLink.to} of 8`, await status())
  })

  await part('a form field on a turned page', async () => {
    await toPage(4)
    const at = await onScreen(3, 460, 792 - 723)
    await page.mouse.click(at.x, at.y)
    const control = kit.getByTestId('pdf-page-field-city')
    await until(async () => (await kit.locator(':focus').getAttribute('data-testid').catch(() => null)) === 'pdf-page-field-city', 30)
    const transform = await control.evaluate((element) => element.style.transform).catch(() => '')
    await step('the field\'s control is over it, turned with the page', transform.includes('rotate(90deg)'), transform)
    await page.keyboard.type('Oslo')
    await press('Tab')
    await until(async () => (await ask('form.listFields')).fields?.find((field) => field.name === 'city')?.value === 'Oslo', 60)
    await step('and takes what is typed', (await ask('form.listFields')).fields?.find((field) => field.name === 'city')?.value === 'Oslo')
    await press('Escape')
  })

  await part('buttons and menus', async () => {
    await kit.getByTestId('ribbon-tab-home').click()
    await kit.getByTestId('pdf-rotate-view-right').click()
    await until(async () => (await rotation()) === 180, 40)
    await step('the Home tab\'s Rotate View Right turns it on', (await rotation()) === 180)
    await step('the status bar says the view is turned', /180/.test((await kit.getByTestId('pdf-view-turned').textContent().catch(() => '')) ?? ''))
    await kit.getByTestId('pdf-status-rotate-view-left').click()
    await until(async () => (await rotation()) === 90, 40)
    await step('the status bar\'s Rotate View Left turns it back', (await rotation()) === 90)
    const box = await surface()
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2, { button: 'right' })
    await kit.getByTestId('pdf-menu-page').waitFor({ timeout: 3000 })
    await kit.getByTestId('pdf-menu-rotate-view-left').click()
    await until(async () => (await rotation()) === 0, 40)
    await step('the page menu turns the view too', (await rotation()) === 0)
    await step('the status bar says nothing once it is straight', (await kit.getByTestId('pdf-view-turned').count()) === 0)
  })

  await part('side panel above the status bar', async () => {
    // In the labelled (Classic) ribbon the editor opens with, on a short window: the side panel
    // ends at the status bar and its thumbnails scroll inside it, so a thumbnail cut off at the
    // bottom is a wheel away, not behind the status bar.
    await step('the ribbon is the labelled one', (await kit.locator('.kui-app').getAttribute('data-mode')) === 'classic')
    await page.setViewportSize({ width: 1440, height: 600 })
    await settle(600)
    if ((await kit.getByTestId('pdf-thumbs').count()) === 0) await kit.getByTestId('pdf-panel-pages').click()
    const list = kit.getByTestId('pdf-thumbs')
    await list.waitFor({ timeout: 5000 })
    const measured = await frame().evaluate(() => {
      const edge = (selector) => document.querySelector(selector)?.getBoundingClientRect().bottom ?? NaN
      const thumbs = document.querySelector('[data-testid="pdf-thumbs"]')
      return { side: edge('[data-testid="pdf-side"]'), thumbs: edge('[data-testid="pdf-thumbs"]'), bar: document.querySelector('.kui-status-bar')?.getBoundingClientRect().top ?? NaN, scrolls: !!thumbs && thumbs.scrollHeight > thumbs.clientHeight && /auto|scroll/.test(getComputedStyle(thumbs).overflowY) }
    })
    await step('the side panel and its thumbnails end above the status bar', measured.side <= measured.bar + 0.5 && measured.thumbs <= measured.bar + 0.5, JSON.stringify(measured))
    await step('the thumbnails scroll inside the panel', measured.scrolls, JSON.stringify(measured))
    const box = await list.boundingBox()
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2)
    const whole = (thumb) => !!thumb && thumb.y >= box.y - 0.5 && thumb.y + thumb.height <= box.y + box.height + 0.5
    for (let i = 0; i < 40; i += 1) {
      const third = await kit.getByTestId('pdf-thumb-2').boundingBox()
      if (!third || whole(third)) break
      // Down while it is cut off at the bottom, up while it is cut off at the top.
      await page.mouse.wheel(0, third.y + third.height > box.y + box.height ? 20 : -20)
      await page.waitForTimeout(120)
    }
    const third = await kit.getByTestId('pdf-thumb-2').boundingBox()
    await step('a wheel over the list brings the third thumbnail whole into view', whole(third), `${JSON.stringify(third)} in ${JSON.stringify(box)}`)
    await page.mouse.click(third.x + third.width / 2, third.y + third.height / 2)
    await until(async () => (await status()) === 'Page 3 of 8', 40)
    await step('and a click on its middle goes to page 3', (await status()) === 'Page 3 of 8', await status())
    await page.setViewportSize({ width: 1440, height: 900 })
  })
} catch (error) {
  await step('ran to the end', false, error instanceof Error ? error.message.split('\n').slice(0, 6).join(' / ') : String(error))
}
await finish()
