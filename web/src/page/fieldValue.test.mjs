import test from 'node:test'
import assert from 'node:assert/strict'
import { isoDate, typedText, typedValue } from './fieldValue.ts'

test('a date typed in the field\'s own format fills it as an ISO 8601 date', () => {
  assert.equal(isoDate('12/18/2026', 'mm/dd/yyyy'), '2026-12-18')
  assert.equal(isoDate('18.12.26', 'dd.mm.yy'), '2026-12-18')
  assert.equal(isoDate('2026-02-30', 'yyyy-mm-dd'), null, 'no such day')
  assert.equal(isoDate('tomorrow', 'mm/dd/yyyy'), null)
  const date = { valueKind: 'date', format: { kind: 'date', pattern: 'mm/dd/yyyy' }, value: '2026-12-18', display: '12/18/2026' }
  assert.equal(typedValue(date, '1/2/2027'), '2027-01-02')
  assert.equal(typedValue(date, 'soon'), 'soon', 'what does not read goes as typed, and form.fill refuses it')
  assert.equal(typedText(date), '12/18/2026', 'it is edited as it shows')
})

test('a number field takes a number; a text field the text', () => {
  assert.equal(typedValue({ valueKind: 'number' }, '1,234.5'), 1234.5)
  assert.equal(typedValue({ valueKind: 'number' }, 'twelve'), 'twelve')
  assert.equal(typedValue({ valueKind: 'text' }, '42'), '42')
  assert.equal(typedText({ valueKind: 'number', value: 12.5 }), '12.5')
  assert.equal(typedText({ valueKind: 'text', value: null }), '')
})
