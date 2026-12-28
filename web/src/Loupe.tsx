/**
 * The loupe's lens: beside the pointer, the page under it drawn `factor` times the
 * view's zoom by the engine (its `render`, the same pixels the canvas draws), with a cross at the
 * point it magnifies. One render at a time; a pointer that moved meanwhile draws next.
 */
import { useEffect, useRef } from 'react'
import type { KitEngine } from '@kition/base/editor'
import type { LoupeAt } from './page/useViewTools'

export const LOUPE_WIDTH = 260
export const LOUPE_HEIGHT = 170
/** How many times the view's zoom the lens shows. */
export const LOUPE_FACTOR = 3

export function Loupe({ doc, at, zoom }: { doc: KitEngine | null; at: LoupeAt | null; zoom: number }) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const busy = useRef(false)
  const next = useRef<{ at: LoupeAt; zoom: number } | null>(null)
  useEffect(() => {
    if (!doc || !at || !(zoom > 0)) return
    next.current = { at, zoom }
    const draw = () => {
      const want = next.current
      if (busy.current || !want) return
      next.current = null
      busy.current = true
      const scale = Math.min(64, want.zoom * LOUPE_FACTOR)
      const x = want.at.x - LOUPE_WIDTH / 2 / scale
      const y = want.at.y - LOUPE_HEIGHT / 2 / scale
      doc.render(x, y, scale, LOUPE_WIDTH, LOUPE_HEIGHT).then((pixels) => {
        const context = canvas.current?.getContext('2d')
        if (context && pixels.length === LOUPE_WIDTH * LOUPE_HEIGHT * 4) context.putImageData(new ImageData(new Uint8ClampedArray(pixels), LOUPE_WIDTH, LOUPE_HEIGHT), 0, 0)
        if (canvas.current) canvas.current.dataset.drawn = String(Number(canvas.current.dataset.drawn ?? 0) + 1)
      }, () => undefined).finally(() => {
        busy.current = false
        draw()
      })
    }
    draw()
  }, [doc, at, zoom])
  if (!at) return null
  // Beside the pointer, below and to the right, so the pointer does not hide what it points at.
  return (
    <div className="pdf-loupe" style={{ left: at.canvasX + 18, top: at.canvasY + 18, width: LOUPE_WIDTH, height: LOUPE_HEIGHT }} data-testid="pdf-loupe" aria-hidden="true">
      <canvas ref={canvas} width={LOUPE_WIDTH} height={LOUPE_HEIGHT} data-testid="pdf-loupe-canvas" />
      <span className="pdf-loupe-cross" />
    </div>
  )
}
