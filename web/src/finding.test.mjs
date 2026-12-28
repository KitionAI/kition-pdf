import test from 'node:test'
import assert from 'node:assert/strict'
import { paletteMatches } from '@kition/base/editor'
import { byPage } from './finding.ts'

test('search results are grouped by page in their order', () => {
  const groups = byPage([{ page: 1, rects: [] }, { page: 1, rects: [] }, { page: 3, rects: [] }])
  assert.deepEqual(groups.map((group) => [group.page, group.matches.length]), [[1, 2], [3, 1]])
  assert.deepEqual(byPage([]), [])
})

test('the palette finds a command by every word typed, in either language or by its id', () => {
  const commands = [
    { id: 'page.rotate', title: 'Rotate pages', label: '旋转页面' },
    { id: 'bookmark.add', title: 'Add a bookmark', label: '添加书签' },
  ]
  assert.deepEqual(paletteMatches(commands, 'rotate').map((c) => c.id), ['page.rotate'])
  assert.deepEqual(paletteMatches(commands, '书签').map((c) => c.id), ['bookmark.add'])
  assert.deepEqual(paletteMatches(commands, 'ADD book').map((c) => c.id), ['bookmark.add'])
  assert.deepEqual(paletteMatches(commands, 'page.').map((c) => c.id), ['page.rotate'])
  assert.equal(paletteMatches(commands, '').length, 2)
  assert.equal(paletteMatches(commands, 'zzz').length, 0)
})
