import test from 'node:test'
import assert from 'node:assert/strict'
import { isoDate, typedNumber, typedText, typedValue } from './fieldValue.ts'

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

test('a number is read in the field\'s own separators, and never as another number', () => {
  const euro = { valueKind: 'number', format: { kind: 'number', separator: 2 }, value: 1234.5 }
  assert.equal(typedValue(euro, '12,50'), 12.5)
  assert.equal(typedValue(euro, '1.234,56'), 1234.56)
  assert.equal(typedValue(euro, '1.234'), 1234)
  assert.equal(typedValue(euro, '12.5'), 12.5, 'a decimal point typed from habit')
  assert.equal(typedText(euro), '1234,5', 'it is edited with the mark it is typed with')
  assert.equal(typedValue(euro, typedText(euro)), 1234.5)
  assert.equal(typedNumber('1234,56', { separator: 3 }), 1234.56)
  assert.equal(typedNumber('1.234', { separator: 3 }), 1.234, 'a field that groups nothing has no thousands to read')
  assert.equal(typedNumber('1.234,5', { separator: 3 }), 1234.5, 'unless a comma follows')
  assert.equal(typedNumber("1'234.56", { separator: 4 }), 1234.56)
  assert.equal(typedNumber('1,234,567.5'), 1234567.5)
  assert.equal(typedNumber('-0.5'), -0.5)
  const plain = { valueKind: 'number', format: { kind: 'number', separator: 0 } }
  for (const text of ['12,50', '1,23', '1,2345', '1.234,56', '12,345,67', ',', '0x10', '1e3']) {
    assert.equal(typedValue(plain, text), text, `${text} goes as typed, and form.fill refuses it`)
  }
})
