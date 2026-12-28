/**
 * Playing the document as slides (Play Slide): a page at a time on black, fitted whole. A click or a wheel's turn goes to the next
 * page, Shift+click to the previous; the right-click menu goes to the first, previous, next, last or
 * a typed page, turns the magnifier on, picks the highlighter pen (and its colour) or the eraser,
 * erases all the ink, and ends the show. The pen's ink is the show's only: it is drawn over the
 * page, never written into the file, and goes when the show ends.
 */
import { useMemo, useRef, useState } from 'react'
import { ColorGrid, ContextMenu, MenuItem, MenuSeparator, TesseraIcons, TextInput, useKitEditor, type ContextMenuPoint, type KitCanvasView, type KitPointer, type KitTool } from '@kition/base/editor'

/** A stroke of the show's pen, in document points. */
export type PlayStroke = { points: [number, number][]; color: string }
export type PlayPen = 'none' | 'pen' | 'eraser'

/** The pen's colours: yellow, green, pink, blue, red. */
export const PLAY_INK = ['#FFD100', '#2E9E5B', '#F06292', '#1A73E8', '#E32222']
/** How far round a stroke (CSS pixels) the eraser takes it. */
const ERASE_PX = 10

/** Whether a stroke passes within `reach` document points of (`x`, `y`). */
export function strokeNear(stroke: PlayStroke, x: number, y: number, reach: number) {
  return stroke.points.some(([px, py], i) => {
    const [qx, qy] = stroke.points[i + 1] ?? [px, py]
    const dx = qx - px, dy = qy - py
    const length = dx * dx + dy * dy
    const t = length > 0 ? Math.max(0, Math.min(1, ((x - px) * dx + (y - py) * dy) / length)) : 0
    return Math.hypot(px + t * dx - x, py + t * dy - y) <= reach
  })
}

/** The show's pointer tool: a click turns the page, the pen draws, the eraser takes strokes away. */
export function usePlayTool(options: {
  pen: PlayPen
  color: string
  zoom: () => number
  turn: (by: 1 | -1) => void
  draw: (stroke: PlayStroke) => void
  erase: (x: number, y: number, reach: number) => void
}): KitTool {
  const live = useRef(options)
  live.current = options
  const base = useMemo<Omit<KitTool, 'cursor'>>(() => ({
    id: 'pdf-play',
    begin(start) {
      const o = live.current
      if (o.pen === 'pen') {
        const points: [number, number][] = [[start.x, start.y]]
        return {
          move(pointer, ctx) {
            points.push([pointer.x, pointer.y])
            ctx.overlay.draw((paint, toScreen) => {
              paint.strokeStyle = live.current.color
              paint.globalAlpha = 0.5
              paint.lineWidth = 12
              paint.lineCap = 'round'
              paint.lineJoin = 'round'
              paint.beginPath()
              points.forEach(([x, y], i) => {
                const p = toScreen(x, y)
                if (i === 0) paint.moveTo(p.x, p.y)
                else paint.lineTo(p.x, p.y)
              })
              paint.stroke()
            })
          },
          end(pointer, ctx) {
            points.push([pointer.x, pointer.y])
            ctx.overlay.clear()
            live.current.draw({ points, color: live.current.color })
          },
          cancel: (ctx) => ctx.overlay.clear(),
        }
      }
      if (o.pen === 'eraser') {
        const erase = (pointer: KitPointer) => live.current.erase(pointer.x, pointer.y, ERASE_PX / Math.max(0.01, live.current.zoom()))
        erase(start)
        return { move: erase }
      }
      return {
        end(pointer) {
          if (Math.hypot(pointer.clientX - start.clientX, pointer.clientY - start.clientY) < 4) live.current.turn(start.shift ? -1 : 1)
        },
      }
    },
  }), [])
  return useMemo(() => ({ ...base, cursor: options.pen === 'none' ? 'default' : 'crosshair' }) as KitTool, [base, options.pen])
}

/** The show's ink over the pages, as the view shows them. */
export function PlayInk({ strokes, view }: { strokes: readonly PlayStroke[]; view: KitCanvasView | null }) {
  if (!view || !strokes.length) return null
  const at = ([x, y]: [number, number]) => `${((x - view.x) * view.zoom).toFixed(1)},${((y - view.y) * view.zoom).toFixed(1)}`
  return (
    <svg className="pdf-play-ink" aria-hidden="true" data-testid="pdf-play-ink">
      {strokes.map((stroke, i) => (
        <polyline key={i} points={stroke.points.map(at).join(' ')} stroke={stroke.color} data-testid="pdf-play-stroke" />
      ))}
    </svg>
  )
}

export type PlayMenuActions = {
  go: (to: 'first' | 'previous' | 'next' | 'last') => void
  goToPage: (page: number) => void
  magnifier: () => void
  pen: (pen: PlayPen) => void
  color: (color: string) => void
  eraseAll: () => void
  end: () => void
}

/** The show's right-click menu. */
export function PlayMenu({ at, onClose, actions, pages, pen, magnifier, hasInk }: {
  at: ContextMenuPoint
  onClose: () => void
  actions: PlayMenuActions
  pages: number
  pen: PlayPen
  magnifier: boolean
  hasInk: boolean
}) {
  const { t } = useKitEditor()
  const [typed, setTyped] = useState('')
  const run = (action: () => void) => () => {
    action()
    onClose()
  }
  return (
    <ContextMenu at={at} onClose={onClose} label={t('playMenu')} testId="pdf-play-menu">
      <MenuItem icon={TesseraIcons.ChevronFirstIcon} label={t('firstPage')} onSelect={run(() => actions.go('first'))} testId="pdf-play-first" />
      <MenuItem icon={TesseraIcons.ChevronLeftIcon} label={t('previousPage')} onSelect={run(() => actions.go('previous'))} testId="pdf-play-previous" />
      <MenuItem icon={TesseraIcons.ChevronRightIcon} label={t('nextPage')} onSelect={run(() => actions.go('next'))} testId="pdf-play-next" />
      <MenuItem icon={TesseraIcons.ChevronLastIcon} label={t('lastPage')} onSelect={run(() => actions.go('last'))} testId="pdf-play-last" />
      <div className="pdf-play-goto">
        <label>
          {t('goToPage')}
          <TextInput
            size="2xs"
            width={64}
            type="number"
            min={1}
            max={pages}
            value={typed}
            onChange={(event) => setTyped(event.target.value)}
            onKeyDown={(event) => {
              event.stopPropagation()
              if (event.key !== 'Enter') return
              event.preventDefault()
              const page = Number(typed)
              if (Number.isInteger(page) && page >= 1 && page <= pages) run(() => actions.goToPage(page))()
            }}
            data-testid="pdf-play-goto"
          />
        </label>
      </div>
      <MenuSeparator />
      <MenuItem icon={TesseraIcons.ZoomInIcon} label={t('useMagnifier')} checked={magnifier} onSelect={run(actions.magnifier)} testId="pdf-play-magnifier" />
      <MenuItem icon={TesseraIcons.HighlighterIcon} label={t('highlighterPen')} checked={pen === 'pen'} onSelect={run(() => actions.pen(pen === 'pen' ? 'none' : 'pen'))} testId="pdf-play-pen" />
      <div className="pdf-menu-label" aria-hidden="true">{t('inkColor')}</div>
      <ColorGrid colors={PLAY_INK} onPick={(color) => { actions.color(color); onClose() }} testId="pdf-play-colors" />
      <MenuItem icon={TesseraIcons.EraserIcon} label={t('eraser')} checked={pen === 'eraser'} onSelect={run(() => actions.pen(pen === 'eraser' ? 'none' : 'eraser'))} testId="pdf-play-eraser" />
      <MenuItem label={t('eraseAllInk')} disabled={!hasInk} onSelect={run(actions.eraseAll)} testId="pdf-play-erase-all" />
      <MenuSeparator />
      <MenuItem label={t('endPlay')} shortcut="Esc" onSelect={run(actions.end)} testId="pdf-play-end" />
    </ContextMenu>
  )
}
