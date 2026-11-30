/**
 * The page layout's rows as the editor uses them: the engine
 * lays the pages out (`view.setLayout`; one or two a row, a cover alone, continuous or a row at a
 * time) and says each page's row (`inspect().pages[].row`). A row at a time, the view stays in the
 * current row (its bounds are where scrolling stops), a wheel's turn or a key goes to the next row,
 * and the fits fit the row in view, again after each turn.
 */

export type Box = { x0: number; y0: number; x1: number; y1: number }
export type Spread = 'single' | 'two' | 'cover'
export type PageLayout = { spread: Spread; continuous: boolean; gaps: boolean }

export const DEFAULT_LAYOUT: PageLayout = { spread: 'single', continuous: true, gaps: true }

/** The layout `inspect()` reports, or the default for one it does not. */
export function layoutOf(value: unknown): PageLayout {
  const given = value && typeof value === 'object' ? (value as Partial<PageLayout>) : {}
  return {
    spread: given.spread === 'two' || given.spread === 'cover' ? given.spread : 'single',
    continuous: given.continuous !== false,
    gaps: given.gaps !== false,
  }
}

/** The rows of the pages (0-based page indices in each, left to right), from each page's `row`. */
export function rowsOf(pages: readonly { row?: number }[]): number[][] {
  const rows: number[][] = []
  pages.forEach((page, index) => {
    const row = Number.isInteger(page.row) && (page.row ?? -1) >= 0 ? page.row! : index
    ;(rows[row] ??= []).push(index)
  })
  return rows.filter((row) => row && row.length)
}

/** The row page `index` is in (its place in `rows`), 0 when none. */
export function rowIndexOf(rows: readonly number[][], index: number): number {
  const found = rows.findIndex((row) => row.includes(index))
  return found < 0 ? 0 : found
}

/** The box round a row's pages. */
export function rowBox(pages: readonly { area: Box }[], row: readonly number[] | undefined): Box | null {
  const boxes = (row ?? []).map((index) => pages[index]?.area).filter((area): area is Box => !!area && area.x1 > area.x0 && area.y1 > area.y0)
  if (!boxes.length) return null
  return {
    x0: Math.min(...boxes.map((box) => box.x0)),
    y0: Math.min(...boxes.map((box) => box.y0)),
    x1: Math.max(...boxes.map((box) => box.x1)),
    y1: Math.max(...boxes.map((box) => box.y1)),
  }
}

/**
 * Where the pages stop scrolling a row at a time: the current row, 24 pt round it (as the
 * continuous pages' bounds are). Continuous, null: the whole document's bounds apply.
 */
export function rowPanBounds(pages: readonly { area: Box }[], rows: readonly number[][], current: number, layout: PageLayout): Box | null {
  if (layout.continuous) return null
  const box = rowBox(pages, rows[rowIndexOf(rows, current)])
  return box ? { x0: box.x0 - 24, y0: box.y0 - 24, x1: box.x1 + 24, y1: box.y1 + 24 } : null
}

/** The first page of the row `by` rows from page `index`'s, kept to the document. */
export function rowStep(rows: readonly number[][], index: number, by: number): number {
  if (!rows.length) return 0
  const at = Math.max(0, Math.min(rows.length - 1, rowIndexOf(rows, index) + by))
  return rows[at][0]
}

/**
 * Whether a wheel's move of `dy` screen pixels turns the row (a row at a time) rather than
 * scrolls it: the row is all in view that way, its edge already reached.
 */
export function wheelTurns(view: { y: number; height: number; zoom: number }, row: Box, dy: number): boolean {
  if (!(view.zoom > 0) || dy === 0) return false
  const top = view.y
  const bottom = view.y + view.height / view.zoom
  const slack = 1 / view.zoom
  return dy > 0 ? bottom >= row.y1 - slack : top <= row.y0 + slack
}
