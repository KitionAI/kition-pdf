// A host that offers to keep comment threads (Kition One's `comment-anchors`) does not get the
// PDF's new comments: they are annotations in the file (P3).
import test from 'node:test'
import assert from 'node:assert/strict'
import { keepCommentsInFile } from './hostComments.ts'

test('a host that keeps threads is not handed the PDF\'s comments', () => {
  const host = { commentAnchors: true }
  keepCommentsInFile(host)
  assert.equal(host.commentAnchors, false)
})
