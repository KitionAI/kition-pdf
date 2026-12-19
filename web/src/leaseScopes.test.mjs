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
