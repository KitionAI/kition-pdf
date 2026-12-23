import test from 'node:test'
import assert from 'node:assert/strict'
import { exportsSeveralFiles, pagesNamed } from './exportPages.ts'

test('a range names each page once, in the order given', () => {
  assert.deepEqual(pagesNamed('1-3,5', 5), [1, 2, 3, 5])
  assert.deepEqual(pagesNamed(' 3 , 1-3 ', 3), [3, 1, 2])
})

test('a range the engine refuses names no page', () => {
  for (const refused of ['', '0', '4', '3-1', '1-', 'a', '1,,2', '1-2-3', undefined, 2]) assert.deepEqual(pagesNamed(refused, 3), [], String(refused))
})

test('only pictures of more than one page write several files', () => {
  assert.equal(exportsSeveralFiles('png', 'allPictures', undefined, 3), true)
  assert.equal(exportsSeveralFiles('png', 'allPictures', undefined, 1), false)
  assert.equal(exportsSeveralFiles('jpg', 'range', '2-3', 3), true)
  assert.equal(exportsSeveralFiles('jpg', 'range', '2', 3), false)
  assert.equal(exportsSeveralFiles('jpg', 'current', '1-3', 3), false)
  assert.equal(exportsSeveralFiles('docx', 'range', '1-3', 3), false)
})
