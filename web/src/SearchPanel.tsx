/**
 * The search panel (Shift+Cmd+F, the right rail's Search): every match of what is typed, grouped
 * by page, each with the words around it; a click (or Enter or Space on a row) goes to the match
 * and marks it, and the arrows walk the rows without going. Match case and Whole words only search
 * again. The find bar (Cmd+F) steps through the same matches one at a time. The results are
 * Tessera's ListBox, its headings the pages.
 */
import { useEffect, useRef, useState } from 'react'
import { Button, TextInput, useKitEditor } from '@kition/base/editor'
import { ListBox } from '@kition/tessera/ui'
import { matchOf, type FoundMatch, type Match } from './searchSession'
import { byPage, type FoundInContext } from './finding'


/** How many characters of the page's text show each side of a match. */
const CONTEXT = 36
/** How many matches one search lists. */
const LIMIT = 500

export function SearchPanel({ revision, ask, onChoose, initial = '' }: {
  /** The document's revision: a change searches again. */
  revision: number
  /** Opens the panel with this text (the selection when Shift+Cmd+F was pressed); moves with each ask. */
  ask: number
  onChoose: (match: Match) => void
  initial?: string
}) {
  const { t, query } = useKitEditor()
  const [text, setText] = useState(initial)
  const [caseSensitive, setCaseSensitive] = useState(false)
  const [wholeWords, setWholeWords] = useState(false)
  const [found, setFound] = useState<FoundInContext[] | null>(null)
  const [busy, setBusy] = useState(false)
  // The result last gone to (by its place in the list), marked as chosen until the next search.
  const [chosen, setChosen] = useState<string | null>(null)
  const field = useRef<HTMLInputElement>(null)
  // Each ask (Shift+Cmd+F) gives the field the keyboard, with what it brought.
  useEffect(() => {
    if (!ask) return
    if (initial) setText(initial)
    field.current?.focus()
    field.current?.select()
  }, [ask, initial])
  useEffect(() => {
    const words = text.trim()
    if (!words) {
      setFound(null)
      return undefined
    }
    let live = true
    setBusy(true)
    const timer = window.setTimeout(() => {
      void query<{ matches: Array<Omit<FoundInContext, 'rects'> & FoundMatch> }>('text.find', { text: words, context: CONTEXT, limit: LIMIT, ...(caseSensitive ? { matchCase: caseSensitive } : {}), ...(wholeWords ? { wholeWord: wholeWords } : {}) }).then((answer) => {
        if (!live) return
        setFound((answer?.matches ?? []).map(matchOf))
        setChosen(null)
        setBusy(false)
      })
    }, 200)
    return () => {
      live = false
      window.clearTimeout(timer)
    }
  }, [text, caseSensitive, wholeWords, revision, query])
  // A heading for each page with matches (they come in page order).
  const pages = [...new Set(byPage(found ?? []).map((group) => group.page))]
  const choose = (key: string | null) => {
    const match = key == null ? undefined : found?.[Number(key)]
    if (!match) return
    setChosen(key)
    onChoose(match)
  }
  return (
    <div className="pdf-search-panel" data-testid="pdf-search-panel">
      <TextInput
        ref={field}
        size="xs"
        value={text}
        placeholder={t('searchPlaceholder')}
        aria-label={t('searchPanel')}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === 'Enter' && found?.length) {
            event.preventDefault()
            choose('0')
          }
        }}
        data-testid="pdf-search-panel-text"
      />
      <div className="pdf-search-panel-options">
        <Button pressed={caseSensitive} onClick={() => setCaseSensitive(!caseSensitive)} data-testid="pdf-search-panel-case">{t('findCase')}</Button>
        <Button pressed={wholeWords} onClick={() => setWholeWords(!wholeWords)} data-testid="pdf-search-panel-whole">{t('findWholeWords')}</Button>
      </div>
      <p className="kui-muted" role="status" data-testid="pdf-search-panel-count">
        {!text.trim() ? '' : busy && !found ? t('searching') : found?.length ? t('searchFound', { count: String(found.length) }) + (found.length >= LIMIT ? '+' : '') : t('noMatches')}
      </p>
      <ListBox
        label={t('searchPanel')}
        className="pdf-search-results"
        selectionFollowsFocus={false}
        selected={chosen == null ? [] : [chosen]}
        onSelect={(_keys, { key }) => choose(key)}
        groups={pages.map((page) => ({ key: String(page), label: t('onPage', { page }) }))}
        rows={(found ?? []).map((match, index) => ({
          key: String(index),
          label: (
            <span className="pdf-search-result-text">
              <span className="kui-muted">{match.before ?? ''}</span>
              <mark>{match.text}</mark>
              <span className="kui-muted">{match.after ?? ''}</span>
            </span>
          ),
          text: `${match.before ?? ''}${match.text ?? ''}${match.after ?? ''}`,
          group: String(match.page),
          className: 'pdf-search-result',
          testId: 'pdf-search-result',
          data: { page: match.page },
        }))}
        testId="pdf-search-results"
      />
    </div>
  )
}
