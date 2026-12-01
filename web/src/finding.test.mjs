import test from 'node:test'
import assert from 'node:assert/strict'
import { byPage } from './finding.ts'

test('search results are grouped by page in their order', () => {
  const groups = byPage([{ page: 1, rects: [] }, { page: 1, rects: [] }, { page: 3, rects: [] }])
  assert.deepEqual(groups.map((group) => [group.page, group.matches.length]), [[1, 2], [3, 1]])
  assert.deepEqual(byPage([]), [])
})
