/**
 * Which leases (Kit UI protocol section 7b) a command takes before it writes, as compact JSON
 * scopes: `{"type":"page","page":P}` (a page, or a container: the page order `pdf.pages`, a
 * bookmark's children, the fields without a page `pdf.fields`), `{"type":"object","page":P,"id":I}`
 * (one comment, link, field or bookmark on it), or `*` (the whole document).
 *
 * The engine answers whether a command rewrites the whole file (`leaseScope`: `*`, also for an undo
 * or redo across such a rewrite); every other command is looked up in the table below by its id and
 * parameters, with the objects' places taken from the engine's `collaborationScene`, which also tells
 * the comments a deletion concerns. A command that writes and is not in the table locks the pages its
 * parameters name, or the whole document when they name none (or none that exists): a command nobody
 * thought about never writes unleased. The commands that take no lease at all are listed in
 * `LEASE_FREE`, with why.
 */
import type { Frame } from './page/geometry.ts'

export type PdfLocation = { id: string; kind: 'comment'|'link'|'field'|'bookmark'; tool: string; page: number; frame?: Frame; index?: number; parent?: string; path?: number[] }
/** `deletes` are the comments the command deletes and all that go with them, by their `tool`: `null` when the engine cannot tell. */
export type Scene = { pages: string[]; rows: PdfLocation[]; step?: { command: string; params: Params } | null; deletes?: string[] | null }
type Params = Record<string, unknown>
export type Scope = { type: 'page'; page: string } | { type: 'object'; page: string; id: string }

/** The lease on the whole document. */
export const WHOLE = '*'

/**
 * The writing commands that take no lease, and why. Each makes something new (with a fresh id
 * nobody else can be editing), only merges by character, or takes back what this person did.
 * Every other writing command takes a lease (`leaseScopes.test.mjs` walks the engine's commands).
 */
export const LEASE_FREE: ReadonlyMap<string, string> = new Map([
  ['comment.add', 'a new comment'],
  ['comment.hide', 'hides comments in this view only'],
  ['link.add', 'a new link'],
  ['link.addFromUrls', 'new links'],
  ['form.addField', 'a new field'],
  ['form.detectFields', 'new fields'],
  ['redaction.mark', 'a new redaction mark'],
  ['measure.distance', 'a new measurement'],
  ['measure.area', 'a new measurement'],
  ['measure.perimeter', 'a new measurement'],
  ['fillSign.add', 'a new fill-and-sign mark'],
  // Takes back or brings back this person's own steps, made under their own leases; the engine
  // answers `*` for one that crosses a whole-file rewrite.
  ['edit.undo', 'this person\'s own step'],
  ['edit.redo', 'this person\'s own step'],
  // Takes what its steps take.
  ['edit.batch', 'its steps\' leases'],
])

const container = (page: string): Scope => ({ type: 'page', page })
const object = (page: string, id: string): Scope => ({ type: 'object', page, id })
const key = (scope: Scope | typeof WHOLE) => scope === WHOLE ? WHOLE : JSON.stringify(scope)

export function parseScope(key: string): Scope | null {
  if (!key.startsWith('{')) return null
  try {
    const s = JSON.parse(key)
    if (typeof s.page === 'string' && (s.type === 'page' || (s.type === 'object' && typeof s.id === 'string'))) return s
  } catch { /* Object ids are also valid overlay targets. */ }
  return null
}

/** Whether two leases collide: a page and the objects on it, two objects with one id, `*` and all. */
export function collides(a: string, b: string) {
  if (a === WHOLE || b === WHOLE || a === b) return true
  const x = parseScope(a), y = parseScope(b)
  if (!x || !y) return false
  return (x.type === 'object' && y.type === 'object') ? x.id === y.id : x.page === y.page
}

/** An object's lease, and with `descendants` its replies' or child bookmarks' too. */
export function members(scene: Scene, row: PdfLocation, descendants: boolean): Scope[] {
  const parent = row.kind === 'bookmark' ? row.parent ?? 'pdf' : scene.pages[row.page - 1] ?? 'pdf.fields'
  const result = [object(parent, row.id)]
  if (descendants) {
    const visited = new Set([row.id])
    const children = [row]
    for (const node of children) {
      if (node.kind === 'bookmark') result.push(container(node.id))
      for (const child of scene.rows) {
        if (visited.has(child.id) || child.kind !== node.kind || child.parent !== (node.kind === 'comment' ? node.tool : node.id)) continue
        visited.add(child.id)
        children.push(child)
        result.push(...members(scene, child, false))
      }
    }
  }
  return result
}

/** The leases of the objects an edit names, as JSON keys. */
export function memberKeys(scene: Scene, row: PdfLocation, descendants: boolean): string[] {
  return members(scene, row, descendants).map(key)
}

function scopes(scene: Scene, cmd: string, p: Params): (Scope | typeof WHOLE)[] {
  const rows = scene.rows
  const matches = (r: PdfLocation, id: unknown) => r.id === id || r.tool === id
  const pageAt = (n: unknown) => scene.pages[Number(n)-1]
  // The SDK also works with hosts that compare opaque scope strings for equality.
  // Reserve the children as part of a container edit so a racing child acquire conflicts
  // even before either session has received lease/changed.
  const pageScopes = (numbers: unknown[]) => numbers.flatMap(n => {
    const page = pageAt(n)
    if (!page) return []
    const children = rows.filter(row => row.page === n && row.kind !== 'bookmark')
    return [container(page), ...children.flatMap(row => members(scene, row, false))]
  })
  // Not in the table, or naming nothing this document has: the pages it names, else everything.
  const fallback = (): (Scope | typeof WHOLE)[] => {
    const named = 'page' in p || Array.isArray(p.pages) ? pageScopes(Array.isArray(p.pages) ? p.pages : [p.page]) : []
    return named.length ? named : [WHOLE]
  }
  const found = <T,>(list: T[]) => list.length ? list : fallback()
  const allPages = scene.pages.map((_, index) => index + 1)
  if (cmd === 'edit.batch') return Array.isArray(p.steps) ? p.steps.flatMap(step => scopes(scene, step.command, step.params ?? {})) : []
  if (LEASE_FREE.has(cmd)) return []
  // Only the engine tells which comments go; `commandKeys` adds their leases, once for all the steps.
  if (cmd === 'comment.delete') return scene.deletes?.length ? [] : [WHOLE]
  if (/^comment\./.test(cmd)) {
    if (cmd === 'comment.edit' && 'body' in p && !['color','frame','width','fill','opacity'].some(k => k in p)) return []
    // `comment` names one comment by its id in comment.list (`comment:<annotation id>`), `id` the
    // thread (`thread:<annotation id>`).
    const named = typeof p.comment === 'string' ? p.comment.replace(/^comment:/, '') : typeof p.id === 'string' ? p.id.replace(/^thread:/, '') : p.id
    const row = rows.find(r => r.kind === 'comment' && matches(r, named))
    if (!row) return fallback()
    return members(scene, row, cmd === 'comment.move')
  }
  if (/^form[._]/.test(cmd) && cmd !== 'form.setTabOrder') {
    const names = p.values && typeof p.values === 'object' ? Object.keys(p.values) : Array.isArray(p.fields) ? p.fields : [p.field ?? p.name]
    return found(rows.filter(r => r.kind === 'field' && ((cmd === 'form.reset' && !p.fields) || names.some(n => matches(r,n)))).flatMap(r => members(scene,r,false)))
  }
  if (/^link\./.test(cmd)) {
    return found(rows.filter(r => r.kind === 'link' && (cmd === 'link.removeAll' || (r.page === p.page && r.index === p.index))).flatMap(r => members(scene,r,false)))
  }
  if (/^bookmark[._]/.test(cmd)) {
    const at = (path: unknown) => rows.find(r => r.kind === 'bookmark' && JSON.stringify(r.path) === JSON.stringify(path))
    const row = at(p.path)
    const result = row ? members(scene,row,true) : []
    if (/move|delete/i.test(cmd) && row) result.push(container(row.parent ?? 'pdf'))
    if (/add|move/i.test(cmd)) result.push(container(at(p.parent)?.id ?? 'pdf'))
    return found(result)
  }
  if (['page.move', 'page.rotate', 'page.delete', 'page.duplicate', 'page.insertBlank', 'page_insert_file'].includes(cmd)) {
    const near = Math.max(1, Math.min(Number(p.at ?? scene.pages.length), scene.pages.length))
    const affected = Array.isArray(p.pages) ? p.pages : cmd === 'page.rotate' ? allPages : [near]
    return [container('pdf.pages'), ...pageScopes(affected)]
  }
  if (cmd === 'page.number') return found(pageScopes(allPages.slice(Number(p.from ?? 1) - 1, Number(p.to ?? scene.pages.length))))
  if (cmd === 'form.setTabOrder' && typeof p.field === 'string') return found(pageScopes(rows.filter(row => row.kind === 'field' && row.tool === p.field).map(row => row.page)))
  if (cmd === 'form.setTabOrder' || cmd === 'redaction.clear') return found(pageScopes(allPages))
  return fallback()
}

/**
 * The leases a writing command takes, as keys: `full` is the engine's `leaseScope` for it (`*` or
 * empty), `wholeHeldByOther` whether another session holds `*` now (then even an edit that takes
 * no lease waits for it: it would be made on the file being replaced).
 */
export function commandKeys(full: string, scene: Scene, command: string, params: Params, wholeHeldByOther: boolean): string[] {
  if (full) return [full]
  // An id no longer resolves. Reserve the whole file and let the command say why.
  if (scene.step === null) return [WHOLE]
  const step = scene.step ?? { command, params }
  const deleted = new Set(scene.deletes)
  const comments = deleted.size ? scene.rows.filter(row => row.kind === 'comment' && deleted.has(row.tool)) : []
  const keys = [...new Set([...scopes(scene, step.command, step.params), ...comments.flatMap(row => members(scene, row, false))].map(key))]
  if (keys.includes(WHOLE)) return [WHOLE]
  if (!keys.length && wholeHeldByOther) keys.push(WHOLE)
  return keys
}
