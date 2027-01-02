import { TesseraIcons } from '@kition/base/editor'
import { Checkbox, IconButton, Select, TextInput, useKitEditor } from '@kition/base/editor'
import { ComboInput, Panel as SidePanelFrame, RadioGroup } from '@kition/tessera/ui'
import type { PdfInfo } from './pdf'
import { Thumbnails, type PageActions } from './Thumbnails'
import { Bookmarks, type BookmarkDraft } from './Bookmarks'
import { focusPages } from './focus'
import { useListing } from './listing'
import { typedText, typedValue } from './page/fieldValue'
import { SearchPanel } from './SearchPanel'
import type { Match } from './searchSession'


const Bookmark = TesseraIcons.BookmarkIcon
const Files = TesseraIcons.FilesIcon
const TextCursorInput = TesseraIcons.TextCursorInputIcon
const Search = TesseraIcons.SearchIcon

export type Panel = 'pages' | 'bookmarks' | 'fields' | 'search'

type FieldOption = { value: string; label: string }
type FieldItem = {
  name: string
  page: number
  kind: string
  valueKind?: string
  value: unknown
  display?: string
  format?: { kind?: string; pattern?: string } | null
  readOnly?: boolean
  required?: boolean
  label?: string
  options?: FieldOption[]
  multiSelect?: boolean
  editable?: boolean
  multiline?: boolean
}

/**
 * The panels a person finds their way with, left of the pages (KitCommon CM-S9): thumbnails,
 * bookmarks, form fields and the search results. The comments are the editor frame's panel, on the right.
 */
export function SidePanel({ info, current, onPage, panel, onPanel, selectedPages, onSelectPages, pageActions, bookmarkDraft, onBookmarkDraftTaken, revision, search }: {
  info: PdfInfo
  current: number
  onPage: (index: number) => void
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
  const panels: Array<{ id: Panel; icon: typeof Files; label: string }> = [
    { id: 'pages', icon: Files, label: p('Page thumbnails') },
    { id: 'bookmarks', icon: Bookmark, label: p('Bookmarks') },
    { id: 'fields', icon: TextCursorInput, label: p('Form fields') },
    { id: 'search', icon: Search, label: t('searchPanel') },
  ]
  const header = panels.find((item) => item.id === panel)?.label
  return (
    <SidePanelFrame
      side="left"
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
      {panel === 'fields' ? <Fields onPage={onPage} /> : null}
      {panel === 'search' ? <SearchPanel revision={revision} ask={search.ask} initial={search.seed} onChoose={search.onChoose} /> : null}
    </SidePanelFrame>
  )
}


const optionValue = (option: FieldOption) => option.value
const optionLabel = (option: FieldOption) => option.label || option.value

/**
 * The form's fields, each with a control for its type: a text box, a check box, a group of radio
 * buttons, a drop-down (with free text when the field takes it) or a list; its label (else its
 * name), its type and whether it is required. A control is made again when its value
 * changes, so an undo or an agent's fill shows.
 */
function Fields({ onPage }: { onPage: (index: number) => void }) {
  const { run, enabled, t } = useKitEditor()
  // Filling a field edits the document: a read-only one shows the values only.
  const canFill = enabled('form.fill')
  const { list, refused } = useListing<{ fields: FieldItem[] }>('form.listFields')
  const items = list?.fields ?? []
  if (!items.length) return <p className="pdf-empty kui-muted">{refused ?? t('noFields')}</p>
  const fill = (field: FieldItem, value: unknown) => void run('form.fill', { values: { [field.name]: value } })
  return (
    <div className="pdf-fields">
      {items.map((field) => {
        const off = field.readOnly || !canFill
        const id = `pdf-field-${field.name}`
        const key = `${field.name}:${JSON.stringify(field.value ?? null)}`
        const text = typedText(field)
        const options = field.options ?? []
        const kind = ['text', 'date', 'checkbox', 'radio', 'comboBox', 'listBox', 'button', 'signature', 'image'].includes(field.kind) ? field.kind : 'text'
        const textBox = () => (
          <TextInput
            key={key}
            size="xs"
            defaultValue={text}
            disabled={off}
            aria-label={field.label || field.name}
            onKeyDown={(event) => {
              // The value is filled as the field lets go, and the keyboard goes back to the pages.
              if (event.key === 'Enter' && !focusPages()) event.currentTarget.blur()
            }}
            onBlur={(event) => {
              const value = event.currentTarget.value
              if (value !== text) fill(field, typedValue(field, value))
            }}
            data-testid={id}
          />
        )
        let control
        if (kind === 'checkbox') {
          control = <Checkbox key={key} size="xs" checked={field.value === true || field.value === 'Yes'} disabled={off} aria-label={field.label || field.name} onChange={(checked) => fill(field, checked)} testId={id} />
        } else if (kind === 'radio') {
          control = (
            <RadioGroup
              className="pdf-field-choices"
              label={field.label || field.name}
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
        } else if (kind === 'comboBox' && field.editable) {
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
              label={field.label || field.name}
              onCommit={(value) => {
                if (value !== text) fill(field, value)
              }}
              onDone={focusPages}
              testId={id}
            />
          )
        } else if (kind === 'comboBox' || kind === 'listBox') {
          const many = kind === 'listBox' && field.multiSelect
          const chosen = Array.isArray(field.value) ? field.value.map(String) : text ? [text] : []
          control = (
            <Select
              key={key}
              size="xs"
              multiple={many}
              value={many ? chosen : chosen[0] ?? ''}
              disabled={off}
              aria-label={field.label || field.name}
              onChange={(event) => fill(field, many ? [...event.target.selectedOptions].map((option) => option.value) : event.target.value)}
              data-testid={id}
            >
              {many ? null : <option value="">{t('fieldNoChoice')}</option>}
              {options.map((option) => <option key={optionValue(option)} value={optionValue(option)}>{optionLabel(option)}</option>)}
            </Select>
          )
        } else if (kind === 'button' || kind === 'signature' || kind === 'image') {
          control = <span className="kui-muted" data-testid={id}>{t(kind === 'signature' ? 'fieldSignatureNote' : 'fieldButtonNote')}</span>
        } else {
          control = textBox()
        }
        return (
          <div key={field.name} className="pdf-field" onFocus={() => onPage(field.page - 1)} data-testid={`pdf-field-row-${field.name}`}>
            <span className="pdf-field-label" title={field.name}>{field.label || field.name}</span>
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
