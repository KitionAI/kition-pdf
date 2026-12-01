/** Pure helpers of the search panel (unit-tested in finding.test.mjs). */
import type { Match } from './searchSession'

/** A match with the page text around it (`text.find`'s `context`). */
export type FoundInContext = Match & { text?: string; before?: string; after?: string }

/** The matches by page, in page order. */
export function byPage(matches: readonly FoundInContext[]): Array<{ page: number; matches: FoundInContext[] }> {
  const groups: Array<{ page: number; matches: FoundInContext[] }> = []
  for (const match of matches) {
    const last = groups[groups.length - 1]
    if (last && last.page === match.page) last.matches.push(match)
    else groups.push({ page: match.page, matches: [match] })
  }
  return groups
}
