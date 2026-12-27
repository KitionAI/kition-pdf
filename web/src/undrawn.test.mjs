// The notice of characters no font here has: only when the engine's count of such edits grew.
import test from 'node:test'
import assert from 'node:assert/strict'
import { newlyUndrawn, readUndrawn } from './undrawn.ts'

test('the characters are named when an edit since the last reading drew them', () => {
  const now = readUndrawn('{"edits":2,"characters":"\u5f20\u{20000}"}')
  assert.equal(newlyUndrawn(1, now), '\u5f20 \u{20000}')
  assert.equal(newlyUndrawn(2, now), '', 'told already')
  assert.equal(newlyUndrawn(0, readUndrawn('{"edits":0,"characters":""}')), '')
})

test('a long list is cut', () => {
  assert.equal(newlyUndrawn(0, { edits: 1, characters: 'abcdefgh' }), 'a b c d e f g h')
  assert.equal(newlyUndrawn(0, { edits: 1, characters: 'abcdefghi' }), 'a b c d e f g h \u2026')
})

test('an answer that is not one tells nothing', () => {
  for (const answer of ['', 'null', '{}', '{"edits":"3","characters":"x"}']) {
    assert.deepEqual(readUndrawn(answer), { edits: 0, characters: '' }, answer)
  }
})
