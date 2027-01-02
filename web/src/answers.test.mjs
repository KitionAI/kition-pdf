import test from 'node:test'
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { inChinese, say } from './words-support.mjs'
import { ANSWERED, FOUND_OF, answerOf, propertiesAnswer, refusalOf } from './answers.ts'
import { AGENT_COMMANDS, FORMS } from './commandForms.ts'

const source = (path) => readFile(new URL(path, import.meta.url), 'utf8')

test('a check is answered with what is wrong, where, and what to do', () => {
  const pdfa = { compliant: false, level: 'PDF/A-2b', issues: [
    { clause: '6.2.11.4', fixable: true, message: "The font Helvetica isn't embedded", page: null },
    { clause: '6.3.3', fixable: false, message: 'A Widget annotation has no appearance stream', page: 2 },
    { clause: '6.3.3', fixable: false, message: 'A Widget annotation has no appearance stream', page: 4 },
  ] }
  const { text, rows, next } = answerOf('pdfa.verify', pdfa, say('zh-CN'))
  assert.match(text, /不符合 PDF\/A-2b/)
  assert.deepEqual(rows, [{ name: '字体 Helvetica 没有嵌入文件', value: '' }, { name: '表单域没有自己的外观', value: '第 2、4 页' }])
  assert.match(next, /另存为 PDF\/A/)
  assert.equal(answerOf('pdfa.verify', { compliant: true, level: 'PDF/A-2b', issues: [] }, say('en-US')).rows, undefined)
  // What could not be changed is said after saving as PDF/A too: that is no success.
  assert.match(answerOf('pdfa.convert', { ...pdfa, issues: pdfa.issues.slice(1) }, say('en-US')).text, /not PDF\/A-2b yet/)

  const checked = answerOf('accessibility.check', { failed: 2, manual: 1, passed: 18, results: [
    { rule: 'title', name: 'Title', status: 'failed', findings: [{ message: 'The document has no title', page: null }] },
    { rule: 'tagged-content', name: 'Tagged content', status: 'failed', findings: [{ message: 'x', page: 2 }, { message: 'y', page: 2 }, { message: 'z', page: 3 }] },
    { rule: 'logical-reading-order', name: 'Logical Reading Order', status: 'manual', findings: [] },
    { rule: 'bookmarks', name: 'Bookmarks', status: 'passed', findings: [] },
  ] }, say('en-US'))
  assert.deepEqual(checked.rows, [{ name: 'Title', value: 'Failed. Put it right with Fix an accessibility problem' }, { name: 'Tagged content', value: 'Pages 2, 3' }, { name: 'Logical Reading Order', value: 'Needs manual check' }])

  assert.deepEqual(answerOf('signature.list', { count: 0, signatures: [] }, say('zh-CN')), { text: '本文档没有签名。' })
  assert.equal(answerOf('file.getHiddenInfo', { categories: [{ label: 'Metadata', count: 0 }] }, say('en-US')).text, 'Nothing hidden was found in this document.')
  assert.equal(answerOf('form.detectFields', { fields: [] }, say('zh-CN')).text, '未检测到表单域')
  assert.deepEqual(answerOf('file.auditSpace', { categories: [{ category: 'Images', bytes: 0, share: 0 }, { category: 'Fonts', bytes: 2048, share: 0.8 }, { category: 'Forms', bytes: 512, share: 0.2 }] }, say('en-US')).rows, [{ name: 'Fonts', value: '2.0 KB (80.0%)' }, { name: 'Forms', value: '512 B (20.0%)' }])
  const changes = [{ kind: 'replaced', old: { text: 'May', page: 1 }, new: { text: 'June', page: 2 } }, { kind: 'deleted', old: { text: 'soon', page: 3 }, new: { text: '', page: 3 } }]
  const compared = answerOf('file.compare', { identical: false, replaced: 1, inserted: 0, deleted: 1, changes }, say('en-US'))
  assert.deepEqual([compared.text, compared.rows], ['1 replaced, 0 inserted, 1 deleted.', [{ name: '“May” became “June”', value: 'Page 2' }, { name: 'Deleted: “soon”', value: 'Page 3' }]])
  assert.equal(answerOf('file.compare', { identical: true, changes: [] }, say('zh-CN')).rows, undefined)
  assert.equal(answerOf('file.compareMark', { comments: 2 }, say('zh-CN')).text, '已把 2 处差异标为批注。')
  assert.equal(answerOf('page.rotate', {}, say('en-US')), null)
})

test('what the engine finds and refuses has words for a person', async () => {
  // What the PDF/A check finds, where it tells it apart from what a conversion did.
  const preflight = (await source('../../crates/engine/preflight/src/lib.rs')).split('#[cfg(test)]')[0]
  const issues = [...preflight.matchAll(/issue\(\s*"[\d.]+",\s*(?:format!\()?"([^"]+)"/g)].map(([, text]) => text.replace(/\{\w*\}/g, '{name}'))
  assert.ok(issues.length > 20, `${issues.length} messages`)
  assert.deepEqual(issues.filter((text) => !inChinese(text)), [])
  assert.deepEqual(issues.filter((text) => text.includes('{name}') && !FOUND_OF.includes(text)), [])
  // The rules of the accessibility check, and the parts of a file and the hidden information that are counted.
  const rules = [...(await source('../../crates/engine/a11y/src/lib.rs')).matchAll(/"[\w-]+",\s*C::\w+,\s*"([^"]+)"/g)].map(([, name]) => name)
  assert.equal(rules.length, 32)
  assert.deepEqual(rules.filter((text) => !inChinese(text)), [])
  // Refusals of commands that have nothing to do here.
  for (const words of ['there are no links to remove', 'no unlinked web addresses were found in the text', 'there are no redaction marks', 'this document has no tagged headings to make bookmarks from', "the document isn't protected", 'there is nothing to remove', 'the document has no tags']) {
    const refused = refusalOf(new Error(words))
    assert.ok(refused?.nothing, words)
    for (const locale of ['en-US', 'zh-CN']) say(locale).t(refused.key, refused.values)
  }
  assert.equal(say('zh-CN').t('pageOutOfRange', refusalOf('page.move: page 99 is out of range: the document has 8 pages').values), '没有第 99 页：这份文档共 8 页。')
  assert.equal(refusalOf(new Error('corrupt data')), null)
})

test('a list that is cut off says so, and where the rest is', () => {
  const compared = (count) => answerOf('file.compare', { identical: false, replaced: 0, inserted: count, deleted: 0, changes: Array.from({ length: Math.min(count, 500) }, (_, i) => ({ kind: 'inserted', old: { text: '', page: 1 }, new: { text: `word ${i}`, page: 1 } })) }, say('en-US'))
  const [all, cut] = [compared(200), compared(201)]
  assert.equal(all.rows.length, 200)
  assert.equal(all.next, 'Mark differences as comments shows them on the pages.')
  assert.equal(cut.rows.length, 200)
  assert.match(cut.next, /^Only the first 200 are listed here\./)
})

test('a file that is only shown is no file without comments, signatures or hidden information', async () => {
  // The words are the engine's own.
  const engine = (await source('../../crates/engine/engine/src/lib.rs')).match(/only the pages of this document can be shown[^"{]*/)?.[0]
  const shown = refusalOf(new Error(`signature.list: ${engine}it cannot be read`))
  assert.deepEqual([shown.key, shown.nothing], ['onlyShown', false])
  for (const locale of ['en-US', 'zh-CN']) assert.ok(!/only the pages|structure/.test(say(locale).t(shown.key)))
  const none = refusalOf(new Error('the document has no comments'))
  assert.deepEqual([none.key, none.nothing], ['noComments', true])
})

test('a page that is damaged is told as that', async () => {
  const engine = (await source('../../crates/engine/engine/src/lib.rs')).match(/"page \{\} \{what\}, so this could not be looked for[^"{]*/)[0]
  const damaged = refusalOf(new Error(engine.slice(1).replace('{}', '3').replace('{what}', 'could not be read in full')))
  assert.deepEqual([damaged.key, damaged.values, damaged.nothing], ['pageNotRead', { page: '3' }, false])
  assert.match(say('zh-CN').t(damaged.key, damaged.values), /^第 3 页有损坏/)
})

test('a page that is too large to look through is not called damaged', async () => {
  const engine = (await source('../../crates/engine/engine/src/lib.rs')).match(/"page \{\} \{what\}, so this could not be looked for[^"{]*/)[0]
  const what = (await source('../../crates/engine/edit/src/unread.rs')).match(/const COULD_NOT_BE_CHECKED: &str = "([^"]+)"/)[1]
  const large = refusalOf(new Error(engine.slice(1).replace('{}', '3').replace('{what}', what)))
  assert.deepEqual([large.key, large.values, large.nothing], ['pageNotSearched', { page: '3' }, false])
  assert.match(say('zh-CN').t(large.key, large.values), /^第 3 页的内容太多/)
  assert.doesNotMatch(say('en-US').t(large.key, large.values), /damaged/)
})

test('a signed or a protected file is refused in the person\'s words, with what to do next', async () => {
  const engine = await source('../../crates/engine/engine/src/lib.rs')
  const said = (name) => new RegExp(`#\\[error\\("([^"]+)"\\)\\]\\s+${name}\\(`).exec(engine)[1].replace('{0}', 'Remove hidden information')
  for (const [name, key, next] of [['SignedRewrite', 'signedRewrite', /签名之前的文件/], ['NotPermitted', 'notAllowed', /没有限制的文件/]]) {
    const refused = refusalOf(new Error(`file.removeHidden: ${said(name)}`))
    assert.deepEqual([refused?.key, refused?.nothing], [key, false])
    assert.match(say('zh-CN').t(key), next)
    for (const locale of ['en-US', 'zh-CN']) assert.doesNotMatch(say(locale).t(key), /owner|rewrite|file\./)
  }
})

test('finding what is hidden sends nobody to a removal that is refused', () => {
  const answer = (notRemovableReason, earlierRevisions = 1) => answerOf('file.getHiddenInfo', { total: 0, categories: [], earlierRevisions, notRemovableReason }, say('en-US'))
  assert.match(answer(null).next, /^Remove hidden information takes out/)
  const signed = answer("Sanitize document isn't possible in a signed document: it would rewrite the file and invalidate the signatures")
  assert.deepEqual(signed.rows, answer(null).rows)
  assert.match(signed.next, /signed.*from before it was signed/)
  assert.match(answer("the document's security settings don't allow changes to the document; open it with the owner password to make this change").next, /protected.*without them/)
  assert.match(answer('the edited document could not be written: unsupported').next, /cannot be written anew here/)
  for (const why of [signed, answer('unsupported', null)]) assert.doesNotMatch(why.next, /Remove hidden information/)
})

test('earlier versions that could not be looked for are not told as none', () => {
  const answer = (count) => answerOf('file.getHiddenInfo', { total: count, categories: [{ category: 'comments', label: 'Comments and markups', count }], earlierRevisions: null }, say('en-US'))
  assert.deepEqual(answer(0).rows, [{ name: 'Earlier versions of the document in its file', value: 'Not known' }])
  assert.match(answer(0).text, /could not be looked for/)
  assert.deepEqual(answer(4).rows.map(({ value }) => value), ['4', 'Not known'])
  for (const count of [0, 4]) assert.match(answer(count).next, /damaged.*Run Remove hidden information and save/)
})

test('a style that a font does not have is refused in the person\'s words', async () => {
  const text = await source('../../crates/engine/edit/src/text.rs')
  const said = (name) => new RegExp(`const ${name}: &str = "([^"]+)"`).exec(text)[1]
  for (const [words, key] of [[`Lora-Regular: ${said('ONE_SLANT')}`, 'oneSlant'], [said('NOT_SLANTED'), 'noItalic']]) {
    assert.equal(refusalOf(new Error(words))?.key, key)
    for (const locale of ['en-US', 'zh-CN']) assert.ok(!/fontFamily/.test(say(locale).t(key)))
  }
})

test('a font alone is not changed where nobody knows whether the text is bold, and the person is asked', async () => {
  const words = (await source('../../crates/engine/automation/src/lib.rs')).match(/nothing in the file says whether this paragraph is bold[^"]*/)[0]
  assert.equal(refusalOf(new Error(`text.edit: ${words}`))?.key, 'boldNotKnown')
  assert.match(say('zh-CN').t('boldNotKnown'), /请在“粗体”里选“是”或“否”/)
  assert.doesNotMatch(say('en-US').t('boldNotKnown'), /true|false/)
})

test('earlier versions of the file are told among what is hidden, also when nothing else is', () => {
  const answer = (count, earlierRevisions) => answerOf('file.getHiddenInfo', { total: count, categories: [{ category: 'comments', label: 'Comments and markups', count }], earlierRevisions }, say('en-US'))
  assert.equal(answer(0, 0).rows, undefined)
  assert.deepEqual(answer(0, 1).rows, [{ name: 'Earlier versions of the document in its file', value: '1' }])
  assert.deepEqual(answer(4, 2).rows.map(({ value }) => value), ['4', '2'])
  assert.match(answer(0, 1).next, /Save the document after it/)
  assert.doesNotMatch(answer(4, 0).next, /Save/)
})

test('what a person is asked for or told is no agent\'s command', () => {
  for (const command of [...ANSWERED, ...Object.keys(FORMS)]) assert.ok(!AGENT_COMMANDS.has(command), command)
})

test('the facts of Properties are in the language of the editor, and what the file says stays as it is', async () => {
  const read = { facts: [{ label: 'File size', value: '31.0 KB (31,744 bytes)' }, { label: 'Tagged', value: 'No' }, { label: 'Security', value: 'None' }, { label: 'Producer', value: 'Pages' }], metadata: { title: 'None' } }
  const shown = JSON.parse(propertiesAnswer(JSON.stringify(read), say('zh-CN').p))
  assert.deepEqual(shown, { facts: [{ label: 'File size', value: '31.0 KB (31,744 字节)' }, { label: 'Tagged', value: '否' }, { label: 'Security', value: '无' }, { label: 'Producer', value: 'Pages' }], metadata: { title: 'None' } })
  assert.equal(propertiesAnswer(null, say('zh-CN').p), null)
  // Every label and every word of the engine's.
  const engine = (await source('../../crates/engine/automation/src/conventions.rs')).split('fn facts(')[1].split('\n}\n')[0]
  const words = [...engine.matchAll(/"([A-Z][\w ]+)"/g)].map(([, text]) => text).filter((text) => !['Link', 'Widget', 'Popup', 'JavaScript'].includes(text))
  assert.ok(words.length > 15, String(words))
  assert.deepEqual(words.filter((text) => !inChinese(text)), [])
})
