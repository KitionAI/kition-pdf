/** Pure helpers of the search panel and the command palette (unit-tested in finding.test.mjs). */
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

/** The commands whose name, English name or id holds every word typed, in menu order. */
export function paletteMatches(commands: readonly { id: string; title: string; shown: string }[], typed: string) {
  const words = typed.toLowerCase().split(/\s+/).filter(Boolean)
  return commands.filter((command) => {
    const text = `${command.shown} ${command.title} ${command.id}`.toLowerCase()
    return words.every((word) => text.includes(word))
  })
}
