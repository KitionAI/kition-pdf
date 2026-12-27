/**
 * Edits the document's KDM state dropped (the engine's `kdmDropped`, a count that only grows): they were
 * made on another version of the file than the document's, and cannot stay in it. An undo or redo of an
 * edit that rewrote the whole file (applying redactions, sanitizing, changing its security) under someone
 * else's later edits, and a draft made on an older file, are refused instead, saying why. The editor
 * tells the person when the count grows.
 */

/** The edits dropped since the count was `seen` (the count is `now`): none when it did not grow. */
export function newlyDropped(seen: number, now: number): number {
  return Number.isFinite(seen) && Number.isFinite(now) && now > seen ? now - seen : 0
}
