import type { HostConnection } from '@kition/base/editor'

/**
 * A PDF's comments are its annotations, on every host (P3): the comments panel reads and writes
 * them through the engine's `comment.*` commands, so a new comment is in the file, under its
 * author's name; the author's identity stays with the session, never in the file. A host that keeps comment threads itself (capability
 * `comment-anchors`, Kit UI protocol section 7k: Kition One) would otherwise be handed every new
 * thread as its `comment.create` service and keep it outside the file: the editor's SDK reads
 * `commentAnchors` from what the host offers, not from what the kit declared, so the kit, which
 * does not declare it, turns it off before anything is drawn.
 */
export function keepCommentsInFile(host: Pick<HostConnection, 'commentAnchors'>) {
  host.commentAnchors = false
}
