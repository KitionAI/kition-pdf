import { useEffect, useMemo, useRef, useState } from 'react'
import { TesseraIcons } from '@kition/sdk/editor'
import { Button, Checkbox, IconButton, Select, TextInput, Textarea, useEngineQuery, useKitEditor } from '@kition/sdk/editor'
import { ComboInput, ListBox, Panel as SidePanelFrame, RadioGroup } from '@kition/tessera/ui'
import type { PdfInfo } from './pdf'
import { Thumbnails, type PageActions } from './Thumbnails'
import { Bookmarks, type BookmarkDraft } from './Bookmarks'
import { focusPages } from './focus'
import { SearchPanel } from './SearchPanel'
import type { Match } from './FindBar'
import { STATUSES, commentItems, commentRef, sameComment, shownDate, statusOf, type CommentItem } from './comments'


const Bookmark = TesseraIcons.BookmarkIcon
const Files = TesseraIcons.FilesIcon
const MessageSquareText = TesseraIcons.MessageSquareTextIcon
const TextCursorInput = TesseraIcons.TextCursorInputIcon
const Search = TesseraIcons.SearchIcon
const Pencil = TesseraIcons.PencilIcon
const Trash = TesseraIcons.TrashIcon

export type Panel = 'pages' | 'bookmarks' | 'comments' | 'fields' | 'search'

type FieldOption = string | { value: string; label: string }
type FieldItem = {
  name: string
  page: number
  type: string
  value: unknown
  read_only?: boolean
  required?: boolean
  tooltip?: string
  options?: FieldOption[]
  multi_select?: boolean
  editable?: boolean
  multiline?: boolean
}

/** The panels beside the pages (Kition PDF's right rail): thumbnails, bookmarks, comments, fields. */
export function SidePanel({ info, current, onPage, chosen, onChoose, onCommentMenu, reply, panel, onPanel, selectedPages, onSelectPages, pageActions, bookmarkDraft, onBookmarkDraftTaken, revision, search }: {
  info: PdfInfo
  current: number
  onPage: (index: number) => void
  /** The comment chosen in the Comments panel or on the page, and choosing one (null: none). */
  chosen: CommentItem | null
  onChoose: (item: CommentItem | null) => void
  /** A right-click on a comment in the Comments panel: its menu (the one it has on the page) at `at`. */
  onCommentMenu: (item: CommentItem, at: { x: number; y: number }) => void
  /** Moves each time a comment's menu asks to reply to the chosen one: the Comments panel shows and its reply box takes the keyboard. */
  reply?: number
  /** The panel shown, and showing another (the editor opens the one a document asks for). */
  panel: Panel
  onPanel: (panel: Panel) => void
  /** The pages selected in the thumbnails (0-based), choosing them, and what the thumbnails do to pages. */
  selectedPages: readonly number[]
  onSelectPages: (pages: number[]) => void
  pageActions: PageActions
  /** A new bookmark asked for (the panel is the bookmarks' then), and its being taken. */
  bookmarkDraft: BookmarkDraft | null
  onBookmarkDraftTaken: () => void
  /** The document's revision (the search panel searches again on a change). */
  revision: number
  /** The search panel: each ask (Shift+Cmd+F) with the text it brings, and a match chosen in it. */
  search: { ask: number; seed: string; onChoose: (match: Match) => void }
}) {
  const { phrase: p, t } = useKitEditor()
  useEffect(() => {
    if (reply) onPanel('comments')
  }, [reply, onPanel])
  // A reply asked for is taken once, by the Comments panel showing it.
  const replied = useRef(0)
  const panels: Array<{ id: Panel; icon: typeof Files; label: string }> = [
    { id: 'pages', icon: Files, label: p('Page thumbnails') },
    { id: 'bookmarks', icon: Bookmark, label: p('Bookmarks') },
    { id: 'comments', icon: MessageSquareText, label: p('Comments') },
    { id: 'fields', icon: TextCursorInput, label: p('Form fields') },
    { id: 'search', icon: Search, label: t('searchPanel') },
  ]
  const header = panels.find((item) => item.id === panel)?.label
  return (
    <SidePanelFrame
      side="right"
      className="pdf-side"
      testId="pdf-side"
      top={
        <div className="pdf-side-tabs" role="tablist">
          {panels.map((item) => (
            <IconButton key={item.id} icon={item.icon} label={item.label} pressed={panel === item.id} onClick={() => onPanel(item.id)} data-testid={`pdf-panel-${item.id}`} />
          ))}
        </div>
      }
      title={
        <>
          {header}
          {panel === 'pages' && selectedPages.length > 1 ? <span className="kui-muted pdf-panel-note" data-testid="pdf-pages-selected"> · {t('pagesSelected', { count: String(selectedPages.length) })}</span> : null}
        </>
      }
      headerProps={{ 'data-testid': 'pdf-panel-header' }}
      bodyProps={panel === 'pages' ? { className: 'pdf-thumbs-body' } : undefined}
    >
      {panel === 'pages' ? <Thumbnails info={info} current={current} onPage={onPage} selected={selectedPages} onSelect={onSelectPages} actions={pageActions} /> : null}
      {panel === 'bookmarks' ? <Bookmarks onPage={onPage} current={current} draft={bookmarkDraft} onDraftTaken={onBookmarkDraftTaken} /> : null}
      {panel === 'comments' ? <Comments chosen={chosen} onChoose={onChoose} onMenu={onCommentMenu} reply={reply && reply !== replied.current ? reply : 0} onReplying={() => { replied.current = reply ?? 0 }} /> : null}
      {panel === 'fields' ? <Fields onPage={onPage} /> : null}
      {panel === 'search' ? <SearchPanel revision={revision} ask={search.ask} initial={search.seed} onChoose={search.onChoose} /> : null}
    </SidePanelFrame>
  )
}

/**
 * The document's comments, each with its type, page, author, time and text: Tessera's ListBox, a
 * row a comment. A click (or Enter, or Space) chooses one: the view goes to it and it is framed on
 * the page; the arrows walk the comments without choosing them, as in the bookmarks and the search
 * results (choosing moves the view and opens the chosen one's editor under it); the chosen one holds its editor under its line (the row's detail): edited in place
 * (double-click too), replied to, given a status and deleted (its button, Delete). The Comments
 * tab's commands that act on one comment act on it.
 */
function Comments({ chosen, onChoose, onMenu, reply: replyAsked, onReplying }: {
  chosen: CommentItem | null
  onChoose: (item: CommentItem | null) => void
  onMenu: (item: CommentItem, at: { x: number; y: number }) => void
  reply: number
  onReplying: () => void
}) {
  const { t, phrase: p, run, enabled, host } = useKitEditor()
  const answer = useEngineQuery<unknown>('comment.list')
  const items = useMemo(() => commentItems(answer), [answer])
  const [editing, setEditing] = useState<{ item: CommentItem; text: string } | null>(null)
  const [reply, setReply] = useState('')
  // The chosen comment (on the page too) is scrolled into view; a reply asked for from its menu takes the keyboard.
  const list = useRef<HTMLDivElement>(null)
  const chosenKey = chosen ? rowKey(chosen) : ''
  const shown = items.length > 0
  useEffect(() => {
    if (!chosenKey || !shown) return
    list.current?.querySelector('.kui-list-row[data-selected]')?.scrollIntoView({ block: 'nearest' })
  }, [chosenKey, shown])
  const took = useRef(0)
  useEffect(() => {
    const field = list.current?.querySelector<HTMLInputElement>('[data-testid="pdf-comment-reply-text"]')
    if (!replyAsked || took.current === replyAsked || !field) return
    took.current = replyAsked
    onReplying()
    field.focus()
  })
  // The press that chose a comment: a second press where it was, at once, is a double-click on that
  // comment even when choosing it moved the rows (the comment chosen before folded up above it).
  const lastPress = useRef<{ item: CommentItem; x: number; y: number; at: number } | null>(null)
  const swallowClick = useRef(false)
  const locale = host.init.locale || 'en-US'
  if (!items.length) return <p className="pdf-empty kui-muted">{t('noComments')}</p>
  const byKey = (key: string | null) => (key == null ? undefined : items.find((item) => rowKey(item) === key))
  const isChosen = (item: CommentItem) => chosen != null && sameComment(chosen, item)
  const edit = (item: CommentItem) => setEditing({ item, text: item.contents ?? '' })
  const save = async () => {
    if (!editing) return
    const { item, text } = editing
    setEditing(null)
    if (text !== (item.contents ?? '')) await run('comment.edit', { ...commentRef(item), body: text })
  }
  const send = async (item: CommentItem) => {
    const text = reply.trim()
    if (!text) return
    setReply('')
    await run('comment.reply', { ...commentRef(item), body: text })
  }
  const remove = async (item: CommentItem) => {
    onChoose(null)
    await run('comment.delete', commentRef(item))
  }
  const replies = (item: CommentItem) => (item.replies ?? []).length ? (
    <ul className="pdf-comment-replies">
      {(item.replies ?? []).map((answer, index) => (
        <li key={answer.id ?? index} data-testid="pdf-comment-reply">
          <span className="kui-muted">{answer.author || t('someone')}: </span>
          {answer.contents}
        </li>
      ))}
    </ul>
  ) : null
  const tools = (item: CommentItem) => editing && sameComment(editing.item, item) ? (
    <div className="pdf-comment-tools">
      <Textarea
        size="xs"
        rows={3}
        value={editing.text}
        autoFocus
        aria-label={t('editComment')}
        onChange={(event) => setEditing({ item, text: event.target.value })}
        onKeyDown={(event) => {
          if (event.key === 'Escape') {
            event.preventDefault()
            event.stopPropagation()
            setEditing(null)
          } else if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) {
            event.preventDefault()
            void save()
          }
        }}
        data-testid="pdf-comment-edit-text"
      />
      <div className="pdf-comment-actions">
        <Button onClick={() => setEditing(null)}>{t('cancel')}</Button>
        <Button variant="primary" onClick={() => void save()} data-testid="pdf-comment-save">{t('save')}</Button>
      </div>
    </div>
  ) : (
    <div className="pdf-comment-tools">
      <div className="pdf-comment-actions">
        <IconButton icon={Pencil} label={t('editComment')} title={t('editComment')} disabled={!enabled('comment.edit') || item.locked} onClick={() => edit(item)} data-testid="pdf-comment-edit" />
        <Select
          size="xs"
          className="pdf-comment-status-field"
          aria-label={t('status')}
          value={statusOf(item)}
          disabled={!enabled('comment.setReviewState')}
          onChange={(event) => void run('comment.setReviewState', { ...commentRef(item), state: event.target.value })}
          data-testid="pdf-comment-set-status"
        >
          {STATUSES.map((status) => <option key={status} value={status}>{t(`status_${status}`)}</option>)}
        </Select>
        <IconButton icon={Trash} label={t('deleteComment')} title={t('deleteComment')} disabled={!enabled('comment.delete') || item.locked} onClick={() => void remove(item)} data-testid="pdf-comment-delete" />
      </div>
      <TextInput
        size="xs"
        value={reply}
        placeholder={t('replyPlaceholder')}
        aria-label={t('reply')}
        disabled={!enabled('comment.reply')}
        onChange={(event) => setReply(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === 'Enter') {
            event.preventDefault()
            void send(item)
          }
        }}
        data-testid="pdf-comment-reply-text"
      />
    </div>
  )
  return (
    <div
      className="pdf-comments"
      ref={list}
      onMouseDownCapture={(event) => {
        // A click this list swallowed belongs to its own press: a press that never got its click
        // (the pointer let go over something else) leaves nothing to swallow.
        swallowClick.current = false
        const last = lastPress.current
        lastPress.current = null
        if (event.button !== 0) return
        if (last && event.timeStamp - last.at <= 500 && Math.abs(event.clientX - last.x) <= 6 && Math.abs(event.clientY - last.y) <= 6) {
          // Whatever moved under the pointer (another row, a reply box, a delete button) does not take
          // this press: it is the chosen comment's double-click.
          event.preventDefault()
          event.stopPropagation()
          swallowClick.current = true
          onChoose(last.item)
          if (enabled('comment.edit') && !last.item.locked) edit(last.item)
          return
        }
        // A press on a row's own line (not its editor or replies) may be the first of a double-click.
        const target = event.target instanceof Element ? event.target : null
        if (!target || target.closest('.kui-list-detail')) return
        const item = byKey(target.closest<HTMLElement>('.kui-list-row')?.dataset.key ?? null)
        if (item) lastPress.current = { item, x: event.clientX, y: event.clientY, at: event.timeStamp }
      }}
      onClickCapture={(event) => {
        if (!swallowClick.current) return
        swallowClick.current = false
        event.preventDefault()
        event.stopPropagation()
      }}
      data-testid="pdf-comments"
    >
      <ListBox
        label={p('Comments')}
        selectionFollowsFocus={false}
        selected={chosenKey ? [chosenKey] : []}
        onSelect={(_keys, { key }) => {
          const item = byKey(key)
          if (item) onChoose(item)
        }}
        onContextMenu={(key, event) => {
          const item = byKey(key)
          if (!item) return
          onChoose(item)
          // A right-click opens it where it was; the menu key or Shift+F10 under the row's start.
          if ('clientX' in event) onMenu(item, { x: event.clientX, y: event.clientY })
          else if (event.target instanceof Element) {
            const box = event.target.getBoundingClientRect()
            onMenu(item, { x: box.left + 24, y: box.top + 20 })
          }
        }}
        onKeyDown={(event) => {
          // Delete on a row (not in its editor) deletes its comment.
          const row = event.target instanceof HTMLElement && event.target.classList.contains('kui-list-row') ? event.target : null
          if (!row || !(event.key === 'Delete' || event.key === 'Backspace') || event.metaKey || event.ctrlKey || event.altKey) return
          event.preventDefault()
          event.stopPropagation()
          const item = byKey(row.dataset.key ?? null)
          if (item && enabled('comment.delete') && !item.locked) void remove(item)
        }}
        rows={items.map((item) => {
          const when = shownDate(item.modified, locale)
          const detail = isChosen(item) ? <>{replies(item)}{tools(item)}</> : replies(item)
          return {
            key: rowKey(item),
            lead: <span className="pdf-comment-mark" style={{ background: item.color ?? 'var(--kit-primary)' }} />,
            label: (
              <span className="pdf-comment-body" data-testid="pdf-comment">
                <span className="kui-muted">
                  {p(item.type)} · {t('onPage', { page: item.page })}
                </span>
                {item.author || when ? <span className="kui-muted pdf-comment-by">{[item.author, when].filter(Boolean).join(' · ')}</span> : null}
                {statusOf(item) !== 'none' ? <span className="pdf-comment-status">{t(`status_${statusOf(item)}`)}</span> : null}
                <span>{item.contents || '—'}</span>
              </span>
            ),
            text: item.contents || p(item.type),
            className: 'pdf-comment-row',
            detail: detail ?? undefined,
          }
        })}
      />
    </div>
  )
}

/** A comment's row in the Comments panel: its id, page and place. */
const rowKey = (item: Pick<CommentItem, 'id' | 'page' | 'index'>) => `${item.id ?? ''}:${item.page}:${item.index}`

const optionValue = (option: FieldOption) => (typeof option === 'string' ? option : option.value)
const optionLabel = (option: FieldOption) => (typeof option === 'string' ? option : option.label || option.value)

/**
 * The form's fields, each with a control for its type: a text box, a check box, a group of radio
 * buttons, a drop-down (with free text when the field takes it) or a list; its label (its tooltip,
 * else its name), its type and whether it is required. A control is made again when its value
 * changes, so an undo or an agent's fill shows.
 */
function Fields({ onPage }: { onPage: (index: number) => void }) {
  const { run, enabled, t } = useKitEditor()
  // Filling a field edits the document: a read-only one shows the values only.
  const canFill = enabled('form.fill')
  const items = useEngineQuery<{ fields: FieldItem[] }>('form.listFields')?.fields ?? []
  if (!items.length) return <p className="pdf-empty kui-muted">{t('noFields')}</p>
  const fill = (field: FieldItem, value: unknown) => void run('form.fill', { values: { [field.name]: value } })
  return (
    <div className="pdf-fields">
      {items.map((field) => {
        const off = field.read_only || !canFill
        const id = `pdf-field-${field.name}`
        const key = `${field.name}:${JSON.stringify(field.value ?? null)}`
        const text = field.value == null ? '' : String(field.value)
        const options = field.options ?? []
        const kind = ['text', 'checkbox', 'radio', 'combo', 'list', 'button', 'signature'].includes(field.type) ? field.type : 'text'
        const textBox = () => (
          <TextInput
            key={key}
            size="xs"
            defaultValue={text}
            disabled={off}
            aria-label={field.tooltip || field.name}
            onKeyDown={(event) => {
              // The value is filled as the field lets go, and the keyboard goes back to the pages.
              if (event.key === 'Enter' && !focusPages()) event.currentTarget.blur()
            }}
            onBlur={(event) => {
              const value = event.currentTarget.value
              if (value !== text) fill(field, value)
            }}
            data-testid={id}
          />
        )
        let control
        if (kind === 'checkbox') {
          control = <Checkbox key={key} size="xs" checked={field.value === true || field.value === 'Yes'} disabled={off} aria-label={field.tooltip || field.name} onChange={(checked) => fill(field, checked)} testId={id} />
        } else if (kind === 'radio') {
          control = (
            <RadioGroup
              className="pdf-field-choices"
              label={field.tooltip || field.name}
              name={id}
              orientation="horizontal"
              size="xs"
              value={text}
              disabled={off}
              options={options.map((option) => ({ value: optionValue(option), label: optionLabel(option) }))}
              onChange={(value) => fill(field, value)}
              testId={id}
            />
          )
        } else if (kind === 'combo' && field.editable) {
          // A drop-down that takes free text: typed (the list narrowing to what matches) or picked;
          // filled on Enter, a pick or as the box is left, and the keyboard goes back to the pages.
          control = (
            <ComboInput
              key={key}
              size="xs"
              width="100%"
              value={text}
              options={options.map((option) => ({ value: optionValue(option), label: optionLabel(option) }))}
              filter
              commitOnBlur
              disabled={off}
              label={field.tooltip || field.name}
              onCommit={(value) => {
                if (value !== text) fill(field, value)
              }}
              onDone={focusPages}
              testId={id}
            />
          )
        } else if (kind === 'combo' || kind === 'list') {
          const many = kind === 'list' && field.multi_select
          const chosen = Array.isArray(field.value) ? field.value.map(String) : text ? [text] : []
          control = (
            <Select
              key={key}
              size="xs"
              multiple={many}
              value={many ? chosen : chosen[0] ?? ''}
              disabled={off}
              aria-label={field.tooltip || field.name}
              onChange={(event) => fill(field, many ? [...event.target.selectedOptions].map((option) => option.value) : event.target.value)}
              data-testid={id}
            >
              {many ? null : <option value="">{t('fieldNoChoice')}</option>}
              {options.map((option) => <option key={optionValue(option)} value={optionValue(option)}>{optionLabel(option)}</option>)}
            </Select>
          )
        } else if (kind === 'button' || kind === 'signature') {
          control = <span className="kui-muted" data-testid={id}>{t(kind === 'button' ? 'fieldButtonNote' : 'fieldSignatureNote')}</span>
        } else {
          control = textBox()
        }
        return (
          <div key={field.name} className="pdf-field" onFocus={() => onPage(field.page - 1)} data-testid={`pdf-field-row-${field.name}`}>
            <span className="pdf-field-label" title={field.name}>{field.tooltip || field.name}</span>
            <span className="kui-muted pdf-field-kind" data-testid={`pdf-field-kind-${field.name}`}>
              {t(`field_${kind}`)}
              {field.required ? ` · ${t('fieldRequired')}` : ''}
            </span>
            {control}
          </div>
        )
      })}
    </div>
  )
}
