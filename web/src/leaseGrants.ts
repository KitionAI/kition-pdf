/**
 * The leases this editor holds, shared by the commands that need the same scope: a press that
 * drags a comment or a page, or a form's text control from its focus to its commit, takes its
 * leases first and keeps them; the command that writes at the end reuses them. Before it does, it
 * confirms each is still this session's (`reconfirm`): a lease held for minutes may have expired
 * while the connection was down, and someone else may hold it now (lease gap L2). A refusal of any
 * lease runs nothing, lets go of what was taken, and tells the person why.
 */
import type { HostConnection, KitLease, KitLeases, LeaseOptions, LeaseOutcome } from '@kition/base/editor'
import { collides } from './leaseScopes.ts'

/** What of the SDK the grants use: passed in, so a unit test runs them against a fake host. */
export type LeaseKit = {
  kitLeases: (host: HostConnection) => KitLeases
  withObjectLease: (host: HostConnection, scope: string | null, edit: () => void | Promise<void>, options?: LeaseOptions) => Promise<LeaseOutcome>
  colourOf: (principalId: string, color?: string) => string
  KitRpcError: new (code: number, message: string, data?: unknown) => Error
}

export type Release = () => Promise<void>
type Refusal = Extract<LeaseOutcome, { granted: false }>
type Grant = { users: number; ready: Promise<void>; close: () => void; finished: Promise<void> }
const grants = new WeakMap<HostConnection, Map<string, Grant>>()

function latch() {
  let resolve!: () => void
  const promise = new Promise<void>(r => { resolve = r })
  return { promise, resolve }
}

/** The error a refused lease answers the command with. */
function refused(kit: LeaseKit, command: string, scope: string, refusal: Refusal) {
  const { reason, holder } = refusal
  return new kit.KitRpcError(-32000, (holder?.name ?? 'Another editor') + ' is editing this object', { command, reason, holder, scope })
}

/** Tells the person why the edit was not made (the SDK's own refusals say the same). */
function tell(kit: LeaseKit, host: HostConnection, refusal: Refusal) {
  if (refusal.reason === 'held') {
    const { holder } = refusal
    const title = holder ? `${holder.name} is editing this object` : 'This object is being edited'
    const coloured = holder && (holder.color || host.init.capabilities.includes('notice-color'))
    host.notify(coloured ? { level: 'info', title, color: kit.colourOf(holder.principalId, holder.color) } : { level: 'info', title })
  } else if (refusal.reason === 'unavailable') {
    host.notify({ level: 'warning', title: 'The other editors cannot be reached: this object cannot be changed until the connection is back' })
  }
}

const permissionOf = (command: string): LeaseOptions => ({ permission: command.startsWith('comment.') ? 'comment' : 'edit' })

async function reserve(kit: LeaseKit, host: HostConnection, key: string, command: string): Promise<Release> {
  let local = grants.get(host)
  if (!local) grants.set(host, local = new Map())
  let grant = local.get(key)
  const reused = grant !== undefined
  if (!grant) {
    const entered = latch(), done = latch()
    const held = kit.kitLeases(host).list().find(l => !l.holder.self && collides(key, l.scope))
    // `withObjectLease` tells the person of its own refusals.
    const finished = kit.withObjectLease(host, held?.scope ?? key, async () => {
      entered.resolve()
      await done.promise
    }, permissionOf(command)).then(answer => {
      if (!answer.granted) throw refused(kit, command, key, answer)
    })
    grant = { users: 0, ready: Promise.race([entered.promise, finished]), close: done.resolve, finished }
    local.set(key, grant)
  }
  const mine = grant
  mine.users++
  const release: Release = async () => {
    if (--mine.users === 0) {
      if (local.get(key) === mine) local.delete(key)
      mine.close()
      await mine.finished.catch(() => undefined)
    }
  }
  try { await mine.ready } catch (error) {
    mine.users--
    if (local.get(key) === mine) local.delete(key)
    throw error
  }
  if (reused) {
    // Held since a press or a focus: still this session's? Asked for again when it expired.
    const outcome = await kit.kitLeases(host).reconfirm(key, permissionOf(command))
    if (!outcome.granted) {
      await release()
      tell(kit, host, outcome)
      throw refused(kit, command, key, outcome)
    }
  }
  return release
}

/** Takes every one of `keys` (in one order, so two editors never wait on each other); a refusal of any lets go of all. */
export async function takePdfLeases(kit: LeaseKit, host: HostConnection, keys: string[], command: string): Promise<Release> {
  const releases: Release[] = []
  const release = async () => { for (const drop of releases.splice(0).reverse()) await drop() }
  try {
    for (const key of [...new Set(keys)].sort()) releases.push(await reserve(kit, host, key, command))
    return release
  } catch (error) { await release(); throw error }
}
