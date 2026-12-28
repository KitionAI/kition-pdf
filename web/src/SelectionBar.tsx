/**
 * The bar beside a text selection once the drag is let go: Add comment (a highlight with a comment),
 * Highlight, Underline, Strikethrough, Mark for redaction and Copy. A markup marks the selection at
 * once, each page of it, and clears it; Copy copies and puts the bar away, keeping the selection.
 * Hidden while the mouse is held. A person who may only comment sees Add comment and Copy.
 *
 * Add comment opens the editor's one field for a comment on selected text, beside the selection
 * (New Comment from the panel, the shortcut and the context menu open it too: `composing`): the
 * quoted text above it, "@" offering the host's people, the selection still marked while it is
 * written. A selection across pages takes no comment: the button is off and says why (`refused`).
 * It is a layer of Tessera's stack: while its field is open, Escape there closes the field (and
 * only that), after any menu above it.
 */
import { useLayoutEffect, useRef } from 'react'
import { IconButton, TesseraIcons, useKitEditor, type KitCanvasView } from '@kition/base/editor'
import { CommentComposer, useLayer, type CommentMention, type CommentPerson } from '@kition/tessera/ui'
import type { PdfInfo } from './pdf'
import type { SelectionResult } from './textSelection'
import { selectionEnd, type MarkupType } from './markup'
import { searchScreenRects } from './searchGeometry'
import { CLICK_PX } from './page/geometry'

const Comment = TesseraIcons.MessageSquarePlusIcon
const Highlighter = TesseraIcons.HighlighterIcon
const Underline = TesseraIcons.UnderlineIcon
const Strikethrough = TesseraIcons.StrikethroughIcon
const Copy = TesseraIcons.CopyIcon
const Redact = TesseraIcons.EraserIcon

/** The bar's gap below the selection's last line, and its size, in CSS pixels. */
const GAP = 6
const BAR_WIDTH = 226
const BAR_HEIGHT = 44

export function SelectionBar({ selected, pages, view, selectFromBar, onMark, onRedact, onCopy, composing, onCompose, onComment, quote, refused, searchPeople, commentOnly }: {
  selected: SelectionResult
  pages: PdfInfo['pages']
  view: KitCanvasView | null
  selectFromBar: (surface: HTMLCanvasElement, press: PointerEvent) => void
  onMark: (type: MarkupType) => void
  /** Marks the selection for redaction (each page of it). */
  onRedact: () => void
  onCopy: () => void
  /** The comment field is open. */
  composing: boolean
  /** Opens (Add comment) or closes (Cancel, Escape) the comment field. */
  onCompose: (open: boolean) => void
  /** Posts the comment on the selection, with the people it mentions. */
  onComment: (body: string, mentions?: CommentMention[]) => void
  /** The selected text, as the thread will quote it. */
  quote: string
  /** Why the selection takes no comment (it runs across pages), or null. */
  refused: string | null
  searchPeople?: (query: string) => Promise<CommentPerson[]>
  /** The person may only comment: no markup and no redaction. */
  commentOnly: boolean
}) {
  const { t, enabled } = useKitEditor()
  const bar = useRef<HTMLDivElement>(null)
  const press = useRef<PointerEvent | null>(null)
  // The bar itself leaves Escape to the editor (it lets the selection go); its field takes it.
  const layer = useLayer(true, bar, { onEscape: composing ? () => onCompose(false) : undefined, escapeFrom: 'inside' })
  // The field and its Post button keep the names the editor's tests know them by.
  useLayoutEffect(() => {
    const box = bar.current
    if (!composing || !box) return
    box.querySelector('[data-testid="pdf-selection-composer-input"]')?.setAttribute('data-testid', 'pdf-selection-note')
    box.querySelector('[data-testid="pdf-selection-composer-send"]')?.setAttribute('data-testid', 'pdf-selection-post')
  })
  const end = selectionEnd(selected)
  const box = end ? searchScreenRects(pages[end.page - 1]?.area, [end.rect], view)[0] : undefined
  if (!box || !view) return null
  // Scrolled out of view, the selection's bar goes with it (an open field stays, keeping its text).
  if (!composing && (box.top + box.height < 0 || box.top > view.height)) return null
  const canMark = enabled('comment.add')
  // Below the selection's end, its right edge on the line's (above it at the view's foot).
  const below = box.top + box.height + GAP
  const top = below + BAR_HEIGHT > view.height ? box.top - GAP - BAR_HEIGHT : below
  const style = { left: Math.max(BAR_WIDTH, Math.min(view.width, box.left + box.width)), top: Math.max(4, top) }
  // Prefer the margin outside the pages, including both pages of a spread.
  if (!composing) {
    let left = view.width, right = 0
    for (const { area } of pages) {
      if ((area.y1 - view.y) * view.zoom < style.top || (area.y0 - view.y) * view.zoom > style.top + BAR_HEIGHT) continue
      left = Math.min(left, (area.x0 - view.x) * view.zoom)
      right = Math.max(right, (area.x1 - view.x) * view.zoom)
    }
    if (right + GAP + BAR_WIDTH <= view.width) style.left = right + GAP + BAR_WIDTH
    else if (left >= GAP + BAR_WIDTH) style.left = left - GAP
  }
  return (
    <div ref={bar} className="pdf-selection-bar" style={style} data-testid="pdf-selection-bar" role="toolbar" aria-label={t('selectionActions')}
      onPointerDown={(event) => {
        event.stopPropagation()
        if (composing || event.button !== 0 || !event.isPrimary) return
        press.current = event.nativeEvent
        // Keep a click on its button until the pointer has travelled far enough for a drag.
        const target = (event.target as Element).closest('button') ?? event.currentTarget
        target.setPointerCapture(event.pointerId)
      }}
      onPointerMove={(event) => {
        const start = press.current
        if (!start || event.pointerId !== start.pointerId || !(event.buttons & 1)) return
        if (Math.hypot(event.clientX - start.clientX, event.clientY - start.clientY) < CLICK_PX) return
        press.current = null
        const surface = event.currentTarget.parentElement?.querySelector<HTMLCanvasElement>('[data-testid="kit-canvas-surface"]')
        if (surface) selectFromBar(surface, start)
      }}
      onLostPointerCapture={() => { press.current = null }}
      onKeyDown={layer.onKeyDown}>
      {composing ? (
        <div className="pdf-selection-compose" data-testid="pdf-selection-compose">
          {quote ? <q className="kui-comment-quote pdf-selection-quote" data-testid="pdf-selection-quote">{quote}</q> : null}
          <CommentComposer
            autoFocus
            cancelButton
            placeholder={t('commentPlaceholder')}
            submitLabel={t('post')}
            searchPeople={searchPeople}
            onCancel={() => onCompose(false)}
            onSubmit={(body, mentions) => onComment(body, mentions)}
            testId="pdf-selection-composer"
          />
        </div>
      ) : (
        <>
          <IconButton icon={Comment} label={t('addComment')} title={refused ?? t('addComment')} disabled={!canMark || !!refused} onClick={() => onCompose(true)} data-testid="pdf-bar-comment" />
          {commentOnly ? null : (
            <>
              <IconButton icon={Highlighter} label={t('highlight')} title={t('highlight')} disabled={!canMark} onClick={() => onMark('highlight')} data-testid="pdf-bar-highlight" />
              <IconButton icon={Underline} label={t('underline')} title={t('underline')} disabled={!canMark} onClick={() => onMark('underline')} data-testid="pdf-bar-underline" />
              <IconButton icon={Strikethrough} label={t('strikethrough')} title={t('strikethrough')} disabled={!canMark} onClick={() => onMark('strikeout')} data-testid="pdf-bar-strikeout" />
              <IconButton icon={Redact} label={t('markRedaction')} title={t('markRedaction')} disabled={!enabled('redaction.mark')} onClick={onRedact} data-testid="pdf-bar-redact" />
            </>
          )}
          <IconButton icon={Copy} label={t('copy')} title={t('copy')} onClick={onCopy} data-testid="pdf-bar-copy" />
        </>
      )}
    </div>
  )
}
