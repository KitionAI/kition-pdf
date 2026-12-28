/**
 * The pages' right-click menus: one for a comment (it is selected first),
 * one for selected text (a right-click on the selection), and the page's own (anywhere else on a
 * page). Rows that cannot run are off, never hidden, so the menu keeps its shape. A read-only
 * document's menus (a viewer's) hold only what reads: the Select and Hand tools, Copy (with a
 * selection), Select All, the fit and view-turn rows, Find, and a comment's Copy text; the rows that
 * edit are left out, not shown off.
 */
import type { ReactNode } from 'react'
import { ColorGrid, ContextMenu, MenuItem, MenuSeparator, TesseraIcons, useKitEditor, useReadOnly, type ContextMenuPoint } from '@kition/base/editor'
import type { MarkupType } from '../markup'
import type { PageComment } from './geometry'
import { ROTATE_VIEW_KEYS } from '../ribbon/HomeTab'

export type PageMenuTarget =
  | { kind: 'comment'; at: ContextMenuPoint; comment: PageComment }
  | { kind: 'selection'; at: ContextMenuPoint }
  | { kind: 'page'; at: ContextMenuPoint; page: number; point: [number, number] }

/** The comment colours a menu offers: yellow, orange, red, pink, purple, blue, light blue, green, grey, black. */
export const COMMENT_COLORS = ['#FFD100', '#FF8A00', '#E32222', '#F06292', '#8E44AD', '#1A73E8', '#4FC3F7', '#2E9E5B', '#8C8C8C', '#000000']

export type PageMenuActions = {
  copy: () => void
  mark: (type: MarkupType) => void
  redact: () => void
  findSelection: () => void
  editText: (item: PageComment) => void
  reply: (item: PageComment) => void
  setStatus: (item: PageComment) => void
  color: (item: PageComment, color: string) => void
  copyText: (item: PageComment) => void
  remove: (item: PageComment) => void
  properties: (item: PageComment) => void
  addNote: (page: number, point: [number, number]) => void
  addText: (page: number, point: [number, number]) => void
  flattenComments: () => void
  tool: (id: 'select' | 'hand') => void
  addBookmark: (page: number) => void
  rotatePage: (page: number, degrees: 90 | -90) => void
  deletePage: (page: number) => void
  fit: (to: 'page' | 'width') => void
  /** Turns the view (not the file) a quarter, clockwise (90) or back (-90). */
  rotateView: (degrees: 90 | -90) => void
  find: () => void
  /** Select All (Cmd+A): the document's text, as the keys select it. */
  selectAll: () => void
  /** New Comment (KitCommon CM-C7): a thread on the selected text, or at the point pressed on the page. */
  newComment: (at?: { page: number; point: [number, number] }) => void
}

export function PageMenu({ target, onClose, actions, hasSelection, pageCount, hasComments }: {
  target: PageMenuTarget | null
  onClose: () => void
  actions: PageMenuActions
  hasSelection: boolean
  pageCount: number
  /** Whether the document has comments (Flatten comments shows only then). */
  hasComments: boolean
}) {
  const { t, enabled } = useKitEditor()
  const readOnly = useReadOnly()
  if (!target) return null
  const mac = /Mac|iPhone|iPad/i.test(navigator.platform)
  const mod = mac ? '⌘' : 'Ctrl+'
  const canMark = enabled('comment.add')
  const newComment = (at?: { page: number; point: [number, number] }) => (
    <MenuItem icon={TesseraIcons.MessageSquarePlusIcon} label={t('commonNewComment')} shortcut={mac ? '⌥⌘M' : 'Ctrl+Alt+M'} onSelect={() => actions.newComment(at)} disabled={!canMark} testId="pdf-menu-new-comment" />
  )
  // A person who may only comment (the document read-only, comments allowed) has New Comment too.
  const rows = readOnly ? <ReaderRows target={target} actions={actions} hasSelection={hasSelection} onClose={onClose} mod={mod} newComment={canMark ? newComment : null} /> : (() => {
    switch (target.kind) {
      case 'comment':
        return <CommentMenuRows comment={target.comment} actions={actions} onClose={onClose} />
      case 'selection':
        return (
          <>
            <MenuItem icon={TesseraIcons.CopyIcon} label={t('copy')} shortcut={`${mod}C`} onSelect={actions.copy} testId="pdf-menu-copy" />
            <MenuSeparator />
            {newComment()}
            <MenuItem icon={TesseraIcons.HighlighterIcon} label={t('highlight')} onSelect={() => actions.mark('highlight')} disabled={!canMark} testId="pdf-menu-highlight" />
            <MenuItem icon={TesseraIcons.UnderlineIcon} label={t('underline')} onSelect={() => actions.mark('underline')} disabled={!canMark} testId="pdf-menu-underline" />
            <MenuItem icon={TesseraIcons.StrikethroughIcon} label={t('strikethrough')} onSelect={() => actions.mark('strikeout')} disabled={!canMark} testId="pdf-menu-strikeout" />
            <MenuItem icon={TesseraIcons.EraserIcon} label={t('markRedaction')} onSelect={actions.redact} disabled={!enabled('redaction.mark')} testId="pdf-menu-redact" />
            <MenuSeparator />
            <MenuItem icon={TesseraIcons.SearchIcon} label={t('menuFindSelection')} onSelect={actions.findSelection} testId="pdf-menu-find-selection" />
          </>
        )
      case 'page': {
        const { page, point } = target
        // The page menu, in this order: the tools, then copy, then what goes on the page,
        // then the page and the view.
        return (
          <>
            <MenuItem icon={TesseraIcons.MousePointer2Icon} label={t('toolSelect')} shortcut="V" onSelect={() => actions.tool('select')} testId="pdf-menu-tool-select" />
            <MenuItem icon={TesseraIcons.HandIcon} label={t('toolHand')} shortcut="H" onSelect={() => actions.tool('hand')} testId="pdf-menu-tool-hand" />
            <MenuItem icon={TesseraIcons.RotateCcwIcon} label={t('menuRotatePageLeft')} onSelect={() => actions.rotatePage(page, -90)} disabled={!enabled('page.rotate')} testId="pdf-menu-rotate-page-left" />
            <MenuItem icon={TesseraIcons.RotateCwIcon} label={t('menuRotatePage')} onSelect={() => actions.rotatePage(page, 90)} disabled={!enabled('page.rotate')} testId="pdf-menu-rotate-page" />
            <MenuSeparator />
            <MenuItem icon={TesseraIcons.CopyIcon} label={t('copy')} shortcut={`${mod}C`} onSelect={actions.copy} disabled={!hasSelection} testId="pdf-menu-copy" />
            <MenuSeparator />
            {newComment({ page, point })}
            <MenuItem icon={TesseraIcons.StickyNoteIcon} label={t('menuAddNote')} onSelect={() => actions.addNote(page, point)} disabled={!canMark} testId="pdf-menu-add-note" />
            {hasComments ? <MenuItem label={t('menuFlattenComments')} onSelect={actions.flattenComments} disabled={!enabled('file.flatten')} testId="pdf-menu-flatten-comments" /> : null}
            <MenuItem icon={TesseraIcons.BookmarkIcon} label={t('menuAddBookmark')} onSelect={() => actions.addBookmark(page)} disabled={!enabled('bookmark.add')} testId="pdf-menu-add-bookmark" />
            <MenuSeparator />
            <MenuItem icon={TesseraIcons.TypeIcon} label={t('menuAddText')} onSelect={() => actions.addText(page, point)} disabled={!enabled('page.addText')} testId="pdf-menu-add-text" />
            <MenuItem icon={TesseraIcons.TrashIcon} label={t('menuDeletePage')} onSelect={() => actions.deletePage(page)} disabled={!enabled('page.delete') || pageCount < 2} testId="pdf-menu-delete-page" />
            <MenuSeparator />
            <MenuItem label={t('fitPage')} shortcut={`${mod}0`} onSelect={() => actions.fit('page')} testId="pdf-menu-fit-page" />
            <MenuItem label={t('fitWidth')} shortcut={`${mod}2`} onSelect={() => actions.fit('width')} testId="pdf-menu-fit-width" />
            <MenuItem icon={TesseraIcons.RotateCcwIcon} label={t('menuRotateViewLeft')} shortcut={ROTATE_VIEW_KEYS.left} onSelect={() => actions.rotateView(-90)} testId="pdf-menu-rotate-view-left" />
            <MenuItem icon={TesseraIcons.RotateCwIcon} label={t('menuRotateViewRight')} shortcut={ROTATE_VIEW_KEYS.right} onSelect={() => actions.rotateView(90)} testId="pdf-menu-rotate-view-right" />
            <MenuSeparator />
            <MenuItem icon={TesseraIcons.SearchIcon} label={t('menuFind')} shortcut={`${mod}F`} onSelect={actions.find} testId="pdf-menu-find" />
          </>
        )
      }
    }
  })()
  return (
    <ContextMenu at={target.at} onClose={onClose} label={target.kind === 'comment' ? t('menuComment') : target.kind === 'selection' ? t('selectionActions') : t('menuPage')} testId={`pdf-menu-${target.kind}`}>
      {rows}
    </ContextMenu>
  )
}

/**
 * A read-only document's rows for `target`: what reads, selects, finds or changes the view only, and
 * New Comment for a person who may comment (`newComment`).
 */
function ReaderRows({ target, actions, hasSelection, onClose, mod, newComment }: {
  target: PageMenuTarget
  actions: PageMenuActions
  hasSelection: boolean
  onClose: () => void
  mod: string
  newComment: ((at?: { page: number; point: [number, number] }) => ReactNode) | null
}) {
  const { t } = useKitEditor()
  const copy = <MenuItem icon={TesseraIcons.CopyIcon} label={t('copy')} shortcut={`${mod}C`} onSelect={actions.copy} testId="pdf-menu-copy" />
  const selectAll = <MenuItem label={t('selectAll')} shortcut={`${mod}A`} onSelect={actions.selectAll} testId="pdf-menu-select-all" />
  switch (target.kind) {
    case 'comment':
      return <CommentMenuRows comment={target.comment} actions={actions} onClose={onClose} />
    case 'selection':
      return (
        <>
          {copy}
          {selectAll}
          {newComment ? <><MenuSeparator />{newComment()}</> : null}
          <MenuSeparator />
          <MenuItem icon={TesseraIcons.SearchIcon} label={t('menuFindSelection')} onSelect={actions.findSelection} testId="pdf-menu-find-selection" />
        </>
      )
    case 'page':
      return (
        <>
          <MenuItem icon={TesseraIcons.MousePointer2Icon} label={t('toolSelect')} shortcut="V" onSelect={() => actions.tool('select')} testId="pdf-menu-tool-select" />
          <MenuItem icon={TesseraIcons.HandIcon} label={t('toolHand')} shortcut="H" onSelect={() => actions.tool('hand')} testId="pdf-menu-tool-hand" />
          <MenuSeparator />
          {hasSelection ? copy : null}
          {selectAll}
          {newComment ? <><MenuSeparator />{newComment({ page: target.page, point: target.point })}</> : null}
          <MenuSeparator />
          <MenuItem label={t('fitPage')} shortcut={`${mod}0`} onSelect={() => actions.fit('page')} testId="pdf-menu-fit-page" />
          <MenuItem label={t('fitWidth')} shortcut={`${mod}2`} onSelect={() => actions.fit('width')} testId="pdf-menu-fit-width" />
          <MenuItem icon={TesseraIcons.RotateCcwIcon} label={t('menuRotateViewLeft')} shortcut={ROTATE_VIEW_KEYS.left} onSelect={() => actions.rotateView(-90)} testId="pdf-menu-rotate-view-left" />
          <MenuItem icon={TesseraIcons.RotateCwIcon} label={t('menuRotateViewRight')} shortcut={ROTATE_VIEW_KEYS.right} onSelect={() => actions.rotateView(90)} testId="pdf-menu-rotate-view-right" />
          <MenuSeparator />
          <MenuItem icon={TesseraIcons.SearchIcon} label={t('menuFind')} shortcut={`${mod}F`} onSelect={actions.find} testId="pdf-menu-find" />
        </>
      )
  }
}

/**
 * A comment's menu rows: on the page (a right-click on it) and in the Comments panel (a right-click
 * on its thread, or its More button).
 */
export function CommentMenuRows({ comment: item, actions, onClose }: { comment: PageComment; actions: PageMenuActions; onClose: () => void }) {
  const { t, enabled } = useKitEditor()
  const readOnly = useReadOnly()
  const canEdit = enabled('comment.edit') && !item.locked
  // A read-only document's comment: its text to copy, nothing that edits it.
  if (readOnly) {
    return <MenuItem icon={TesseraIcons.CopyIcon} label={t('menuCopyText')} onSelect={() => actions.copyText(item)} disabled={!item.contents} testId="pdf-menu-copy-text" />
  }
  return (
    <>
      <MenuItem icon={TesseraIcons.PencilIcon} label={t('menuEditText')} onSelect={() => actions.editText(item)} disabled={!canEdit} testId="pdf-menu-edit-text" />
      <MenuItem icon={TesseraIcons.MessageSquareIcon} label={t('reply')} onSelect={() => actions.reply(item)} disabled={!enabled('comment.reply')} testId="pdf-menu-reply" />
      <MenuItem label={t('menuSetStatus')} onSelect={() => actions.setStatus(item)} disabled={!enabled('comment.setReviewState')} testId="pdf-menu-status" />
      <MenuItem icon={TesseraIcons.CopyIcon} label={t('menuCopyText')} onSelect={() => actions.copyText(item)} disabled={!item.contents} testId="pdf-menu-copy-text" />
      <MenuSeparator />
      <div className="pdf-menu-label" aria-hidden="true">{t('menuColor')}</div>
      {canEdit ? <ColorGrid colors={COMMENT_COLORS} onPick={(color) => { actions.color(item, color); onClose() }} testId="pdf-menu-colors" /> : null}
      <MenuSeparator />
      <MenuItem icon={TesseraIcons.TrashIcon} label={t('deleteComment')} shortcut="Delete" onSelect={() => actions.remove(item)} disabled={!enabled('comment.delete') || !!item.locked} testId="pdf-menu-delete" />
      <MenuItem label={t('menuProperties')} onSelect={() => actions.properties(item)} disabled={!canEdit} testId="pdf-menu-properties" />
    </>
  )
}
