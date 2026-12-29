// A file from the network for a test. A server that is busy, or a connection that breaks,
// is asked again after a longer wait each time; what another attempt cannot help ends at once.
import { writeFile } from 'node:fs/promises'
import { setTimeout as sleep } from 'node:timers/promises'

/** How long to wait before each further attempt, in seconds. */
export const WAITS = [5, 20, 60, 120]
/** A server that asks for a longer wait is not waited for. */
const LONGEST_WAIT = 180

/** The seconds a `Retry-After` header asks to wait: a number, or until a date. 0 where it says neither. */
function asked(after, now) {
  if (!after) return 0
  const seconds = Number(after)
  if (!Number.isNaN(seconds)) return seconds
  const until = Date.parse(after)
  return Number.isNaN(until) ? 0 : Math.max(0, Math.ceil((until - now()) / 1000))
}

/** The bytes at `url`, or how long the server asks to wait (`again`, in seconds) and why. */
async function attempt(url, ask, now) {
  let answer
  try {
    answer = await ask(url, { signal: AbortSignal.timeout(120_000) })
    if (answer.ok) return { bytes: Buffer.from(await answer.arrayBuffer()) }
  } catch (error) {
    return { again: 0, why: `${url}: ${error.message}` }
  }
  const why = `${url}: ${answer.status}`
  if (answer.status !== 408 && answer.status !== 429 && answer.status < 500) throw new Error(why)
  return { again: asked(answer.headers.get('retry-after'), now), why }
}

/** Writes what is at `url` to `to`, once `check` has let the bytes pass. */
export async function download(url, to, check, { ask = fetch, wait = (seconds) => sleep(seconds * 1000), say = console.log, now = Date.now } = {}) {
  for (let tried = 0; ; tried++) {
    const { bytes, again, why } = await attempt(url, ask, now)
    if (bytes) {
      check(bytes)
      await writeFile(to, bytes)
      return to
    }
    if (tried === WAITS.length) throw new Error(why)
    if (again > LONGEST_WAIT) throw new Error(`${why}, and not again for ${again} s`)
    const seconds = Math.max(WAITS[tried], again)
    say(`${why}; again in ${seconds} s`)
    await wait(seconds)
  }
}
