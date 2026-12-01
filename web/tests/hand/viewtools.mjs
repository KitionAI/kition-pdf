// The view's tools by hand: node tests/hand/viewtools.mjs [chromium|webkit]
// Real pointer and keys only, on the hand fixture. Play Slide (Cmd+L): a page at a time
// on black, a click, the wheel, Space and Return turn to the next page, Shift+click back, Home and
// End to the ends; the right-click menu's highlighter pen draws ink that is not the file's, Erase
// All Ink takes it away, Use Magnifier shows the loupe; Escape ends the show at the layout and
// zoom from before. Reading full screen (the status bar's button): continuous pages, a
// small bar to zoom and leave. Marquee Zoom fills the view with a dragged box, a click zooms in a
// step and Alt+click out, V turns it off. The Loupe shows the page under the pointer larger.
// Previous View and Next View go back and forth through jumps: a typed page, a thumbnail.
// Prints PASS or FAIL per step.
import { PAGES, handPdf } from './fixture.mjs'
import { openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-viewtools', which)
const { page, kit, frame, step, until, part, finish, mod, openFixture, ask, inspect, view, pages, surface, settle, press, status, toScreen } = hand

/** Full screen: the workspace's `data-full-screen` (`playing` for the show, `reading`), none otherwise. */
const mode = () => kit.getByTestId('pdf-workspace').getAttribute('data-full-screen')
const near = (a, b, within) => Math.abs(a - b) <= within
/** The page (0-based) whole in view nearest its middle, -1 when none is whole. */
const wholeInView = async () => {
  const v = await view()
  const list = (await pages()).map((item) => item.area)
  const middle = v.y + v.height / v.zoom / 2
  const index = list.findIndex((area) => area.y <= middle && area.y + area.height >= middle)
  const area = list[index]
  return area && area.y >= v.y - 1 && area.y + area.height <= v.y + v.height / v.zoom + 1 ? index : -1
}
/** The canvas's pixel at its left edge, half way down (the pasteboard beside a fitted page). */
const edgePixel = () => frame().evaluate(() => {
  const canvas = document.querySelector('[data-testid="kit-canvas-surface"]')
  return Array.from(canvas.getContext('2d').getImageData(3, Math.floor(canvas.height / 2), 1, 1).data)
})
const comments = async () => (await ask('comment.list')).threads?.length ?? 0
const centre = async () => {
  const box = await surface()
  return { x: box.x + box.width / 2, y: box.y + box.height / 2 }
}

try {
  await openFixture(handPdf())

  await part('play', async () => {
    await press(`${mod}+l`)
    await until(async () => (await mode()) != null, 30)
    await until(async () => (await wholeInView()) === 0, 40)
    await settle(800)
    await step('Cmd+L plays the pages: Focus, page 1 whole', (await mode()) != null && (await wholeInView()) === 0, String(await wholeInView()))
    await step('a page at a time while it plays', (await inspect()).layout?.continuous === false)
    await until(async () => (await edgePixel()).slice(0, 3).every((value) => value < 20), 40)
    const edge = await edgePixel()
    await step('on black', edge.slice(0, 3).every((value) => value < 20), JSON.stringify(edge))
    let c = await centre()
    await page.mouse.click(c.x, c.y)
    await until(async () => (await wholeInView()) === 1, 30)
    await settle(300)
    await step('a click goes to the next page', (await wholeInView()) === 1, String(await wholeInView()))
    await page.mouse.wheel(0, 100)
    await until(async () => (await wholeInView()) === 2, 30)
    await step('a wheel\'s turn goes to the next', (await wholeInView()) === 2, String(await wholeInView()))
    await page.keyboard.down('Shift')
    await page.mouse.click(c.x, c.y)
    await page.keyboard.up('Shift')
    await until(async () => (await wholeInView()) === 1, 30)
    await settle(300)
    await step('Shift+click goes back', (await wholeInView()) === 1, String(await wholeInView()))
    await press(' ')
    await until(async () => (await wholeInView()) === 2, 30)
    await step('Space goes to the next', (await wholeInView()) === 2)
    await press('Enter')
    await until(async () => (await wholeInView()) === 3, 30)
    await step('Return goes to the next', (await wholeInView()) === 3)
    await press('End')
    await until(async () => (await wholeInView()) === PAGES - 1, 30)
    await step('End goes to the last page', (await wholeInView()) === PAGES - 1)
    await press('Home')
    await until(async () => (await wholeInView()) === 0, 30)
    await step('Home goes to the first', (await wholeInView()) === 0)

    // The pen: its ink is drawn over the page and is not the file's.
    const before = await comments()
    c = await centre()
    await page.mouse.click(c.x, c.y, { button: 'right' })
    await kit.getByTestId('pdf-play-menu').waitFor({ timeout: 3000 })
    await kit.getByTestId('pdf-play-pen').click()
    await page.mouse.move(c.x - 80, c.y)
    await page.mouse.down()
    await page.mouse.move(c.x + 80, c.y + 20, { steps: 10 })
    await page.mouse.up()
    await until(async () => (await kit.getByTestId('pdf-play-stroke').count()) === 1, 30)
    await step('the menu\'s highlighter pen draws ink on the page', (await kit.getByTestId('pdf-play-stroke').count()) === 1)
    await step('and the ink is not the file\'s, and the page did not turn', (await comments()) === before && (await wholeInView()) === 0)
    await page.mouse.click(c.x, c.y, { button: 'right' })
    await kit.getByTestId('pdf-play-erase-all').click()
    await until(async () => (await kit.getByTestId('pdf-play-stroke').count()) === 0, 30)
    await step('Erase All Ink takes it away', (await kit.getByTestId('pdf-play-stroke').count()) === 0)
    await page.mouse.click(c.x, c.y, { button: 'right' })
    await kit.getByTestId('pdf-play-magnifier').click()
    await page.mouse.move(c.x, c.y - 40)
    await page.mouse.move(c.x + 10, c.y - 30)
    await until(async () => Number((await kit.getByTestId('pdf-loupe-canvas').getAttribute('data-drawn').catch(() => '0')) ?? 0) > 0, 40)
    await step('Use Magnifier shows the page larger beside the pointer', Number((await kit.getByTestId('pdf-loupe-canvas').getAttribute('data-drawn').catch(() => '0')) ?? 0) > 0)
    await press('Escape')
    await until(async () => (await mode()) == null, 30)
    await until(async () => (await inspect()).layout?.continuous === true, 40)
    await settle(800)
    await step('Escape ends the show at the layout from before', (await mode()) == null && (await inspect()).layout?.continuous === true)
    await step('and the pasteboard is not black any more', !(await edgePixel()).slice(0, 3).every((value) => value < 20), JSON.stringify(await edgePixel()))
  })

  await part('read full screen', async () => {
    const before = await view()
    await kit.getByTestId('pdf-status-full-screen').click()
    await until(async () => (await mode()) != null, 30)
    await kit.getByTestId('pdf-read-bar').waitFor({ timeout: 5000 })
    await settle(800)
    await step('the status bar\'s Full Screen reads full screen with a small bar', (await kit.getByTestId('pdf-read-bar').count()) === 1 && (await inspect()).layout?.continuous === true)
    const z = (await view()).zoom
    await kit.getByTestId('pdf-read-in').click()
    await settle(400)
    await step('its + zooms in', (await view()).zoom > z * 1.05, `${z.toFixed(3)} -> ${(await view()).zoom.toFixed(3)}`)
    const y = (await view()).y
    await press('PageDown')
    await step('the pages still scroll', (await view()).y > y + 50)
    await kit.getByTestId('pdf-read-exit').click()
    await until(async () => (await mode()) == null, 30)
    await settle(800)
    await step('Exit Full Screen goes back to the zoom from before', near((await view()).zoom, before.zoom, before.zoom * 0.02) && (await kit.getByTestId('pdf-read-bar').count()) === 0, `${before.zoom.toFixed(3)} -> ${(await view()).zoom.toFixed(3)}`)
  })

  await part('marquee zoom', async () => {
    await press('Home')
    await kit.getByTestId('ribbon-tab-home').click()
    await kit.getByTestId('pdf-marquee-zoom').click()
    const a = await toScreen(0, 72, 100)
    const b = await toScreen(0, 272, 200)
    await page.mouse.move(a.x, a.y)
    await page.mouse.down()
    await page.mouse.move(b.x, b.y, { steps: 8 })
    await page.mouse.up()
    await settle(600)
    const v = await view()
    const area = (await pages())[0].area
    const box = [area.x + 72, area.y + 100, area.x + 272, area.y + 200]
    const fits = Math.min(v.width / 200, v.height / 100)
    const inside = box[0] >= v.x - 1 && box[1] >= v.y - 1 && box[2] <= v.x + v.width / v.zoom + 1 && box[3] <= v.y + v.height / v.zoom + 1
    await step('a dragged box fills the view', inside && near(v.zoom, fits, fits * 0.1), `zoom ${v.zoom.toFixed(3)}, fits ${fits.toFixed(3)}`)
    await step('and Marquee Zoom stays on', (await kit.getByTestId('pdf-marquee-zoom').getAttribute('aria-pressed')) === 'true')
    const c = await centre()
    await page.mouse.click(c.x, c.y)
    await settle(400)
    const up = (await view()).zoom
    await step('a click zooms in a step', up > v.zoom * 1.05, `${v.zoom.toFixed(3)} -> ${up.toFixed(3)}`)
    await page.keyboard.down('Alt')
    await page.mouse.click(c.x, c.y)
    await page.keyboard.up('Alt')
    await settle(400)
    await step('Alt+click zooms out a step', (await view()).zoom < up * 0.95, `${up.toFixed(3)} -> ${(await view()).zoom.toFixed(3)}`)
    await press('v')
    await step('V turns it off', (await kit.getByTestId('pdf-marquee-zoom').getAttribute('aria-pressed')) !== 'true')
    await press(`${mod}+0`)
  })

  await part('loupe', async () => {
    await kit.getByTestId('pdf-loupe-tool').click()
    const c = await centre()
    await page.mouse.move(c.x, c.y)
    await page.mouse.move(c.x + 12, c.y + 8)
    await until(async () => Number((await kit.getByTestId('pdf-loupe-canvas').getAttribute('data-drawn').catch(() => '0')) ?? 0) > 0, 40)
    await step('the Loupe shows the page under the pointer', Number((await kit.getByTestId('pdf-loupe-canvas').getAttribute('data-drawn').catch(() => '0')) ?? 0) > 0)
    await press('Escape')
    await step('Escape puts it away', (await kit.getByTestId('pdf-loupe').count()) === 0 && (await kit.getByTestId('pdf-loupe-tool').getAttribute('aria-pressed')) !== 'true')
  })

  await part('view history', async () => {
    await press('Home')
    await press(`${mod}+Shift+n`)
    await page.keyboard.type('5')
    await press('Enter')
    await until(async () => (await status()) === `Page 5 of ${PAGES}`, 40)
    await step('Previous View is on after a jump', await kit.getByTestId('pdf-view-back').isEnabled())
    await kit.getByTestId('pdf-view-back').click()
    await until(async () => (await status()) === `Page 1 of ${PAGES}`, 40)
    await step('Previous View goes back to page 1', (await status()) === `Page 1 of ${PAGES}`, await status())
    await kit.getByTestId('pdf-view-forward').click()
    await until(async () => (await status()) === `Page 5 of ${PAGES}`, 40)
    await step('Next View goes to page 5 again', (await status()) === `Page 5 of ${PAGES}`, await status())
    if ((await kit.getByTestId('pdf-thumbs').count()) === 0) await kit.getByTestId('pdf-panel-pages').click()
    // The thumbnail of page 6, next to the current page's (the list draws those near it).
    await kit.getByTestId('pdf-thumb-5').click()
    await until(async () => (await status()) === `Page 6 of ${PAGES}`, 40)
    await press('Alt+ArrowLeft')
    await until(async () => (await status()) === `Page 5 of ${PAGES}`, 40)
    await step('a thumbnail\'s jump is kept too: Alt+Left goes back to page 5', (await status()) === `Page 5 of ${PAGES}`, await status())
  })
} catch (error) {
  await step('ran to the end', false, error instanceof Error ? error.message.split('\n').slice(0, 6).join(' / ') : String(error))
}
await finish()
