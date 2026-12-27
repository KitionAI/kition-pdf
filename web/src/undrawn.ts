/**
 * Characters an edit drew as "?" (the engine's `undrawn`: how many edits did, a count that only
 * grows, and the characters of the last one). A comment, a field, a stamp or a measurement keeps the
 * text it was given, but the page shows "?" for a character that neither its font nor any font here
 * has. An agent reads it in the command's answer; the editor's controls run commands without reading
 * their answers, so the editor tells the person when the count grows.
 */

export interface Undrawn {
  edits: number
  characters: string
}

/** The engine's answer; no edits when it is none it understands. */
export function readUndrawn(answer: string): Undrawn {
  try {
    const { edits, characters } = JSON.parse(answer) as Partial<Undrawn>
    if (Number.isFinite(edits) && typeof characters === 'string') return { edits: edits!, characters }
  } catch { /* not an answer of `undrawn` */ }
  return { edits: 0, characters: '' }
}

/** How many characters the notice names. */
const NAMED = 8

/** The characters to name to the person: none when no edit since the count was `seen` drew any. */
export function newlyUndrawn(seen: number, now: Undrawn): string {
  if (!(now.edits > seen)) return ''
  const characters = [...now.characters]
  return characters.slice(0, NAMED).join(' ') + (characters.length > NAMED ? ' …' : '')
}
