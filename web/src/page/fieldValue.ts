/**
 * A form field's value as the person types it and as `form.fill` takes it (the fields protocol):
 * each value kind has one JSON form, so what is typed into a number field goes as a number and
 * what is typed into a date field goes as an ISO 8601 date, read in the field's own format.
 */

/**
 * What `form.listFields` says of a field's format: a date field's pattern (`mm/dd/yyyy`), a number
 * field's separators (0 `1,234.56`, 1 `1234.56`, 2 `1.234,56`, 3 `1234,56`, 4 `1'234.56`).
 */
export type FieldFormat = { kind?: string; pattern?: string; separator?: number }

type Typed = { valueKind?: string; format?: FieldFormat | null; display?: string | null; value?: unknown }

/** The order of the year, month and day in a date pattern (`mm/dd/yyyy` → `mdy`). */
function order(pattern: string): string {
  let out = ''
  for (const letter of pattern.replace(/dddd|ddd/g, ' ')) {
    const part = letter === 'y' ? 'y' : letter === 'm' ? 'm' : letter === 'd' ? 'd' : ''
    if (part && !out.includes(part)) out += part
  }
  return out
}

/** A date typed in `pattern`'s order as `YYYY-MM-DD`, or null when it does not read as one. */
export function isoDate(text: string, pattern: string): string | null {
  const numbers = text.match(/\d+/g) ?? []
  const parts = order(pattern)
  if (parts.length !== 3 || numbers.length !== 3) return null
  const at = (part: string) => Number(numbers[parts.indexOf(part)])
  let year = at('y')
  if (numbers[parts.indexOf('y')]!.length <= 2) year += year < 50 ? 2000 : 1900
  const month = at('m')
  const day = at('d')
  const date = new Date(Date.UTC(year, month - 1, day))
  if (date.getUTCFullYear() !== year || date.getUTCMonth() !== month - 1 || date.getUTCDate() !== day) return null
  return `${String(year).padStart(4, '0')}-${String(month).padStart(2, '0')}-${String(day).padStart(2, '0')}`
}

/** Whether the field writes its decimals after a comma. */
const decimalComma = (format: FieldFormat | null | undefined) => format?.separator === 2 || format?.separator === 3

/**
 * The number `text` is in the field's own separators, or null when it does not read as one: `12,50`
 * is 12.5 where decimals follow a comma and no number elsewhere, never 1250.
 */
export function typedNumber(text: string, format?: FieldFormat | null): number | null {
  const comma = decimalComma(format)
  const plain = text.replace(/\s/g, '')
  // A field that groups nothing (3) has points between thousands only where a comma follows them.
  const points = format?.separator === 2 ? /^[+-]?\d{1,3}(\.\d{3})+(,\d*)?$/ : /^[+-]?\d{1,3}(\.\d{3})+,\d*$/
  const grouped = comma ? points : /^[+-]?\d{1,3}(([,'’])\d{3})(\2\d{3})*(\.\d*)?$/
  const digits = grouped.test(plain) ? plain.replace(comma ? /\./g : /[,'’]/g, '') : plain
  // A point left in a comma field is a decimal point typed from habit: `12.5` groups nothing.
  const pointed = comma ? digits.replace(',', '.') : digits
  return /^[+-]?(\d+(\.\d*)?|\.\d+)$/.test(pointed) ? Number(pointed) : null
}

/** What a typed text fills the field with: a number for a number field, an ISO date for a date field (the text itself when it does not read, which `form.fill` refuses), the text for any other. */
export function typedValue(field: Typed, text: string): unknown {
  if (text.trim() === '') return text
  if (field.valueKind === 'number') {
    return typedNumber(text, field.format) ?? text
  }
  if (field.valueKind === 'date') return isoDate(text, field.format?.pattern ?? 'yyyy-mm-dd') ?? text
  return text
}

/** The text a field shows to be edited: a date in its own format, a number with its own decimal mark, any other value as it is. */
export function typedText(field: Typed): string {
  if (field.valueKind === 'date' && typeof field.display === 'string') return field.display
  const value = field.value
  if (typeof value === 'number' && decimalComma(field.format)) return String(value).replace('.', ',')
  return value == null || typeof value === 'boolean' ? '' : Array.isArray(value) ? value.map(String).join(', ') : String(value)
}
