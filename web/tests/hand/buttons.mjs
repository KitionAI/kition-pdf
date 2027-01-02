// The ribbon's buttons by hand, in the Chinese editor: node tests/hand/buttons.mjs [chromium|webkit] [asks|answers|names]
// asks: a button that can do nothing without a value asks for it, in the editor's own words (a watermark, the passwords, the
// tab order, a field's properties, filled in with how they are), and marking for redaction is a drag over the page.
// answers: a check and a count tell the person what they found, a button with nothing to do says so, going to a comment goes
// there, and the commands that only answer an agent are neither on the ribbon nor among the commands a person searches.
// names: every button of every tab is pressed: none fails for want of a value, and every dialog is in Chinese, its choices too.
// Real pointer and keys; a choice of a native list is picked with selectOption. Prints PASS or FAIL per step.
import { COUNTRIES, NOTE, handPdf } from './fixture.mjs'
import { openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const only = process.argv[3]
const hand = await openHand('hand-buttons', which, { query: 'locale=zh-CN' })
const { page, kit, frame, step, until, part, finish, mod, openFixture, ask, toScreen, settle } = hand
await page.setViewportSize({ width: 1900, height: 1000 })
page.setDefaultTimeout(15_000)

const segment = (name, body) => (!only || only === name ? part(name, body) : undefined)
const button = (command) => kit.getByTestId(`pdf-cmd-${command}`).first()
const dialog = () => kit.getByTestId('pdf-params-dialog')
const run = () => kit.getByTestId('command-dialog-run')
const answer = () => kit.getByTestId('pdf-answer')
const notices = () => frame().evaluate(() => [...document.querySelectorAll('.kui-toast')].map((toast) => toast.innerText.replace(/\s+/g, ' ').trim()))
const clear = async () => {
  for (let i = 0; i < 2; i += 1) await page.keyboard.press('Escape')
  for (const close of await kit.locator('.kui-toast button').all()) await close.click({ timeout: 500 }).catch(() => undefined)
  await until(async () => (await notices()).length === 0 && (await kit.getByRole('dialog').count()) === 0, 30)
}
const tab = async (id) => {
  await clear()
  await kit.getByTestId(`ribbon-tab-${id}`).click()
}
/** Presses `command`'s button and waits for its dialog. */
const openForm = async (command) => {
  await clear()
  await button(command).click()
  await dialog().waitFor()
}
const write = async (into, text) => {
  await into.click()
  await page.keyboard.press(`${mod}+a`)
  await page.keyboard.type(text)
}
const type = (field, text) => write(kit.locator(`#param-${field}`), text)
const closed = () => until(async () => (await dialog().count()) === 0, 80)
const security = async () => (await ask('file.properties')).facts.find(({ label }) => label === 'Security').value
const pageText = async (n) => JSON.stringify(await ask('text.extract', { pages: [n] }))

try {
  await openFixture(handPdf())

  await segment('asks', async () => {
    await tab('document')
    await openForm('file.setWatermark')
    await step('a watermark asks for its text first, and does nothing without one', (await kit.locator('#param-text').inputValue()) === '' && (await run().isDisabled()))
    await type('text', 'Draft')
    await run().click()
    await closed()
    await step('the watermark is on every page', (await pageText(1)).includes('Draft') && (await pageText(8)).includes('Draft'))

    await openForm('file.protect')
    await step('the limits show with the password that protects them', (await kit.locator('#param-printing').count()) === 0 && (await run().isDisabled()))
    await type('openPassword', 'aurora-1')
    await step('a password is not shown as it is typed', (await kit.locator('#param-openPassword').getAttribute('type')) === 'password')
    await write(kit.getByTestId('pdf-param-again-openPassword'), 'aurora-2')
    await run().click()
    const error = await kit.getByTestId('pdf-param-error-openPassword').textContent()
    await step('a password typed differently the second time is refused, and the document stays open to all', /密码/.test(error) && (await security()) === 'None', error)
    await write(kit.getByTestId('pdf-param-again-openPassword'), 'aurora-1')
    await run().click()
    await closed()
    await step('the same password twice protects the document', (await dialog().count()) === 0 && (await security()) === 'Encrypted', await security())

    // A field above page 2's other one, and after it among what the page holds.
    await ask('form.addField', { kind: 'text', page: 2, name: 'above', frame: { x: 380, y: 20, width: 100, height: 20 } })
    const order = async () => {
      const at = Object.fromEntries((await ask('form.listFields')).fields.map(({ name, widgets }) => [name, widgets[0].tab]))
      return at.above < at.observer ? 'by rows' : 'as added'
    }
    const added = await order()
    await tab('forms')
    await openForm('form.setTabOrder')
    await step('the tab order is chosen from the orders there are', (await kit.locator('#param-order option').count()) === 4 && (await kit.locator('#param-pages').inputValue()) === '')
    await run().click()
    await closed()
    await step('the tab order is set', (await dialog().count()) === 0 && !(await notices()).some((text) => /失败/.test(text)), JSON.stringify(await notices()))
    await step('the fields follow one another by the order chosen', added === 'as added' && (await order()) === 'by rows', `${added}, then ${await order()}`)

    await openForm('form.setProps')
    const fields = async () => (await ask('form.listFields')).fields
    const before = (await fields()).find(({ name }) => name === 'country')
    const names = await kit.locator('#param-field option').allTextContents()
    await step('the fields are chosen by their names and pages', names.length === (await fields()).length && names.some((name) => name.includes('Country of residence') && name.includes('第 4 页')), JSON.stringify(names))
    await kit.locator('#param-field').selectOption({ label: names.find((name) => name.includes('Country of residence')) })
    const shown = { label: await kit.locator('#param-label').inputValue(), options: await kit.locator('#param-options').inputValue() }
    await step('the form shows how the chosen field is', shown.label === 'Country of residence' && shown.options === COUNTRIES.map(([, name]) => name).join(', ') && (await run().isDisabled()), JSON.stringify(shown))
    await type('label', 'Country of birth')
    await run().click()
    await closed()
    const after = (await fields()).find(({ name }) => name === 'country')
    // (A field's appearance is drawn again with its properties.)
    const kept = ({ label: _label, widgets: _widgets, ...rest } = {}) => JSON.stringify(rest)
    await step('only what was changed is changed', after?.label === 'Country of birth' && kept(after) === kept(before), `${kept(before)} ${kept(after)}`)

    await tab('protect')
    await button('redaction.mark').click()
    await step('marking for redaction says what to do', /拖/.test(await kit.getByTestId('pdf-fill-bar').textContent()), await kit.getByTestId('pdf-fill-bar').textContent())
    const marks = async () => (await ask('comment.list')).threads.filter((thread) => JSON.stringify(thread).includes('"redaction"'))
    const [from, to] = [await toScreen(0, 72, 110), await toScreen(0, 300, 170)]
    await page.mouse.move(from.x, from.y)
    await page.mouse.down()
    await page.mouse.move((from.x + to.x) / 2, (from.y + to.y) / 2, { steps: 6 })
    await page.mouse.move(to.x, to.y, { steps: 6 })
    await page.mouse.up()
    await until(async () => (await marks()).length === 1)
    await step('a drag over the page marks the box', (await marks()).length === 1, JSON.stringify(await marks()))
    await page.keyboard.press('Escape')
    await step('Escape ends it', await until(async () => (await kit.getByTestId('pdf-fill-bar').count()) === 0, 20))
  })

  if (!only) await openFixture(handPdf())

  await segment('answers', async () => {
    const told = async (command) => {
      await clear()
      await button(command).click()
      await until(async () => (await answer().count()) > 0 || (await notices()).length > 0)
      const text = (await answer().count()) ? await answer().innerText() : (await notices()).join(' ')
      return { text, rows: await answer().locator('dt').allTextContents() }
    }
    await tab('document')
    for (const [command, name, known] of [['accessibility.check', 'the accessibility check', '标题'], ['pdfa.verify', 'the PDF/A check', 'Helvetica'], ['file.auditSpace', 'the count of the space used', 'KB']]) {
      const { text, rows } = await told(command)
      await step(`${name} tells what it found`, rows.length > 0 && text.includes(known) && /[\u4e00-\u9fff]/.test(text), text.replace(/\s+/g, ' ').slice(0, 300))
    }
    const hidden = await told('file.getHiddenInfo')
    await step('hidden information is told by kind and count', hidden.rows.some((row) => /批注/.test(row)), hidden.text.replace(/\s+/g, ' '))
    await tab('protect')
    await step('a document without signatures is said to have none', /没有签名/.test((await told('signature.list')).text), (await told('signature.list')).text)
    await tab('edit')
    const links = await told('link.removeAll')
    await step('with no links to remove it says so, and that is no failure', /没有/.test(links.text) && !/失败|there are/.test(links.text), links.text)
    await tab('pages')
    const headings = await told('bookmark.addFromStructure')
    await step('with no headings to make bookmarks of it says so', /标题/.test(headings.text) && !/失败|tagged/.test(headings.text), headings.text)
    await tab('comment')
    await button('comment.next').click()
    await until(async () => /6/.test(await kit.getByTestId('pdf-status').textContent()))
    await step('Next comment goes to the comment', /6/.test(await kit.getByTestId('pdf-status').textContent()), `${await kit.getByTestId('pdf-status').textContent()}, on page ${NOTE.page}`)

    // What only an agent reads.
    const agents = ['text.extract', 'text.listLines', 'form.listFields', 'link.list', 'bookmark.list', 'content.list', 'comment.list', 'action.list', 'file.listRevisions', 'file.inspect', 'measure.list', 'object.list', 'page.render']
    const met = []
    for (const id of ['comment', 'edit', 'pages', 'forms', 'protect', 'document']) {
      await tab(id)
      for (const command of agents) if (await kit.getByTestId(`pdf-cmd-${command}`).count()) met.push(`${id}: ${command}`)
    }
    await step('the lists an agent reads are not on the ribbon', met.length === 0, met.join(', '))
    await clear()
    await page.keyboard.press(`${mod}+Shift+P`)
    await kit.getByTestId('pdf-palette-field').waitFor()
    const searched = []
    for (const id of agents) {
      await write(kit.getByTestId('pdf-palette-field'), id)
      await settle(60)
      const found = await kit.getByTestId('pdf-palette-item').evaluateAll((rows) => rows.map((row) => row.getAttribute('data-command')))
      if (found.includes(id)) searched.push(id)
    }
    await write(kit.getByTestId('pdf-palette-field'), 'file.setWatermark')
    await step('nor among the commands a person searches', searched.length === 0 && await until(async () => (await kit.getByTestId('pdf-palette-item').count()) > 0, 20), searched.join(', '))
    await clear()
    // The same editor drawn with menus instead of the ribbon.
    const drawn = await page.context().newPage()
    await drawn.setViewportSize({ width: 1900, height: 1000 })
    await drawn.goto(`${new URL(page.url()).origin}/dev.html?locale=zh-CN&modes=menus`)
    const menus = drawn.frameLocator('#kit')
    const held = {}
    for (const id of ['comment', 'edit', 'pages', 'forms', 'protect', 'document']) {
      await menus.getByTestId(`ribbon-tab-${id}`).click({ timeout: 90_000 })
      await menus.locator('.kui-popover [data-testid^="pdf-cmd-"]').first().waitFor()
      held[id] = await menus.locator('.kui-popover [data-testid^="pdf-cmd-"]').evaluateAll((rows) => rows.map((row) => row.getAttribute('data-testid').slice('pdf-cmd-'.length)))
      await menus.getByTestId(`ribbon-tab-${id}`).click()
    }
    const inMenus = Object.values(held).flat()
    await step('nor in the menus', (await menus.locator('.kui-app').getAttribute('data-mode')) === 'menus' && Object.values(held).every((list) => list.length > 0) && !agents.some((id) => inMenus.includes(id)), `${Object.entries(held).map(([id, list]) => `${id} ${list.length}`).join(', ')}; ${agents.filter((id) => inMenus.includes(id)).join(', ')}`)
    await drawn.close()
    await step('an agent has them as before', (await ask('link.list')).links?.length === 0 && (await ask('form.listFields')).fields?.length > 0 && (await pageText(1)).includes('Page 1 heading'))
  })

  if (!only || only === 'names') await openFixture(handPdf({ marks: true, outline: true }))

  await segment('names', async () => {
    // Names that are the same in every language, what a person wrote in this document, and sizes.
    const same = /JavaScript|NeedAppearances|Helvetica(-Bold)?|PDF\/A(-\d\w)?|PDF|Word|HTML|RTF|JPEG|PNG|TIFF|Times|Courier|\b(KB|MB|dpi|mm|cm|pt|in|ft|yd|mi|km|m|URL|OCR|Tab|FOIA|RGB|CMYK|Device\w+|XMP|ID)\b|\b[IVXivx]+\b|\b[A-Ca-c]\b/g
    const wrote = /\d+\.\d+ A quiet .*|Country of residence|aurora|Norway|Iceland|Finland|city|country|subscribe|observer|size|City|Size|Subscribe|Observer|Page \d+ heading|Part one|Part two|Chapter \d|Appendix|https?:\S+|display|#[0-9A-F]{6}|en-US|zh-CN/gi
    const english = (text) => /[a-z]{2}/i.test(text.replace(wrote, '').replace(same, ''))
    const bad = { failed: [], english: [] }
    let pressed = 0
    for (const id of ['home', 'comment', 'edit', 'pages', 'forms', 'protect', 'document']) {
      await tab(id)
      // The commands that act on a comment are there once one is chosen.
      const choose = async () => {
        await button('comment.next').click()
        return until(() => button('comment.reply').isEnabled(), 30)
      }
      if (id === 'comment') await choose()
      const commands = await kit.locator('[data-testid^="pdf-cmd-"]').evaluateAll((buttons) => [...new Set(buttons.filter((one) => one.getBoundingClientRect().width > 0 && !one.disabled).map((one) => one.getAttribute('data-testid').slice('pdf-cmd-'.length)))])
      for (const command of commands.filter((one) => !/^(file\.(print|export|compare|compareMark)|edit\.(undo|redo))$/.test(one))) {
        await tab(id)
        const one = button(command)
        const name = (await one.getAttribute('aria-label')) || (await one.innerText())
        if (english(name)) bad.english.push(`${command}: ${name}`)
        if (await one.isDisabled() && !(id === 'comment' && await choose() && await one.isEnabled())) continue
        await one.click()
        pressed += 1
        await until(async () => (await notices()).length > 0 || (await kit.getByRole('dialog').count()) > 0, 8)
        const failed = (await notices()).filter((text) => /失败|error|invalid|missing/i.test(text) || english(text))
        if (failed.length) bad.failed.push(`${command}: ${failed.join(' ')}`)
        const more = kit.getByTestId('pdf-params-more-trigger')
        if (await more.count()) await more.click()
        const shown = await kit.getByRole('dialog').evaluateAll((dialogs) => dialogs.flatMap((dialog) => {
          // Dates as they will be written, and languages by the names they have themselves.
          const own = new Set([...dialog.querySelectorAll('#param-format option, #param-language option')].map((option) => option.textContent))
          return [
            ...dialog.innerText.split('\n'),
            ...[...dialog.querySelectorAll('option')].map((option) => option.textContent),
            ...[...dialog.querySelectorAll('[placeholder],[aria-label],[title]')].flatMap((item) => [item.getAttribute('placeholder'), item.getAttribute('aria-label'), item.getAttribute('title')]),
          ].filter((text) => text && !own.has(text))
        }))
        const words = [...new Set(shown.map((text) => text.trim()))].filter(english)
        if (words.length) bad.english.push(`${command}: ${words.join(' | ')}`)
        if (await kit.getByRole('dialog').count()) await clear()
        else if (await kit.getByTestId('pdf-undo').isEnabled().catch(() => false)) await page.keyboard.press(`${mod}+z`)
      }
    }
    await step('no button fails for want of a value', pressed > 50 && bad.failed.length === 0, `${pressed} pressed${bad.failed.length ? `; ${bad.failed.join('; ')}` : ''}`)
    await step('every button, field and choice has a Chinese name', bad.english.length === 0, bad.english.join('; '))
  })
} finally {
  await finish()
}
