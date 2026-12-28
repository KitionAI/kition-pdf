/**
 * The bar under a selected text markup (a highlight, an underline, a strikethrough):
 * Copy (the text under it), Delete, and five colours (Tessera's ColorGrid, the markup's own
 * marked). Each is one command; the markup stays selected after a colour. It is a layer of
 * Tessera's stack: Escape with the keyboard in it lets the markup go (on the pages Escape is the
 * editor's, which goes back one layer at a time).
 */
import { useRef } from 'react'
import { IconButton, TesseraIcons, useKitEditor, type KitCanvasView } from '@kition/base/editor'
import { ColorGrid, useLayer } from '@kition/tessera/ui'
import type { PdfInfo } from '../pdf'
import { searchScreenRects } from '../searchGeometry'
import type { PageComment } from './geometry'

/** The five colours of the bar: yellow, green, blue, pink, purple. */
export const MARKUP_COLORS = ['#FFFF80', '#7FE07F', '#80C8FF', '#FF9FD0', '#C8A0FF']

/** The bar's gap below the markup, and its size, in CSS pixels. */
const GAP = 6
const BAR_HEIGHT = 40

export function MarkupBar({ comment, pages, view, onCopy, onDelete, onColor, onClose }: {
  comment: PageComment
  pages: PdfInfo['pages']
  view: KitCanvasView | null
  onCopy: () => void
  onDelete: () => void
  onColor: (color: string) => void
  /** Escape in the bar: the markup is no longer selected. */
  onClose: () => void
}) {
  const { t, enabled } = useKitEditor()
  const bar = useRef<HTMLDivElement>(null)
  const layer = useLayer(true, bar, { onEscape: onClose, escapeFrom: 'inside' })
  const box = comment.rect ? searchScreenRects(pages[comment.page - 1]?.area, [comment.rect], view)[0] : undefined
  if (!box) return null
  const canEdit = enabled('comment.edit') && !comment.locked
  const below = box.top + box.height + GAP
  const top = view && below + BAR_HEIGHT > view.height ? box.top - GAP - BAR_HEIGHT : below
  return (
    <div ref={bar} className="pdf-selection-bar pdf-markup-bar" style={{ left: Math.max(4, box.left), top: Math.max(4, top) }} role="toolbar" aria-label={t('menuComment')}
      data-testid="pdf-markup-bar" onPointerDown={(event) => event.stopPropagation()} onKeyDown={layer.onKeyDown}>
      <IconButton icon={TesseraIcons.CopyIcon} label={t('copy')} onClick={onCopy} data-testid="pdf-markup-copy" />
      <IconButton icon={TesseraIcons.TrashIcon} label={t('deleteComment')} disabled={!enabled('comment.delete') || !!comment.locked} onClick={onDelete} data-testid="pdf-markup-delete" />
      <span className="pdf-markup-colors">
        <ColorGrid
          colors={MARKUP_COLORS.map((color) => ({ color, label: `${t('menuColor')} ${color}`, testId: 'pdf-markup-color' }))}
          columns={MARKUP_COLORS.length}
          swatchSize={16}
          selected={comment.color ?? null}
          disabled={!canEdit}
          onPick={(color) => onColor(color)}
        />
      </span>
    </div>
  )
}
