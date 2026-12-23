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
