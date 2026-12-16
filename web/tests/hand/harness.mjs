// The hand tests' shared start: starts Vite, opens dev.html
// in `which` browser, opens the synthetic PDF (fixture.mjs) through the host's file input as a
// person does, and gives the steps their helpers. The steps use real `page.mouse` and
// `page.keyboard` input only, and never focus anything before a key; the helpers read the editor
// back: the host's `inspect` and read commands, the canvas's view, where the keyboard is.
import { mkdirSync } from 'node:fs'
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'
import { handPdf } from './fixture.mjs'

export const FILE = 'hand.pdf'

/** The page's switch that turns the editor's autosave off (kit-editor's `autosaveSwitch('kit.pdf')`), read as it loads. */
export const AUTOSAVE_OFF = () => window.localStorage.setItem('kit.pdf.autosave', 'off')

/**
 * Opens the hand PDF in `which` browser. The editor's autosave is off unless `autosave`: the tests
 * keep their edits unsaved until they save. `host` is the page that hosts the editor: dev.html, or
 * a test's mocked host with the same status line and file input (`tests/host/comments.html`),
 * which says `ready` before a file is opened in it.
 */
export async function openHand(script, which, { query = 'locale=en-US', autosave = false, host = 'dev.html' } = {}) {
  const server = await createServer({ configFile: new URL('../../vite.config.ts', import.meta.url).pathname, server: { port: 0, host: '127.0.0.1' }, logLevel: 'error' })
  await server.listen()
  const origin = `http://127.0.0.1:${server.httpServer.address().port}`
  const browser = await (which === 'webkit' ? webkit : chromium).launch()
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 } })
  if (!autosave) await context.addInitScript(AUTOSAVE_OFF)
  const page = await context.newPage()
  const errors = []
  let failures = 0
  let shots = 0
  page.on('pageerror', (error) => errors.push(error.message))
  const evidence = new URL('../../test-results/hand/', import.meta.url).pathname
  const step = async (name, ok, detail = '') => {
    if (!ok) {
      failures += 1
      mkdirSync(evidence, { recursive: true })
      shots += 1
      await page.screenshot({ path: `${evidence}${script}-${which}-${shots}.png` }).catch(() => undefined)
    }
    console.log(`${ok ? 'PASS' : 'FAIL'} ${name}${detail ? ` - ${detail}` : ''}`)
  }
  const until = async (check, tries = 80) => {
    for (let i = 0; i < tries; i += 1) {
      if (await check().catch(() => false)) return true
      await page.waitForTimeout(100)
    }
    return false
  }
  /** Runs one part; a part that throws fails and the next one still runs. */
  const part = async (name, body) => {
    try {
      await body()
    } catch (error) {
      await step(`${name}: ran to the end`, false, error instanceof Error ? error.message.split('\n').slice(0, 4).join(' / ') : String(error))
    }
  }
  const finish = async () => {
    if (errors.length) console.log(`page errors:\n${errors.slice(0, 8).join('\n')}`)
    await browser.close()
    await server.close()
    console.log(`${failures ? 'FAIL' : 'PASS'} ${script} (${which}): ${failures} failed`)
    process.exit(failures ? 1 : 0)
  }

  await page.goto(`${origin}/${host}?${query}`)
  await page.waitForFunction(() => { const text = document.getElementById('status')?.textContent; return text === 'ready' || !!text?.includes(' open in ') }, null, { timeout: 90_000 })
  const kit = page.frameLocator('#kit')
  const frame = () => page.frames().find((candidate) => candidate !== page.mainFrame())
  const mod = (await page.evaluate(() => /Mac|iPhone|iPad/i.test(navigator.platform))) ? 'Meta' : 'Control'
  const status = () => kit.getByTestId('pdf-status').textContent({ timeout: 2000 }).catch(() => '')

  /** Opens the synthetic PDF (or `buffer`) through the host's file input; nothing in the editor is clicked. */
  const openFixture = async (buffer = handPdf()) => {
    await page.evaluate(() => { document.getElementById('status').textContent = 'opening…' })
    await page.setInputFiles('#file', { name: FILE, mimeType: 'application/pdf', buffer })
    await page.waitForFunction((name) => document.getElementById('status')?.textContent?.includes(`${name} open in`), FILE, { timeout: 90_000 })
    await until(async () => /^Page 1 of \d+$/.test(await status()), 200)
    await until(async () => (await view()) != null, 100)
    await page.waitForTimeout(600)
  }

  // Reads, not a person's actions: the editor's own state (its development hook `pdfEditor`, the
  // engine's `inspect()`, as the editor reads it) and commands the host runs (`origin: 'system'`,
  // in the editor's forms). An agent's `ai/inspect` and `ai/run` meet the kit's agent face instead.
  const inspect = () => frame().evaluate(async () => (await window.pdfEditor?.inspected())?.details)
  const ask = (command, params = {}) => page.evaluate(async ([command, params]) => {
    const answer = await window.devHost.connection().ai.run([{ command, params }], false, { origin: 'system' })
    return answer.completed?.[0]?.result ?? answer
  }, [command, params])
  const pages = async () => (await inspect()).pages
  /** The canvas's view (zoom, the document point at its top-left, its size in CSS pixels), read through the canvas's handle. */
  const view = () => frame().evaluate(() => {
    const element = document.querySelector('[data-testid="kit-canvas"]')
    if (!element) return null
    const key = Object.keys(element).find((name) => name.startsWith('__reactFiber'))
    for (let fiber = element[key], i = 0; fiber && i < 80; fiber = fiber.return, i += 1) {
      const handle = fiber.memoizedProps?.ref?.current ?? fiber.memoizedProps?.canvas?.current
      if (handle && typeof handle.view === 'function') return handle.view()
    }
    return null
  })
  /** Where the keyboard is in the editor's page: `body`, `pages`, or a test id or tag. */
  const focused = () => frame().evaluate(() => {
    const active = document.activeElement
    if (!active || active === document.body) return 'body'
    if (active.classList.contains('pdf-pages')) return 'pages'
    return active.getAttribute('data-testid') ?? active.className ?? active.tagName.toLowerCase()
  })
  const surface = async () => kit.getByTestId('kit-canvas-surface').boundingBox()
  /** A page-local point (PDF points from the top-left) of page `index` (0-based) on the browser page. */
  const toScreen = async (index, px, py) => {
    const [v, list, box] = [await view(), await pages(), await surface()]
    const area = list[index].area
    return { x: box.x + (area.x + px - v.x) * v.zoom, y: box.y + (area.y + py - v.y) * v.zoom }
  }
  /** Waits until the view stops moving (a scroll past the painted frame waits for its render). */
  const settle = async (min = 250) => {
    await page.waitForTimeout(min)
    let last = ''
    for (let i = 0; i < 30; i += 1) {
      const now = JSON.stringify(await view().catch(() => null)) + (await status())
      if (now === last) return
      last = now
      await page.waitForTimeout(120)
    }
  }
  const press = async (key) => {
    await page.keyboard.press(key)
    await settle()
  }
  return { page, kit, frame, step, until, part, finish, mod, status, openFixture, inspect, ask, pages, view, focused, surface, toScreen, settle, press }
}

/** A frame or area `{x, y, width, height}` as its corners `[left, top, right, bottom]`. */
export const cornersOf = (frame) => (frame ? [frame.x, frame.y, frame.x + frame.width, frame.y + frame.height] : undefined)

/** A thread, field or link as the engine reads it, with its `frame` also as corners (`rect`) and a text markup's `areas` as `rects`. */
export const withCorners = (item) => ({ ...item, rect: cornersOf(item.frame), ...(item.areas ? { rects: item.areas.map(cornersOf) } : {}) })
