/**
 * The view's rotation (Shift+Cmd+plus / minus: quarter turns clockwise, a setting of the view, not
 * of the file): page-local points as the engine gives them (the page as the file turns it, origin
 * top-left, y down) and as the view shows them. Everything the editor lays over a page (the
 * selection, comments, fields, links, picked points) goes through these.
 */

/** Quarter turns clockwise, 0 to 3. */
export type Turns = 0 | 1 | 2 | 3

/** `turns` brought to 0-3 (negative turns go the other way). */
export function turnsOf(turns: number): Turns {
  return ((((Math.round(turns) % 4) + 4) % 4) as Turns)
}

/** The size of a `width` × `height` page as the view shows it turned. */
export function turnedSize(width: number, height: number, turns: Turns): [number, number] {
  return turns % 2 ? [height, width] : [width, height]
}

/** A point of a `width` × `height` page as the view shows it turned `turns` quarters clockwise. */
export function toView([x, y]: readonly [number, number], width: number, height: number, turns: Turns): [number, number] {
  switch (turns) {
    case 1: return [height - y, x]
    case 2: return [width - x, height - y]
    case 3: return [y, width - x]
    default: return [x, y]
  }
}

/** A point the view shows back on the page (the inverse of `toView`). */
export function fromView([x, y]: readonly [number, number], width: number, height: number, turns: Turns): [number, number] {
  switch (turns) {
    case 1: return [y, height - x]
    case 2: return [width - x, height - y]
    case 3: return [width - y, x]
    default: return [x, y]
  }
}

/** A rectangle `[x0, y0, x1, y1]` of the page as the view shows it (still `x0 < x1`, `y0 < y1`). */
export function rectToView(rect: readonly number[], width: number, height: number, turns: Turns): [number, number, number, number] {
  const [ax, ay] = toView([rect[0], rect[1]], width, height, turns)
  const [bx, by] = toView([rect[2], rect[3]], width, height, turns)
  return [Math.min(ax, bx), Math.min(ay, by), Math.max(ax, bx), Math.max(ay, by)]
}

/** A rectangle the view shows back on the page. */
export function rectFromView(rect: readonly number[], width: number, height: number, turns: Turns): [number, number, number, number] {
  const [ax, ay] = fromView([rect[0], rect[1]], width, height, turns)
  const [bx, by] = fromView([rect[2], rect[3]], width, height, turns)
  return [Math.min(ax, bx), Math.min(ay, by), Math.max(ax, bx), Math.max(ay, by)]
}
