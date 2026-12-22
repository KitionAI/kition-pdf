// Full screen is never drawn with the find bar: Cmd+L with the bar open takes it away with the
// same change that makes the editor full screen, and leaving full screen brings it back the same
// way (it stayed for a frame or two over the full-screen page).
// node tests/full-screen-find-bar.mjs [chromium|webkit]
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
  const bar = kit.getByTestId('pdf-find-bar')
  await app.focus()
  await page.keyboard.press('ControlOrMeta+f')
  await bar.waitFor({ timeout: 5000 })
  // Every state of the page the browser can draw: whether it is full screen, whether the bar shows.
  await app.evaluate(() => {
    window.__states = []
    new MutationObserver(() => {
      const full = document.querySelector('[data-testid="pdf-workspace"]')?.hasAttribute('data-full-screen') ?? false
      const state = `${full ? 'full screen' : 'window'}, ${document.querySelector('[data-testid="pdf-find-bar"]') ? 'find bar' : 'no find bar'}`
      if (window.__states.at(-1) !== state) window.__states.push(state)
    }).observe(document, { subtree: true, childList: true, attributes: true })
  })
  const states = () => app.evaluate(() => window.__states)
  await page.keyboard.press('ControlOrMeta+l')
  await bar.waitFor({ state: 'detached', timeout: 5000 })
  await page.keyboard.press('ControlOrMeta+l')
  await bar.waitFor({ timeout: 5000 })
  const seen = await states()
  console.log(`states (${which}): ${JSON.stringify(seen)}`)
  assert(!seen.includes('full screen, find bar'), `full screen is never shown with the find bar: ${JSON.stringify(seen)}`)
  assert(seen.includes('full screen, no find bar'), '(setup) the editor was full screen')
  assert.equal(seen.at(-1), 'window, find bar', 'the find bar is back after full screen')
  assert(!seen.includes('window, no find bar'), `leaving full screen brings the find bar back with it: ${JSON.stringify(seen)}`)
  console.log(`PASS kit.pdf full-screen find bar (${which})`)
} finally {
  await browser.close()
  await server.close()
}
