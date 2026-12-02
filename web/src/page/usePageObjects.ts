import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { NO_OBJECTS, asRect, fieldsAndLinks, type PageObjects, type Rect } from './geometry'
import { commentItem, commentItems, type Thread } from '../comments'

type Query = <R>(command: string, params?: Record<string, unknown>) => Promise<R | null>
type Engine = { execute: (command: string, params: Record<string, unknown>) => Promise<string> }

/**
 * What lies on the pages for the page layer to hit: every comment, form field and link with its
 * rectangle. The frame's comment list supplies the threads, and each settled change refreshes
 * fields and links. Until those lists arrive the previous ones answer. `lines(page)` answers a page's
 * text lines (`text.listLines`) for the pointer's cursor, read when first asked for in a revision,
 * or null while they are on the way (or when the engine cannot read them).
 */
export function usePageObjects(doc: Engine | null, revision: number, gesture: boolean, query: Query) {
  const [widgets, setWidgets] = useState<{ doc: Engine; items: Pick<PageObjects, 'fields' | 'links'> } | null>(null)
  const [threads, setThreads] = useState<{ doc: Engine; items: PageObjects['comments'] } | null>(null)
  const currentDoc = useRef(doc)
  currentDoc.current = doc
  const pendingComment = useRef<Promise<string | null> | null>(null)
  // The frame reads the threads after an edit or once a burst of changes ends. Keep the PDF
  // geometry from the same answer for the page. Fields and links follow their edits immediately.
  const pageQuery = useCallback(async <R,>(command: string, params: Record<string, unknown> = {}) => {
    const list = command === 'comment.list' && !Object.keys(params).length
    if (list && pendingComment.current) await pendingComment.current.catch(() => undefined)
    const answer = await query<R>(command, params)
    if (doc && currentDoc.current === doc && list && answer != null) {
      setThreads({ doc, items: commentItems(answer) })
    }
    return answer
  }, [doc, query])
  // After a page edit the next press must hit the new position and open the saved text, even
  // while the frame's next full list is pending. Only this thread needs to be read back.
  const refreshThread = useCallback(async (id: string) => {
    const answer = await query<{ thread: Thread }>('comment.goto', { id })
    if (!answer?.thread || !doc) return
    const item = commentItem(answer.thread)
    setThreads((now) => now?.doc === doc ? { doc, items: now.items.map((old) => old.id === id ? item : old) } : now)
  }, [doc, query])
  useEffect(() => {
    if (!doc || gesture) return undefined
    let live = true
    void Promise.all([query('form.listFields'), query('link.list')]).then(([fields, links]) => {
      if (live) setWidgets({ doc, items: fieldsAndLinks(fields, links) })
    })
    return () => { live = false }
  }, [doc, revision, gesture, query])
  const comments = threads?.doc === doc ? threads.items : NO_OBJECTS.comments
  const other = widgets?.doc === doc ? widgets.items : NO_OBJECTS
  const objects = useMemo(() => ({ fields: other.fields, links: other.links, comments }), [other, comments])

  const lineCache = useRef<{ doc: Engine | null; revision: number; pages: Map<number, Rect[] | 'reading' | 'unknown'> }>({ doc: null, revision: -1, pages: new Map() })
  const lines = useCallback((page: number): Rect[] | null => {
    const cache = lineCache.current
    if (cache.doc !== doc || cache.revision !== revision) lineCache.current = { doc, revision, pages: new Map() }
    const pages = lineCache.current.pages
    const known = pages.get(page)
    if (known === 'reading' || known === 'unknown') return null
    if (known) return known
    if (!doc) return null
    pages.set(page, 'reading')
    doc.execute('text.listLines', { page }).then((text) => {
      const answer = JSON.parse(text) as { lines?: Array<{ rect?: number[] }> }
      pages.set(page, (answer.lines ?? []).map((line) => asRect(line.rect)).filter((rect): rect is Rect => rect != null))
    // Lines the engine cannot read: the whole page shows the text cursor, as before.
    }).catch(() => pages.set(page, 'unknown'))
    return null
  }, [doc, revision])
  return { objects, lines, pageQuery, pendingComment, refreshThread }
}
