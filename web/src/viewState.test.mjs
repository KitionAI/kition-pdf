// The person's view of a PDF as the host keeps it: `{ v: 1, page, camera }`, the page 1-based as
// text; a malformed or other version is nothing; a page that is gone opens at the opening view.
import test from 'node:test'
import assert from 'node:assert/strict'
import { keptView, parseViewState, viewStateOf } from './viewStateShape.ts'

test('the view is kept as { v: 1, page, camera }', () => {
  assert.deepEqual(viewStateOf(4, { x: 10, y: 20.5, zoom: 1.5 }), { v: 1, page: '5', camera: { x: 10, y: 20.5, zoom: 1.5 } })
  assert.deepEqual(viewStateOf(0, null), { v: 1, page: '1' })
})

test('a kept state reads back, and anything else is nothing', () => {
  const state = { v: 1, page: '3', camera: { x: 1, y: 2, zoom: 0.75 } }
  assert.deepEqual(parseViewState(state), state)
  assert.equal(parseViewState({ v: 2, page: '3' }), null)
  assert.equal(parseViewState(null), null)
  assert.deepEqual(parseViewState({ v: 1, page: '0', camera: { x: 1, y: 2, zoom: 0 } }), { v: 1 })
})

test('the page kept opens where it was; a page that is gone opens at the opening view', () => {
  const state = parseViewState({ v: 1, page: '3', camera: { x: 1, y: 2, zoom: 0.75 } })
  assert.deepEqual(keptView(state, 5), { page: 2, camera: { x: 1, y: 2, zoom: 0.75 } })
  assert.equal(keptView(state, 2), null)
  assert.equal(keptView(parseViewState({ v: 1 }), 2), null)
  assert.equal(keptView(null, 2), null)
})
