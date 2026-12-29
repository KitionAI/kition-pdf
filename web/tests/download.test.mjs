import assert from 'node:assert/strict'
import { mkdtemp, readFile, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test from 'node:test'
import { download } from './download.mjs'

const url = 'https://example.com/file'
const check = (bytes) => assert.equal(bytes.toString(), 'the file', 'another file')
const busy = (after) => new Response('', { status: 429, headers: after ? { 'retry-after': after } : {} })

/** Downloads from a server that gives `answers` one after the other: how it ended, and the waits between. */
async function from(answers, { to = 'file' } = {}) {
  const folder = await mkdtemp(join(tmpdir(), 'kition-download-'))
  const waits = []
  const ask = async () => {
    const answer = answers.shift()
    if (answer instanceof Error) throw answer
    return answer
  }
  try {
    const path = await download(url, join(folder, to), check, { ask, wait: async (seconds) => void waits.push(seconds), say() {}, now: () => Date.parse('Tue, 29 Dec 2026 10:00:00 GMT') })
    return { text: await readFile(path, 'utf8'), waits, left: answers.length }
  } catch (error) {
    return { error: error.message, waits, left: answers.length }
  } finally {
    await rm(folder, { recursive: true })
  }
}

test('a busy server is asked again, later each time, and not before it says', async () => {
  const answers = [busy(), busy('45'), new TypeError('fetch failed'), new Response('', { status: 503 }), new Response('the file')]
  assert.deepEqual(await from(answers), { text: 'the file', waits: [5, 45, 60, 120], left: 0 })
})

test('a server may name the time to ask again', async () => {
  const waits = async (after) => (await from([busy(after), new Response('the file')])).waits
  assert.deepEqual(await waits('Tue, 29 Dec 2026 10:02:00 GMT'), [120])
  assert.deepEqual(await waits('Tue, 29 Dec 2026 10:03:00 GMT'), [180])
  assert.deepEqual(await waits('Tue, 29 Dec 2026 09:00:00 GMT'), [5])
  assert.deepEqual(await waits('soon'), [5])
})

test('a server that asks for a longer wait than the test has is not asked again', async () => {
  for (const [after, seconds] of [['9000', 9000], ['181', 181], ['Tue, 29 Dec 2026 12:00:00 GMT', 7200]]) {
    const end = await from([busy(after), new Response('the file')])
    assert.deepEqual(end, { error: `${url}: 429, and not again for ${seconds} s`, waits: [], left: 1 })
  }
})

test('a server that stays busy ends it', async () => {
  const end = await from(Array.from({ length: 9 }, () => busy()))
  assert.deepEqual(end, { error: `${url}: 429`, waits: [5, 20, 60, 120], left: 4 })
})

test('what another attempt cannot help ends at once', async () => {
  const good = () => new Response('the file')
  assert.deepEqual(await from([new Response('', { status: 404 }), good()]), { error: `${url}: 404`, waits: [], left: 1 })
  const another = await from([new Response('another'), good()])
  assert.match(another.error, /another file/)
  assert.deepEqual([another.waits, another.left], [[], 1])
  const unwritable = await from([good(), good()], { to: 'no/such/folder' })
  assert.match(unwritable.error, /ENOENT/)
  assert.deepEqual([unwritable.waits, unwritable.left], [[], 1])
})
