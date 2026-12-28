/**
 * The view's own tools: Marquee Zoom, a drag that zooms to fill the view with the box dragged (a click zooms
 * in a step at it, Alt or Shift a step out; the tool stays on until V or Escape), and the
 * Loupe, a lens beside the pointer that shows the page under it larger. Neither changes the file.
 */
import { useMemo, useRef } from 'react'
import type { KitPointer, KitTool, RasterRect } from '@kition/base/editor'

/** A drag shorter than this (CSS pixels) is a click. */
export const MARQUEE_CLICK_PX = 4

/** The box between two document points, ordered. */
export function marqueeRect(a: { x: number; y: number }, b: { x: number; y: number }): RasterRect {
  return { x0: Math.min(a.x, b.x), y0: Math.min(a.y, b.y), x1: Math.max(a.x, b.x), y1: Math.max(a.y, b.y) }
}

export function useMarqueeTool(options: {
  /** Fills the view with `rect` (document points). */
  zoomToRect: (rect: RasterRect) => void
  /** A step of the zoom ladder in (1) or out (-1), keeping the document point (`x`, `y`) under the pointer. */
  zoomStep: (by: 1 | -1, pointer: KitPointer) => void
}): KitTool {
  const live = useRef(options)
  live.current = options
  return useMemo<KitTool>(() => ({
    id: 'pdf-marquee-zoom',
    cursor: 'zoom-in',
    begin(start) {
      const travelled = (pointer: KitPointer) => Math.hypot(pointer.clientX - start.clientX, pointer.clientY - start.clientY)
      const primary = () => getComputedStyle(document.documentElement).getPropertyValue('--kit-primary').trim() || 'currentColor'
      return {
        move(pointer, ctx) {
          if (travelled(pointer) < MARQUEE_CLICK_PX) return
          ctx.overlay.draw((paint, toScreen) => {
            const a = toScreen(start.x, start.y)
            const b = toScreen(pointer.x, pointer.y)
            paint.strokeStyle = primary()
            paint.setLineDash([4, 3])
            paint.lineWidth = 1
            paint.strokeRect(Math.min(a.x, b.x) + 0.5, Math.min(a.y, b.y) + 0.5, Math.abs(b.x - a.x), Math.abs(b.y - a.y))
          })
        },
        end(pointer, ctx) {
          ctx.overlay.clear()
          if (travelled(pointer) < MARQUEE_CLICK_PX) live.current.zoomStep(start.alt || start.shift ? -1 : 1, start)
          else live.current.zoomToRect(marqueeRect(start, pointer))
        },
        cancel: (ctx) => ctx.overlay.clear(),
      }
    },
  }), [])
}

/** Where the loupe looks: the document point under the pointer and the pointer on the canvas. */
export type LoupeAt = { x: number; y: number; canvasX: number; canvasY: number }

export function useLoupeTool(onMove: (at: LoupeAt | null) => void): KitTool {
  const live = useRef(onMove)
  live.current = onMove
  return useMemo<KitTool>(() => {
    const at = (pointer: KitPointer): LoupeAt => ({ x: pointer.x, y: pointer.y, canvasX: pointer.canvasX, canvasY: pointer.canvasY })
    return {
      id: 'pdf-loupe',
      cursor: 'crosshair',
      // A press moves the lens with the pointer too (a drag over the page looks along it).
      begin(start) {
        live.current(at(start))
        return { move: (pointer) => live.current(at(pointer)) }
      },
      hover(pointer) {
        live.current(at(pointer))
        return undefined
      },
      leave() {
        live.current(null)
      },
    }
  }, [])
}
