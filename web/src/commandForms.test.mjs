import test from 'node:test'
import assert from 'node:assert/strict'
import { inChinese, say } from './words-support.mjs'
import { FORMS, asksFirst, readerOf } from './commandForms.ts'
import { CHOICE_LABELS, PARAM_LABELS, humanize, initialText, parseValue, shownValue } from './params.ts'

test('every field and every choice a person is shown has a Chinese name', () => {
  const english = new Set([...Object.values(PARAM_LABELS), ...Object.values(CHOICE_LABELS)])
  for (const form of Object.values(FORMS)) {
    for (const key of form.fields) english.add(form.names?.[key] ?? PARAM_LABELS[key] ?? humanize(key))
    for (const names of Object.values(form.choices ?? {})) for (const name of Object.values(names)) english.add(name)
  }
  assert.deepEqual([...english].filter((text) => !inChinese(text)), [])
})

test('what a form says, and what is said when there is nothing to choose from, is in both languages', () => {
  const { t } = say('en-US')
  for (const form of Object.values(FORMS)) for (const key of [form.note, ...Object.values(form.choose ?? {}).map((choose) => choose.none)]) if (key) {
    t(key)
    say('zh-CN').t(key)
  }
})

test('a form names only what it has', () => {
  for (const [command, form] of Object.entries(FORMS)) {
    for (const key of [...(form.needs ?? []), ...(form.oneOf ?? []), ...(form.secret ?? []), ...Object.keys(form.when ?? {}), ...Object.keys(form.names ?? {}), ...Object.keys(form.choices ?? {}), ...Object.keys(form.choose ?? {})]) {
      assert.ok(form.fields.includes(key), `${command} ${key}`)
    }
    for (const key of [...(form.either ?? []).flat(), ...Object.keys(form.emptied ?? {}), ...Object.entries(form.along ?? {}).flatMap(([key, others]) => [key, ...others])]) assert.ok(form.fields.includes(key), `${command} ${key}`)
  }
})

test('the commands that can do nothing without a value ask for it, and run with one', () => {
  for (const command of ['file.setWatermark', 'file.protect', 'form.setTabOrder', 'form.setProps', 'file.setHeaderFooter', 'page.setBox']) {
    assert.ok(asksFirst(command, undefined) && asksFirst(command, {}), command)
    assert.ok(!asksFirst(command, { pages: [1] }), command)
  }
  assert.ok(!asksFirst('file.auditSpace', undefined))
})

test('a share is typed as a percentage, the sides as four numbers, and the choices of a list by what they show', () => {
  const share = { type: 'number', unit: 'ratio' }
  assert.equal(shownValue(share, 0.35), '35')
  assert.deepEqual(parseValue(share, '35'), { value: 0.35 })
  const sides = { type: 'object', description: 'The space left {left, top, right, bottom}, in points.' }
  assert.equal(initialText(sides, { left: 72, top: 36, right: 72, bottom: 0 }), '72, 36, 72, 0')
  assert.deepEqual(parseValue(sides, '1, 2, 3, 4'), { value: { left: 1, top: 2, right: 3, bottom: 4 } })
  assert.deepEqual(parseValue(sides, '1, 2'), { error: { kind: 'numbers', count: 4 } })
  const options = { type: 'array', items: { type: 'object', properties: { value: { type: 'string' }, label: { type: 'string' } } } }
  const was = [{ value: 'NO', label: 'Norway' }, { value: 'IS', label: 'Iceland' }]
  assert.equal(shownValue(options, was), 'Norway, Iceland')
  assert.deepEqual(parseValue(options, 'Iceland, Finland', was), { value: [{ value: 'IS', label: 'Iceland' }, { value: 'Finland', label: 'Finland' }] })
})

test('things of the document are chosen by what a person knows them by', async () => {
  const answers = {
    'form.listFields': { fields: [{ name: 'city', label: 'City', page: 4, kind: 'text', required: true }, { name: 'notes', page: 2, kind: 'text' }] },
    'link.list': { links: [{ page: 1, index: 2, toPage: 7, border: false, frame: {} }, { page: 3, index: 1, url: 'https://example.org/' }] },
    'bookmark.list': { bookmarks: [{ title: 'Part one', path: [1], page: 1, children: [{ title: 'Chapter 1', path: [1, 1], page: 2, children: [] }] }] },
    'file.getHiddenInfo': { categories: [{ category: 'metadata', label: 'Metadata', count: 0 }, { category: 'comments', label: 'Comments and markups', count: 4 }] },
  }
  const read = async (command) => answers[command]
  const choices = (command, key, locale = 'en-US') => FORMS[command].choose[key].load(read, { page: 1 }, say(locale))
  assert.deepEqual((await choices('form.setProps', 'field')).map(({ label, params, now }) => [label, params, now.required]), [['Page 4: City (city)', { field: 'city' }, true], ['Page 2: notes', { field: 'notes' }, undefined]])
  assert.deepEqual((await choices('link.edit', 'link', 'zh-CN')).map(({ label, params }) => [label, params]), [['第 1 页：到第 7 页', { page: 1, index: 2 }], ['第 3 页：https://example.org/', { page: 3, index: 1 }]])
  assert.deepEqual((await choices('bookmark.move', 'parent')).map(({ label, params, now }) => [label.trim(), params, now]), [['Part one', { parent: [1] }, undefined], ['Chapter 1', { parent: [1, 1] }, undefined]])
  assert.deepEqual((await choices('file.removeHidden', 'hiddenInfo')).map(({ label, params }) => [label, params]), [['Comments and markups (4)', { categories: 'comments' }]])
  for (const command of ['form.setProps', 'link.delete', 'bookmark.rename', 'file.removeHidden', 'image.edit', 'content.set', 'text.edit', 'accessibility.setAlt']) {
    for (const choose of Object.values(FORMS[command].choose)) assert.deepEqual(await choose.load(async () => null, { page: 1 }, say('en-US')), [], command)
  }
})

/** The choices of a field of `command`'s form, from a document that answers as `answers` says. */
const choicesOf = (command, key, answers, locale = 'en-US') => FORMS[command].choose[key].load(async (id, params) => (typeof answers[id] === 'function' ? answers[id](params ?? {}) : answers[id]), { page: 1 }, say(locale))

test('a place is moved or sized by drawing it: the forms of a link, of added content and of a picture have its rectangle, as it is', async () => {
  const frame = { x: 72, y: 90, width: 120, height: 14 }
  const answers = {
    'link.list': { links: [{ page: 2, index: 1, url: 'https://example.org/', border: false, frame }] },
    'content.list': { items: [{ page: 2, index: 1, kind: 'image', frame }] },
    'page.listImages': { images: [{ image: 1, rotation: 90, flipH: false, flipV: false, frame }] },
  }
  for (const [command, key] of [['link.edit', 'link'], ['content.set', 'added'], ['image.edit', 'image']]) {
    assert.ok(FORMS[command].fields.includes('frame'), command)
    assert.deepEqual((await choicesOf(command, key, answers))[0].now.frame, frame, command)
  }
  const { when } = FORMS['content.set']
  assert.ok(FORMS['content.set'].fields.includes('crop') && when.crop({ kind: 'image' }) && !when.crop({ kind: 'text' }))
})

test('what the document has is read to its end', async () => {
  const all = Array.from({ length: 250 }, (_, i) => ({ title: `Chapter ${i + 1}`, path: [1, i + 1], page: i + 1, children: [] }))
  const answers = {
    'bookmark.list': ({ offset = 0 }) => ({
      // The second part begins under a bookmark of the first.
      bookmarks: offset ? all.slice(offset, offset + 100) : [{ title: 'Part one', path: [1], page: 1, children: all.slice(0, 100) }],
      next: offset + 100 < all.length ? offset + 100 : null,
    }),
  }
  const choices = await choicesOf('bookmark.move', 'path', answers)
  assert.equal(choices.length, 251)
  assert.deepEqual(choices.at(-1).params, { path: [1, 250] })
  const [first, last] = [choices[1].label, choices.at(-1).label]
  assert.equal(first.length - first.trim().length, last.length - last.trim().length)
  assert.ok(last !== last.trim())
})

test('a read that fails is a failure, never nothing to choose from', async () => {
  const read = readerOf({ execute: async () => { throw new Error('the page could not be read') } })
  for (const [command, form] of Object.entries(FORMS)) {
    for (const choose of Object.values(form.choose ?? {})) await assert.rejects(choose.load(read, { page: 1 }, say('en-US')), /could not be read/, command)
    if (form.present) await assert.rejects(form.present(read, { id: 'thread:a' }), /could not be read/, command)
  }
})

test('a form says how a thing is, or that it does not know', async () => {
  const frame = { x: 72, y: 90, width: 120.5, height: 40 }
  const paragraphs = {
    'text.listParagraphs': { paragraphs: [
      { paragraph: 1, text: 'Heading', lines: [1], area: frame, baseFont: 'ABCDEF+Lora-BoldItalic', bold: true, italic: true, fontSize: 20 },
      { paragraph: 2, text: 'First line second line', lines: [2, 3], area: frame, baseFont: 'Helvetica', bold: false, italic: false, fontSize: 11 },
      { paragraph: 3, text: 'Note', lines: [4], area: frame, baseFont: 'CMBX10', fontSize: 11 },
    ] },
    'text.listLines': { lines: [{ line: 1, text: 'Heading' }, { line: 2, text: 'First line' }, { line: 3, text: 'second line' }, { line: 4, text: 'Note' }] },
  }
  const [heading, plain, line, , unsaid] = await choicesOf('text.edit', 'paragraph', paragraphs)
  assert.deepEqual([heading.now.bold, heading.now.italic, heading.now.width], [true, true, 120.5])
  assert.deepEqual([plain.now.bold, plain.now.italic], [false, false])
  // What the engine does not tell of one, or of any, is not known, which is not off.
  assert.deepEqual([unsaid.now.bold, unsaid.now.italic, plain.now.underline, plain.now.color, plain.now.align], [undefined, undefined, undefined, undefined, undefined])
  // A line of a paragraph is changed by itself, and keeps its look.
  assert.deepEqual([line.label.trim(), line.params], ['First line', { page: 1, line: 2 }])
  const { when } = FORMS['text.edit']
  assert.ok(when.bold({}) && when.width({}) && !when.bold({ line: '2' }))

  const [field] = await choicesOf('form.setProps', 'field', { 'form.listFields': { fields: [{ name: 'notes', kind: 'text', page: 1 }] } })
  // No limit and no tooltip are known to be none; whether it is locked is not told.
  assert.deepEqual([field.now.maxLength, field.now.label, field.now.locked], [null, null, undefined])
  assert.equal(FORMS['form.setProps'].emptied.maxLength, 0)

  const thread = { kind: 'oval', color: { gray: 0.5 }, comments: [{ body: 'Look here' }] }
  const now = await FORMS['comment.edit'].present(async () => ({ thread }), { id: 'thread:a' })
  assert.deepEqual(now, { kind: 'oval', body: 'Look here', color: undefined, fill: null })
})

test('a file with nothing hidden in it that has earlier versions is still cleaned of them', async () => {
  const { otherwise } = FORMS['file.removeHidden'].choose.hiddenInfo
  const revisions = (count) => async () => ({ total: 0, categories: [], earlierRevisions: count - 1 })
  assert.equal(await otherwise(revisions(1), say('zh-CN')), null)
  assert.match(await otherwise(revisions(2), say('zh-CN')), /1 个旧版本/)
  assert.match(await otherwise(revisions(4), say('en-US')), /3 earlier versions/)
})

test('a file whose earlier versions are not known can be cleaned', async () => {
  const { otherwise } = FORMS['file.removeHidden'].choose.hiddenInfo
  const read = async () => ({ total: 0, categories: [], earlierRevisions: null })
  assert.match(await otherwise(read, say('en-US')), /is not known\. Run this and save the document/)
})

test('a file with earlier versions that refuses to be cleaned says why', async () => {
  const { otherwise } = FORMS['file.removeHidden'].choose.hiddenInfo
  const notRemovableReason = "Sanitize document isn't possible in a signed document: it would rewrite the file and invalidate the signatures"
  const said = await otherwise(async () => ({ total: 0, categories: [], earlierRevisions: 2, notRemovableReason }), say('en-US'))
  assert.match(said, /^This document is signed/)
  assert.doesNotMatch(said, /Run this/)
})

test('a date is put in as all dates are written, or otherwise this once', async () => {
  const settings = (language) => ({ 'fillSign.setDateFormat': { format: 'dd.mm.yyyy', language, presets: ['mm/dd/yyyy', 'dd.mm.yyyy'], languages: [{ code: 'de', name: 'Deutsch' }] } })
  assert.deepEqual((await choicesOf('fillSign.add', 'format', settings('auto'))).map(({ params }) => params.format), ['dd.mm.yyyy', 'mm/dd/yyyy'])
  // The language that is chosen by itself is none to name.
  assert.deepEqual((await choicesOf('fillSign.add', 'language', settings('auto'))).map(({ params }) => params), [{}, { language: 'de' }])
  assert.deepEqual((await choicesOf('fillSign.add', 'language', settings('de'))).map(({ params }) => params), [{ language: 'de' }])
  assert.deepEqual((await choicesOf('fillSign.setDateFormat', 'language', settings('de'))).map(({ params }) => params), [{ language: 'auto' }, { language: 'de' }])
})

test('a choice with a comma in it stays one, and two that show the same keep their own values', () => {
  const options = { type: 'array', items: { type: 'object', properties: { value: { type: 'string' }, label: { type: 'string' } } } }
  const was = [{ value: 'P', label: 'Paris, France' }, { value: '1', label: 'Other' }, { value: '2', label: 'Other' }, { value: 'q', label: 'The "old" one' }]
  const shown = shownValue(options, was)
  assert.equal(shown, '"Paris, France", Other, Other, "The ""old"" one"')
  assert.deepEqual(parseValue(options, shown, was), { value: was })
  assert.deepEqual(parseValue(options, `${shown}, Rome`, was).value.at(-1), { value: 'Rome', label: 'Rome' })
  assert.deepEqual(parseValue(options, 'Other, Other', was).value.map(({ value }) => value), ['1', '2'])
})

test('how much of a picture is cut off is typed in percent', () => {
  const ratio = { type: 'number', unit: 'ratio' }
  const crop = { type: 'object', description: 'The share trimmed {left, top, right, bottom}, from 0 to 0.45.', properties: { left: ratio, top: ratio, right: ratio, bottom: ratio } }
  assert.equal(shownValue(crop, { left: 0.1, top: 0, right: 0.255, bottom: 0 }), '10, 0, 25.5, 0')
  assert.deepEqual(parseValue(crop, '10, 0, 25.5, 0'), { value: { left: 0.1, top: 0, right: 0.255, bottom: 0 } })
})

test('a paragraph is bold and italic as the engine says, whatever the name of its font', async () => {
  const of = async (font, bold, italic) => {
    const list = { 'text.listParagraphs': { paragraphs: [{ paragraph: 1, text: 'Heading', lines: [1], baseFont: font, bold, italic, fontSize: 20 }] }, 'text.listLines': { lines: [] } }
    const [{ now }] = await choicesOf('text.edit', 'paragraph', list)
    return [now.bold, now.italic]
  }
  assert.deepEqual(await of('CIDFont+F1', true, false), [true, false])
  assert.deepEqual(await of('Blackadder', false, true), [false, true])
})

test('a list whose next part does not begin further on is not read for ever', async () => {
  for (const next of [0, 100]) {
    let reads = 0
    const read = async () => {
      reads += 1
      assert.ok(reads < 5, 'it goes on reading')
      return { links: [{ page: 1, index: reads, url: 'https://example.org/' }], next }
    }
    const list = await FORMS['link.edit'].choose.link.load(read, { page: 1 }, say('en-US'))
    assert.deepEqual([list.length, reads], next ? [2, 2] : [1, 1])
  }
})

test('a blank choice of a list stays one', () => {
  const options = { type: 'array', items: { type: 'object', properties: { value: { type: 'string' }, label: { type: 'string' } } } }
  const was = [{ value: '', label: '' }, { value: 'a', label: 'Alpha' }]
  assert.equal(shownValue(options, was), '"", Alpha')
  assert.deepEqual(parseValue(options, '"", Alpha, Beta', was), { value: [...was, { value: 'Beta', label: 'Beta' }] })
  // Nothing between two commas is no choice.
  assert.deepEqual(parseValue(options, 'Alpha,, Beta', was).value.map(({ label }) => label), ['Alpha', 'Beta'])
})

test('a fill of grey or of four inks is shown as it looks, so that it can be taken away', async () => {
  const fillOf = async (fill) => (await FORMS['comment.edit'].present(async () => ({ thread: { kind: 'oval', fill, comments: [] } }), { id: 'thread:a' })).fill
  assert.deepEqual(await fillOf({ gray: 0.5 }), { rgb: '#808080' })
  assert.deepEqual(await fillOf({ cmyk: [0, 1, 1, 0] }), { rgb: '#FF0000' })
  assert.deepEqual(await fillOf({ cmyk: [0, 0, 0, 1] }), { rgb: '#000000' })
  assert.deepEqual(await fillOf({ rgb: '#12ab34' }), { rgb: '#12ab34' })
  assert.equal(await fillOf(undefined), null)
})
