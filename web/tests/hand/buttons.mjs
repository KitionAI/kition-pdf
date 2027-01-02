// The ribbon's buttons by hand, in the Chinese editor: node tests/hand/buttons.mjs [chromium|webkit] [asks]
// asks: a button that can do nothing without a value asks for it, in the editor's own words (a watermark, the passwords, the
// tab order, a field's properties, filled in with how they are), and marking for redaction is a drag over the page.
// Real pointer and keys; a choice of a native list is picked with selectOption. Prints PASS or FAIL per step.
import { COUNTRIES, handPdf } from './fixture.mjs'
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

    await tab('forms')
    await openForm('form.setTabOrder')
    await step('the tab order is chosen from the orders there are', (await kit.locator('#param-order option').count()) === 4 && (await kit.locator('#param-pages').inputValue()) === '')
    await run().click()
    await closed()
    await step('the tab order is set', (await dialog().count()) === 0 && !(await notices()).some((text) => /失败/.test(text)), JSON.stringify(await notices()))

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

} finally {
  await finish()
}
