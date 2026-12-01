// Zoom the way a reader expects:
// node tests/hand/zoom.mjs [chromium|webkit]
// Real keys, wheel and pointer only. Cmd+0 and the status bar's Fit fit the largest page box (not
// every page at once, which shrank a 14-page document to 7 %); Cmd+1 is 100 %, Cmd+2 fits the widest page's width; Cmd+= and Cmd+- step the ladder
// from 6.25 % to 6400 %; a mouse wheel's notch with Cmd zooms 1.2 times around the pointer and a
// trackpad's small steps keep their feel; the percentage takes a typed
// value and the list its steps; Actual Size is in the Home tab's row, not under More;
// Right scrolls sideways while the page is wider than the view.
// Prints PASS or FAIL per step.
import { openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-zoom', which)
const { page, kit, step, part, finish, mod, status, openFixture, pages, view, focused, surface, settle, press } = hand

const near = (a, b, within) => Math.abs(a - b) <= within
/** The current page (from the status bar) and whether all of it is in view. */
const pageShown = async () => {
  const number = Number(/^Page (\d+)/.exec(await status())?.[1] ?? 1)
  const area = (await pages())[number - 1].area
  const v = await view()
  const inside = area.y >= v.y - 0.5 && area.y + area.height <= v.y + v.height / v.zoom + 0.5 && area.x >= v.x - 0.5 && area.x + area.width <= v.x + v.width / v.zoom + 0.5
  // The zoom the largest page box fits at (with a 16 pt rim, 32 px from the view's edges): in
  // continuous pages Fit Page fits the document's widest and tallest page.
  const all = (await pages()).map((item) => item.area)
  const [width, height] = [Math.max(...all.map((item) => item.width)), Math.max(...all.map((item) => item.height))]
  const fit = Math.min((v.width - 64) / (width + 32), (v.height - 64) / (height + 32))
  return { inside, fit, zoom: v.zoom }
}
const zoom = async () => (await view()).zoom

try {
  await openFixture()

  await part('fits', async () => {
    await press('PageDown')
    await press(`${mod}+0`)
    let shown = await pageShown()
    await step('Cmd+0 fits the current page', shown.inside && near(shown.zoom, shown.fit, shown.fit * 0.02), `zoom ${shown.zoom.toFixed(3)}, a page fits at ${shown.fit.toFixed(3)}`)
    await press(`${mod}+1`)
    await step('Cmd+1 is 100 %', near(await zoom(), 1, 1e-6), String(await zoom()))
    await press(`${mod}+2`)
    const v = await view()
    // The widest page of the document and 24 pt each side.
    const widest = Math.max(...(await pages()).map((item) => item.area.width))
    await step('Cmd+2 fits the widest page\'s width', near(v.width / v.zoom, widest + 48, (widest + 48) * 0.06), `${(v.width / v.zoom).toFixed(1)} pt across for a ${widest} pt page`)
    // The status bar's Fit: the zoom control's menu (the frame's, at the bar's right end).
    await kit.getByTestId('kit-zoom-menu').click()
    await kit.getByTestId('kit-zoom-menu-fit').click()
    await settle()
    shown = await pageShown()
    await step('the status bar\'s Fit fits the current page', shown.inside && near(shown.zoom, shown.fit, shown.fit * 0.02), `zoom ${shown.zoom.toFixed(3)}`)
    await step('the status bar shows the percentage', (await kit.getByTestId('kit-zoom').inputValue()) === `${Math.round(shown.zoom * 100)}%`, await kit.getByTestId('kit-zoom').inputValue())
  })

  await part('ladder', async () => {
    await press(`${mod}+1`)
    await press(`${mod}+=`)
    await step('Cmd+= steps up the ladder', near(await zoom(), 1.25, 1e-6), String(await zoom()))
    await press(`${mod}+-`)
    await press(`${mod}+-`)
    await step('Cmd+- steps down the ladder', near(await zoom(), 0.75, 1e-6), String(await zoom()))
    for (let i = 0; i < 12; i += 1) await page.keyboard.press(`${mod}+-`)
    await settle()
    // The ladder's range.
    await step('Cmd+- stops at 6.25 %', near(await zoom(), 0.0625, 1e-6), String(await zoom()))
    for (let i = 0; i < 24; i += 1) await page.keyboard.press(`${mod}+=`)
    await settle()
    await step('Cmd+= stops at 6400 %', near(await zoom(), 64, 1e-6), String(await zoom()))
    await press(`${mod}+1`)
  })

  await part('wheel zoom', async () => {
    // Fit the width first: zoomed in from there, the page is wider than the view (narrower, it stays centred).
    await press(`${mod}+2`)
    const box = await surface()
    const at = { x: box.x + box.width * 0.4, y: box.y + box.height * 0.45 }
    const docAt = (v) => ({ x: v.x + (at.x - box.x) / v.zoom, y: v.y + (at.y - box.y) / v.zoom })
    await page.mouse.move(at.x, at.y)
    const before = await view()
    await page.keyboard.down(mod)
    await page.mouse.wheel(0, -100)
    await page.keyboard.up(mod)
    await settle()
    const after = await view()
    const ratio = after.zoom / before.zoom
    const [p, q] = [docAt(before), docAt(after)]
    await step('one mouse wheel notch with Cmd zooms 1.2 times', near(ratio, 1.2, 0.01), ratio.toFixed(3))
    await step('the point under the pointer stays there', near(p.x, q.x, 1) && near(p.y, q.y, 1), `${p.x.toFixed(1)},${p.y.toFixed(1)} -> ${q.x.toFixed(1)},${q.y.toFixed(1)}`)
    await page.keyboard.down(mod)
    await page.mouse.wheel(0, 100)
    await page.keyboard.up(mod)
    await settle()
    await step('a notch the other way zooms back', near(await zoom(), before.zoom, 0.01), String(await zoom()))
    // A trackpad (or a pinch) sends small steps: the canvas's own smooth zoom.
    const small = await zoom()
    await page.keyboard.down(mod)
    await page.mouse.wheel(0, -10)
    await page.keyboard.up(mod)
    await settle()
    const smooth = (await zoom()) / small
    await step('a trackpad\'s small step zooms a little', smooth > 1.05 && smooth < 1.15, smooth.toFixed(3))
  })

  await part('zoom field', async () => {
    await kit.getByTestId('kit-zoom').click()
    await page.keyboard.type('150')
    await press('Enter')
    await step('a typed percentage sets the zoom', near(await zoom(), 1.5, 1e-6), String(await zoom()))
    await step('after Enter in the zoom field, the pages have the keyboard', (await focused()) === 'pages', await focused())
    await kit.getByTestId('kit-zoom').click()
    await page.keyboard.type('abc')
    await press('Enter')
    await step('text that is no zoom changes nothing', near(await zoom(), 1.5, 1e-6) && (await kit.getByTestId('kit-zoom').inputValue()) === '150%', await kit.getByTestId('kit-zoom').inputValue())
    await kit.getByTestId('kit-zoom-menu').click()
    await kit.getByTestId('kit-zoom-menu-200').click()
    await settle()
    await step('the list sets a step', near(await zoom(), 2, 1e-6), String(await zoom()))
    await kit.getByTestId('kit-zoom-menu').click()
    await kit.getByTestId('kit-zoom-menu-fit').click()
    await settle()
    const shown = await pageShown()
    await step('the list fits the page', shown.inside && near(shown.zoom, shown.fit, shown.fit * 0.02), String(shown.zoom))
  })

  await part('actual size', async () => {
    const actual = kit.getByTestId('pdf-actual-size')
    await step('Actual Size is in the Home tab\'s row', await actual.isVisible(), 'not under More')
    await actual.click()
    await settle()
    await step('Actual Size is 100 %', near(await zoom(), 1, 1e-6), String(await zoom()))
  })

  await part('sideways', async () => {
    await kit.getByTestId('kit-zoom-menu').click()
    await kit.getByTestId('kit-zoom-menu-300').click()
    await settle()
    // The keyboard back on the pages, the way a person does: a click on the page.
    const box = await surface()
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2)
    await press('Home')
    const before = await view()
    const at = await status()
    await press('ArrowRight')
    const after = await view()
    await step('Right scrolls sideways 20 px while the page is wider than the view', near((after.x - before.x) * after.zoom, 20, 1) && (await status()) === at, `${((after.x - before.x) * after.zoom).toFixed(1)} px, ${await status()}`)
    await press('ArrowLeft')
    await step('Left scrolls back', near((await view()).x, before.x, 0.5))
  })
} catch (error) {
  await step('ran to the end', false, error instanceof Error ? error.message.split('\n').slice(0, 6).join(' / ') : String(error))
}
await finish()
