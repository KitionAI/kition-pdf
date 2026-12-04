// Full screen (Cmd+L) shows the pages only: the find bar is hidden while full screen and back
// after it, and Escape cancels first (KitPointer 4.4): with text selected it clears the selection
// and stays full screen; with nothing to cancel it leaves. (The frame's Focus mode, Cmd+\, is gone:
// the editor's own full screen is the pages over the whole editor, `pdf-workspace[data-full-screen]`.)
// node tests/focus.mjs [chromium|webkit]
import assert from 'node:assert/strict'
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'

const which = process.argv[2] ?? 'chromium'
const server = await createServer({ configFile: new URL('../vite.config.ts', import.meta.url).pathname, server: { port: 0, host: '127.0.0.1' }, logLevel: 'error' })
await server.listen()
const browser = await (which === 'webkit' ? webkit : chromium).launch()
const page = await browser.newPage({ viewport: { width: 1165, height: 900 } })
try {
  await page.goto(`http://127.0.0.1:${server.httpServer.address().port}/dev.html?modes=classic&locale=en-US`)
  await page.waitForFunction(() => document.getElementById('status')?.textContent?.includes(' open in '), null, { timeout: 90_000 })
  const kit = page.frameLocator('#kit')
  const app = kit.locator('.kui-app')
  /** Whether the editor is full screen: the workspace's `data-full-screen` (`playing` or `reading`). */
  const fullScreen = async () => (await kit.getByTestId('pdf-workspace').getAttribute('data-full-screen')) != null
  const escape = async () => {
    await page.keyboard.press('Escape')
    await page.waitForTimeout(300)
  }
  await page.waitForTimeout(500)

  // An opened document gives the pages the keyboard (`focusPages`), and a click on them does too:
  // neither draws a ring around the whole canvas area (the global `:focus-visible` ring counts a
  // script's focus at load as visible). The pages are no tab stop; the controls keep their rings.
  const pagesRing = (how) => kit.locator('.pdf-pages').evaluate((pages, how) => {
    if (how === 'script') pages.focus({ preventScroll: true })
    const style = getComputedStyle(pages)
    return { focused: document.activeElement === pages, visible: pages.matches(':focus-visible'), outline: `${style.outlineStyle} ${style.outlineWidth}` }
  }, how)
  const opened = await pagesRing('open')
  console.log(`the pages after open (${which}): ${JSON.stringify(opened)}`)
  assert(!opened.focused || opened.outline.startsWith('none') || opened.outline.endsWith(' 0px'), `the opened pages draw no focus ring: ${JSON.stringify(opened)}`)
  const scripted = await pagesRing('script')
  assert.equal(scripted.focused, true, '(setup) the pages take the focus from a script')
  assert(scripted.outline.startsWith('none') || scripted.outline.endsWith(' 0px'), `the pages focused by a script draw no focus ring: ${JSON.stringify(scripted)}`)
  await kit.getByTestId('kit-canvas-surface').click({ position: { x: 5, y: 5 } })
  const clicked = await pagesRing('click')
  assert(!clicked.focused || clicked.outline.startsWith('none') || clicked.outline.endsWith(' 0px'), `the pages clicked draw no focus ring: ${JSON.stringify(clicked)}`)

  // The find bar (the frame's): hidden while full screen, back after it.
  await app.focus()
  await page.keyboard.press('ControlOrMeta+f')
  await kit.getByTestId('pdf-find-bar').waitFor({ timeout: 5000 })
  await page.keyboard.press('ControlOrMeta+l')
  assert.equal(await fullScreen(), true, 'Cmd+L enters full screen from the find field')
  assert.equal(await kit.getByTestId('pdf-find-bar').count(), 0, 'full screen shows no find bar')
  await page.keyboard.press('ControlOrMeta+l')
  assert.equal(await fullScreen(), false, 'Cmd+L leaves full screen')
  await kit.getByTestId('pdf-find-bar').waitFor({ timeout: 5000 })
  await kit.getByTestId('pdf-find-bar-input').focus()
  await escape()
  assert.equal(await kit.getByTestId('pdf-find-bar').count(), 0, 'Escape closes the find bar')

  // Text selected while full screen: the first Escape clears it, the next one leaves full screen.
  await app.focus()
  // (setup) The drag below is placed for the view the editor opened at before (Fit
  // Width); it opens at Fit Page now: that view first.
  await page.keyboard.press('ControlOrMeta+2')
  await page.waitForTimeout(500)
  // Reading full screen (the status bar's Full Screen) keeps the page's tools, as Focus did; Cmd+L
  // is the show, where a drag turns pages.
  await kit.getByTestId('pdf-status-full-screen').click()
  await page.waitForTimeout(500)
  assert.equal(await fullScreen(), true)
  // (setup) Reading full screen fits the page; the drag below is placed for Fit Width, as before
  // (the keyboard on the editor: a click on a button gives WebKit's none).
  await app.focus()
  await page.keyboard.press('ControlOrMeta+2')
  await page.waitForTimeout(500)
  const surface = kit.getByTestId('kit-canvas-surface')
  const box = await surface.boundingBox()
  assert(box, 'the canvas is drawn')
  // The sample's heading, a third of the way down the first page's top.
  const y = box.y + box.height * 0.3955
  await page.mouse.move(box.x + box.width * 0.17, y)
  await page.mouse.down()
  await page.mouse.move(box.x + box.width * 0.7, y, { steps: 8 })
  await page.mouse.up()
  await page.waitForTimeout(500)
  // What the editor is in before the first Escape (printed for a failure's reading, not asserted).
  const before = await kit.locator('.kui-app').evaluate(() => ({
    selected: document.querySelectorAll('[data-testid="pdf-selection-highlight"]').length,
    keyboard: document.activeElement ? `${document.activeElement.tagName}.${document.activeElement.className}`.slice(0, 80) : null,
    browserFullScreen: !!document.fullscreenElement,
    editorFullScreen: document.querySelector('[data-testid="pdf-workspace"]')?.getAttribute('data-full-screen') ?? null,
  }))
  console.log(`state before the first Escape (${which}): ${JSON.stringify(before)}`)
  await escape()
  console.log(`after the first Escape (${which}): ${JSON.stringify(await kit.locator('.kui-app').evaluate(() => ({ selected: document.querySelectorAll('[data-testid="pdf-selection-highlight"]').length, browserFullScreen: !!document.fullscreenElement, editorFullScreen: document.querySelector('[data-testid="pdf-workspace"]')?.getAttribute('data-full-screen') ?? null })))}`)
  assert.equal(await fullScreen(), true, 'an Escape that cleared the selection stays full screen')
  await escape()
  assert.equal(await fullScreen(), false, 'an Escape with nothing to cancel leaves full screen')
  console.log(`PASS kit.pdf focus (${which})`)
} finally {
  await browser.close()
  await server.close()
}
