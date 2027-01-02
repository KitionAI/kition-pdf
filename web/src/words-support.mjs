// What a person reads in each language, for the unit tests of the editor's words.
import assert from 'node:assert/strict'
import { readFile } from 'node:fs/promises'
import { CATALOGS, PHRASES } from './strings.ts'

/** The Chinese of the engine's English: this editor's, and the upstream catalogue's (context, English, Chinese). */
const upstream = new Map((await readFile(new URL('./i18n/upstream/zh-hans.tsv', import.meta.url), 'utf8')).split('\n').map((line) => line.split('\t').slice(1, 3)))
const chinese = (english) => PHRASES['zh-CN'][english] ?? upstream.get(english) ?? english

/** Whether a person who reads Chinese is shown `english` in Chinese; numbers and letters that are names stay as they are. */
export const inChinese = (english) => /[\u3400-\u9fff]/.test(chinese(english)) || !/[a-z]{2}/i.test(english.replace(/\bPDF\b|[IVXivx]+\b/g, ''))

/** `t` and `p` of the editor in `locale`: a sentence that is not there, or is not given what it names, is a mistake. */
export const say = (locale) => ({
  p: locale === 'zh-CN' ? chinese : (english) => english,
  t: (key, values = {}) => {
    const text = CATALOGS[locale][key]
    assert.ok(text, `${locale} has ${key}`)
    return text.replace(/\{(\w+)\}/g, (_, name) => {
      assert.ok(name in values, `${key} gets {${name}}`)
      return values[name]
    })
  },
})
