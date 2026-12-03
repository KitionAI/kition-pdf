// A lease held from a press or a focus to the commit (a comment dragged, a page dragged in the
// thumbnails, a form's text control) is confirmed before the command that writes reuses it (lease
// gap L2): still this session's, it writes; taken by someone else or unreachable meanwhile, nothing
// is written, what was taken is let go, and the person is told.
import test from 'node:test'
import assert from 'node:assert/strict'
import { takePdfLeases } from './leaseGrants.ts'

const alice = { principalId: 'p1', name: 'Alice', self: false, color: '#bd4776' }

class FakeRpcError extends Error {
  constructor(code, message, data) {
    super(message)
    this.code = code
    this.data = data
  }
}

/** A host whose lease answers are scripted: `confirm` is what `reconfirm` answers. */
function fixture({ confirm = { granted: true, lease: null } } = {}) {
  const calls = []
  const notices = []
  const host = { init: { capabilities: ['lease'] }, notify: notice => notices.push(notice) }
  const store = {
    available: true,
    list: () => [],
    reconfirm: async (scope, options) => {
      calls.push(['reconfirm', scope, options.permission])
      return confirm
    },
  }
  const kit = {
    kitLeases: () => store,
    withObjectLease: async (_host, scope, edit) => {
      calls.push(['acquire', scope])
      await edit()
      calls.push(['release', scope])
      return { granted: true, lease: { scope } }
    },
    colourOf: (_id, color) => color,
    KitRpcError: FakeRpcError,
  }
  return { calls, notices, host, kit }
}

const settle = () => new Promise(resolve => setTimeout(resolve, 0))

test('a fresh lease is taken and let go, with nothing to confirm', async () => {
  const { calls, host, kit } = fixture()
  const drop = await takePdfLeases(kit, host, ['b', 'a'], 'comment.move')
  await drop()
  assert.deepEqual(calls, [['acquire', 'a'], ['acquire', 'b'], ['release', 'b'], ['release', 'a']])
})

test('a held lease still this session\'s is confirmed, and the commit writes under it', async () => {
  const { calls, notices, host, kit } = fixture()
  const hold = await takePdfLeases(kit, host, ['x'], 'form.fill')
  const commit = await takePdfLeases(kit, host, ['x'], 'form.fill')
  assert.deepEqual(calls, [['acquire', 'x'], ['reconfirm', 'x', 'edit']])
  await commit()
  assert.deepEqual(calls.at(-1), ['reconfirm', 'x', 'edit'], 'the hold keeps the lease')
  await hold()
  await settle()
  assert.deepEqual(calls.at(-1), ['release', 'x'])
  assert.deepEqual(notices, [])
})

test('a held lease someone else took meanwhile refuses the commit and says who', async () => {
  const { calls, notices, host, kit } = fixture({ confirm: { granted: false, reason: 'held', holder: alice } })
  const hold = await takePdfLeases(kit, host, ['x'], 'comment.move')
  await assert.rejects(takePdfLeases(kit, host, ['x'], 'comment.move'), error => {
    assert.equal(error.code, -32000)
    assert.equal(error.data.reason, 'held')
    assert.equal(error.data.scope, 'x')
    return /Alice is editing this object/.test(error.message)
  })
  assert.deepEqual(calls, [['acquire', 'x'], ['reconfirm', 'x', 'comment']])
  assert.deepEqual(notices, [{ level: 'info', title: 'Alice is editing this object', color: '#bd4776' }])
  await hold()
  await settle()
  assert.deepEqual(calls.at(-1), ['release', 'x'])
})

test('a held lease that cannot be confirmed (the host is unreachable) refuses and warns', async () => {
  const { notices, host, kit } = fixture({ confirm: { granted: false, reason: 'unavailable', holder: null } })
  const hold = await takePdfLeases(kit, host, ['x'], 'page.move')
  await assert.rejects(takePdfLeases(kit, host, ['x'], 'page.move'), error => error.data.reason === 'unavailable')
  assert.equal(notices.length, 1)
  assert.equal(notices[0].level, 'warning')
  assert.match(notices[0].title, /cannot be reached/)
  await hold()
})

test('a refused commit lets go of the leases it took before the refused one', async () => {
  const { calls, host, kit } = fixture({ confirm: { granted: false, reason: 'held', holder: alice } })
  const hold = await takePdfLeases(kit, host, ['b'], 'page.move')
  await assert.rejects(takePdfLeases(kit, host, ['a', 'b'], 'page.move'))
  await settle()
  assert.deepEqual(calls, [['acquire', 'b'], ['acquire', 'a'], ['reconfirm', 'b', 'edit'], ['release', 'a']])
  await hold()
})
