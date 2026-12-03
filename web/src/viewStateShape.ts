/**
 * The shape of the person's view of a PDF as the host keeps it (`viewState.ts`): `{ v: 1, page,
 * camera }`, the shape every kit shares; `page` is the page's number, 1-based, as text.
 */
export type Camera = { x: number; y: number; zoom: number }
export type PdfViewState = { v: 1; page?: string; camera?: Camera }
/** A kept view as the editor shows it: the page (0-based) and the camera. */
export type KeptView = { page: number; camera: Camera | null }

const finite = (value: unknown): value is number => typeof value === 'number' && Number.isFinite(value)

/** A kept view state, or null for anything else (another version, a malformed one). */
export function parseViewState(state: unknown): PdfViewState | null {
  const value = state as { v?: unknown; page?: unknown; camera?: { x?: unknown; y?: unknown; zoom?: unknown } } | null
  if (!value || typeof value !== 'object' || value.v !== 1) return null
  const out: PdfViewState = { v: 1 }
  if (typeof value.page === 'string' && /^[1-9]\d*$/.test(value.page)) out.page = value.page
  const camera = value.camera
  if (camera && finite(camera.x) && finite(camera.y) && finite(camera.zoom) && camera.zoom > 0) out.camera = { x: camera.x, y: camera.y, zoom: camera.zoom }
  return out
}

/** The view to open at from a kept state, in a document of `pages` pages: null when nothing usable is kept. */
export function keptView(state: PdfViewState | null, pages: number): KeptView | null {
  if (!state) return null
  const page = state.page ? Number(state.page) - 1 : 0
  // A page that is gone takes the opening view: its camera belonged to it.
  if (page >= pages) return null
  if (!state.page && !state.camera) return null
  return { page, camera: state.camera ?? null }
}

/** The state to keep for the view now: page `page` (0-based) and the camera. */
export function viewStateOf(page: number, camera: Camera | null): PdfViewState {
  return { v: 1, page: String(page + 1), ...(camera ? { camera: { x: camera.x, y: camera.y, zoom: camera.zoom } } : {}) }
}
