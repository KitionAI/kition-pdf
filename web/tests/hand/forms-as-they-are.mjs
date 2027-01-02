// The forms of the editor's buttons by hand, in the Chinese editor: node tests/hand/forms-as-they-are.mjs [chromium|webkit] [forms|unread]
// forms: a form of something that is there shows how it is, its place too, or says that it does not know; only what is
// changed is sent, and a paragraph that gets another font stays bold; a value that is emptied is sent as none or refused at
// its field. A link, an added text and a picture are moved by dragging their new place on their own page, and a drag on
// another page turns to it; a link goes to an address or to a page, never both; lists are whole however long the
// document's are. A document without hidden information that still holds an earlier version says so, and drops it; words
// deleted and not saved yet are told too, and are not in the file saved after hidden information was removed. A font that
// does not say whether it is bold is not exchanged before the person says it. Nobody is sent to a removal that is refused.
// unread: what could not be read, in a damaged file or for a failure, is told as that and never as nothing being there; what
// was read of it is there.
// Real pointer and keys; a choice of a native list is picked with selectOption. Prints PASS or FAIL per step.
import { constants, inflateSync } from 'node:zlib'
import { handPdf } from './fixture.mjs'
import { cornersOf, openHand } from './harness.mjs'

const which = process.argv[2] ?? 'chromium'
const only = process.argv[3]
const hand = await openHand('hand-forms-as-they-are', which, { query: 'locale=zh-CN' })
const { page, kit, frame, step, until, part, finish, mod, ask, view, status, toScreen, settle } = hand
await page.setViewportSize({ width: 1900, height: 1000 })
page.setDefaultTimeout(15_000)

const dialog = () => kit.getByTestId('pdf-params-dialog')
const run = () => kit.getByTestId('command-dialog-run')
const field = (name) => kit.locator(`#param-${name}`)
const error = (name) => kit.getByTestId(`pdf-param-error-${name}`)
const optionsOf = (name) => field(name).locator('option').allTextContents()
const button = (command) => kit.getByTestId(`pdf-cmd-${command}`).first()
const notices = () => frame().evaluate(() => [...document.querySelectorAll('.kui-toast')].map((toast) => toast.innerText.replace(/\s+/g, ' ').trim()))
const near = (a, b, slack = 1.5) => a.length === b.length && a.every((value, i) => Math.abs(value - b[i]) <= slack)
const numbers = (text) => text.split(/[\s,，]+/).filter(Boolean).map(Number)
const clear = async () => {
  for (let i = 0; i < 2; i += 1) await page.keyboard.press('Escape')
  for (const close of await kit.locator('.kui-toast button').all()) await close.click({ timeout: 500 }).catch(() => undefined)
  await until(async () => (await notices()).length === 0 && (await kit.getByRole('dialog').count()) === 0, 30)
}
/** Presses `command`'s button on the tab `id` and waits for its form. */
const open = async (id, command) => {
  await clear()
  await kit.getByTestId(`ribbon-tab-${id}`).click()
  await button(command).click()
  await dialog().waitFor()
}
/** Opens `command`'s form from the command palette. */
const search = async (command) => {
  await clear()
  await page.keyboard.press(`${mod}+Shift+P`)
  await write(kit.getByTestId('pdf-palette-field'), command)
  await kit.locator(`[data-testid="pdf-palette-item"][data-command="${command}"]`).click()
  await dialog().waitFor()
}
const write = async (into, text) => {
  await into.click()
  await page.keyboard.press(`${mod}+a`)
  if (text) await page.keyboard.type(text)
  else await page.keyboard.press('Backspace')
}
const choose = async (name, words) => {
  const label = (await optionsOf(name)).find((option) => option.includes(words))
  await field(name).selectOption({ label })
}
const done = async () => {
  await run().click()
  return until(async () => (await dialog().count()) === 0)
}
/** Presses the button that points at the page for `name`, drags over page `index` (0-based), and waits for the form. */
const dragFor = async (name, index, [left, top, right, bottom]) => {
  if (!(await kit.getByTestId(`pdf-param-pick-${name}`).isVisible())) await kit.getByTestId('pdf-params-more-trigger').click()
  await kit.getByTestId(`pdf-param-pick-${name}`).click()
  await kit.getByTestId('pdf-pick-bar').waitFor()
  await settle(600)
  const bar = await kit.getByTestId('pdf-pick-bar').textContent()
  const [from, to] = [await toScreen(index, left, top), await toScreen(index, right, bottom)]
  await page.mouse.move(from.x, from.y)
  await page.mouse.down()
  await page.mouse.move(to.x, to.y, { steps: 10 })
  await page.mouse.up()
  await dialog().waitFor()
  return bar
}
/** The commands the host runs one after another, as one agent's run. */
const setUp = (commands) => page.evaluate((list) => window.devHost.connection().ai.run(list, false, { origin: 'system' }), commands)

/** A PDF of `objects` (the first is its catalog), with what `then` adds to its end as a later version of the file. */
function pdfOf(objects, then = []) {
  let file = '%PDF-1.7\n'
  const write = (list, before) => {
    const at = list.map(([id, body]) => {
      const start = file.length
      file += `${id} 0 obj\n${body}\nendobj\n`
      return [id, start]
    })
    const xref = file.length
    file += `xref\n${before == null ? '0 1\n0000000000 65535 f \n' : ''}${at.map(([id, start]) => `${id} 1\n${String(start).padStart(10, '0')} 00000 n \n`).join('')}`
    file += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R${before == null ? '' : ` /Prev ${before}`} >>\nstartxref\n${xref}\n%%EOF\n`
    return xref
  }
  const first = write(objects.map((body, i) => [i + 1, body]))
  if (then.length) write(then, first)
  return Buffer.from(file, 'latin1')
}
/** The bytes of the file as the host has it, what is compressed in it as well. */
const savedFile = async (name) => {
  const bytes = Buffer.from(await page.evaluate((file) => [...new Uint8Array(window.devHost.files.get(file).bytes)], name))
  const parts = [bytes]
  for (let at = bytes.indexOf('stream'); at >= 0; at = bytes.indexOf('stream', at + 6)) {
    const from = at + (bytes[at + 6] === 13 ? 8 : 7)
    try { parts.push(inflateSync(bytes.subarray(from), { finishFlush: constants.Z_SYNC_FLUSH })) } catch { /* not compressed */ }
  }
  return Buffer.concat(parts).toString('latin1')
}
const words = (text) => `<< /Length ${text.length} >>\nstream\n${text}\nendstream`
const page1 = '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>'
const small = (kids, then) => pdfOf([
  '<< /Type /Catalog /Pages 2 0 R >>',
  `<< /Type /Pages /Kids [${kids}] /Count ${kids.split('R').length - 1} >>`,
  page1,
  words('BT /F1 14 Tf 72 700 Td (The fee is 900 a year.) Tj ET'),
  '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
], then)

/** Opens a file as a person does, whatever page it says it is on. */
const openFile = async (name, buffer) => {
  await clear()
  await page.evaluate(() => { document.getElementById('status').textContent = 'opening' })
  await page.setInputFiles('#file', { name, mimeType: 'application/pdf', buffer })
  await page.waitForFunction((wanted) => document.getElementById('status')?.textContent?.includes(`${wanted} open in`), name, { timeout: 90_000 })
  await until(async () => (await view()) != null)
  await settle(600)
}

try {
  if (only !== 'unread') {
    await openFile('hand.pdf', handPdf({ marks: true, outline: true }))
    await part('a link', async () => {
      const links = async () => (await ask('link.list')).links ?? []
      for (let i = 0; i < 2; i += 1) await page.keyboard.press(`${mod}+PageDown`)
      await open('edit', 'link.edit')
      await choose('link', 'example.org')
      const before = (await links()).find((link) => link.url)
      await step('a link is shown with its address and its place', (await field('url').inputValue()) === before.url && near(cornersOf(frameOf(await field('frame').inputValue())), cornersOf(before.frame)), `${await field('url').inputValue()} ${await field('frame').inputValue()}`)
      await step('what the document does not tell of it is said to be left as it is', (await optionsOf('highlight'))[0] === '保持不变' && (await field('highlight').inputValue()) === '' && (await field('width').getAttribute('placeholder')) === '保持不变', JSON.stringify(await optionsOf('highlight')))
      const bar = await dragFor('frame', 0, [72, 560, 272, 590])
      await step('its new place is dragged on its own page', /第 1 页/.test(bar) && near(cornersOf(frameOf(await field('frame').inputValue())), [72, 560, 272, 590]), `${bar} ${await field('frame').inputValue()}`)
      await done()
      const moved = (await links()).find((link) => link.url)
      await step('the link is there, and goes where it went', near(cornersOf(moved.frame), [72, 560, 272, 590]) && moved.url === before.url, JSON.stringify(moved))

      await open('edit', 'link.edit')
      await choose('link', 'example.org')
      await write(field('url'), '')
      await step('a link that goes nowhere is not made', await run().isDisabled())
      await write(field('toPage'), '5')
      await step('a page takes the place of the address', (await field('url').inputValue()) === '' && await run().isEnabled())
      await done()
      const turned = (await links()).filter((link) => link.page === 1)
      await step('the link goes to the page', turned.length === 2 && turned.some((link) => link.toPage === 5 && !link.url) && turned.some((link) => link.toPage === 7), JSON.stringify(turned))
    })

    await part('a place on another page', async () => {
      await open('edit', 'link.edit')
      await choose('link', 'example.org').catch(() => field('link').selectOption({ index: 1 }))
      if (!(await kit.getByTestId('pdf-param-pick-frame').isVisible())) await kit.getByTestId('pdf-params-more-trigger').click()
      await kit.getByTestId('pdf-param-pick-frame').click()
      await kit.getByTestId('pdf-pick-bar').waitFor()
      await settle(600)
      for (let i = 0; i < 2; i += 1) await page.keyboard.press(`${mod}+PageDown`)
      await until(async () => (await status()).startsWith('第 3 页'))
      await settle(600)
      const drag = async (index, [left, top, right, bottom]) => {
        const [from, to] = [await toScreen(index, left, top), await toScreen(index, right, bottom)]
        await page.mouse.move(from.x, from.y)
        await page.mouse.down()
        await page.mouse.move(to.x, to.y, { steps: 10 })
        await page.mouse.up()
      }
      await drag(2, [100, 200, 300, 240])
      await until(async () => (await status()).startsWith('第 1 页'), 30)
      await settle(600)
      await step('a place dragged on another page is not taken, and its own page is shown', (await dialog().count()) === 0 && await kit.getByTestId('pdf-pick-bar').isVisible() && (await status()).startsWith('第 1 页'), `${await status()} ${(await dialog().count()) ? await field('frame').inputValue() : ''}`)
      if (!(await dialog().count())) await drag(0, [90, 200, 290, 240])
      await dialog().waitFor()
      await step('there it is dragged', near(cornersOf(frameOf(await field('frame').inputValue())), [90, 200, 290, 240]), await field('frame').inputValue())
    })

    await part('an added text', async () => {
      await setUp([{ command: 'page.addText', params: { page: 2, text: 'Seen by Robin', frame: { x: 320, y: 360, width: 160, height: 24 } } }])
      await open('edit', 'content.set')
      const item = async () => (await ask('content.list')).items[0]
      // A text is as high as its lines.
      const at = ({ x, y, width }, wanted) => near([x, y, width], wanted)
      const bar = await dragFor('frame', 1, [330, 400, 530, 440])
      await step('an added text is moved on the page it is on', /第 2 页/.test(bar), bar)
      await done()
      const now = await item()
      await step('and keeps its words', at(now.frame, [330, 400, 200]) && now.text === 'Seen by Robin', JSON.stringify(now))
      await search('page.addText')
      await write(field('text'), 'In a box')
      await dragFor('frame', 1, [330, 460, 530, 500])
      await done()
      const added = (await ask('content.list')).items.find(({ text }) => text === 'In a box')
      await step('a new text takes a box dragged on the page', !!added && at(added.frame, [330, 460, 200]), JSON.stringify(added))
    })

    await part('a paragraph', async () => {
      const paragraphs = async () => (await ask('text.listParagraphs', { page: 2 })).paragraphs
      await open('edit', 'text.edit')
      await choose('paragraph', 'Page 2 heading')
      await step('a bold paragraph is shown bold, its size too', await field('bold').isChecked() && (await field('fontSize').inputValue()) === '20', await field('fontSize').inputValue())
      await step('what is not known of it is said to be left as it is', (await field('color').getAttribute('placeholder')) === '保持不变' && (await field('align').locator('option').first().textContent()) === '保持不变')
      await write(field('fontSize'), '')
      await field('bold').click()
      await run().click()
      await step('a size that is emptied is refused at its field', /不能留空/.test(await error('fontSize').textContent()) && (await dialog().count()) === 1)
      await write(field('fontSize'), '20')
      await done()
      const plain = (await paragraphs()).find(({ text }) => text === 'Page 2 heading')
      await step('the paragraph is plain now', plain?.baseFont === 'Helvetica' && plain.fontSize === 20, JSON.stringify(plain))
      await open('edit', 'text.edit')
      await choose('paragraph', '2.3 A quiet')
      const many = (await paragraphs()).find(({ lines }) => lines.length > 1)
      const all = await optionsOf('paragraph')
      await field('paragraph').selectOption({ label: all.filter((label) => label.includes('2.3 A quiet')).at(-1) })
      await step('a line of a paragraph is chosen by its words', !many || (await field('text').inputValue()).startsWith('2.3 A quiet'), await field('text').inputValue())
      await write(field('text'), 'One line of it')
      await done()
      const lines = (await ask('text.listLines', { page: 2 })).lines.map(({ text }) => text)
      await step('and only that line is changed', lines.includes('One line of it') && lines.some((text) => text.startsWith('2.2 A quiet')) && lines.some((text) => text.startsWith('2.4 A quiet')), JSON.stringify(lines.slice(0, 6)))
    })

    await part('a font alone', async () => {
      // The font's name does not say that it is bold; the file does.
      await openFile('quill.pdf', pdfOf([
        '<< /Type /Catalog /Pages 2 0 R >>',
        '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        page1,
        words('BT /F1 14 Tf 72 700 Td (Harbour notes) Tj ET'),
        `<< /Type /Font /Subtype /TrueType /BaseFont /Quill /Encoding /WinAnsiEncoding /FirstChar 32 /LastChar 126 /Widths [${'500 '.repeat(95)}] /FontDescriptor 6 0 R >>`,
        '<< /Type /FontDescriptor /FontName /Quill /Flags 32 /FontWeight 700 /ItalicAngle 0 /Ascent 900 /Descent -200 /CapHeight 700 /StemV 120 /FontBBox [0 -200 1000 900] >>',
      ]))
      const paragraph = async () => (await ask('text.listParagraphs', { page: 1 })).paragraphs[0]
      await open('edit', 'text.edit')
      await choose('paragraph', 'Harbour notes')
      await step('a paragraph is shown as bold as it is, whatever its font is called', await field('bold').isChecked() && !(await field('italic').isChecked()), JSON.stringify(await paragraph()))
      await field('italic').click()
      await run().click()
      const failure = kit.getByTestId('pdf-param-failure')
      const told = await failure.textContent({ timeout: 4000 }).catch(() => '')
      await step('a slant its font does not have is refused in words, and the font stays', /字体/.test(told) && /[一-龥]/.test(told) && !/[A-Za-z]{4}/.test(told) && (await paragraph()).baseFont === 'Quill', told || JSON.stringify(await paragraph()))
      if (!(await dialog().count())) await open('edit', 'text.edit')
      if (await field('italic').isChecked()) await field('italic').click()
      await field('fontFamily').selectOption({ label: (await optionsOf('fontFamily')).find((label) => /times/i.test(label)) })
      await done()
      await step('with another font chosen and nothing else, it stays bold', (await paragraph()).baseFont === 'Times-Bold', JSON.stringify(await paragraph()))
    })

    await part('a font that says little of itself', async () => {
      const letters = (name, style) => pdfOf([
        '<< /Type /Catalog /Pages 2 0 R >>',
        '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        page1,
        words('BT /F1 14 Tf 72 700 Td (Harbour notes) Tj ET'),
        `<< /Type /Font /Subtype /TrueType /BaseFont /${name} /Encoding /WinAnsiEncoding /FirstChar 32 /LastChar 126 /Widths [${'500 '.repeat(95)}] /FontDescriptor 6 0 R >>`,
        `<< /Type /FontDescriptor /FontName /${name} /Flags 32 /ItalicAngle 0 /Ascent 900 /Descent -200 /CapHeight 700 ${style} /FontBBox [0 -200 1000 900] >>`,
      ])
      const paragraph = async () => (await ask('text.listParagraphs', { page: 1 })).paragraphs[0]
      const times = async () => field('fontFamily').selectOption({ label: (await optionsOf('fontFamily')).find((label) => /times/i.test(label)) })
      const shown = async () => {
        await open('edit', 'text.edit')
        await choose('paragraph', 'Harbour notes')
      }
      // Nothing but the width of its stems says that it is bold.
      await openFile('stems.pdf', letters('CMBX10', '/StemV 114'))
      await shown()
      await step('a font with bold stems is shown bold', await field('bold').isChecked().catch(() => false), JSON.stringify(await paragraph()))
      await times()
      await done()
      await step('with another font it stays bold', (await paragraph()).baseFont === 'Times-Bold', JSON.stringify(await paragraph()))
      // Nothing says it: the width is one that is written for any font.
      await openFile('silent.pdf', letters('CMBX10', '/StemV 80'))
      await shown()
      await step('a font that does not say it is not shown as not bold', (await optionsOf('bold').catch(() => []))[0] === '保持不变', JSON.stringify(await paragraph()))
      await times()
      await run().click()
      const told = await kit.getByTestId('pdf-param-failure').textContent({ timeout: 4000 }).catch(() => '')
      await step('the font alone is not changed, and the person is asked', /是不是粗体.*选“是”或“否”/.test(told) && (await paragraph()).baseFont === 'CMBX10', told || JSON.stringify(await paragraph()))
      if (!(await dialog().count())) return
      await field('bold').selectOption({ label: '是' })
      await done()
      await step('with the answer it changes to the bold one', (await paragraph()).baseFont === 'Times-Bold', JSON.stringify(await paragraph()))
    })

    await part('a field', async () => {
      await openFile('hand.pdf', handPdf({ marks: true, outline: true }))
      await setUp([{ command: 'form.setProps', params: { field: 'city', maxLength: 12 } }, { command: 'form.setProps', params: { field: 'country', options: [{ value: 'BQ', label: 'Bonaire, Saba' }, { value: 'TD', label: 'Chad' }] } }])
      const read = async (name) => (await ask('form.listFields')).fields.find((one) => one.name === name)
      await open('forms', 'form.setProps')
      await choose('field', 'City')
      await step('the longest text a field takes is shown', (await field('maxLength').inputValue()) === '12', await field('maxLength').inputValue())
      await write(field('maxLength'), '')
      await done()
      await step('emptied, the field takes any length', !(await read('city')).maxLength, JSON.stringify(await read('city')))
      await open('forms', 'form.setProps')
      await choose('field', 'Country')
      const shown = await field('options').inputValue()
      await write(field('options'), `${shown}, Cuba`)
      await done()
      await step('a choice with a comma in it stays one choice', JSON.stringify((await read('country')).options.map((option) => option.label ?? option)) === JSON.stringify(['Bonaire, Saba', 'Chad', 'Cuba']), `${shown} ${JSON.stringify((await read('country')).options)}`)
    })

    await part('a long list', async () => {
      const titles = Array.from({ length: 130 }, (_, i) => `Section ${i + 1}`)
      await setUp(titles.map((title) => ({ command: 'bookmark.add', params: { title, page: 2 } })))
      await open('pages', 'bookmark.delete')
      const listed = await optionsOf('path')
      await step('every bookmark is there to choose', titles.every((title) => listed.some((label) => label.trim() === title)), `${listed.length} listed, the last "${listed.at(-1)}"`)
      await field('path').selectOption({ label: listed.find((label) => label.trim() === 'Section 130') ?? listed.at(-1) })
      await done()
      const left = JSON.stringify(await ask('bookmark.list', { limit: 1000 }))
      await step('the one chosen is deleted', !left.includes('"Section 130"') && left.includes('"Section 129"'))
    })

    await part('a password', async () => {
      await open('document', 'file.protect')
      const second = kit.getByTestId('pdf-param-again-openPassword')
      await write(field('openPassword'), 'aurora-1')
      await write(second, 'aurora-1')
      await write(field('openPassword'), '')
      await write(field('openPassword'), 'aurora-1')
      await step('a password taken away takes its second typing with it', (await second.inputValue()) === '', await second.inputValue())
    })

    await part('a scale', async () => {
      await clear()
      await kit.getByTestId('ribbon-tab-home').click()
      await write(kit.getByTestId('pdf-page-field'), '3')
      await page.keyboard.press('Enter')
      await settle(600)
      await open('document', 'measure.setScale')
      await write(field('unitsPerPoint'), '0.5')
      await dragFor('frame', 2, [72, 72, 372, 372])
      await done()
      const at = async (x, y) => JSON.stringify(await ask('measure.setScale', { page: 3, at: [x, y] }))
      await step('a scale is given by what a point stands for, for a part of a page', (await at(100, 100)).includes('0.5') && !(await at(500, 600)).includes('0.5'), `${await at(100, 100)} ${await at(500, 600)}`)
    })

    await part('a picture', async () => {
      await openFile('picture.pdf', pdfOf([
        '<< /Type /Catalog /Pages 2 0 R >>',
        '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /XObject << /Im1 5 0 R >> >> >>',
        words('q 100 0 0 50 72 600 cm /Im1 Do Q'),
        '<< /Type /XObject /Subtype /Image /Width 2 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 2 >>\nstream\n@p\nendstream',
      ]))
      const placed = async () => cornersOf((await ask('page.listImages', { page: 1 })).images[0].frame)
      await open('edit', 'image.edit')
      await step('a picture is shown with its place', near(cornersOf(frameOf(await field('frame').inputValue())), [72, 142, 172, 192]), await field('frame').inputValue())
      await dragFor('frame', 0, [200, 300, 400, 400])
      await done()
      await step('a picture is moved and sized by dragging its new place', near(await placed(), [200, 300, 400, 400]), JSON.stringify(await placed()))
    })
    await part('an earlier version', async () => {
      await openFile('earlier.pdf', small('3 0 R', [[4, words('BT /F1 14 Tf 72 700 Td (The fee is 700 a year.) Tj ET')]]))
      const revisions = async () => (await ask('file.listRevisions')).revisions.length
      await step('the file holds two versions', (await revisions()) === 2, String(await revisions()))
      await open('document', 'file.removeHidden').catch(() => undefined)
      const note = await kit.getByTestId('pdf-params-note').textContent({ timeout: 2000 }).catch(() => '')
      await step('nothing hidden is counted, and the earlier version is told', /1 个旧版本/.test(note), note || JSON.stringify(await notices()))
      await done()
      await page.keyboard.press(`${mod}+s`)
      await until(async () => (await revisions()) === 1)
      await step('saved after it, the file holds the last version only', (await revisions()) === 1, String(await revisions()))
    })

    await part('words deleted before a save', async () => {
      await openFile('deleted.pdf', small('3 0 R'))
      await open('edit', 'text.edit')
      await choose('paragraph', 'The fee is 900')
      await write(field('text'), 'See the agreement.')
      await done()
      await clear()
      await kit.getByTestId('ribbon-tab-document').click()
      await button('file.getHiddenInfo').click()
      await until(async () => (await notices()).length > 0 || (await kit.getByTestId('pdf-answer').count()) > 0)
      const found = (await kit.getByTestId('pdf-answer').count()) ? (await kit.getByTestId('pdf-answer').innerText()).replace(/\s+/g, ' ') : (await notices()).join(' ')
      await step('the version of before is told of when hidden information is looked for', /旧版本 ?1/.test(found), found)
      await open('document', 'file.removeHidden').catch(() => undefined)
      const note = await kit.getByTestId('pdf-params-note').textContent({ timeout: 2000 }).catch(() => '')
      await step('and when it is removed', /1 个旧版本/.test(note), note || JSON.stringify(await notices()))
      if (await dialog().count()) await done()
      await clear()
      const before = await page.evaluate(() => window.devHost.files.get('deleted.pdf').version)
      await page.keyboard.press(`${mod}+s`)
      await until(async () => (await page.evaluate(() => window.devHost.files.get('deleted.pdf').version)) > before)
      const file = await savedFile('deleted.pdf')
      await step('the deleted words are not in the file saved after it', !/fee|900/.test(file) && (file.match(/%%EOF/g) ?? []).length === 1, `${(file.match(/%%EOF/g) ?? []).length} versions, ${/fee|900/.test(file) ? 'with' : 'without'} the deleted words`)
    })

    await part('hidden information that is not taken out', async () => {
      const found = async () => {
        await clear()
        await kit.getByTestId('ribbon-tab-document').click()
        await button('file.getHiddenInfo').click()
        await until(async () => (await notices()).length > 0 || (await kit.getByTestId('pdf-answer').count()) > 0)
        return (await kit.getByTestId('pdf-answer').count()) ? (await kit.getByTestId('pdf-answer').innerText()).replace(/\s+/g, ' ') : (await notices()).join(' ')
      }
      const removed = async () => {
        await open('document', 'file.removeHidden').catch(() => undefined)
        if (await dialog().count()) await run().click()
        await until(async () => (await kit.getByTestId('pdf-param-failure').count()) > 0 || (await dialog().count()) === 0, 40)
        return (await kit.getByTestId('pdf-param-failure').textContent({ timeout: 500 }).catch(() => '')) || (await notices()).join(' ')
      }
      await openFile('signed.pdf', pdfOf([
        '<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R] /SigFlags 3 >> >>',
        '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        page1.replace('/Contents', '/Annots [6 0 R] /Contents'),
        words('BT /F1 14 Tf 72 700 Td (The fee is 900 a year.) Tj ET'),
        '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        '<< /Type /Annot /Subtype /Widget /FT /Sig /T (Approval) /Rect [72 100 200 140] /P 3 0 R /F 132 /V 7 0 R >>',
        '<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /ByteRange [0 10 20 10] /Contents <00> /M (D:20270101000000Z) >>',
      ], [[4, words('BT /F1 14 Tf 72 700 Td (The fee is 700 a year.) Tj ET')]]))
      const signed = await found()
      await step('of a signed file the person is not sent to a removal that is refused', /旧版本/.test(signed) && /已经签名.*签名之前的文件/.test(signed) && !/用“删除隐藏信息/.test(signed), signed)
      const refused = await removed()
      await step('and the removal is refused in words, with what to do next', /已经签名.*签名之前的文件/.test(refused) && !/signed|rewrite/.test(refused), refused)

      await openFile('limits.pdf', small('3 0 R', [[4, words('BT /F1 14 Tf 72 700 Td (The fee is 700 a year.) Tj ET')]]))
      await open('document', 'file.protect')
      await write(field('permissionsPassword'), 'aurora-1')
      await write(kit.getByTestId('pdf-param-again-permissionsPassword'), 'aurora-1')
      await field('changes').selectOption('none')
      await done()
      const before = await page.evaluate(() => window.devHost.files.get('limits.pdf').version)
      await page.keyboard.press(`${mod}+s`)
      await until(async () => (await page.evaluate(() => window.devHost.files.get('limits.pdf').version)) > before)
      await openFile('limited.pdf', Buffer.from(await page.evaluate(() => [...new Uint8Array(window.devHost.files.get('limits.pdf').bytes)])))
      const limited = await removed()
      await step('a protected file is refused in words, with what to do next', /限制不允许.*没有限制的文件/.test(limited) && !/security|password/.test(limited), limited)

      // Where the index is, the file says wrongly: it is put together from what the file has.
      const whole = small('3 0 R', [[4, words('BT /F1 14 Tf 72 700 Td (The fee is 700 a year.) Tj ET')]]).toString('latin1')
      await openFile('rebuilt.pdf', Buffer.from(`${whole.slice(0, whole.lastIndexOf('startxref'))}startxref\n7\n%%EOF\n`, 'latin1'))
      const rebuilt = await found()
      await step('a file whose index was rebuilt may hold earlier versions, and that is said', /没法检查文件里有没有旧版本/.test(rebuilt) && !/^没有发现隐藏的信息。/.test(rebuilt), rebuilt)
      await open('document', 'file.removeHidden').catch(() => undefined)
      const note = await kit.getByTestId('pdf-params-note').textContent({ timeout: 2000 }).catch(() => '')
      await step('and the removal can be run', /不知道里面还有没有旧版本/.test(note), note || JSON.stringify(await notices()))
      if (await dialog().count()) await done()
      await clear()
      const version = await page.evaluate(() => window.devHost.files.get('rebuilt.pdf').version)
      await page.keyboard.press(`${mod}+s`)
      await until(async () => (await page.evaluate(() => window.devHost.files.get('rebuilt.pdf').version)) > version)
      const file = await savedFile('rebuilt.pdf')
      await step('saved after it, the file holds the last version only', /700/.test(file) && !/900/.test(file), `${/900/.test(file) ? 'with' : 'without'} the earlier words`)
    })
  }

  if (only !== 'forms') {
    await openFile('hand.pdf', handPdf({ marks: true, outline: true }))
    await part('a failure', async () => {
      // The engine fails for the list the form needs: no person can bring that about, so the request for it is given another name.
      await frame().evaluate(() => {
        const send = Worker.prototype.postMessage
        Worker.prototype.postMessage = function (message, ...rest) {
          const request = message?.request
          return send.call(this, request?.command === window.failing ? { ...message, request: { ...request, command: 'not.there' } } : message, ...rest)
        }
      })
      for (const [id, command, reads] of [['edit', 'link.delete', 'link.list'], ['comment', 'comment.next', 'comment.next']]) {
        await clear()
        await kit.getByTestId(`ribbon-tab-${id}`).click()
        await frame().evaluate((name) => { window.failing = name }, reads)
        await button(command).click()
        await until(async () => (await notices()).length > 0)
        const told = (await notices()).join(' ')
        await step(`${command}: what could not be read is told as that, not as nothing being there`, /没能从文档里读出/.test(told) && !/没有(链接|批注)/.test(told), told)
        await frame().evaluate(() => { window.failing = undefined })
      }
    })

    await part('a file whose pages are only shown', async () => {
      await openFile('shown.pdf', small('3 0 R 3 0 R'))
      const first = (await notices()).join(' ')
      await step('opening it says nothing of lists that nobody asked for', !/没法检查|没能从文档里读出/.test(first), first)
      for (const [id, command, name] of [['document', 'accessibility.check', 'accessibility'], ['document', 'pdfa.verify', 'PDF/A'], ['document', 'file.auditSpace', 'the space used'], ['document', 'file.getHiddenInfo', 'hidden information'], ['protect', 'signature.list', 'signatures']]) {
        await clear()
        await kit.getByTestId(`ribbon-tab-${id}`).click()
        await button(command).click()
        await until(async () => (await notices()).length > 0 || (await kit.getByTestId('pdf-answer').count()) > 0)
        const told = `${(await notices()).join(' ')} ${(await kit.getByTestId('pdf-answer').count()) ? await kit.getByTestId('pdf-answer').innerText() : ''}`.trim()
        await step(`${name}: said not to be checked`, /没法检查/.test(told) && !/没有发现|没有签名|未检测到|符合 PDF/.test(told), told.replace(/\s+/g, ' '))
      }
      for (const [id, command] of [['comment', 'comment.next'], ['edit', 'link.edit'], ['edit', 'link.delete'], ['edit', 'content.set'], ['forms', 'form.setProps'], ['forms', 'form.deleteField'], ['pages', 'bookmark.delete']]) {
        await clear()
        await kit.getByTestId(`ribbon-tab-${id}`).click()
        await button(command).click()
        await until(async () => (await notices()).length > 0, 40)
        const told = (await notices()).join(' ')
        await step(`${command}: said not to be looked for, not that there is none`, /没法检查/.test(told) && !/没有(批注|链接|表单域|书签|添加)/.test(told), told)
      }
    })

    await part('the side panels of a file whose pages are only shown', async () => {
      const panel = async (name) => {
        await clear()
        await kit.getByTestId(`pdf-panel-${name}`).click()
        await settle(600)
        return (await kit.locator('.pdf-empty').textContent({ timeout: 1000 }).catch(() => '')) ?? ''
      }
      await openFile('bare.pdf', small('3 0 R 3 0 R'))
      for (const name of ['bookmarks', 'fields']) {
        const told = await panel(name)
        await step(`${name}: the panel says that it could not look, not that there is none`, /没法检查/.test(told) && !/没有/.test(told), told)
      }
      const outlined = (kids) => pdfOf([
        '<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R >>',
        `<< /Type /Pages /Kids [${kids}] /Count ${kids.split('R').length - 1} >>`,
        page1,
        words('BT /F1 14 Tf 72 700 Td (The fee is 900 a year.) Tj ET'),
        '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
        '<< /Type /Outlines /First 7 0 R /Last 8 0 R /Count 2 >>',
        '<< /Title (Harbour) /Parent 6 0 R /Next 8 0 R /Dest [3 0 R /Fit] >>',
        '<< /Title (Tides) /Parent 6 0 R /Prev 7 0 R /Dest [9 0 R /Fit] >>',
        page1,
      ])
      await openFile('outlined.pdf', outlined('3 0 R 9 0 R 3 0 R'))
      const told = await panel('bookmarks')
      const rows = await kit.getByTestId('pdf-bookmark').allTextContents()
      await step('the bookmarks that were read with its pages are listed', rows.length === 2 && /Harbour/.test(rows[0]) && /Tides/.test(rows[1]), rows.join(' | ') || told)
      if (rows.length) await kit.getByTestId('pdf-bookmark').filter({ hasText: 'Tides' }).click()
      const at = async () => kit.getByTestId('pdf-page-field').inputValue()
      await until(async () => (await at()) === '2', 30)
      await step('and one of them goes to its page', (await at()) === '2', await at())
      // A whole file without any has none.
      await openFile('whole.pdf', small('3 0 R'))
      await step('a file that was read says that it has none', /没有/.test(await panel('bookmarks')) && /没有/.test(await panel('fields')))
    })

    await part('a page that is damaged', async () => {
      await openFile('damaged.pdf', pdfOf([
        '<< /Type /Catalog /Pages 2 0 R >>',
        '<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
        page1,
        '<< /Filter /FlateDecode /Length 12 >>\nstream\nx~~~~~~~~~~~\nendstream',
        '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>',
      ]))
      for (const command of ['text.edit', 'image.edit']) {
        await clear()
        await kit.getByTestId('ribbon-tab-edit').click()
        await button(command).click()
        await until(async () => (await notices()).length > 0)
        const told = (await notices()).join(' ')
        await step(`${command}: the page is said to be damaged, not to have nothing on it`, /第 1 页有损坏/.test(told) && !/没有(文字|图片)/.test(told), told)
      }
    })
  }
} finally {
  await finish()
}

/** A rectangle as its field shows it: x, y, width, height. */
function frameOf(text) {
  const [x, y, width, height] = numbers(text)
  return { x, y, width, height }
}
