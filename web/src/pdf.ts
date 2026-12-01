import type { KitCommand, KitEngineInfo, RasterRect } from '@kition/sdk/editor'
import { layoutOf, type PageLayout } from './layout.ts'

/** What the editor reads from the engine's `inspect()`. */
export type PdfInfo = {
  /** Each page's box as the view shows it, with the view's quarter turns (`turns`, `view.rotate`). */
  pages: Array<{ area: RasterRect & { turns: number }; label: string; row: number }>
  /** The view's page layout (`view.setLayout`): one or two pages a row, continuous or a row at a time, gaps. */
  layout: PageLayout
  /** The view's rotation, degrees clockwise (0, 90, 180, 270): how the pages are shown, not the file. */
  viewRotation: number
  editable: boolean
  readOnlyReason: string | null
  formFields: number
  /** The panel the document asks to open with (`/PageMode`): `bookmarks`, `pages`, `attachments`, `layers` or `page`. */
  navigation: string
}

type Area = { x: number; y: number; width: number; height: number }

export function describe(info: KitEngineInfo): PdfInfo {
  const inspected = info.inspected as { layout?: unknown; pages?: Array<{ area?: Area; label?: string; row?: number }>; editable?: boolean; readOnlyReason?: string | null; formFields?: number; navigation?: string; viewRotation?: number }
  const rotation = [0, 90, 180, 270].includes(inspected.viewRotation ?? 0) ? inspected.viewRotation ?? 0 : 0
  const turns = rotation / 90
  return {
    pages: (inspected.pages ?? []).map((page, index) => ({
      area: page.area ? { x0: page.area.x, y0: page.area.y, x1: page.area.x + page.area.width, y1: page.area.y + page.area.height, turns } : { x0: 0, y0: 0, x1: 0, y1: 0, turns },
      label: page.label ?? String(index + 1),
      row: Number.isInteger(page.row) ? page.row! : index,
    })),
    layout: layoutOf(inspected.layout),
    viewRotation: rotation,
    editable: inspected.editable !== false,
    readOnlyReason: inspected.readOnlyReason ?? null,
    formFields: inspected.formFields ?? 0,
    navigation: inspected.navigation ?? 'page',
  }
}

/** A page's full width with a margin, from its top: the canvas opens and fits width with it. */
export function pageWidthArea(page: RasterRect | undefined): RasterRect | null {
  if (!page) return null
  const width = page.x1 - page.x0
  return { x0: page.x0 - 24, y0: page.y0 - 24, x1: page.x1 + 24, y1: page.y0 + width * 0.6 }
}

/**
 * Where panning stops: every page with the same margin `pageWidthArea` opens with, so a drag
 * never pulls the pages out of view (a document smaller than the view stays centred in it).
 */
export function pagesPanBounds(pages: readonly RasterRect[]): RasterRect | null {
  const shown = pages.filter((page) => page.x1 > page.x0 && page.y1 > page.y0)
  if (!shown.length) return null
  return {
    x0: Math.min(...shown.map((page) => page.x0)) - 24,
    y0: Math.min(...shown.map((page) => page.y0)) - 24,
    x1: Math.max(...shown.map((page) => page.x1)) + 24,
    y1: Math.max(...shown.map((page) => page.y1)) + 24,
  }
}

/**
 * The pages' extent for the continuous fits: the left and right of the
 * widest page (the pages are centred on one column) and the largest width and height of any page,
 * so a fit holds still while pages of other sizes scroll past.
 */
export function pagesExtent(pages: readonly RasterRect[]): { x0: number; x1: number; width: number; height: number } | null {
  const shown = pages.filter((page) => page.x1 > page.x0 && page.y1 > page.y0)
  if (!shown.length) return null
  const x0 = Math.min(...shown.map((page) => page.x0))
  const x1 = Math.max(...shown.map((page) => page.x1))
  return { x0, x1, width: x1 - x0, height: Math.max(...shown.map((page) => page.y1 - page.y0)) }
}

/** Fit Width in continuous pages: the widest page and 24 pt each side across, from `top` down. */
export function widestArea(pages: readonly RasterRect[], top: number): RasterRect | null {
  const extent = pagesExtent(pages)
  return extent ? { x0: extent.x0 - 24, y0: top - 24, x1: extent.x1 + 24, y1: top + extent.width * 0.6 } : null
}

/** Fit Page in continuous pages: the largest page box (and 16 pt round it) from the top of `page`. */
export function largestPageArea(pages: readonly RasterRect[], page: RasterRect | undefined): RasterRect | null {
  const extent = pagesExtent(pages)
  if (!extent || !page) return null
  return { x0: extent.x0 - 16, y0: page.y0 - 16, x1: extent.x1 + 16, y1: page.y0 + extent.height + 16 }
}

export function wholePageArea(page: RasterRect | undefined): RasterRect | null {
  return page ? { x0: page.x0 - 16, y0: page.y0 - 16, x1: page.x1 + 16, y1: page.y1 + 16 } : null
}

/** What the person has in front of them as a dialog opens (`commandDefaults`). */
export type Where = {
  /** The current page, 0-based. */
  current: number
  /** The last press on a page: its page (1-based) and the page-local point. */
  click: { page: number; point: [number, number] } | null
  /** A text selection on one page: its page, the rectangle round it and its text. */
  selection: { page: number; rect: number[]; text: string } | null
  /** The pages selected in the thumbnails (1-based), when any are. */
  pages?: number[]
}

const round = (value: number) => Math.round(value)

/**
 * Where the person is, as a command's dialog starts: the selection's page, else the current page
 * (1-based), for `page` and `pages` (the pages selected in the thumbnails for `pages`); the last press on that page for a point (`at`), else a point
 * near the page's top-left; the selection's rectangle for `rect` and its text for `find`; a blank
 * page goes after the current one.
 */
export function commandDefaults({ current, click, selection, pages }: Where) {
  return (command: KitCommand): Record<string, unknown> => {
    const schema = command.schema ?? {}
    const values: Record<string, unknown> = {}
    const page = selection?.page ?? current + 1
    if ('page' in schema) values.page = page
    if ('pages' in schema) values.pages = pages?.length ? [...pages] : [page]
    if ('from' in schema && command.id === 'page.number') values.from = 1
    if ('at' in schema) values.at = command.id === 'page.insertBlank' ? current + 2 : click && click.page === page ? click.point.map(round) : [72, 72]
    if ('rect' in schema && selection) values.rect = selection.rect.map(round)
    const text = selection?.text.replace(/\s+/g, ' ').trim() ?? ''
    if ('find' in schema && text && text.length <= 200) values.find = text
    if (command.id === 'comment.add') Object.assign(values, { type: 'note', body: '' })
    return values
  }
}

/**
 * The editor's tabs, the engine menus each one gathers (`menu: [menu, group]`), and the engine
 * commands its Single line row shows (Office's Simplified Ribbon; a command a browser build does
 * not offer is simply not drawn).
 */
export const TABS: Array<{ id: string; label: string; menus: string[]; primary: readonly string[] }> = [
  { id: 'home', label: 'Home', menus: [], primary: [] },
  { id: 'comment', label: 'Comments', menus: ['Comment'], primary: ['comment.add', 'comment.reply', 'comment.edit', 'comment.delete', 'comment.resolve', 'comment.setReviewState', 'comment.hide'] },
  { id: 'edit', label: 'Edit', menus: ['Edit PDF', 'Text', 'Links'], primary: ['content.set', 'image.edit', 'object.move', 'text.find', 'text.select', 'text.edit', 'link.add', 'link.edit', 'link.delete'] },
  { id: 'pages', label: 'Pages', menus: ['Pages', 'Bookmarks'], primary: ['page.insertBlank', 'page.duplicate', 'page.delete', 'page.rotate', 'page.move', 'page.number', 'page.addText', 'bookmark.add', 'bookmark_rename', 'bookmark_delete'] },
  { id: 'forms', label: 'Forms', menus: ['Forms'], primary: ['form.addField', 'form.fill', 'form.reset', 'form.detectFields', 'form.setProps', 'form.deleteField', 'fillSign.add'] },
  { id: 'protect', label: 'Protect', menus: ['Protect', 'Redact'], primary: ['signature.list', 'redaction.mark', 'redaction.apply', 'redaction.clear'] },
  { id: 'document', label: 'Document', menus: ['Document', 'Measure', 'Accessibility', 'Tools'], primary: ['file.getInfo', 'doc_set_info', 'file.setWatermark', 'file.setHeaderFooter', 'file.protect', 'doc_optimize', 'measure.distance', 'measure.area', 'accessibility.check', 'ocr.recognize'] },
]

/**
 * The page a page field's text names (0-based): a page label (`iv`), or a number kept to the
 * document (`99` is the last page, `0` the first); null for text that names no page.
 */
export function pageFromField(text: string, pages: readonly { label: string }[], count: number): number | null {
  const wanted = text.trim()
  if (!wanted || count < 1) return null
  const index = pages.findIndex((item) => item.label === wanted)
  if (index >= 0) return index
  if (!/^\d+$/.test(wanted)) return null
  return Math.max(0, Math.min(count - 1, Number(wanted) - 1))
}
