/** The picture formats `file.export` writes one file per page in. */
export const PICTURE_FORMATS = ['png', 'jpg']

/**
 * The pages a range such as `1-3,5` names, counted from 1, each once in the order given, as the
 * engine reads `pages`; none when it is malformed, runs backwards or names a page the document lacks.
 */
export function pagesNamed(pages: unknown, count: number): number[] {
  const text = typeof pages === 'string' ? pages.trim() : ''
  if (!text) return []
  const named = new Set<number>()
  for (const part of text.split(',')) {
    const bounds = part.split('-').map((side) => side.trim())
    if (bounds.length > 2 || bounds.some((side) => !/^\d+$/.test(side))) return []
    const [from, to = from] = bounds.map(Number)
    if (from < 1 || from > to || to > count) return []
    for (let page = from; page <= to; page += 1) named.add(page)
  }
  return [...named]
}

/** Whether an export writes several files (the dialog's Choose… then asks for a folder): a picture of each of several pages. */
export function exportsSeveralFiles(format: string, scope: string | undefined, pages: unknown, count: number): boolean {
  if (!PICTURE_FORMATS.includes(format)) return false
  if (scope === 'allPictures') return count > 1
  return scope === 'range' && pagesNamed(pages, count).length > 1
}

/**
 * What the browser's console is told of an exported file that may lack something (the answer's `warnings`): which page, and
 * that it was not read or not checked in full; the first, and that there are more. Nothing when there is nothing to tell. The
 * engine's reasons stay out of it: they name what is in the file, and may hold a word of it. A person reads `exportLacks`.
 */
export function exportNotice(answer: unknown): string {
  const told = warningsOf(answer).map((warning) => OF_PAGES.exec(warning)?.[0] ?? (warning.startsWith(NOT_KNOWN) ? NOT_KNOWN : 'not all of the document could be read in full'))
  return told.length > 1 ? `${told[0]} …` : (told[0] ?? '')
}

const warningsOf = (answer: unknown): string[] => {
  const { warnings } = (answer ?? {}) as { warnings?: unknown }
  return Array.isArray(warnings) ? warnings.filter((warning) => typeof warning === 'string') : []
}

/** The engine's words for what it knows of pages (`told` in `crates/engine/engine/src/unread.rs`): which, and that they were not read, or not checked, in full. */
const OF_PAGES = /^pages? (\d[\d, -]*?) could not be (read|checked) in full/
/** And of a document that is only shown. */
const NOT_KNOWN = 'whether the pages could be read in full is not known'

/**
 * What an exported file may lack (the answer's `warnings`), for the notice a person reads: a sentence in the editor's
 * language that names the pages, once each however often the engine names them. None when the file lacks nothing.
 */
export function exportLacks(answer: unknown, t: (key: string, values?: Record<string, string>) => string): string[] {
  const unread = new Set<number>()
  const unchecked = new Set<number>()
  let notKnown = false
  let other = false
  for (const told of warningsOf(answer)) {
    const [, pages, what] = OF_PAGES.exec(told) ?? []
    if (pages) for (const page of pagesIn(pages)) (what === 'read' ? unread : unchecked).add(page)
    else if (told.startsWith(NOT_KNOWN)) notKnown = true
    else other = true
  }
  for (const page of unread) unchecked.delete(page)
  const of = (pages: Set<number>, one: string, many: string) => (pages.size ? [t(pages.size > 1 ? many : one, { pages: rangesOf(pages).join(t('pagesJoin')) })] : [])
  const whys = [
    ...of(unread, 'exportPageUnread', 'exportPagesUnread'),
    ...of(unchecked, 'exportPageUnchecked', 'exportPagesUnchecked'),
    ...(notKnown ? [t('exportPagesNotKnown')] : []),
    ...(other ? [t('exportLacksOther')] : []),
  ]
  return whys.map((why) => t('exportLacks', { why }))
}

/** The pages of `1-3, 7`, as the engine names them. */
const pagesIn = (named: string) =>
  named.split(',').flatMap((part) => {
    const [from, to = from] = part.split('-').map(Number)
    return Array.from({ length: to - from + 1 }, (_, i) => from + i)
  })

/** Pages as a person reads them, in order: `1-3` and `7`. */
function rangesOf(pages: Iterable<number>): string[] {
  const ranges: [number, number][] = []
  for (const page of [...pages].sort((a, b) => a - b)) {
    const last = ranges.at(-1)
    if (last && page === last[1] + 1) last[1] = page
    else ranges.push([page, page])
  }
  return ranges.map(([from, to]) => (from === to ? `${from}` : `${from}-${to}`))
}
