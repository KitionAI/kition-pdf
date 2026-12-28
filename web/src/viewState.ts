/**
 * The person's view of the PDF (Kit UI protocol section 7n, capability `view-state`): the page
 * shown and the camera (`x`, `y`: the view's top-left corner in canvas units; `zoom`), kept by the
 * host per person and device (by document id, so it follows a rename or a move), never in the
 * file. `page` is the page's number, 1-based, as text. Read when the document opens and taken
 * by the opening fit (a remembered page that is gone leaves the opening view as it is); written a
 * second after the view stops changing, when the page changes, when the page goes away, and after
 * each save (`useKitSession`'s `viewState`). A read-only person's view is kept too; a write the
 * host refuses changes nothing else. The shape is the one every kit shares (`{ v: 1, page,
 * camera }`); there is no shared SDK hook yet, so this follows Kition Board's
 * `web/src/board/viewState.ts`.
 */
import { useCallback, useEffect, useRef } from 'react'
import { readViewState, writeViewState, type HostConnection, type KitViewState } from '@kition/base/editor'

import { keptView, parseViewState, viewStateOf, type Camera, type KeptView } from './viewStateShape'

export { keptView, parseViewState, viewStateOf, type Camera, type KeptView, type PdfViewState } from './viewStateShape'

/** How long the view rests before it is written, ms. */
export const VIEW_STATE_PAUSE_MS = 1000

type Options = {
  host: HostConnection
  /** The open engine (a new one is a new document). */
  doc: unknown
  /** The page shown (0-based). */
  page: number
  /** The canvas's camera now, or null before it is laid out. */
  camera: () => Camera | null
  /** The kept view arrived (once per document): the editor shows it if the person has not moved yet. */
  restore: (view: KeptView | null) => void
  /** How many pages the document has, once known (null before). */
  pages: number | null
}

export type PdfViewStateKeeper = {
  /** The canvas's view moved: written once it rests. */
  moved: () => void
  /** The view as kept now, for `useKitSession`'s `viewState` (undefined before it was read). */
  current: () => KitViewState | undefined
}

/** Reads the kept view as a PDF opens and keeps the person's view as it changes. */
export function usePdfViewState({ host, doc, page, camera, restore, pages }: Options): PdfViewStateKeeper {
  const path = host.init.document.path
  // A host that keeps no view state (no capability `view-state`) has nothing to read or write.
  const keeps = host.files.viewState !== undefined
  const read = useRef<unknown>(null)
  const ready = useRef<unknown>(null)
  const latest = useRef({ page, camera, restore })
  latest.current = { page, camera, restore }

  const known = pages !== null
  useEffect(() => {
    if (!keeps || !doc || !known || read.current === doc) return
    read.current = doc
    let current = true
    void (async () => {
      const kept = parseViewState((await readViewState(host.files, path))?.state ?? null)
      if (!current) return
      ready.current = doc
      latest.current.restore(keptView(kept, pages ?? 0))
    })()
    return () => {
      current = false
      if (read.current === doc) read.current = null
    }
    // The pages are counted once, as the document opens.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [doc, host, keeps, known, path])

  const current = useCallback((): KitViewState | undefined => {
    if (!keeps || ready.current !== doc || !doc) return undefined
    return { state: viewStateOf(latest.current.page, latest.current.camera()) }
  }, [doc, keeps])

  const written = useRef<string | null>(null)
  const write = useCallback(() => {
    const value = current()
    if (!value) return
    const text = JSON.stringify(value.state)
    if (text === written.current) return
    written.current = text
    void writeViewState(host.files, path, value)
  }, [current, host, path])

  const timer = useRef<number | null>(null)
  const moved = useCallback(() => {
    if (!keeps) return
    if (timer.current !== null) window.clearTimeout(timer.current)
    timer.current = window.setTimeout(() => {
      timer.current = null
      write()
    }, VIEW_STATE_PAUSE_MS)
  }, [keeps, write])

  // Another page shown: written at once.
  useEffect(() => {
    write()
  }, [page, write])

  // The page going away (closed, reloaded, hidden): written at once.
  useEffect(() => {
    const away = () => {
      if (timer.current !== null) window.clearTimeout(timer.current)
      timer.current = null
      write()
    }
    const hidden = () => {
      if (document.visibilityState === 'hidden') away()
    }
    window.addEventListener('pagehide', away)
    document.addEventListener('visibilitychange', hidden)
    return () => {
      window.removeEventListener('pagehide', away)
      document.removeEventListener('visibilitychange', hidden)
      away()
    }
  }, [write])

  return { moved, current }
}
