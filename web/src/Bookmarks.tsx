import { useEffect, useRef, useState, type ReactNode } from 'react'
import { ContextMenu, IconButton, MenuItem, MenuSeparator, TesseraIcons, useKitEditor, useReadOnly, type ContextMenuPoint } from '@kition/base/editor'
import { TreeView, type ListRow } from '@kition/tessera/ui'
import { useListing } from './listing'

type BookmarkItem = { path: number[]; title: string; page: number | null; open?: boolean; children?: BookmarkItem[] }
type Row = { item: BookmarkItem; depth: number; key: string; parent: string | null; hasChildren: boolean; expanded: boolean }

/** A new bookmark asked for (Cmd+B, a menu, the Pages tab): written in place, at the top level or under `parent`. */
export type BookmarkDraft = { key: number; parent: number[] | null; page?: number }

type Editing = { kind: 'rename'; key: string; path: number[] } | { kind: 'new'; parent: number[] | null; page: number | null }

const keyOf = (path: readonly number[]) => path.join('.')
const NO_BOOKMARKS: BookmarkItem[] = []
/** The stand-in row a new bookmark is titled in, before anything is added. */
const NEW_ROW = 'new'

/**
 * The document's bookmarks: Tessera's TreeView, folding and unfolding as the file
 * has it at first, then as the person leaves it this session; a click (or Enter, or Space) goes to
 * the page, and the arrows walk the rows without going (Right unfolds, Left folds or goes to the
 * row above). A double-click or F2 renames a bookmark in place (Enter or a click elsewhere keeps
 * the title, Escape drops it); Delete removes it and those under it; a right-click (the menu key,
 * Shift+F10) offers Rename, Add a bookmark under it and Delete. A new bookmark goes to the current
 * page (or the page whose menu asked for it) and is titled in place, in a stand-in row, before
 * anything is added: Escape adds nothing. Each edit is one command, one undo step.
 */
export function Bookmarks({ onPage, current, draft, onDraftTaken }: { onPage: (index: number) => void; current: number; draft: BookmarkDraft | null; onDraftTaken: () => void }) {
  const { t, run, enabled, session: { doc } } = useKitEditor()
  const { list: read, refused } = useListing<{ bookmarks: BookmarkItem[] }>('bookmark.list', { limit: 1000 })
  const items = read?.bookmarks ?? NO_BOOKMARKS
  const [folded, setFolded] = useState<Map<string, boolean>>(new Map())
  const [editing, setEditingState] = useState<Editing | null>(null)
  // What is being written, as the handlers see it at once (a blur can follow an Enter before the next render).
  const editingRef = useRef<Editing | null>(null)
  const setEditing = (next: Editing | null) => {
    editingRef.current = next
    setEditingState(next)
  }
  const [menu, setMenu] = useState<{ at: ContextMenuPoint; row: Row } | null>(null)
  // The bookmark last gone to, shown chosen.
  const [chosen, setChosen] = useState<string | null>(null)
  const tree = useRef<HTMLDivElement>(null)
  // A row to give the keyboard to once the list has been read again, by its path.
  const focusNext = useRef<{ key: string } | null>(null)
  // A right-click selects its row first; that choice is not a go-to.
  const opening = useRef(false)

  // A new document starts with the file's own folding, nothing being written.
  useEffect(() => {
    setFolded(new Map())
    setEditing(null)
    setMenu(null)
    setChosen(null)
  }, [doc])
  // A new bookmark asked for from outside the panel, taken once.
  useEffect(() => {
    if (!draft) return
    onDraftTaken()
    startNew(draft.parent, draft.page ?? null)
  }, [draft])

  const isOpen = (item: BookmarkItem) => folded.get(keyOf(item.path)) ?? item.open ?? false
  const rows: Row[] = []
  const walk = (list: BookmarkItem[], depth: number, parent: string | null) => {
    for (const item of list) {
      const hasChildren = (item.children ?? []).length > 0
      const newChild = editing?.kind === 'new' && editing.parent && keyOf(editing.parent) === keyOf(item.path)
      const expanded = (hasChildren || !!newChild) && (isOpen(item) || !!newChild)
      rows.push({ item, depth, key: keyOf(item.path), parent, hasChildren, expanded })
      if (expanded && hasChildren) walk(item.children ?? [], depth + 1, keyOf(item.path))
    }
  }
  walk(items, 0, null)
  const rowOf = (key: string | null) => rows.find((row) => row.key === key)

  useEffect(() => {
    const wanted = focusNext.current
    if (!wanted || editing) return
    const found = [...(tree.current?.querySelectorAll<HTMLElement>('[data-testid="pdf-bookmark"]') ?? [])]
    const element = found.find((row) => row.dataset.path === wanted.key)
    if (!element) {
      if (!found.length) focusNext.current = null
      return
    }
    focusNext.current = null
    element.focus({ preventScroll: true })
  })

  // A read-only document's bookmarks are only gone to: no New Bookmark button and no menu (each row edits).
  const readOnly = useReadOnly()
  const canAdd = enabled('bookmark.add')
  const canRename = enabled('bookmark.rename')
  const canDelete = enabled('bookmark.delete')

  function startNew(parent: number[] | null, page: number | null = null) {
    if (!canAdd) return
    setMenu(null)
    if (parent) setFolded((now) => new Map(now).set(keyOf(parent), true))
    setEditing({ kind: 'new', parent, page })
  }
  const rename = (row: Row) => {
    if (!canRename) return
    setMenu(null)
    setEditing({ kind: 'rename', key: row.key, path: row.item.path })
  }
  const remove = (row: Row) => {
    if (!canDelete) return
    setMenu(null)
    // The keyboard goes to the row after it (and those under it), else the one before; rows are
    // known by their paths, which the delete shifts.
    const index = rows.indexOf(row)
    const after = rows.slice(index + 1).find((other) => !other.key.startsWith(`${row.key}.`))
    const target = after ?? rows[index - 1]
    focusNext.current = target ? { key: keyOf(shiftedPath(target.item.path, row.item.path)) } : null
    void run('bookmark.delete', { path: row.item.path })
  }
  /** Enter or a click elsewhere: the title, trimmed, is kept; an empty or unchanged one changes nothing. */
  const commit = async (text: string) => {
    const now = editingRef.current
    if (!now) return
    setEditing(null)
    const title = text.trim()
    if (now.kind === 'rename') {
      focusNext.current = { key: now.key }
      if (title && title !== rowOf(now.key)?.item.title) await run('bookmark.rename', { path: now.path, title })
      return
    }
    if (!title) return
    const siblings = now.parent ? findItem(items, now.parent)?.children ?? [] : items
    focusNext.current = { key: keyOf([...(now.parent ?? []), siblings.length + 1]) }
    await run('bookmark.add', { title, page: (now.page ?? current) + 1, ...(now.parent ? { parent: now.parent } : {}) })
  }
  const cancel = () => {
    const now = editingRef.current
    setEditing(null)
    focusNext.current = now?.kind === 'rename' ? { key: now.key } : rows.length ? { key: rows[0].key } : null
  }
  const goTo = (row: Row | undefined) => {
    if (!row) return
    setChosen(row.key)
    if (row.item.page != null) onPage(row.item.page - 1)
  }

  const shown: ListRow[] = rows.map((row) => ({
    key: row.key,
    label: <span className="pdf-bookmark-text">{row.item.title}</span>,
    text: row.item.title,
    trailing: row.item.page != null ? <span className="pdf-bookmark-page">{row.item.page}</span> : undefined,
    depth: row.depth,
    expanded: row.hasChildren ? row.expanded : undefined,
    className: 'pdf-bookmark-row',
    testId: 'pdf-bookmark',
    toggleTestId: 'pdf-bookmark-toggle',
    data: { path: row.key, page: row.item.page ?? undefined },
  }))
  // A new bookmark is written in a row of its own: after its parent's last child, or at the end.
  if (editing?.kind === 'new') {
    const parentKey = editing.parent ? keyOf(editing.parent) : null
    let at = shown.length
    if (parentKey !== null) {
      const last = rows.reduce((found, other, place) => (other.key === parentKey || other.key.startsWith(`${parentKey}.`) ? place : found), -1)
      if (last >= 0) at = last + 1
    }
    shown.splice(at, 0, { key: NEW_ROW, label: '', text: t('untitledBookmark'), depth: editing.parent?.length ?? 0, className: 'pdf-bookmark-row' })
  }
  // The rename field opens with the title in it, all of it chosen, so typing writes over it.
  const renaming = editing?.kind === 'new' ? NEW_ROW : editing?.kind === 'rename' ? editing.key : null

  let list: ReactNode = <p className="pdf-empty kui-muted">{refused ?? t('noBookmarks')}</p>
  if (shown.length) {
    list = (
      <TreeView
        label={t('bookmarks')}
        className="pdf-bookmark-tree"
        selectionFollowsFocus={false}
        selected={chosen ? [chosen] : []}
        onSelect={(_keys, { key }) => {
          if (opening.current || key === NEW_ROW) return
          goTo(rowOf(key))
        }}
        onToggle={(key, open) => setFolded((now) => new Map(now).set(key, open))}
        onActivate={(key, event) => {
          // The double-click renames (Enter and Space go to the page, as a click does).
          const row = rowOf(key)
          if (row && event.type === 'dblclick') rename(row)
        }}
        onRenameRequest={(key) => {
          const row = rowOf(key)
          if (row) rename(row)
        }}
        renaming={renaming}
        renameLabel={editing?.kind === 'new' ? t('newBookmark') : t('renameBookmark')}
        renameTestId="pdf-bookmark-title"
        onRename={(_key, text) => {
          if (text === null) cancel()
          else void commit(text)
        }}
        onContextMenu={(key, event) => {
          const row = rowOf(key)
          if (!row || readOnly) return
          if ('clientX' in event) setMenu({ at: { x: event.clientX, y: event.clientY }, row })
          else if (event.target instanceof Element) {
            const box = event.target.getBoundingClientRect()
            setMenu({ at: { x: box.left + 24, y: box.bottom - 4 }, row })
          }
        }}
        onKeyDown={(event) => {
          // Delete on a row deletes its bookmark and those under it.
          const element = event.target instanceof HTMLElement && event.target.classList.contains('kui-list-row') ? event.target : null
          if (!element || event.metaKey || event.ctrlKey || event.altKey || event.shiftKey || !(event.key === 'Delete' || event.key === 'Backspace')) return
          const row = rowOf(element.dataset.key ?? null)
          if (!row) return
          event.preventDefault()
          event.stopPropagation()
          remove(row)
        }}
        rows={shown}
        testId="pdf-bookmarks"
      />
    )
  }

  return (
    <div className="pdf-bookmarks">
      {readOnly ? null : (
        <div className="pdf-bookmarks-bar">
          <IconButton icon={TesseraIcons.BookmarkIcon} label={t('newBookmark')} disabled={!canAdd} onClick={() => startNew(null)} data-testid="pdf-bookmark-new" />
        </div>
      )}
      <div ref={tree} className="pdf-bookmark-list" onContextMenuCapture={() => {
        opening.current = true
        window.setTimeout(() => { opening.current = false }, 0)
      }}>
        {list}
      </div>
      <ContextMenu at={menu?.at ?? null} onClose={() => setMenu(null)} label={t('bookmarks')} testId="pdf-bookmark-menu">
        {menu ? (
          <>
            <MenuItem icon={TesseraIcons.PencilIcon} label={t('renameBookmark')} shortcut="F2" disabled={!canRename} onSelect={() => rename(menu.row)} testId="pdf-bookmark-menu-rename" />
            <MenuItem icon={TesseraIcons.PlusIcon} label={t('addChildBookmark')} disabled={!canAdd} onSelect={() => startNew(menu.row.item.path)} testId="pdf-bookmark-menu-child" />
            <MenuSeparator />
            <MenuItem icon={TesseraIcons.TrashIcon} label={t('deleteBookmark')} shortcut="Delete" disabled={!canDelete} onSelect={() => remove(menu.row)} testId="pdf-bookmark-menu-delete" />
          </>
        ) : null}
      </ContextMenu>
    </div>
  )
}

/** Where the bookmark at `path` is once the one at `deleted` (and those under it) is gone. */
function shiftedPath(path: readonly number[], deleted: readonly number[]): number[] {
  const out = [...path]
  const level = deleted.length - 1
  if (out.length > level && deleted.slice(0, level).every((step, at) => out[at] === step) && out[level] > deleted[level]) out[level] -= 1
  return out
}

function findItem(items: readonly BookmarkItem[], path: readonly number[]): BookmarkItem | null {
  let list = items
  let found: BookmarkItem | null = null
  for (const step of path) {
    found = list[step - 1] ?? null
    if (!found) return null
    list = found.children ?? []
  }
  return found
}
