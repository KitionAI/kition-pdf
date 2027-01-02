import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { exportLacks, exportNotice, exportsSeveralFiles, pagesNamed } from './exportPages.ts'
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

/** The editor's strings of `locale`, as `createKitStrings` fills them in. */
const stringsOf = (locale) => (key, values = {}) => {
  const text = CATALOGS[locale][key]
  assert.ok(text, `${locale} has ${key}`)
  return text.replace(/\{(\w+)\}/g, (_, name) => values[name])
}
const WHY = ', so the file may lack some of it: content stream 1 (object 5): FlateDecode: corrupt data: unexpected end of deflate data'

test('a person reads once, in the language of the editor, which pages the file may lack a part of', () => {
  const of = (...warnings) => ['en-US', 'zh-CN'].map((locale) => exportLacks({ data: '', warnings }, stringsOf(locale)))
  assert.deepEqual(of(`page 2 could not be read in full${WHY}`), [
    ['The file may lack something: page 2 could not be read in full. Compare that page with this document.'],
    ['文件里可能缺少内容：第 2 页没有读完整，请对照原文件检查这一页。'],
  ])
  // Every page is named, in one sentence, whichever of the engine's words name it.
  assert.deepEqual(of(`page 2 could not be read in full${WHY}`, `page 7 could not be read in full${WHY}`, 'pages 3-4, 9 could not be read in full either'), [
    ['The file may lack something: pages 2-4, 7, 9 could not be read in full. Compare those pages with this document.'],
    ['文件里可能缺少内容：第 2-4、7、9 页没有读完整，请对照原文件检查这几页。'],
  ])
  // A page that holds too much to be checked, one whose pages are not known, and words this editor has none for.
  const [english, chinese] = of('page 3 could not be checked in full, so the file may lack some of it: its content takes more than 512 MiB to read', 'whether the pages could be read in full is not known: its page tree is damaged', 'some new words of /FlateDecode')
  assert.equal(english.length, 3)
  for (const line of chinese) assert.doesNotMatch(line, /[a-z]/i, line)
  for (const line of [...english, ...chinese]) assert.doesNotMatch(line, /stream|object|Decode|MiB|page tree/, line)
  for (const nothing of [{ data: '' }, { warnings: [] }, { warnings: 'page 2' }, null]) assert.deepEqual(exportLacks(nothing, stringsOf('en-US')), [])
})

test('the pages are found in the words the engine has for them', async () => {
  const source = await readFile(new URL('../../crates/engine/engine/src/unread.rs', import.meta.url), 'utf8')
  const words = await readFile(new URL('../../crates/engine/edit/src/unread.rs', import.meta.url), 'utf8')
  const text = await readFile(new URL('../../crates/engine/engine/src/export.rs', import.meta.url), 'utf8')
  assert.ok(source.includes('format!("page {page} {what}, so the file may lack some of it: {why}")') && source.includes('format!("{} {what} either"'))
  for (const what of ['could not be read in full', 'could not be checked in full']) assert.ok(words.includes(`"${what}"`), what)
  assert.ok(text.includes('"whether the pages could be read in full is not known: {why}"'))
})

test('the console is told the page and nothing that is in the document', () => {
  const engine = [
    'page 2 could not be read in full, so the file may lack some of it: object 14: unexpected keyword "Robin"',
    'pages 4-6, 9 could not be checked in full either',
    'page 3 of budget.pdf could not be read in full, so its picture here may lack some of it: /Logo',
    'whether the pages could be read in full is not known: object 3 is damaged',
  ]
  assert.deepEqual(engine.map((warning) => exportNotice({ warnings: [warning] })), [
    'page 2 could not be read in full',
    'pages 4-6, 9 could not be checked in full',
    'not all of the document could be read in full',
    'whether the pages could be read in full is not known',
  ])
})
