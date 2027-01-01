import test from 'node:test'
import assert from 'node:assert/strict'
import { exportNotice, exportsSeveralFiles, pagesNamed } from './exportPages.ts'
import { CATALOGS } from './strings.ts'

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

test('a file that lacks a part of a page is told of', () => {
  const warnings = ['page 2 could not be read in full', 'page 5 could not be read in full']
  assert.equal(exportNotice({ data: '', warnings }), 'page 2 could not be read in full …')
  assert.equal(exportNotice({ data: '', warnings: warnings.slice(1) }), 'page 5 could not be read in full')
  for (const none of [{ data: '' }, { warnings: [] }, { warnings: 'page 2' }, null]) assert.equal(exportNotice(none), '')
})

test('the notice says no more of the file than the engine knows', () => {
  // The engine may say that it is not known whether the pages could be read, as of a file that is only shown.
  const notice = CATALOGS['en-US'].exportLacks.replace('{why}', 'whether the pages could be read in full is not known')
  assert.equal(notice, 'The file may lack something: whether the pages could be read in full is not known')
})
