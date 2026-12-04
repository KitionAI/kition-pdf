// The editor saves on its own:
// node tests/hand/autosave.mjs [chromium|webkit]
// On the hand fixture's form (page 4). A person fills the text field "city", typing a word key by
// key and leaving it with Tab: about a second later the file is saved through the host without
// Save and without a notice, the top bar says Saved, and the burst of typing is one save and one
// incremental revision of the file (a field is filled as it lets go, not per key). Then a check box
// ticked and the text field typed into for longer than the wait: the check box saves meanwhile,
// the field keeps the keyboard and what was typed, and Enter fills it with one more save. Real
// pointer and keys; the saves are read from the host's file. Prints PASS or FAIL per step.
import { FILE, openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const hand = await openHand('hand-autosave', which, { autosave: true })
const { page, kit, step, until, part, finish, mod, status, openFixture, ask, focused, toScreen, settle, press } = hand

const value = async (name) => ((await ask('form.listFields')).fields ?? []).find((item) => item.name === name)?.value ?? null
/** The host's copy of the file: its version and how many revisions it holds (one `%%EOF` each). */
const stored = () => page.evaluate((name) => {
  const file = window.devHost.files.get(name)
  if (!file) return { version: 0, revisions: 0 }
  const text = new TextDecoder('latin1').decode(new Uint8Array(file.bytes))
  return { version: file.version, revisions: text.split('%%EOF').length - 1 }
}, FILE)
const local = ([x0, y0, x1, y1]) => [x0, 792 - y1, x1, 792 - y0]
const middle = (rect) => [(rect[0] + rect[2]) / 2, (rect[1] + rect[3]) / 2]
const CITY = local([380, 712, 540, 734])
const SUBSCRIBE = local([380, 656, 392, 668])
const click = async (rect) => {
  const p = await toScreen(3, ...middle(rect))
  await page.mouse.click(p.x, p.y)
  await settle(150)
}
const saveState = () => kit.getByTestId('pdf-save-state').getAttribute('data-state', { timeout: 500 }).catch(() => null)

try {
  await openFixture()
  await kit.getByTestId('pdf-page-field').click()
  await page.keyboard.press(`${mod}+a`)
  await page.keyboard.type('4')
  await press('Enter')
  await press(`${mod}+0`)
  await until(async () => (await status()) === 'Page 4 of 8', 40)

  await part('a typed field saves on its own', async () => {
    await step('nothing unsaved to start with', await until(async () => (await kit.getByTestId('pdf-save').count()) === 0, 100))
    const before = await stored()
    await click(CITY)
    await page.keyboard.type('Oslo harbour', { delay: 60 })
    await step('typing saves nothing while the field has the keyboard', (await stored()).version === before.version)
    const left = Date.now()
    await page.keyboard.press('Tab')
    await until(async () => (await value('city')) === 'Oslo harbour', 60)
    await step('Tab fills the field', (await value('city')) === 'Oslo harbour', String(await value('city')))
    const saved = await until(async () => (await stored()).version > before.version, 60)
    const waited = Date.now() - left
    await step('the field saves without Save', saved, JSON.stringify([before, await stored()]))
    await step('it waits about a second after the change', waited >= 800, `${waited} ms`)
    await page.waitForTimeout(2000)
    const after = await stored()
    console.log(`autosave: typing "Oslo harbour" and Tab -> ${after.version - before.version} save(s), ${after.revisions - before.revisions} new revision(s) of the file`)
    await step('the burst of typing is one save and one incremental revision', after.version === before.version + 1 && after.revisions === before.revisions + 1, JSON.stringify([before, after]))
    await step('the top bar says Saved, with no Save button', (await saveState()) === 'saved' && (await kit.getByTestId('pdf-save').count()) === 0, String(await saveState()))
    await step('no notice for a save the person did not ask for', (await kit.locator('.kui-toast').count()) === 0)
  })

  await part('a save while a field is typed into', async () => {
    const before = await stored()
    await click(SUBSCRIBE)
    await until(async () => (await value('subscribe')) === true, 60)
    await click(CITY)
    await page.keyboard.press('End')
    // Longer than the wait: the check box saves while the field has the keyboard.
    await page.keyboard.type(', pier 4', { delay: 250 })
    await until(async () => (await stored()).version > before.version, 40)
    await step('the check box saves while the field is typed into', (await stored()).version === before.version + 1, JSON.stringify([before, await stored()]))
    await step('the field keeps the keyboard and what was typed', (await focused()) === 'pdf-page-field-city' && (await kit.getByTestId('pdf-page-field-city').inputValue()) === 'Oslo harbour, pier 4', `${await focused()} ${await kit.getByTestId('pdf-page-field-city').inputValue()}`)
    await step('the typing is not filled before it lets go', (await value('city')) === 'Oslo harbour', String(await value('city')))
    await page.keyboard.press('Enter')
    await until(async () => (await value('city')) === 'Oslo harbour, pier 4', 60)
    await until(async () => (await stored()).version > before.version + 1, 60)
    await page.waitForTimeout(2000)
    const after = await stored()
    console.log(`autosave: a check box, then ", pier 4" typed over 2 s and Enter -> ${after.version - before.version} save(s), ${after.revisions - before.revisions} new revision(s)`)
    await step('Enter fills the field with one more save', after.version === before.version + 2 && after.revisions === before.revisions + 2 && (await value('city')) === 'Oslo harbour, pier 4', JSON.stringify([before, after]))
  })
} finally {
  await finish()
}
