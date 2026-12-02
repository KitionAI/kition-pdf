import { useEffect, useLayoutEffect, useState } from 'react'
import { kitLeases, withObjectLease, type HostConnection, type KitEngine } from '@kition/sdk/editor'
import { KitRpcError } from '@kition/sdk/protocol'
import type { Rect } from './page/geometry'

export type PdfLocation = { id: string; kind: 'comment'|'link'|'field'|'bookmark'; tool: string; page: number; rect?: Rect; index?: number; parent?: string; path?: number[] }
export type Scene = { pages: string[]; rows: PdfLocation[] }
const empty: Scene = { pages: [], rows: [] }
type Params = Record<string, unknown>
export type Scope = { type: 'page'; page: string } | { type: 'object'; page: string; id: string }
const container = (page: string): Scope => ({ type: 'page', page })
const object = (page: string, id: string): Scope => ({ type: 'object', page, id })
export function parseScope(key: string): Scope | null {
  if (!key.startsWith('{')) return null
  try {
    const s = JSON.parse(key)
    if (typeof s.page === 'string' && (s.type === 'page' || (s.type === 'object' && typeof s.id === 'string'))) return s
  } catch { /* Object ids are also valid overlay targets. */ }
  return null
}
const sceneOf = async (doc: KitEngine): Promise<Scene> => JSON.parse(await doc.invoke<string>('collaborationScene'))

function members(scene: Scene, row: PdfLocation, descendants: boolean): Scope[] {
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

function scopes(scene: Scene, cmd: string, p: Params): Scope[] {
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
  const allPages = scene.pages.map((_, index) => index + 1)
  if (cmd === 'edit.batch' && Array.isArray(p.steps)) {
    return p.steps.flatMap(step => scopes(scene, step.command, step.params ?? {}))
  }
  if (/^comment\./.test(cmd)) {
    if (cmd === 'comment.add' || cmd === 'comment.hide') return []
    if (cmd === 'comment.edit' && 'body' in p && !['color','rect','width','fill','opacity'].some(k => k in p)) return []
    const row = rows.find(r => r.kind === 'comment' && matches(r, p.comment ?? p.id))
    if (!row) return []
    return members(scene, row, cmd === 'comment.delete' || cmd === 'comment.move')
  }
  if (/^form[._]/.test(cmd) && !['form.addField','form.detectFields','form.setTabOrder'].includes(cmd)) {
    const names = p.values && typeof p.values === 'object' ? Object.keys(p.values) : Array.isArray(p.fields) ? p.fields : [p.name ?? p.field]
    return rows.filter(r => r.kind === 'field' && ((cmd === 'form.reset' && !p.fields) || names.some(n => matches(r,n)))).flatMap(r => members(scene,r,false))
  }
  if (/^link\./.test(cmd)) {
    if (cmd === 'link.add' || cmd === 'link.addFromUrls') return []
    return rows.filter(r => r.kind === 'link' && (cmd === 'link.removeAll' || (r.page === p.page && r.index === p.index))).flatMap(r => members(scene,r,false))
  }
  if (/^bookmark[._]/.test(cmd)) {
    const at = (path: unknown) => rows.find(r => r.kind === 'bookmark' && JSON.stringify(r.path) === JSON.stringify(path))
    const row = at(p.path)
    const result = row ? members(scene,row,true) : []
    if (/move|delete/i.test(cmd) && row) result.push(container(row.parent ?? 'pdf'))
    if (/add|move/i.test(cmd)) result.push(container(at(p.parent)?.id ?? 'pdf'))
    return result
  }
  if (['page.move', 'page.rotate', 'page.delete', 'page.duplicate', 'page.insertBlank', 'page_insert_file'].includes(cmd)) {
    const near = Math.max(1, Math.min(Number(p.at ?? scene.pages.length), scene.pages.length))
    const affected = Array.isArray(p.pages) ? p.pages : cmd === 'page.rotate' ? allPages : [near]
    return [container('pdf.pages'), ...pageScopes(affected)]
  }
  if (/^(form\.(addField|detectFields)|redaction.mark|measure\.(distance|area|perimeter)|fillSign\.add)/.test(cmd)) return []
  if (cmd === 'page.number') return pageScopes(allPages.slice(Number(p.from ?? 1) - 1, Number(p.to ?? scene.pages.length)))
  if (cmd === 'form.setTabOrder' && typeof p.field === 'string') return pageScopes(rows.filter(row => row.kind === 'field' && row.tool === p.field).map(row => row.page))
  if ('page' in p || Array.isArray(p.pages)) return pageScopes(Array.isArray(p.pages) ? p.pages : [p.page])
  if (cmd === 'form.setTabOrder' || cmd === 'redaction.clear') return pageScopes(allPages)
  return []
}

function collides(a: string,b: string) {
  if (a === '*' || b === '*' || a === b) return true
  const x = parseScope(a), y = parseScope(b)
  if (!x || !y) return false
  return (x.type === 'object' && y.type === 'object') ? x.id === y.id : x.page === y.page
}

type Release = () => Promise<void>
type Grant = { users: number; ready: Promise<void>; close: () => void; finished: Promise<void> }
const grants = new WeakMap<HostConnection, Map<string, Grant>>()
function latch() {
  let resolve!: () => void
  const promise = new Promise<void>(r => { resolve = r })
  return { promise, resolve }
}

async function reserve(host: HostConnection, key: string, command: string): Promise<Release> {
  let local = grants.get(host)
  if (!local) grants.set(host, local = new Map())
  let grant = local.get(key)
  if (!grant) {
    const entered = latch(), done = latch()
    const held = kitLeases(host).list().find(l => !l.holder.self && collides(key,l.scope))
    const finished = withObjectLease(host, held?.scope ?? key, async () => {
      entered.resolve()
      await done.promise
    }, { permission: command.startsWith('comment.') ? 'comment' : 'edit' }).then(answer => {
      if (!answer.granted) throw new KitRpcError(-32000, (answer.holder?.name ?? 'Another editor') + ' is editing this object', {
        command, reason: answer.reason, holder: answer.holder, scope: key,
      })
    })
    grant = { users: 0, ready: Promise.race([entered.promise,finished]), close: done.resolve, finished }
    local.set(key,grant)
  }
  const mine = grant
  mine.users++
  try { await mine.ready } catch (error) {
    if (local.get(key) === mine) local.delete(key)
    throw error
  }
  return async () => {
    if (--mine.users === 0) {
      local.delete(key)
      mine.close()
      await mine.finished
    }
  }
}

async function takePdfLeases(host: HostConnection, keys: string[], command: string): Promise<Release> {
  const releases: Release[] = []
  const release = async () => { for (const drop of releases.splice(0).reverse()) await drop() }
  try {
    for (const key of [...new Set(keys)].sort()) releases.push(await reserve(host,key,command))
    return release
  } catch (error) { await release(); throw error }
}

export function usePdfCollaboration(host: HostConnection, doc: KitEngine|null, revision: number) {
  const enabled = host.init.capabilities.some(c => ['presence','live-editing','lease','history-authors'].includes(c))
  const [loaded, setScene] = useState<{doc: KitEngine; scene: Scene}|null>(null)
  useEffect(() => {
    if (!enabled || !doc) return
    let current = true
    void sceneOf(doc).then(scene => { if (current) setScene({ doc, scene }) }).catch(() => {})
    return () => { current = false }
  }, [enabled,doc,revision])
  useLayoutEffect(() => {
    if (!doc || !kitLeases(host).available) return
    const original = doc.execute
    const writes = doc.commands().then(commands => new Set(commands.filter(c => c.mutates).map(c => c.id)))
    doc.execute = async (command, params = {}, origin, agent) => {
      const edit = () => original.call(doc,command,params,origin,agent)
      if (!(await writes).has(command)) return edit()
      const full = await doc.invoke<string>('leaseScope', command)
      const keys = full ? [full] : scopes(await sceneOf(doc),command,params).map(s => JSON.stringify(s))
      // Even an insertion or unlocked text edit waits for a full-file rewrite.
      if (!keys.length && kitLeases(host).list().some(l => l.scope === '*' && !l.holder.self)) keys.push('*')
      const drop = await takePdfLeases(host,keys,command)
      try { return await edit() } finally { await drop() }
    }
    return () => { doc.execute = original }
  }, [doc,host])
  return loaded?.doc === doc ? loaded.scene : empty
}

export async function holdPages(host: HostConnection, doc: KitEngine | null, pages: number[]) {
  if (!doc || !kitLeases(host).available) return async () => {}
  const scene = await sceneOf(doc)
  const keys = scopes(scene, 'page.move', { pages }).map(scope => JSON.stringify(scope))
  return takePdfLeases(host, keys, 'page.move')
}

export async function holdItem(host: HostConnection, doc: KitEngine | null, kind: 'comment'|'field', tool: string|null) {
  if (!doc || !kitLeases(host).available) return async () => {}
  const scene = await sceneOf(doc)
  const command = kind === 'comment' ? 'comment.move' : 'form.fill'
  const rows = scene.rows.filter(r => r.kind === kind && r.tool === tool)
  if (!rows.length) throw new Error('The object is no longer in this document')
  return takePdfLeases(host,rows.flatMap(r => members(scene,r,kind === 'comment')).map(s => JSON.stringify(s)),command)
}
