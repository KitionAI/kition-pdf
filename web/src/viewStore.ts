/**
 * The view a file was left at (a file opens again at its last page and zoom): kept in
 * the browser's storage of this origin by the file's path and shape, never in the file, so it
 * dirties nothing. A host that names a view to open at (`init.view`) comes first.
 */

import { pageSize, type Area } from './page/geometry'

/** What is kept of a view: the page in the middle of it (0-based) and the zoom. */
export type KeptView = { page: number; zoom: number }

/** How many files' views are kept; the oldest go first. */
const KEPT = 200
const STORE = 'kition-pdf.views.v1'

/**
 * The key of a file: its path and its pages' count and first page's size, as the file turns it
 * (another file under the same path is another key; turning the view is not another file).
 */
export function viewKey(path: string, pages: readonly { area: Area }[]): string | null {
  const first = pages[0]?.area
  if (!path || !first) return null
  const [width, height] = pageSize(first)
  return `${path}|${pages.length}|${Math.round(width)}x${Math.round(height)}`
}

function read(): Array<[string, KeptView]> {
  try {
    const value = JSON.parse(globalThis.localStorage?.getItem(STORE) ?? '[]') as unknown
    return Array.isArray(value) ? value.filter((entry): entry is [string, KeptView] => Array.isArray(entry) && typeof entry[0] === 'string' && typeof entry[1]?.page === 'number' && typeof entry[1]?.zoom === 'number') : []
  } catch {
    return []
  }
}

/** The view `key` was left at, if any. */
export function keptView(key: string | null): KeptView | null {
  if (!key) return null
  return read().find(([name]) => name === key)?.[1] ?? null
}

/** Keeps the view `key` is at now (the newest first). */
export function keepView(key: string | null, view: KeptView) {
  if (!key || !Number.isFinite(view.zoom) || view.zoom <= 0 || !Number.isInteger(view.page) || view.page < 0) return
  try {
    const entries = [[key, view] as [string, KeptView], ...read().filter(([name]) => name !== key)].slice(0, KEPT)
    globalThis.localStorage?.setItem(STORE, JSON.stringify(entries))
  } catch {
    // No storage (a sandboxed frame, a full quota): the file opens at the fit next time.
  }
}
