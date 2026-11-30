import test from 'node:test'
import assert from 'node:assert/strict'
import { layoutOf, rowBox, rowIndexOf, rowPanBounds, rowStep, rowsOf, wheelTurns } from './layout.ts'

const page = (x0, y0, row) => ({ area: { x0, y0, x1: x0 + 100, y1: y0 + 200 }, row })
// A cover alone, then 2-3, then 4.
const pages = [page(150, 40, 0), page(40, 300, 1), page(150, 300, 1), page(40, 560, 2)]

test('the layout inspect reports, or the default', () => {
  assert.deepEqual(layoutOf(undefined), { spread: 'single', continuous: true, gaps: true })
  assert.deepEqual(layoutOf({ spread: 'cover', continuous: false, gaps: false }), { spread: 'cover', continuous: false, gaps: false })
  assert.deepEqual(layoutOf({ spread: 'three' }).spread, 'single')
})

test('rows from each page\'s row, and a page without one its own', () => {
  assert.deepEqual(rowsOf(pages), [[0], [1, 2], [3]])
  assert.deepEqual(rowsOf([{}, {}]), [[0], [1]])
  const rows = rowsOf(pages)
  assert.equal(rowIndexOf(rows, 2), 1)
  assert.deepEqual(rowBox(pages, rows[1]), { x0: 40, y0: 300, x1: 250, y1: 500 })
})

test('a row at a time stops scrolling at the current row; continuous does not', () => {
  const rows = rowsOf(pages)
  assert.deepEqual(rowPanBounds(pages, rows, 2, { spread: 'cover', continuous: false, gaps: true }), { x0: 16, y0: 276, x1: 274, y1: 524 })
  assert.equal(rowPanBounds(pages, rows, 2, { spread: 'cover', continuous: true, gaps: true }), null)
})

test('a turn goes to the first page of the next or previous row, kept to the document', () => {
  const rows = rowsOf(pages)
  assert.equal(rowStep(rows, 0, 1), 1)
  assert.equal(rowStep(rows, 2, 1), 3)
  assert.equal(rowStep(rows, 2, -1), 0)
  assert.equal(rowStep(rows, 3, 1), 3)
  assert.equal(rowStep(rows, 0, -1), 0)
})

test('the wheel turns the row once its edge is in view, and scrolls it before', () => {
  const row = { x0: 0, y0: 0, x1: 100, y1: 1000 }
  // A 500 pt high view at the row's top: down scrolls, up turns back.
  assert.equal(wheelTurns({ y: -24, height: 500, zoom: 1 }, row, 100), false)
  assert.equal(wheelTurns({ y: -24, height: 500, zoom: 1 }, row, -100), true)
  // At its bottom: down turns.
  assert.equal(wheelTurns({ y: 524, height: 500, zoom: 1 }, row, 100), true)
  // The whole row in view: either way turns.
  assert.equal(wheelTurns({ y: -24, height: 1100, zoom: 1 }, row, 100), true)
})
