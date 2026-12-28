import type { ReactNode } from 'react'
import { TesseraIcons } from '@kition/base/editor'
import { MenuItem, RibbonGroup, RibbonItem, RibbonMenu, RibbonRow, RibbonStack, TextInput, toast, useKitEditor, useReadOnly } from '@kition/base/editor'
import { pageFromField, type PdfInfo } from '../pdf'
import type { MarkupType } from '../markup'
import type { ToolId } from '../page/tools'
import { focusPages, selectOnFocus } from '../focus'
import { NamedButton } from './NamedButton'


const ChevronFirst = TesseraIcons.ChevronFirstIcon
const ChevronLast = TesseraIcons.ChevronLastIcon
const ChevronLeft = TesseraIcons.ChevronLeftIcon
const ChevronRight = TesseraIcons.ChevronRightIcon
const Copy = TesseraIcons.CopyIcon
const CopyPlus = TesseraIcons.CopyPlusIcon
const FilePlus2 = TesseraIcons.FilePlusCornerIcon
const Highlighter = TesseraIcons.HighlighterIcon
const MessageSquarePlus = TesseraIcons.MessageSquarePlusIcon
const RotateCcw = TesseraIcons.RotateCcwIcon
const RotateCw = TesseraIcons.RotateCwIcon
const Scan = TesseraIcons.ScanIcon
const ScanSearch = TesseraIcons.ScanSearchIcon
const StretchHorizontal = TesseraIcons.StretchHorizontalIcon
const Trash2 = TesseraIcons.TrashIcon
const Type = TesseraIcons.TypeIcon
const Underline = TesseraIcons.UnderlineIcon
const Strikethrough = TesseraIcons.StrikethroughIcon
const BookOpen = TesseraIcons.BookOpenIcon
/** The text selection tool's icon, here and in the Focus bar. */
export const SelectTool = TesseraIcons.TextCursorIcon
const FileIcon = TesseraIcons.FileIcon
const More = TesseraIcons.EllipsisIcon
const Play = TesseraIcons.PlayIcon
const ZoomIn = TesseraIcons.ZoomInIcon
const Search = TesseraIcons.SearchIcon

/** How the shortcuts' modifier is written on this platform. */
const mod = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/i.test(navigator.platform) ? '⌘' : 'Ctrl+'
/** The view rotation's keys (Shift with the zoom keys), as this platform writes them. */
export const ROTATE_VIEW_KEYS = mod === '⌘' ? { right: '⇧⌘+', left: '⇧⌘−' } : { right: 'Ctrl+Shift++', left: 'Ctrl+Shift+−' }

export function HomeTab({ info, current, targets, onPage, onZoom, onFullScreen, onRotateView, viewTool, onViewTool, pageDisplay, selectionAvailable, onCopySelection, onMark, tool, onTool }: {
  info: PdfInfo
  current: number
  /** The pages the Page group acts on (0-based): those selected in the thumbnails, else the current one. */
  targets: readonly number[]
  onPage: (index: number) => void
  onZoom: (to: 'width' | 'page' | 'actual') => void
  /** Full screen: the page whole, a page at a time (Cmd+L). */
  onFullScreen: () => void
  /** Turns the view a quarter, clockwise (90) or back (-90): how the pages are shown, not the file. */
  onRotateView: (degrees: 90 | -90) => void
  /** The view's tools on (Marquee Zoom, the Loupe), and turning one on or off. */
  viewTool: 'marquee' | 'loupe' | null
  onViewTool: (id: 'marquee' | 'loupe') => void
  /** The Page Display group (the page layout's switches), after the Zoom group. */
  pageDisplay?: ReactNode
  selectionAvailable: boolean
  onCopySelection: () => void
  /** Marks the selected text (or the find bar's match) at once; false when there is none. */
  onMark: (type: MarkupType) => boolean
  /** The tool on the pages, and choosing one (the Comment group's buttons are tools). */
  tool: ToolId
  onTool: (id: ToolId) => void
}) {
  const { run, ask, enabled, phrase: p, t } = useKitEditor()
  const count = info.pages.length
  const page = [current + 1]
  const pages = targets.map((index) => index + 1)
  // A read-only document (a viewer's) has no Page or Comment groups: every button of them edits but Copy text, which moves to Select text.
  const readOnly = useReadOnly()
  const editable = info.editable
  const label = info.pages[current]?.label ?? String(current + 1)

  // With text selected (or a match found) the markup buttons mark it; else they turn the tool on,
  // to mark text by dragging over it (the parameters dialog is under More).
  const markup = (type: MarkupType) => {
    if (!onMark(type)) onTool(type)
  }

  const copyText = async () => {
    const answer = await run('text.extract', { pages: page })
    if (!answer) return
    const parsed = JSON.parse(answer) as { text?: string; pages?: Array<{ text?: string }> }
    const text = parsed.text ?? (parsed.pages ?? []).map((item) => item.text ?? '').join('\n')
    await navigator.clipboard.writeText(text).then(
      () => toast('success', t('copied')),
      () => toast('error', t('commandFailed')),
    )
  }

  return (
    <>
      <RibbonGroup label={p('Navigate')} icon={BookOpen}>
        <RibbonStack>
          <RibbonRow>
            <NamedButton icon={ChevronFirst} size="icon" label={p('First page')} disabled={current === 0} onClick={() => onPage(0)} data-testid="pdf-first-page" />
            <NamedButton icon={ChevronLeft} size="icon" label={p('Previous page')} disabled={current === 0} onClick={() => onPage(current - 1)} data-testid="pdf-previous" />
            <RibbonItem>
              <TextInput
                size="2xs"
                width={44}
                className="pdf-page-field"
                key={current}
                defaultValue={label}
                aria-label={t('page')}
                {...selectOnFocus}
                onKeyDown={(event) => {
                  const field = event.currentTarget
                  if (event.key === 'Escape') {
                    event.preventDefault()
                    field.value = label
                    focusPages()
                    return
                  }
                  if (event.key !== 'Enter') return
                  event.preventDefault()
                  const index = pageFromField(field.value, info.pages, count)
                  // Something that names no page: the field shows the current page again.
                  if (index === null) {
                    field.value = label
                    field.select()
                    return
                  }
                  // The keyboard goes back to the pages before the field is made again for the new page.
                  focusPages()
                  onPage(index)
                }}
                onBlur={(event) => {
                  event.currentTarget.value = label
                  delete event.currentTarget.dataset.selecting
                }}
                data-testid="pdf-page-field"
              />
              <span className="kui-muted pdf-page-count">/ {count}</span>
            </RibbonItem>
            <NamedButton icon={ChevronRight} size="icon" label={p('Next page')} disabled={current >= count - 1} onClick={() => onPage(current + 1)} data-testid="pdf-next" />
            <NamedButton icon={ChevronLast} size="icon" label={p('Last page')} disabled={current >= count - 1} onClick={() => onPage(count - 1)} data-testid="pdf-last-page" />
          </RibbonRow>
        </RibbonStack>
      </RibbonGroup>

      <RibbonGroup label={p('Zoom')} icon={ScanSearch}>
        <NamedButton icon={StretchHorizontal} size="large" label={t('fitWidth')} keys={`${mod}2`} onClick={() => onZoom('width')} data-testid="pdf-fit-width" />
        <RibbonStack>
          <NamedButton icon={Scan} label={t('fitPage')} keys={`${mod}0`} onClick={() => onZoom('page')} data-testid="pdf-fit-page" />
          <NamedButton icon={ScanSearch} label={t('actualSize')} keys={`${mod}1`} onClick={() => onZoom('actual')} data-testid="pdf-actual-size" />
          <NamedButton icon={Play} label={t('playSlide')} title={t('playSlideTip')} keys={`${mod}L`} onClick={onFullScreen} data-testid="pdf-full-screen" />
        </RibbonStack>
        <RibbonStack>
          <NamedButton icon={ZoomIn} label={t('marqueeZoom')} title={t('marqueeZoomTip')} pressed={viewTool === 'marquee'} onClick={() => onViewTool('marquee')} data-testid="pdf-marquee-zoom" />
          <NamedButton icon={Search} label={t('loupe')} title={t('loupeTip')} pressed={viewTool === 'loupe'} onClick={() => onViewTool('loupe')} data-testid="pdf-loupe-tool" />
        </RibbonStack>
        <RibbonStack>
          <NamedButton icon={RotateCcw} label={t('rotateViewLeft')} title={t('rotateViewTip')} keys={ROTATE_VIEW_KEYS.left} onClick={() => onRotateView(-90)} data-testid="pdf-rotate-view-left" />
          <NamedButton icon={RotateCw} label={t('rotateViewRight')} title={t('rotateViewTip')} keys={ROTATE_VIEW_KEYS.right} onClick={() => onRotateView(90)} data-testid="pdf-rotate-view-right" />
        </RibbonStack>
      </RibbonGroup>

      {pageDisplay}

      {readOnly ? null : (<>
      <RibbonGroup label={p('Page')} icon={FileIcon}>
        <RibbonStack>
          <NamedButton icon={RotateCcw} label={t('rotateLeft')} disabled={!editable || !enabled('page.rotate')} onClick={() => void run('page.rotate', { degrees: -90, pages })} data-testid="pdf-rotate-left" />
          <NamedButton icon={RotateCw} label={t('rotateRight')} disabled={!editable || !enabled('page.rotate')} onClick={() => void run('page.rotate', { degrees: 90, pages })} data-testid="pdf-rotate-right" />
        </RibbonStack>
        <RibbonStack>
          <NamedButton icon={FilePlus2} label={t('insertPage')} disabled={!editable || !enabled('page.insertBlank')} onClick={() => void run('page.insertBlank', { at: Math.max(...targets) + 2 })} data-testid="pdf-insert-page" />
          <NamedButton icon={CopyPlus} label={t('duplicatePage')} disabled={!editable || !enabled('page.duplicate')} onClick={() => void run('page.duplicate', { pages })} data-testid="pdf-duplicate-page" />
          <NamedButton icon={Trash2} label={t('deletePage')} disabled={!editable || pages.length >= count || !enabled('page.delete')} onClick={() => void run('page.delete', { pages })} data-testid="pdf-delete-page" />
        </RibbonStack>
      </RibbonGroup>

      <RibbonGroup label={p('Comment')} icon={MessageSquarePlus}>
        <NamedButton icon={MessageSquarePlus} size="large" label={t('stickyNote')} pressed={tool === 'note'} disabled={!editable || !enabled('comment.add')} onClick={() => onTool(tool === 'note' ? 'select' : 'note')} data-testid="pdf-sticky-note" />
        <RibbonStack>
          <NamedButton icon={Highlighter} label={t('highlightText')} pressed={tool === 'highlight'} disabled={!editable || !enabled('comment.add')} onClick={() => (tool === 'highlight' ? onTool('select') : markup('highlight'))} data-testid="pdf-highlight" />
          <NamedButton icon={Type} label={t('addText')} pressed={tool === 'addText'} disabled={!editable || !enabled('page.addText')} onClick={() => onTool(tool === 'addText' ? 'select' : 'addText')} data-testid="pdf-add-text" />
          <NamedButton icon={Copy} label={t('copyText')} disabled={!enabled('text.extract')} onClick={() => void copyText()} data-testid="pdf-copy-text" />
        </RibbonStack>
        <RibbonStack>
          <NamedButton icon={Underline} label={t('underline')} pressed={tool === 'underline'} disabled={!editable || !enabled('comment.add')} onClick={() => (tool === 'underline' ? onTool('select') : markup('underline'))} data-testid="pdf-underline" />
          <NamedButton icon={Strikethrough} label={t('strikethrough')} pressed={tool === 'strikeout'} disabled={!editable || !enabled('comment.add')} onClick={() => (tool === 'strikeout' ? onTool('select') : markup('strikeout'))} data-testid="pdf-strikeout" />
          <RibbonMenu icon={More} label={t('commentMore')} disabled={!editable} testId="pdf-comment-more">
            <MenuItem icon={MessageSquarePlus} label={t('noteDialog')} disabled={!enabled('comment.add')} onSelect={() => ask('comment.add')} testId="pdf-note-dialog" />
            <MenuItem icon={Highlighter} label={t('highlightDialog')} disabled={!enabled('comment.add')} onSelect={() => ask('comment.add', { kind: 'highlight', find: '' })} testId="pdf-highlight-dialog" />
            <MenuItem icon={Type} label={t('addTextDialog')} disabled={!enabled('page.addText')} onSelect={() => ask('page.addText')} testId="pdf-add-text-dialog" />
          </RibbonMenu>
        </RibbonStack>
      </RibbonGroup>
      </>)}
      <RibbonGroup label={p('Select text')} icon={SelectTool}>
        {readOnly ? <NamedButton icon={Copy} label={t('copyText')} disabled={!enabled('text.extract')} onClick={() => void copyText()} data-testid="pdf-copy-text" /> : null}
        <NamedButton icon={Copy} label={p('Copy selection')} title={p('Drag to select text. Alt-drag selects a column. Hold Space to pan.')} disabled={!selectionAvailable} onClick={onCopySelection} data-testid="pdf-copy-selection" />
      </RibbonGroup>
    </>
  )
}
