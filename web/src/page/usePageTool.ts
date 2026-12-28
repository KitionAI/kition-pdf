import { useMemo, useRef } from 'react'
import type { KitGesture, KitPointer, KitTool, KitToolContext } from '@kition/base/editor'
import {
  CLICK_PX,
  asRect,
  cursorFor,
  hitTest,
  keptOnPage,
  movable,
  moveSlipped,
  pageAt,
  pageDelta,
  pageSize as areaSize,
  turnsOfArea,
  resizeSlipped,
  resized,
  shifted,
  type Area,
  type Hit,
  type PageComment,
  type PageLink,
  type PageObjects,
  type Rect,
} from './geometry'

/** A comment being dragged: where its frame is drawn until the release (and until the change shows). */
export type Dragging = { page: number; index: number; id: string | null; rect: Rect; kind: 'move' | 'resize' }
/** The comment under a resting pointer, for its tip. */
export type Hovering = { comment: PageComment; clientX: number; clientY: number }

type Options = {
  pages: readonly { area: Area }[]
  objects: PageObjects
  /** A page's text lines for the cursor (null: not known). */
  lines: (page: number) => Rect[] | null
  /** The canvas's zoom now. */
  zoom: () => number
  /** Text selection, which a press on the text or the blank page (or a drag over a link or a highlight) starts. */
  text: KitTool
  clearText: () => void
  chosen: PageComment | null
  choose: (item: PageComment | null) => void
  hold: (item: PageComment) => Promise<() => Promise<void>>
  move: (item: PageComment, dx: number, dy: number) => void|Promise<void>
  resize: (item: PageComment, rect: Rect) => void|Promise<void>
  follow: (link: PageLink) => void
  /** A comment double-clicked: its text opens on the page. */
  open: (item: PageComment) => void
  onDrag: (drag: Dragging | null) => void
  onHover: (hover: Hovering | null) => void
  /** A read-only document: a comment is chosen (to read it) but never moved, resized or opened to edit. */
  readOnly?: boolean
}

const travelled = (a: KitPointer, b: KitPointer) => Math.hypot(b.clientX - a.clientX, b.clientY - a.clientY)

/**
 * The page's pointer tool: a press goes, in order, to the selected comment's handles
 * (resize), a form field (taken, so it starts no text selection; filling on the page is `FormFields.tsx`),
 * a comment (chosen, and dragged it moves), a link (a click follows it), a highlight (a click
 * chooses it), and else to text selection, which a press on the blank page starts too (clearing
 * the chosen comment). A drag only moves the frame drawn over the page; the release sends one
 * `comment.edit` (`move`, or `frame` for a resize), so a gesture is one undo step, and Escape during
 * the drag (the canvas cancels the gesture) sends nothing. The cursor follows what the pointer is
 * over: the text cursor on text, a move cursor on a comment, a resize cursor on a handle, a hand
 * on a link, an arrow elsewhere.
 */
export function usePageTool(options: Options) {
  const live = useRef(options)
  live.current = options

  return useMemo(() => {
    const where = (pointer: KitPointer) => {
      const { pages, objects, chosen, zoom } = live.current
      const at = pageAt(pages, pointer.x, pointer.y)
      const hit: Hit = at ? hitTest(objects, chosen, at.page, at.point, zoom()) : { kind: 'off' }
      return { at, hit }
    }
    /** Text selection for this press; `after` runs on a release that did not travel (a click). */
    const select = (start: KitPointer, context: KitToolContext, after?: () => void): KitGesture | void => {
      const gesture = live.current.text.begin(start, context)
      if (!after) return gesture
      let far = false
      return {
        move: (pointer, ctx) => {
          if (travelled(start, pointer) >= CLICK_PX) far = true
          gesture?.move?.(pointer, ctx)
        },
        end: (pointer, ctx) => {
          gesture?.end?.(pointer, ctx)
          if (!far && travelled(start, pointer) < CLICK_PX) after()
        },
        cancel: (ctx) => gesture?.cancel?.(ctx),
      }
    }
    const pageSize = (page: number) => areaSize(live.current.pages[page - 1]?.area)
    /** How far the pointer went from `start`, on page `page` (the view may show it turned). */
    const moved = (page: number, start: KitPointer, pointer: KitPointer) => pageDelta(live.current.pages[page - 1]?.area, pointer.x - start.x, pointer.y - start.y)
    const dragLease = (item: PageComment, move: (p: KitPointer) => void, end: (p: KitPointer) => void|Promise<void>, start: KitPointer): KitGesture => {
      let held: Promise<(() => Promise<void>)|null>|null = null
      let latest = start
      let finished = false
      return {
        move(p) {
          latest = p
          if (!held && travelled(start,p) < CLICK_PX) return
          held ??= live.current.hold(item).catch(() => null)
          void held.then(drop => { if (drop && !finished && latest === p) move(p) })
        },
        end(p) {
          finished = true
          if (!held) return
          void held.then(async drop => {
            if (!drop) return
            try { await end(p) } finally { await drop() }
          })
        },
        cancel() {
          finished = true
          live.current.onDrag(null)
          void held?.then(drop => drop?.())
        },
      }
    }
    let throughBar = false
    const tool: KitTool = {
      id: 'pdf-page',
      cursor: 'text',
      begin(start, context) {
        if (throughBar) return select({ ...start, clicks: 1 }, context)
        const { hit } = where(start)
        const o = live.current
        o.onHover(null)
        if (o.readOnly && (hit.kind === 'handle' || hit.kind === 'comment')) {
          o.clearText()
          o.choose(hit.comment)
          return {}
        }
        switch (hit.kind) {
          case 'handle': {
            const from = asRect(hit.comment.rect)
            if (!from) return
            const item = hit.comment
            let to = from
            return dragLease(item, pointer => {
              to = resized(from, hit.handle, ...moved(item.page, start, pointer), pointer.shift)
              live.current.onDrag({ page: item.page, index: item.index, id: item.id, rect: to, kind: 'resize' })
            }, pointer => {
              to = resized(from, hit.handle, ...moved(item.page, start, pointer), pointer.shift)
              if (resizeSlipped(from, to)) live.current.onDrag(null)
              else return live.current.resize(item, to)
            }, start)
          }
          case 'field':
            o.clearText()
            o.choose(null)
            return {}
          case 'comment': {
            const item = hit.comment
            o.clearText()
            o.choose(item)
            const from = asRect(item.rect)
            if (!movable(item) || !from) return {}
            const [width, height] = pageSize(item.page)
            const offset = (pointer: KitPointer) => keptOnPage(from, ...moved(item.page, start, pointer), width, height)
            return dragLease(item, pointer => {
              const [dx, dy] = offset(pointer)
              live.current.onDrag({ page: item.page, index: item.index, id: item.id, rect: shifted(from, dx, dy), kind: 'move' })
            }, pointer => {
              const [dx, dy] = offset(pointer)
              if (moveSlipped(dx, dy)) live.current.onDrag(null)
              else return live.current.move(item, dx, dy)
            }, start)
          }
          case 'link': {
            const link = hit.link
            return select(start, context, () => live.current.follow(link))
          }
          case 'markup': {
            const item = hit.comment
            // The second press of a double click is the highlight's: its note opens (doubleClick).
            if ((start.clicks ?? 1) >= 2) return {}
            return select(start, context, () => live.current.choose(item))
          }
          default:
            return select(start, context)
        }
      },
      hover(pointer) {
        const { at, hit } = where(pointer)
        const o = live.current
        o.onHover(hit.kind === 'comment' || hit.kind === 'markup' ? { comment: hit.comment, clientX: pointer.clientX, clientY: pointer.clientY } : null)
        // The canvas shows the cursor the hover answers until the next hover or the pointer leaving.
        if (o.readOnly && (hit.kind === 'handle' || hit.kind === 'comment')) return 'default'
        return cursorFor(hit, at && hit.kind === 'page' ? o.lines(at.page) : null, at?.point ?? null, at ? turnsOfArea(o.pages[at.page - 1]?.area) : 0)
      },
      leave() {
        live.current.onHover(null)
      },
      doubleClick(pointer) {
        const { hit } = where(pointer)
        if ((hit.kind === 'comment' || hit.kind === 'markup') && hit.comment.kind !== 'textbox' && hit.comment.kind !== 'callout') {
          if (live.current.readOnly) live.current.choose(hit.comment)
          else live.current.open(hit.comment)
        }
      },
    }
    return {
      ...tool,
      // The canvas captures the held pointer. Only select text, even over a movable comment.
      selectFromBar(surface: HTMLCanvasElement, press: PointerEvent) {
        throughBar = true
        try { surface.dispatchEvent(new PointerEvent('pointerdown', press)) }
        finally { throughBar = false }
      },
    }
  }, [])
}
