// Which leases a writing command takes (lease gap L4, P9): every writing command of the engine
// takes one unless it is listed as lease-free, a command the table does not know locks the pages
// it names or the whole document, and the engine's `*` (a full rewrite, or an undo or redo across
// one) wins over the table.
import test from 'node:test'
import assert from 'node:assert/strict'
import { existsSync, readFileSync } from 'node:fs'
import { commandKeys, LEASE_FREE, WHOLE } from './leaseScopes.ts'

const scene = {
  pages: ['p1', 'p2'],
  rows: [
    { id: 'c1', kind: 'comment', tool: 'n1', page: 1 },
    { id: 'c2', kind: 'comment', tool: 'n2', page: 1, parent: 'n1' },
    { id: 'f1', kind: 'field', tool: 'City', page: 2 },
    { id: 'l1', kind: 'link', tool: 'l1', page: 2, index: 1 },
  ],
}
const keys = (command, params = {}, full = '', whole = false) => commandKeys(full, scene, command, params, whole)
const page = id => JSON.stringify({ type: 'page', page: id })
const object = (pageId, id) => JSON.stringify({ type: 'object', page: pageId, id })

const engineDir = new URL('../public/engine/', import.meta.url)

test('a rename takes the lease on the field under its current name', () => {
  assert.deepEqual(keys('form.setProps', { field: 'City', name: 'Town' }), [object('p2', 'f1')])
})

test('steps from the tools reserve the same pages and objects as editor steps', async () => {
  const mod = await import(new URL('kition_pdf_kit.js', engineDir).href)
  mod.initSync({ module: readFileSync(new URL('kition_pdf_kit_bg.wasm', engineDir)) })
  const doc = mod.PdfDocument.create('ids.pdf', 612, 792)
  const run = (command, params) => doc.execute(command, JSON.stringify(params))
  run('page.insertBlank', { at: 2 })
  run('comment.add', { page: 2, kind: 'note', at: [30, 30], body: 'Keep' })
  run('link.add', { page: 2, frame: { x: 20, y: 60, width: 100, height: 20 }, toPage: 1 })
  run('bookmark.add', { page: 2, title: 'Here' })
  const current = JSON.parse(doc.collaborationScene())
  const second = JSON.parse(doc.agentInspect()).pages[1].id
  const row = kind => current.rows.find(r => r.kind === kind)
  const p = current.pages[1]
  const onPage = [page(p), object(p, row('comment').id), object(p, row('link').id)]
  const listed = (command, params) => {
    const scene = JSON.parse(doc.collaborationScene(command, JSON.stringify(params)))
    return commandKeys('', scene, command, params, false)
  }
  assert.deepEqual(listed('page.rotate', { pages: [second], degrees: 90 }), [page('pdf.pages'), ...onPage])
  assert.deepEqual(listed('page.number', { from: second, to: second }), onPage)
  assert.deepEqual(listed('text.edit', { id: 'line:' + second.slice(5) + '/1', text: 'A' }), onPage)
  const link = 'link:' + row('link').tool
  const bookmark = 'bookmark:' + row('bookmark').tool
  assert.deepEqual(listed('link.delete', { ids: [link] }), [object(p, row('link').id)])
  assert.deepEqual(listed('comment.delete', { id: 'thread:' + row('comment').tool }), [object(p, row('comment').id)])
  assert.deepEqual(listed('edit.batch', { steps: [
    { command: 'link.delete', params: { id: link } },
    { command: 'bookmark.rename', params: { id: bookmark, title: 'Start' } },
  ] }), [object(p, row('link').id), object('pdf', row('bookmark').id), page(row('bookmark').id)])
  doc.free()
})

test('every writing command of the engine takes a lease or is listed as lease-free', async () => {
  assert(existsSync(new URL('kition_pdf_kit_bg.wasm', engineDir)), 'the engine is built (pnpm engine)')
  const mod = await import(new URL('kition_pdf_kit.js', engineDir).href)
  mod.initSync({ module: readFileSync(new URL('kition_pdf_kit_bg.wasm', engineDir)) })
  const doc = mod.PdfDocument.create('a.pdf', 612, 792)
  const writing = JSON.parse(doc.commands()).filter(c => c.mutates).map(c => c.id)
  assert(writing.length > 40, 'the engine lists its commands')
  for (const id of LEASE_FREE.keys()) assert(writing.includes(id), `${id} is a writing command of the engine`)
  const unleased = writing.filter(id => !LEASE_FREE.has(id) && keys(id).length === 0)
  assert.deepEqual(unleased, [], 'writing commands that would run without a lease')
})

test('a command the table does not know locks the pages it names, else the whole document', () => {
  assert.deepEqual(keys('file.flatten'), [WHOLE])
  assert.deepEqual(keys('some.newCommand'), [WHOLE])
  assert.deepEqual(keys('file.flatten', { pages: [2] }), [page('p2'), object('p2', 'f1'), object('p2', 'l1')])
  assert.deepEqual(keys('page.addText', { page: 1 }), [page('p1'), object('p1', 'c1'), object('p1', 'c2')])
  // A page that is not there names nothing: the whole document.
  assert.deepEqual(keys('page.addText', { page: 9 }), [WHOLE])
})

test('an edit of an object that is not there locks the whole document', () => {
  assert.deepEqual(keys('comment.move', { id: 'thread:gone' }), [WHOLE])
  assert.deepEqual(keys('form.fill', { values: { Nobody: 'x' } }), [WHOLE])
  assert.deepEqual(keys('link.delete', { page: 1, index: 4 }), [page('p1'), object('p1', 'c1'), object('p1', 'c2')])
})

test('the table still names the objects an edit touches', () => {
  assert.deepEqual(keys('comment.move', { id: 'thread:n1' }), [object('p1', 'c1'), object('p1', 'c2')])
  assert.deepEqual(keys('form.fill', { values: { City: 'Oslo' } }), [object('p2', 'f1')])
  assert.deepEqual(keys('link.edit', { page: 2, index: 1 }), [object('p2', 'l1')])
  // Typing a comment's text merges by character: no lease.
  assert.deepEqual(keys('comment.edit', { id: 'thread:n1', body: 'more' }), [])
  // One comment of a thread, by its id in comment.list (`comment:<annotation id>`).
  assert.deepEqual(keys('comment.edit', { id: 'thread:n1', comment: 'comment:n2', color: { rgb: '#FF0000' } }), [object('p1', 'c2')])
})

test('a deletion takes the leases of the comments that the engine names, and of the whole document when it names none', () => {
  const taken = (deletes, command = 'comment.delete', params = { id: 'thread:n1' }) => commandKeys('', { ...scene, deletes }, command, params, false)
  assert.deepEqual(taken(['n1', 'n2']), [object('p1', 'c1'), object('p1', 'c2')])
  assert.deepEqual(taken(['n1']), [object('p1', 'c1')])
  for (const unknown of [undefined, null, []]) assert.deepEqual(taken(unknown), [WHOLE])
  const steps = [{ command: 'link.delete', params: { page: 2, index: 1 } }, { command: 'comment.delete', params: { id: 'thread:n2' } }]
  assert.deepEqual(taken(['n2'], 'edit.batch', { steps }), [object('p2', 'l1'), object('p1', 'c2')])
  assert.deepEqual(taken(null, 'edit.batch', { steps }), [WHOLE])
  // Each row is looked at once, however many comments and steps there are.
  let looked = 0
  const rows = Array.from({ length: 10_000 }, (_, i) => ({ id: `c${i}`, kind: 'comment', page: 1, get tool() { looked += 1; return `n${i}` } }))
  const many = { steps: rows.slice(0, 100).map((_, i) => ({ command: 'comment.delete', params: { id: `thread:n${i}` } })) }
  const all = commandKeys('', { pages: ['p1'], rows, deletes: rows.map((_, i) => `n${i}`) }, 'edit.batch', many, false)
  assert.deepEqual([all.length, looked], [10_000, 10_000])
})

test('lease-free commands take nothing, unless someone else rewrites the file', () => {
  for (const id of ['comment.add', 'link.add', 'form.addField', 'redaction.mark', 'measure.area', 'fillSign.add', 'edit.undo', 'edit.redo']) {
    assert.deepEqual(keys(id, { page: 1 }), [], id)
    assert.deepEqual(keys(id, { page: 1 }, '', true), [WHOLE], `${id} while another rewrites`)
  }
})

test('a batch takes its steps\' leases, and the whole document when any step needs it', () => {
  assert.deepEqual(keys('edit.batch', { steps: [{ command: 'comment.add', params: {} }] }), [])
  assert.deepEqual(keys('edit.batch', { steps: [{ command: 'comment.move', params: { id: 'thread:n2' } }] }), [object('p1', 'c2')])
  assert.deepEqual(keys('edit.batch', { steps: [{ command: 'comment.add', params: {} }, { command: 'file.flatten', params: {} }] }), [WHOLE])
})

test('the engine\'s whole-document lease wins: a rewrite, and an undo or redo across one', () => {
  assert.deepEqual(keys('redaction.apply', {}, WHOLE), [WHOLE])
  assert.deepEqual(keys('edit.undo', {}, WHOLE), [WHOLE])
  assert.deepEqual(keys('edit.redo', {}, WHOLE), [WHOLE])
  assert.deepEqual(keys('comment.move', { id: 'thread:n1' }, WHOLE), [WHOLE])
})
