/**
 * What a person reads of a command that answers instead of changing the document (a check, a count, a list of
 * signatures): a sentence, which shows as a notice, and with `rows` a dialog of them. An agent gets the answer itself.
 */

export type Row = { name: string; value?: string }
export type Answer = { text: string; rows?: Row[]; /** What to do next, under the rows. */ next?: string; level?: 'info' | 'success' }

type Say = { t: (key: string, values?: Record<string, string>) => string; p: (english: string) => string }
type Item = Record<string, unknown>

const items = (answer: unknown, key: string): Item[] => {
  const list = (answer as Item | null)?.[key]
  return Array.isArray(list) ? list : []
}
const count = (answer: unknown, key: string) => Number((answer as Item | null)?.[key] ?? 0)

/** What the PDF/A check finds wrong that has a name from the file in it, as the phrases have it. */
export const FOUND_OF = [
  "The font {name} isn't embedded",
  'A {name} annotation has no appearance stream',
  "A {name} annotation isn't set to print, or is hidden",
  'A {name} annotation has additional actions',
  "{name} annotations aren't allowed",
  "A {name} action isn't allowed",
  'Page {name} has additional actions',
  "The metadata doesn't identify the file as {name}",
  'The file is PDF {name}; this part of PDF/A ends at PDF 1.7',
]
const FOUND = FOUND_OF.map((phrase) => ({ phrase, of: new RegExp(`^${phrase.replace(/[.*+?^$()|[\]\\]/g, '\\$&').replace('{name}', '(.+)')}$`) }))

/** What a person calls the kinds of annotation of a PDF file; the others are named as they are. */
const KINDS: Record<string, string> = { Widget: 'Form field', Text: 'Note', FreeText: 'Text box', StrikeOut: 'Strikethrough', Square: 'Rectangle', Circle: 'Oval', PolyLine: 'Connected lines', Ink: 'Freehand', Caret: 'Insert text', FileAttachment: 'Attachment' }

function found(message: string, p: Say['p']): string {
  for (const { phrase, of } of FOUND) {
    const name = of.exec(message)?.[1]
    if (name) return p(phrase).replace('{name}', () => (phrase.includes('annotation') ? p(KINDS[name] ?? name) : name))
  }
  return p(message)
}

/** The pages (1-based) the findings are on, each once: nothing for what is of the whole document. */
const pagesOf = (findings: readonly Item[]) => [...new Set(findings.map(({ page }) => page).filter((page): page is number => typeof page === 'number'))].sort((a, b) => a - b)

/** The most pages a row names. */
const NAMED = 12

function onPages(findings: readonly Item[], { t }: Say): string {
  const pages = pagesOf(findings)
  if (!pages.length) return ''
  const named = pages.slice(0, NAMED).join(t('pagesJoin'))
  return pages.length > 1 ? t(pages.length > NAMED ? 'onPagesMore' : 'onPages', { pages: named }) : t('onThePage', { pages: named })
}

function pdfa(answer: unknown, say: Say, fixed: boolean): Answer {
  const { t, p } = say
  const level = String((answer as Item).level ?? 'PDF/A-2b')
  const all = items(answer, 'issues')
  if ((answer as Item).compliant === true) return { text: t(fixed ? 'pdfaMade' : 'pdfaYes', { level }), level: 'success' }
  const by = new Map<string, Item[]>()
  for (const issue of all) by.set(String(issue.message), [...(by.get(String(issue.message)) ?? []), issue])
  const fixable = !fixed && all.some((issue) => issue.fixable === true)
  return {
    text: t(fixed ? 'pdfaLeft' : 'pdfaNo', { level }),
    rows: [...by].map(([message, issues]) => ({ name: found(message, p), value: onPages(issues, say) })),
    next: t(fixable ? 'pdfaFixable' : 'pdfaSource'),
  }
}

/** The rules of the accessibility check a person can put right in this editor, and with what. */
const FIXED_HERE: Record<string, string> = { primaryLanguage: 'a11yFix', title: 'a11yFix', tabOrder: 'a11yFix', 'figures-alt-text': 'a11yFixAlt', 'field-descriptions': 'a11yFixTooltip' }

function accessibility(answer: unknown, say: Say): Answer {
  const { t, p } = say
  const of = (status: string) => items(answer, 'results').filter((result) => result.status === status)
  const failed = of('failed')
  const manual = of('manual').map((result) => ({ name: p(String(result.name)), value: p('Needs manual check') }))
  return {
    text: failed.length ? t('a11yProblems', { count: String(failed.length) }) : t('a11yNone'),
    rows: [
      ...failed.map((result) => {
        const where = onPages(items(result, 'findings'), say)
        const how = FIXED_HERE[String(result.rule)]
        return { name: p(String(result.name)), value: [where || p('Failed'), how ? t(how) : ''].filter(Boolean).join(t('sentencesJoin')) }
      }),
      ...manual,
    ],
    ...(failed.some((result) => !FIXED_HERE[String(result.rule)]) ? { next: t('a11ySource') } : {}),
  }
}

function signatures(answer: unknown, { t, p }: Say): Answer {
  const all = items(answer, 'signatures')
  if (!all.length) return { text: p('This document has no signatures.') }
  const state = { valid: 'signatureValid', invalid: 'signatureInvalid', unknown: 'signatureUnknown', unsigned: 'signatureEmpty' }
  const changed = all.some((one) => one.signed && one.modification && one.modification !== 'none')
  return {
    text: (answer as Item).allValid === true ? p('Signed and all signatures are valid.') : t('signaturesCount', { count: String(count(answer, 'signed')) }),
    rows: all.map((one) => ({
      name: String(one.signer ?? one.field ?? ''),
      value: [t(state[one.status as keyof typeof state] ?? 'signatureUnknown'), one.date ? String(one.date) : ''].filter(Boolean).join(t('sentencesJoin')),
    })),
    ...(changed ? { next: t('signatureChanged') } : {}),
  }
}

/** The most differences listed: the rest are on the pages (the engine lists 500 at most). */
const LISTED = 200

/** Bytes as the person reads them. */
const size = (bytes: number) => (bytes < 1024 ? `${bytes} B` : bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(1)} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`)

/** How many earlier versions `file.getHiddenInfo` counts in the file; null where they could not be looked for. */
export function earlierVersions(answer: unknown): number | null {
  const { earlierRevisions = 0 } = (answer ?? {}) as Item
  return earlierRevisions === null ? null : Number(earlierRevisions)
}

/** What a person is told where `file.removeHidden` would refuse the file (a key of the strings); null where it would not. */
export function notRemovable(answer: unknown): string | null {
  const reason = (answer as Item | null)?.notRemovableReason
  if (!reason) return null
  const key = refusalOf(reason)?.key
  return key === 'signedRewrite' ? 'hiddenSigned' : key === 'notAllowed' ? 'hiddenNotAllowed' : 'hiddenNotHere'
}

const ANSWERS: Record<string, (answer: unknown, say: Say) => Answer | null> = {
  'accessibility.check': accessibility,
  'pdfa.verify': (answer, say) => pdfa(answer, say, false),
  'pdfa.convert': (answer, say) => pdfa(answer, say, true),
  'signature.list': signatures,
  'file.getHiddenInfo': (answer, { t, p }) => {
    const rows = items(answer, 'categories').filter((category) => Number(category.count) > 0).map((category) => ({ name: p(String(category.label)), value: String(category.count) }))
    const counted = rows.length > 0
    // What was changed or deleted since an earlier version is in the file all the same, and nowhere to be seen.
    const earlier = earlierVersions(answer)
    if (earlier !== 0) rows.push({ name: t('hiddenEarlierVersions'), value: earlier === null ? t('hiddenNotKnown') : String(earlier) })
    if (!rows.length) return { text: t('hiddenNone') }
    const remove = earlier === null ? 'hiddenRemoveUnknown' : earlier ? 'hiddenRemoveEarlier' : 'hiddenRemove'
    return { text: t(counted || earlier !== null ? 'hiddenFound' : 'hiddenOnlyUnknown'), rows, next: t(notRemovable(answer) ?? remove) }
  },
  'file.auditSpace': (answer, { t, p }) => {
    const used = items(answer, 'categories').filter((category) => Number(category.bytes) > 0).sort((a, b) => Number(b.bytes) - Number(a.bytes))
    return { text: t('spaceUsed', { size: size(used.reduce((sum, { bytes }) => sum + Number(bytes), 0)) }), rows: used.map((category) => ({ name: p(String(category.category)), value: `${size(Number(category.bytes))} (${(Number(category.share) * 100).toFixed(1)}%)` })) }
  },
  'form.detectFields': (answer, { p }) => {
    const found = items(answer, 'fields').length
    return found ? { text: p('Detected {n} form fields').replace('{n}', String(found)), level: 'success' } : { text: p('No form fields were detected') }
  },
  'file.compare': (answer, say) => {
    const { t, p } = say
    if ((answer as Item).identical === true) return { text: p('No differences in the text.') }
    const text = (one: unknown) => String((one as Item | undefined)?.text ?? '')
    const line = (value: string) => (value.length > 80 ? `${value.slice(0, 79)}…` : value)
    const all = ['replaced', 'inserted', 'deleted'].reduce((sum, kind) => sum + count(answer, kind), 0)
    const kinds: Record<string, string> = { replaced: 'compareReplaced', inserted: 'compareInserted', deleted: 'compareDeleted' }
    return {
      text: t('compareCounts', { replaced: String(count(answer, 'replaced')), inserted: String(count(answer, 'inserted')), deleted: String(count(answer, 'deleted')) }),
      rows: items(answer, 'changes').slice(0, LISTED).map((change) => ({
        name: t(kinds[String(change.kind)] ?? 'compareReplaced', { old: line(text(change.old)), new: line(text(change.new)) }),
        value: onPages([change.new as Item], say),
      })),
      next: all > LISTED ? t('compareFirst', { count: String(LISTED) }) : t('compareNext'),
    }
  },
  'file.compareMark': (answer, { t, p }) => (count(answer, 'comments') ? { text: t('compareMarked', { count: String(count(answer, 'comments')) }), level: 'success' } : { text: p('No differences in the text.') }),
}

/** The commands whose answer a person is told. */
export const ANSWERED: ReadonlySet<string> = new Set(Object.keys(ANSWERS))

export function answerOf(command: string, answer: unknown, say: Say): Answer | null {
  return answer == null ? null : (ANSWERS[command]?.(answer, say) ?? null)
}

/** The facts of Properties whose values are the engine's words; the others are numbers, or what the file says of itself. */
const WORDED = new Set(['Tagged', 'Security', 'JavaScript', 'XFA form'])

/** What `file.properties` answers, its facts' values in the person's language (the frame has the labels put in it). */
export function propertiesAnswer(answer: string | null, p: Say['p']): string | null {
  const read = answer == null ? null : (JSON.parse(answer) as { facts?: unknown })
  if (!Array.isArray(read?.facts)) return answer
  const facts = (read.facts as { label: string; value: string }[]).map(({ label, value }) => ({ label, value: WORDED.has(label) ? p(value) : label === 'File size' ? value.replace('bytes', () => p('bytes')) : value }))
  return JSON.stringify({ ...read, facts })
}

/**
 * What a person reads in place of the engine's words when it refuses for a reason that is the person's to know: there is
 * nothing here for the command to do, or a page that is not there. By the engine's words: a key of the strings, and the
 * names in it of what the words capture.
 */
const REFUSALS: readonly { words: RegExp; key: string; values?: readonly string[]; /** No failure: nothing was there to do. */ nothing?: true }[] = [
  { words: /there are no links to remove/, key: 'noLinks', nothing: true },
  { words: /no unlinked web addresses were found/, key: 'noAddresses', nothing: true },
  { words: /there are no redaction marks/, key: 'noRedactionMarks', nothing: true },
  { words: /no tagged headings to make bookmarks from/, key: 'noHeadings', nothing: true },
  { words: /the document isn't protected/, key: 'notProtected', nothing: true },
  { words: /there is nothing to remove$/, key: 'noMarksToRemove', nothing: true },
  { words: /the document has no tags/, key: 'noTags', nothing: true },
  { words: /the document has no comments/, key: 'noComments', nothing: true },
  { words: /only the pages of this document can be shown/, key: 'onlyShown' },
  { words: /page (\d+) could not be read in full, so this could not be looked for/, key: 'pageNotRead', values: ['page'] },
  { words: /page (\d+) could not be checked in full, so this could not be looked for/, key: 'pageNotSearched', values: ['page'] },
  { words: /the paragraph's font is known in this slant only/, key: 'oneSlant' },
  { words: /no italic font has the characters of this text/, key: 'noItalic' },
  { words: /nothing in the file says whether this paragraph is bold/, key: 'boldNotKnown' },
  { words: /isn't possible in a signed document: it would rewrite the file/, key: 'signedRewrite' },
  { words: /the document's security settings don't allow/, key: 'notAllowed' },
  { words: /page (\d+) is out of range: the document has (\d+) pages?/, key: 'pageOutOfRange', values: ['page', 'count'] },
]

export function refusalOf(error: unknown): { key: string; values: Record<string, string>; nothing: boolean } | null {
  const text = error instanceof Error ? error.message : String(error ?? '')
  for (const { words, key, values = [], nothing = false } of REFUSALS) {
    const match = words.exec(text)
    if (match) return { key, values: Object.fromEntries(values.map((name, i) => [name, match[i + 1]])), nothing }
  }
  return null
}
