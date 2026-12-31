import { useEffect, useLayoutEffect, useState } from 'react'
import { colourOf, kitLeases, withObjectLease, type HostConnection, type KitEngine } from '@kition/base/editor'
import { KitRpcError } from '@kition/base/protocol'
import { commandKeys, memberKeys, WHOLE, type Scene } from './leaseScopes'
import { takePdfLeases, type LeaseKit } from './leaseGrants'

export { parseScope, type PdfLocation, type Scene, type Scope } from './leaseScopes'

const SDK: LeaseKit = { kitLeases, withObjectLease, colourOf, KitRpcError }
const empty: Scene = { pages: [], rows: [] }
const sceneOf = async (doc: KitEngine, ...listed: string[]): Promise<Scene> => JSON.parse(await doc.invoke<string>('collaborationScene', ...listed))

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
    // What a caller states beyond the agent's place (the form, the revision its answer rests on, …) reaches the engine as it came.
    doc.execute = async (command, params = {}, ...stated) => {
      const edit = () => original.call(doc,command,params,...stated)
      if (!(await writes).has(command)) return edit()
      const full = await doc.invoke<string>('leaseScope', command)
      // Even an insertion or unlocked text edit waits for a full-file rewrite.
      const whole = kitLeases(host).list().some(l => l.scope === WHOLE && !l.holder.self)
      const [origin, , published] = stated
      // The engine resolves an agent's ids, and tells the comments that go with a deleted one.
      const listed = origin?.kind === 'agent' || (origin?.kind === 'system' && published) || command === 'comment.delete'
      const scene = full ? empty : listed ? await sceneOf(doc, command, JSON.stringify(params)) : await sceneOf(doc)
      const keys = commandKeys(full, scene, command, params, whole)
      const drop = await takePdfLeases(SDK, host, keys, command)
      try { return await edit() } finally { await drop() }
    }
    return () => { doc.execute = original }
  }, [doc,host])
  return loaded?.doc === doc ? loaded.scene : empty
}

export async function holdPages(host: HostConnection, doc: KitEngine | null, pages: number[]) {
  if (!doc || !kitLeases(host).available) return async () => {}
  const scene = await sceneOf(doc)
  return takePdfLeases(SDK, host, commandKeys('', scene, 'page.move', { pages }, false), 'page.move')
}

export async function holdItem(host: HostConnection, doc: KitEngine | null, kind: 'comment'|'field', tool: string|null) {
  if (!doc || !kitLeases(host).available) return async () => {}
  const scene = await sceneOf(doc)
  const command = kind === 'comment' ? 'comment.move' : 'form.fill'
  // A comment is named `thread:<id>` or `comment:<id>`; the scene's rows hold the annotation's own id.
  const named = kind === 'comment' ? tool?.replace(/^(thread|comment):/, '') ?? null : tool
  const rows = scene.rows.filter(r => r.kind === kind && r.tool === named)
  if (!rows.length) throw new Error('The object is no longer in this document')
  return takePdfLeases(SDK, host, rows.flatMap(r => memberKeys(scene, r, kind === 'comment')), command)
}
