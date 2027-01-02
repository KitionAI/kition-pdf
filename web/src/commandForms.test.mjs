import test from 'node:test'
import assert from 'node:assert/strict'
import { inChinese, say } from './words-support.mjs'
import { FORMS, asksFirst } from './commandForms.ts'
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
