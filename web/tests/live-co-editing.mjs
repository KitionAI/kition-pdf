import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { KdmState, parseSchema } from '@kition/base/kdm'
import { openHand, FILE } from './hand/harness.mjs'
import { handPdf, MARKS, NOTE } from './hand/fixture.mjs'

const which = process.argv[2] ?? 'chromium'
const h = await openHand('live-co-editing', which, { query: 'locale=en-US&kdm-state=1&live=1&presence=1&leases=1&checkpoints=1' })
const { page, kit, frame } = h
const schema = parseSchema(JSON.parse(await readFile(new URL('../../crates/kdm/kdm-model/model/schema.json', import.meta.url))))
const ada = { name: 'Ada', principal: 'peer-ada', color: '#bd4776' }
const held = scope => ({ scope, holder: { self: false, principalId: ada.principal, name: ada.name, color: ada.color } })
const peers = (peer, leases) => page.evaluate(([peer, leases]) => window.devHost.setPeers(peer, leases), [peer, leases])
const remote = (cmd, params) => page.evaluate(([cmd, params]) => window.remoteEdit(cmd, params), [cmd, params])
const version = () => page.evaluate(async () => Array.from(new Uint8Array(await window.devHost.connection().kdmState.version())))
const outputs = () => page.evaluate(async () => {
  const { ai } = window.devHost.connection()
  return [(await ai.preview(96)).png, (await ai.run([{ command: 'file.print', params: {} }], false, { origin: 'system' })).completed[0].result.data]
})
try {
  await page.addInitScript(() => {
    window.changed = 0
    window.leaseMessages = []
    const original = MessagePort.prototype.postMessage
    MessagePort.prototype.postMessage = function (message, ...rest) {
      if (['host/leaseAcquire', 'host/leaseRelease'].includes(message?.method)) window.leaseMessages.push([message.method, message.params.scope])
      if (message?.method === 'kdmState/changed') window.changed++
      return original.call(this, message, ...rest)
    }
  })
  await h.openFixture(handPdf({ marks: true }))
  const saved = await page.evaluate(async file => {
    const c = window.devHost.connection()
    await c.save()
    const pair = window.devHost.history.kdmState(file)
    await window.devHost.reopenChanged(window.devHost.files.get(file).bytes.slice(0))
    return Array.from(new Uint8Array(pair.snapshot))
  }, FILE)
  await h.settle()
  assert.equal(await frame().evaluate(() => window.changed), 0, 'matching pair emits no change')
  const kdmState = KdmState.load(schema, new Uint8Array(saved))
  const id = kdmState.objectsOfType('Annotation').find(o => kdmState.get(o, 'id') === MARKS.note.id)
  const parent = kdmState.objectsOfType('Page').find(p => kdmState.list(p, 'annotations').includes(id))
  assert(id && parent)
  const scope = JSON.stringify({ type: 'object', page: parent, id })
  const pageScope = JSON.stringify({ type: 'page', page: parent })
  await page.evaluate(async file => {
    const c = window.devHost.connection()
    await c.live.start(0)
    const { snapshot, blobs } = window.devHost.history.kdmState(file)
    const mod = await import('/engine/kition_pdf_kit.js')
    await mod.default()
    const other = mod.PdfDocument.openWithKdmState(file, new Uint8Array(), new Uint8Array(snapshot), new Uint8Array(blobs))
    other.startLive(0n)
    let seq = 0
    window.remoteEdit = async (cmd, params) => {
      const pending = await c.live.export()
      if (pending.changes.byteLength) {
        other.addBlobs(new Uint8Array(pending.blobs))
        other.receiveLive(BigInt(++seq), new Uint8Array(pending.changes))
        await c.live.accept(seq, pending.changes)
      }
      other.execute(cmd, JSON.stringify(params))
      const data = other.exportLive()
      await c.live.receive(++seq, data.slice().buffer, other.blobs().slice().buffer)
      other.acceptLive(BigInt(seq), data)
    }
  }, FILE)
  const go = kit.getByTestId('pdf-page-field')
  await go.fill('2')
  await go.press('Enter')
  await h.press(h.mod + '+0')
  const at = await h.toScreen(1, 530, 182)
  await page.mouse.click(at.x, at.y)
  assert(await h.until(() => page.evaluate(id => window.devHost.presences.at(-1)?.selection.includes(id), id)), 'shares durable selection')
  for (const scheme of ['light', 'dark']) {
    await page.evaluate(theme => window.devHost.setScheme(theme), scheme)
    await peers([], [])
    await h.settle()
    const before = await outputs()
    assert(before.every(Boolean))
    for (const kind of ['caret', 'selection', 'lease']) {
      await peers([{ ...ada, selection: kind === 'selection' ? [id] : [], ...(kind === 'caret' && { caret: { object: id, field: 'body', offset: 2 } }) }], kind === 'lease' ? [held(scope)] : [])
      const mark = kit.locator('[data-mark="' + kind + '"]').first()
      await mark.waitFor({ state: 'visible', timeout: 3500 })
      if (kind === 'caret') assert.equal(await mark.textContent(), ada.name)
      const box = await mark.boundingBox()
      assert(Math.abs(box.x - at.x) < 40 && Math.abs(box.y - at.y) < 40)
      const shot = await mark.screenshot({ path: 'test-results/live/' + which + '-' + scheme + '-' + kind + '.png' })
      const count = await page.evaluate(async data => {
        const img = new Image()
        img.src = 'data:image/png;base64,' + data
        await img.decode()
        const canvas = document.createElement('canvas')
        canvas.width = img.width
        canvas.height = img.height
        const ctx = canvas.getContext('2d')
        ctx.drawImage(img, 0, 0)
        const bytes = ctx.getImageData(0, 0, img.width, img.height).data
        let n = 0
        for (let i = 0; i < bytes.length; i += 4) if (bytes[i] === 189 && bytes[i+1] === 71 && bytes[i+2] === 118) n++
        return n
      }, shot.toString('base64'))
      assert(count >= 4, scheme + ' ' + kind + ' screenshot shows Ada’s colour')
    }
    assert.deepEqual(await outputs(), before)
    await page.emulateMedia({ media: 'print' })
    assert(await kit.locator('[data-mark=lease]').isHidden())
    await page.emulateMedia({ media: 'screen' })
  }
  const stamp = await version()
  const drag = async (end = true) => {
    await page.mouse.move(at.x, at.y)
    await page.mouse.down()
    await page.mouse.move(at.x + 24, at.y + 10, { steps: 5 })
    if (end) await page.mouse.up()
  }
  await drag()
  assert(await h.until(() => page.locator('#status').textContent().then(s => s.includes('Ada'))))
  assert.equal(await page.locator('#status span').evaluate(e => e.style.color), 'rgb(189, 71, 118)')
  for (const [lease, command, params] of [
    [scope, 'page.rotate', { pages: [2], degrees: 90 }], [scope, 'page.delete', { pages: [2] }],
    [scope, 'page.move', { pages: [2], to: 1 }], [pageScope, 'comment.delete', { id: `thread:${MARKS.note.id}` }],
  ]) {
    await peers([], [held(lease)])
    const refusal = await page.evaluate(async step => {
      try { await window.devHost.connection().ai.run([step], false) } catch (error) { return error.data }
    }, { command, params })
    assert.equal(refusal?.holder?.name, ada.name, command)
    assert.equal(refusal.holder.color, ada.color)
  }
  await peers([], [held(scope)])
  const second = (await page.evaluate(() => window.devHost.connection().ai.inspect())).details.pages[1].id
  for (const options of [undefined, { origin: 'system', form: 'published' }]) {
    const refusal = await page.evaluate(async ({ second, options }) => {
      const rotate = { command: 'page.rotate', params: { pages: [second], degrees: 90 } }
      try { await window.devHost.connection().ai.run([rotate], false, options) } catch (error) { return error.data }
    }, { second, options })
    assert.equal(refusal?.holder?.name, ada.name, 'rotating by id waits for the comment on that page')
  }
  assert.deepEqual(await version(), stamp)
  await peers([], [])
  await drag(false)
  const start = await h.view()
  await remote('comment.edit', { id: `thread:${MARKS.square.id}`, body: 'peer change', author: NOTE.author })
  await page.mouse.move(at.x + 40, at.y + 20)
  await page.mouse.up()
  const moved = () => h.ask('comment.list').then(r => r.threads.find(t => t.comments[0].body === MARKS.note.contents))
  assert(await h.until(async () => (await moved()).frame.x > 530), 'gesture commits after remote edit')
  const note = await moved()
  const p = await h.toScreen(1, note.frame.x+note.frame.width/2, note.frame.y+note.frame.height/2)
  await page.mouse.dblclick(p.x, p.y)
  const field = kit.getByTestId('pdf-note-text')
  await field.fill('local composing')
  await field.evaluate(el => { el.setSelectionRange(2, 6); el.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true, data: 'ing' })) })
  await remote('comment.edit', { id: `thread:${MARKS.square.id}`, body: 'another change', author: NOTE.author })
  assert.deepEqual(await field.evaluate(el => [el === document.activeElement, el.value, el.selectionStart, el.selectionEnd]), [true, 'local composing', 2, 6])
  assert.deepEqual(await h.view(), start)
  await field.evaluate(el => el.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true })))
  const base = MARKS.note.contents
  await field.fill(base + ' from me')
  await remote('comment.edit', { id: `thread:${MARKS.note.id}`, body: 'Ada: ' + base, author: MARKS.note.author })
  await kit.getByTestId('pdf-note-post').click()
  assert(await h.until(async () => (await h.ask('comment.list')).threads.some(t => t.comments[0].body === 'Ada: ' + base + ' from me')), 'posting a local draft keeps concurrent text in the same note')
  await page.mouse.dblclick(p.x, p.y)
  await field.waitFor()
  await remote('comment.delete', { id: `thread:${MARKS.note.id}` })
  await field.waitFor({ state: 'detached' })
  assert(await h.until(() => kit.getByTestId('pdf-comment-outline').count().then(n => n === 0)))
  const form = kit.getByTestId('pdf-page-field-observer')
  const formId = kdmState.objectsOfType('Field').find(o => kdmState.get(o, 'name') === 'observer')
  const formScope = JSON.stringify({ type: 'object', page: parent, id: formId })
  const requested = method => frame().evaluate(([method, scope]) => window.leaseMessages.some(([m,s]) => m === method && scope === s), [method, formScope])
  await peers([], [held(pageScope)])
  const beforeField = await version()
  await form.focus()
  assert(await h.until(() => form.evaluate(el => el !== document.activeElement)), 'a held page refuses its field on entry')
  assert.deepEqual(await version(), beforeField)
  await peers([], [])
  await form.focus()
  assert(await h.until(() => requested('host/leaseAcquire')), 'holds the durable field while typing')
  await form.fill('draft')
  await form.press('Escape')
  assert(await h.until(() => requested('host/leaseRelease')), 'cancel releases field')
  // A text control holds its field's lease from its focus to its commit, which confirms it first
  // (L2): when the lease expired and Ada holds it now, nothing is written and the person is told.
  await form.focus()
  await form.fill('lost lease')
  const beforeLost = await version()
  await page.locator('#status').evaluate(e => { e.textContent = '' })
  await page.evaluate(leases => window.devHost.connection().leasesChanged(leases), [held(formScope)])
  await form.press('Enter')
  assert(await h.until(() => page.locator('#status').textContent().then(s => s.includes('Ada'))), 'a lost lease names who holds it now')
  assert.deepEqual(await version(), beforeLost, 'nothing is written under a lost lease')
  await peers([], [])
  await form.focus()
  await form.fill('kept lease')
  await form.press('Enter')
  assert(await h.until(async () => ((await h.ask('form.listFields')).fields ?? []).some(f => f.name === 'observer' && f.value === 'kept lease')), 'a lease still held commits')
  await h.step('ordered editing, coloured leases, continuity and outputs', true)
} catch (error) {
  await h.step('ordered editing, coloured leases, continuity and outputs', false, error.stack)
} finally {
  await h.finish()
}
