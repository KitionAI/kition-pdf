/**
 * The bar beside a text selection once the drag is let go: Add comment (a highlight with a note),
 * Highlight, Underline, Strikethrough, Mark for redaction and Copy. A markup marks the selection at once, each page of
 * it, and clears it; Copy copies and puts the bar away, keeping the selection. Hidden while the
 * mouse is held; Add comment is off for a selection across pages. It is a layer of Tessera's stack:
 * while its note box is open, Escape there closes the box (and only that), after any menu above it.
 */
import { useRef, useState } from 'react'
import { Button, IconButton, TesseraIcons, Textarea, useKitEditor, type KitCanvasView } from '@kition/sdk/editor'
import { useLayer } from '@kition/tessera/ui'
import type { PdfInfo } from './pdf'
import type { SelectionResult } from './textSelection'
import { selectionEnd, type MarkupType } from './markup'
import { searchScreenRects } from './searchGeometry'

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

export function SelectionBar({ selected, pages, view, onMark, onRedact, onCopy }: {
  selected: SelectionResult
  pages: PdfInfo['pages']
  view: KitCanvasView | null
  onMark: (type: MarkupType, contents?: string) => void
  /** Marks the selection for redaction (each page of it). */
  onRedact: () => void
  onCopy: () => void
}) {
  const { t, enabled } = useKitEditor()
  const [composing, setComposing] = useState(false)
  const [note, setNote] = useState('')
  const bar = useRef<HTMLDivElement>(null)
  // The bar itself leaves Escape to the editor (it lets the selection go); its note box takes it.
  const layer = useLayer(true, bar, { onEscape: composing ? () => setComposing(false) : undefined, escapeFrom: 'inside' })
  const end = selectionEnd(selected)
  const box = end ? searchScreenRects(pages[end.page - 1]?.area, [end.rect], view)[0] : undefined
  if (!box) return null
  const canMark = enabled('comment.add')
  const onePage = selected.pages.filter((item) => item.rects.length).length === 1
  const post = () => {
    onMark('highlight', note.trim() || undefined)
    setComposing(false)
    setNote('')
  }
  // Below the selection's end, its right edge on the line's (above it at the view's foot).
  const below = box.top + box.height + GAP
  const top = view && below + BAR_HEIGHT > view.height ? box.top - GAP - BAR_HEIGHT : below
  const style = { left: Math.max(BAR_WIDTH, box.left + box.width), top: Math.max(4, top) }
  return (
    <div ref={bar} className="pdf-selection-bar" style={style} data-testid="pdf-selection-bar" role="toolbar" aria-label={t('selectionActions')}
      onPointerDown={(event) => event.stopPropagation()} onKeyDown={layer.onKeyDown}>
      {composing ? (
        <div className="pdf-selection-compose" data-testid="pdf-selection-compose">
          <Textarea
            size="xs"
            value={note}
            autoFocus
            rows={3}
            placeholder={t('commentPlaceholder')}
            aria-label={t('addComment')}
            onChange={(event) => setNote(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) {
                event.preventDefault()
                post()
              }
            }}
            data-testid="pdf-selection-note"
          />
          <div className="pdf-selection-compose-actions">
            <Button onClick={() => setComposing(false)}>{t('cancel')}</Button>
            <Button variant="primary" onClick={post} data-testid="pdf-selection-post">{t('post')}</Button>
          </div>
        </div>
      ) : (
        <>
          <IconButton icon={Comment} label={t('addComment')} title={t('addComment')} disabled={!canMark || !onePage} onClick={() => setComposing(true)} data-testid="pdf-bar-comment" />
          <IconButton icon={Highlighter} label={t('highlight')} title={t('highlight')} disabled={!canMark} onClick={() => onMark('highlight')} data-testid="pdf-bar-highlight" />
          <IconButton icon={Underline} label={t('underline')} title={t('underline')} disabled={!canMark} onClick={() => onMark('underline')} data-testid="pdf-bar-underline" />
          <IconButton icon={Strikethrough} label={t('strikethrough')} title={t('strikethrough')} disabled={!canMark} onClick={() => onMark('strikeout')} data-testid="pdf-bar-strikeout" />
          <IconButton icon={Redact} label={t('markRedaction')} title={t('markRedaction')} disabled={!enabled('redaction.mark')} onClick={onRedact} data-testid="pdf-bar-redact" />
          <IconButton icon={Copy} label={t('copy')} title={t('copy')} onClick={onCopy} data-testid="pdf-bar-copy" />
        </>
      )}
    </div>
  )
}

