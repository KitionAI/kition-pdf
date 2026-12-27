// The form fields panel and the parameters dialog by hand:
// node tests/hand/fields-panel.mjs [chromium|webkit]
// The panel draws each field for its type: a drop-down lists its options by name, radio buttons are
// a group, labels are the fields' labels with their type and whether they are required; a
// value an undo takes back shows in its box. The parameters dialog names its fields as people
// do, takes pages as 3 and 2-4 and starts on the current page; a value it cannot use is refused at
// its field, and a command that fails keeps the dialog and what was typed, the error under the
// field it names. In Chinese the Comments tab and the dialog's fields are Chinese; a click on that
// tab chooses it with its commands in it, whatever the engine is asked for later and has not answered.
// Real pointer and keys; a drop-down's option is picked with selectOption (a native list's popup is
// the browser's own). Prints PASS or FAIL per step.
import { COUNTRIES, PAGES, SIZES, handPdf } from './fixture.mjs'
import { FILE, openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-fields', which)
const { page, kit, step, until, part, finish, mod, status, openFixture, ask, focused, press } = hand

const fields = async () => (await ask('form.listFields')).fields ?? []
const value = async (name) => (await fields()).find((item) => item.name === name)?.value ?? null
/** The first line of page `n`'s text: its heading says which page it was. */
const heading = async (n) => /Page (\d+) heading/.exec(JSON.stringify(await ask('text.extract', { pages: [n] })))?.[1] ?? null
const dialog = () => kit.getByTestId('pdf-params-dialog')

/**
 * Runs in the editor's frame before it loads. The list of commands comes with the answer to the
 * open, as the pages do, so a tab has its commands from the first picture. The engine answers one
 * request at a time (after waiting for fonts, if any are on their way), and a list asked for after
 * the open may come late on a busy machine: here it always does, when the test calls
 * `letCommandsCome()`, and no tab may wait for it. `tabEvents` keeps what the pointer and the
 * focus did and how the tabs changed, each with its time, for a step that fails.
 */
function holdCommands() {
  const events = []
  window.tabEvents = events
  const note = (what) => events.push(`${Math.round(performance.now())} ms ${what}`)
  const named = (node) => (node instanceof Element ? node.closest('[data-testid]')?.getAttribute('data-testid') ?? node.tagName : 'the window')
  for (const type of ['pointerdown', 'pointerup', 'pointercancel', 'click', 'focusin']) window.addEventListener(type, (event) => note(`${type} on ${named(event.target)}`), true)
  const holdsTabs = (node) => node instanceof Element && (node.matches('.kui-ribbon-tab') || node.querySelector('.kui-ribbon-tab') !== null)
  new MutationObserver((changes) => {
    for (const { type, target, attributeName, addedNodes, removedNodes } of changes) {
      if (type === 'attributes') {
        if (target.matches('.kui-ribbon-tab')) note(`${named(target)} ${attributeName}=${target.getAttribute(attributeName)}`)
        continue
      }
      for (const node of removedNodes) if (holdsTabs(node)) note(`tabs taken off: ${named(node)}`)
      for (const node of addedNodes) if (holdsTabs(node)) note(`tabs drawn: ${named(node)}`)
    }
  }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['aria-selected', 'hidden'] })
  const held = []
  let asked = 0
  let answered = 0
  let holding = true
  const OriginalWorker = window.Worker
  window.Worker = class extends OriginalWorker {
    postMessage(message, ...rest) {
      if (!holding || message?.request?.method !== 'commands') return super.postMessage(message, ...rest)
      asked += 1
      const heard = ({ data }) => {
        if (data?.id !== message.id) return
        this.removeEventListener('message', heard)
        if (data.ok) answered += 1
      }
      this.addEventListener('message', heard)
      held.push(() => super.postMessage(message, ...rest))
    }
  }
  window.heldCommands = () => held.length
  /** Whether every list held back was let go and has come. */
  window.commandsCame = () => held.length === 0 && asked > 0 && answered === asked
  window.letCommandsCome = () => {
    holding = false
    note('the commands come')
    for (const send of held.splice(0)) send()
  }
}

try {
  await openFixture()

  await part('field list', async () => {
    await kit.getByTestId('pdf-panel-fields').click()
    const country = kit.getByTestId('pdf-field-country')
    await country.waitFor({ timeout: 10_000 })
    const options = await country.locator('option').allTextContents()
    await step('a drop-down lists its options by name', await country.evaluate((element) => element.tagName === 'SELECT') && COUNTRIES.every(([, label]) => options.includes(label)), JSON.stringify(options))
    await step('a field shows its label, its type and whether it is required', (await kit.getByTestId('pdf-field-row-country').textContent()).includes('Country of residence') && (await kit.getByTestId('pdf-field-kind-country').textContent()) === 'Drop-down' && (await kit.getByTestId('pdf-field-kind-city').textContent()).includes('Required'), `${await kit.getByTestId('pdf-field-kind-country').textContent()} / ${await kit.getByTestId('pdf-field-kind-city').textContent()}`)
    await country.selectOption({ label: 'Iceland' })
    await until(async () => (await value('country')) === 'IS', 60)
    await step('picking a drop-down\'s option fills it (by its export value)', (await value('country')) === 'IS', String(await value('country')))
    const radios = kit.getByTestId('pdf-field-size').locator('input[type="radio"]')
    await step('radio buttons are a group of their options', (await radios.count()) === SIZES.length, String(await radios.count()))
    await kit.getByTestId('pdf-field-size').getByText('M', { exact: true }).click()
    await until(async () => (await value('size')) === 'M', 60)
    await step('a radio button fills its group', (await value('size')) === 'M', String(await value('size')))
    await kit.getByTestId('pdf-field-subscribe').click()
    await until(async () => (await value('subscribe')) === true, 60)
    await step('a check box fills', (await value('subscribe')) === true)
  })

  await part('box after undo', async () => {
    const city = kit.getByTestId('pdf-field-city')
    await city.click()
    await page.keyboard.type('Oslo')
    await page.keyboard.press('Enter')
    await until(async () => (await value('city')) === 'Oslo', 60)
    await step('(setup) the city is filled', (await value('city')) === 'Oslo')
    await until(async () => kit.getByTestId('pdf-undo').isEnabled(), 40)
    await page.keyboard.press(`${mod}+z`)
    await until(async () => !(await value('city')), 60)
    await until(async () => (await kit.getByTestId('pdf-field-city').inputValue()) === '', 40)
    await step('after an undo the box shows the field\'s value again', !(await value('city')) && (await kit.getByTestId('pdf-field-city').inputValue()) === '', `engine ${JSON.stringify(await value('city'))}, box ${JSON.stringify(await kit.getByTestId('pdf-field-city').inputValue())}`)
    await kit.getByTestId('pdf-panel-pages').click()
  })

  await part('dialog fields', async () => {
    await press('End')
    await until(async () => (await status()) === `Page ${PAGES} of ${PAGES}`, 30)
    await press('Home')
    await kit.getByTestId('ribbon-tab-pages').click()
    const move = kit.getByTestId('pdf-cmd-page.move')
    await move.click()
    await dialog().waitFor({ timeout: 10_000 })
    const pagesField = kit.locator('#param-pages')
    await step('the pages field starts on the current page, without brackets', (await pagesField.inputValue()) === '1', await pagesField.inputValue())
    const labels = await dialog().locator('label').allTextContents()
    await step('the fields have people\'s names', labels.some((text) => text.startsWith('Pages')) && labels.some((text) => text.startsWith('To')), JSON.stringify(labels))
    // Something that is no page: refused at the field, before anything runs; the rest is kept.
    await pagesField.click()
    await page.keyboard.press(`${mod}+a`)
    await page.keyboard.type('three')
    await kit.locator('#param-to').click()
    await page.keyboard.type('1')
    await kit.getByTestId('command-dialog-run').click()
    await kit.getByTestId('pdf-param-error-pages').waitFor({ timeout: 5000 })
    await step('a value that is no list of pages is refused at its field, the dialog stays', (await dialog().count()) === 1 && (await kit.locator('#param-to').inputValue()) === '1')
    // A page the document does not have: the command fails, and the dialog keeps what was typed.
    await pagesField.click()
    await page.keyboard.press(`${mod}+a`)
    await page.keyboard.type('99')
    await kit.getByTestId('command-dialog-run').click()
    const failed = await until(async () => (await kit.getByTestId('pdf-param-error-pages').count()) + (await kit.getByTestId('pdf-param-failure').count()) > 0 && (await kit.getByTestId('pdf-param-error-pages').textContent().catch(() => '')) !== 'Type page numbers such as 3, or 3, 5, or 2-4', 60)
    const message = (await kit.getByTestId('pdf-param-error-pages').textContent().catch(() => '')) || (await kit.getByTestId('pdf-param-failure').textContent().catch(() => ''))
    await step('a command that fails keeps the dialog and what was typed, and says why', failed && (await dialog().count()) === 1 && (await pagesField.inputValue()) === '99' && (await kit.locator('#param-to').inputValue()) === '1', message)
    // 3 moves page 3 to the front.
    await pagesField.click()
    await page.keyboard.press(`${mod}+a`)
    await page.keyboard.type('3')
    await kit.getByTestId('command-dialog-run').click()
    await until(async () => (await dialog().count()) === 0, 60)
    await until(async () => (await heading(1)) === '3', 60)
    await step('pages typed as 3 moves page 3 to the front', (await heading(1)) === '3' && (await heading(2)) === '1', `${await heading(1)}, ${await heading(2)}`)
    await until(async () => (await focused()) === 'pages', 20)
    await step('after the dialog ran, the pages have the keyboard', (await focused()) === 'pages', await focused())
    // 2-4: a range.
    await move.click()
    await dialog().waitFor({ timeout: 10_000 })
    await pagesField.click()
    await page.keyboard.press(`${mod}+a`)
    await page.keyboard.type('6-8')
    await kit.locator('#param-to').click()
    await page.keyboard.type('1')
    await page.keyboard.press('Enter')
    await until(async () => (await dialog().count()) === 0, 60)
    await until(async () => (await heading(1)) === '6', 60)
    await step('pages typed as 6-8 move three pages', (await heading(1)) === '6' && (await heading(2)) === '7' && (await heading(3)) === '8', `${await heading(1)}, ${await heading(2)}, ${await heading(3)}`)
    await kit.getByTestId('ribbon-tab-home').click()
  })

  await part('Chinese labels', async () => {
    // The same file in Chinese, in a second tab of the same browser.
    const zh = await page.context().newPage()
    await zh.addInitScript(holdCommands)
    await zh.goto(page.url().replace(/\?.*$/, '?locale=zh-CN'))
    await zh.waitForFunction(() => document.getElementById('status')?.textContent?.includes(' open in '), null, { timeout: 90_000 })
    await zh.setInputFiles('#file', { name: FILE, mimeType: 'application/pdf', buffer: handPdf() })
    await zh.waitForFunction((name) => document.getElementById('status')?.textContent?.includes(`${name} open in`), FILE, { timeout: 90_000 })
    const kitZh = zh.frameLocator('#kit')
    await kitZh.getByTestId('pdf-status').waitFor({ timeout: 30_000 })
    const inFrame = (read) => zh.frames().find((frame) => frame !== zh.mainFrame()).evaluate(read)
    const commandButtons = () => inFrame(() => [...document.querySelectorAll('[data-testid^="pdf-cmd-comment"]')].map((button) => button.getAttribute('data-testid')))
    const tabEvents = async () => (await inFrame(() => window.tabEvents)).slice(-40).join('; ')
    const chosen = kitZh.getByTestId('ribbon-tab-comment')
    const asked = await until(async () => (await inFrame(() => window.heldCommands())) > 0)
    const first = await kitZh.getByTestId('ribbon-tab-home').getAttribute('aria-selected')
    await step('(setup) the Home tab is chosen, and a list of commands asked for after the open is not answered', asked && first === 'true', `asked ${asked}, Home aria-selected ${first}`, zh)
    await chosen.click()
    await zh.waitForTimeout(500)
    const selected = await chosen.getAttribute('aria-selected')
    const early = await commandButtons()
    await step('a click chooses the Comments tab, and its commands are in it without that list', selected === 'true' && early.length > 0, selected === 'true' && early.length > 0 ? '' : `aria-selected ${selected}, ${early.length} commands; ${await tabEvents()}`, zh)
    await inFrame(() => window.letCommandsCome())
    const came = await until(async () => inFrame(() => window.commandsCame()))
    // What the editor makes of the list is drawn a moment after it came.
    await zh.waitForTimeout(500)
    const after = await commandButtons()
    const stay = came && (await chosen.getAttribute('aria-selected')) === 'true' && after.join() === early.join()
    await step('the commands stay in the chosen tab when that list has come', stay, stay ? '' : `came ${came}; ${early.join()}, then ${after.join()}; ${await tabEvents()}`, zh)
    const english = ['List comments', 'New Comment', 'Resolve a comment', "Set a comment's review state", 'Mark a comment with a checkmark', 'Lock a comment', 'Reply to a comment', 'Edit a comment', 'Delete a comment', 'Preview image signature layers']
    const shown = await inFrame(() => [...document.querySelectorAll('[data-testid^="pdf-cmd-comment"]')].map((button) => `${button.getAttribute('aria-label') ?? ''} ${button.getAttribute('title') ?? ''} ${button.textContent ?? ''}`))
    await step('the Comments tab\'s commands are Chinese', shown.length > 0 && !shown.some((text) => english.some((title) => text.includes(title))), JSON.stringify(shown.slice(0, 12)), zh)
    await kitZh.getByTestId('ribbon-tab-home').click()
    // The parameters dialog of a sticky note is under the Comment group's More (Sticky Note is the note tool).
    await kitZh.getByTestId('pdf-comment-more').click()
    await kitZh.getByTestId('pdf-note-dialog').click()
    await kitZh.getByTestId('pdf-params-dialog').waitFor({ timeout: 10_000 })
    const labels = (await kitZh.getByTestId('pdf-params-dialog').locator('label').allTextContents()).map((text) => text.replace(/\s*\*$/, '').trim())
    await step('the dialog\'s fields are named in Chinese, not by their parameters', labels.includes('位置') && labels.includes('内容') && labels.includes('页面') && !labels.some((text) => /^(at|body|page|type)$/.test(text)), JSON.stringify(labels), zh)
    await zh.close()
  })
} catch (error) {
  await step('ran to the end', false, error instanceof Error ? error.message.split('\n').slice(0, 6).join(' / ') : String(error))
}
await finish()
