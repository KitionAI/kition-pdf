/**
 * What the page layer lays over the pages (HTML over the canvas, never in the rendered pixels):
 * the selected comment's frame and handles, the tip of the comment under the pointer, and the card
 * a comment's text is written in.
 */
import { useEffect, useRef, useState } from 'react'
import { Button, CommentMarker, Textarea, useFrameComments, useKitEditor, useReadOnly, type KitCanvasView, type RasterView } from '@kition/base/editor'
import type { CommentItem } from '../comments'
import type { PdfInfo } from '../pdf'
import { searchScreenRects } from '../searchGeometry'
import { useLayer } from '@kition/tessera/ui'
import { HANDLES, asRect, handlePoint, resizable, screenBox, type Area, type PageComment, type Rect } from './geometry'
import type { Dragging, Hovering } from './usePageTool'

/**
 * A discussion on marked text follows its individual lines as the page turns or zooms. It shows with
 * every tool; `inert` while a tool needs the pointer for itself.
 */
export function RangeMarkers({ items, pages, view, onPress, inert = false, open, onOpen }: {
  items: CommentItem[]
  pages: PdfInfo['pages']
  view: KitCanvasView | null
  onPress: (item: CommentItem) => void
  /** Shown but not pressed: the pointer is the tool's (presses go through to the page). */
  inert?: boolean
  /** The thread shown beside its mark (its id), and its opening and closing. */
  open: string | null
  onOpen: (id: string | null) => void
}) {
  const comments = useFrameComments()
  if (!comments?.available || !view) return null
  return items.map((item) => {
    if (!item.id || !item.rects?.length || (!item.contents && !item.replies?.length)) return null
    const boxes = searchScreenRects(pages[item.page - 1]?.area, item.rects, view)
    if (!boxes.some((box) => box.left < view.width && box.top < view.height && box.left + box.width > 0 && box.top + box.height > 0)) return null
    // The first line gives the marker its position and size. The other lines extend outside it.
    const origin = boxes[0]
    const rects = boxes.map(({ left, top, width, height }) => ({ x: left - origin.left, y: top - origin.top, width, height }))
    const marker = comments.markerProps(item.id, { variant: 'range', rects, style: { position: 'absolute', ...origin, ...(inert ? { pointerEvents: 'none' as const } : {}) } })
    // A resolved thread's mark shows only while its thread is selected (in the panel or beside it).
    if (!marker || (marker.resolved && !marker.selected)) return null
    const id = item.id
    return <CommentMarker key={id} {...marker} threadOpen={open === id} onThreadOpenChange={(shown) => onOpen(shown ? id : open === id ? null : open)} onPress={(event) => {
      onPress(item)
      marker.onPress?.(event)
    }} />
  })
}

/** The frame round the selected comment: 3 px outside its rectangle, with handles when it resizes; during a drag, where the drag puts it, and a faint frame where it was. */
export function SelectionFrame({ comment, area, view, drag }: { comment: PageComment; area: Area | undefined; view: RasterView | null; drag: Dragging | null }) {
  // A read-only document's comment is outlined to show it is chosen, with no handles to resize it.
  const readOnly = useReadOnly()
  const rect = asRect(comment.rect)
  if (!rect) return null
  const moving = drag && drag.page === comment.page && drag.index === comment.index && drag.id === comment.id ? drag.rect : null
  const shown: Rect = moving ?? rect
  const box = screenBox(area, shown, view)
  if (!box) return null
  const before = moving ? screenBox(area, rect, view) : null
  return (
    <>
      {before ? <div className="pdf-comment-ghost" style={{ left: before.left - 3, top: before.top - 3, width: before.width + 6, height: before.height + 6 }} aria-hidden="true" /> : null}
      <div className="pdf-comment-outline" style={{ left: box.left - 3, top: box.top - 3, width: box.width + 6, height: box.height + 6 }} data-testid="pdf-comment-outline" data-dragging={moving ? drag?.kind : undefined} aria-hidden="true" />
      {resizable(comment) && !readOnly
        ? HANDLES.map((handle) => {
            const [x, y] = handlePoint(shown, handle)
            const point = screenBox(area, [x, y, x, y], view)
            return point ? <span key={handle} className="pdf-comment-handle" style={{ left: point.left, top: point.top }} data-testid="pdf-comment-handle" data-handle={handle} aria-hidden="true" /> : null
          })
        : null}
    </>
  )
}

/** The tip of the comment under a resting pointer: its author, then its text (its kind when it has no author). */
export function CommentTip({ hover, box }: { hover: Hovering; box: DOMRect | null }) {
  const { phrase: p } = useKitEditor()
  const { comment } = hover
  if (!box || (!comment.author && !comment.contents)) return null
  return (
    <div className="pdf-comment-tip" role="tooltip" style={{ left: hover.clientX - box.left + 12, top: hover.clientY - box.top + 18 }} data-testid="pdf-comment-tip">
      <strong>{comment.author || p(comment.kind.charAt(0).toUpperCase() + comment.kind.slice(1))}</strong>
      {comment.contents ? <span>{comment.contents}</span> : null}
    </div>
  )
}

/**
 * The card a comment's text is written in, beside it on the page: a comment's own text (a
 * double-click, Edit text in its menu), a new sticky note's (the sticky note tool, Add a sticky
 * note here), a new text box's or new page text's (their tools). Post (or
 * Cmd+Enter, or a press elsewhere after a change) keeps it, Cancel (or Escape) changes nothing.
 */
export function NoteCard({ area, rect, view, title, initial, onPost, onCancel, onRange }: {
  area: Area | undefined
  rect: Rect
  view: RasterView | null
  title: string
  initial: string
  onRange: (range: {anchor:number;focus:number}) => void
  onPost: (text: string) => void
  onCancel: () => void
}) {
  const { t } = useKitEditor()
  const [text, setText] = useState(initial)
  // The caret starts after the text, to go on writing.
  const field = useRef<HTMLTextAreaElement>(null)
  useEffect(() => {
    const element = field.current
    element?.setSelectionRange(element.value.length, element.value.length)
  }, [])
  // The card is a layer of Tessera's stack: Escape in it cancels (after any menu above it), and a
  // press anywhere else (outside the layers above it) closes it, keeping what was written (as Post
  // does), or, with nothing changed, as Cancel does.
  const card = useRef<HTMLDivElement>(null)
  const layer = useLayer(true, card, {
    onEscape: onCancel,
    escapeFrom: 'inside',
    onPressOutside: () => {
      if (text !== initial) onPost(text)
      else onCancel()
    },
  })
  const box = screenBox(area, rect, view)
  if (!box) return null
  return (
    <div ref={card} className="pdf-note-card" style={{ left: box.left + box.width + 8, top: box.top }} data-testid="pdf-note-card" role="dialog" aria-label={title}
      onPointerDown={(event) => event.stopPropagation()} onKeyDown={layer.onKeyDown}>
      <div className="pdf-note-card-title">{title}</div>
      <Textarea
        ref={field}
        size="xs"
        value={text}
        autoFocus
        rows={4}
        placeholder={t('commentPlaceholder')}
        aria-label={title}
        onSelect={event => {
          const el = event.currentTarget
          const a = [...el.value.slice(0,el.selectionStart)].length, b = [...el.value.slice(0,el.selectionEnd)].length
          onRange(el.selectionDirection === 'backward' ? {anchor:b,focus:a} : {anchor:a,focus:b})
        }}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          // A key an input method takes while composing (Chinese, Japanese) is the input method's.
          if (event.nativeEvent.isComposing || event.keyCode === 229) {
            // Escape too (it cancels the composition, not the card).
            event.stopPropagation()
            return
          }
          if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) {
            event.preventDefault()
            event.stopPropagation()
            onPost(text)
          }
        }}
        data-testid="pdf-note-text"
      />
      <div className="pdf-selection-compose-actions">
        <Button onClick={onCancel} data-testid="pdf-note-cancel">{t('cancel')}</Button>
        <Button variant="primary" onClick={() => onPost(text)} data-testid="pdf-note-post">{t('post')}</Button>
      </div>
    </div>
  )
}
