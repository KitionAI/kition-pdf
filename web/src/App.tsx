import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type MouseEvent as ReactMouseEvent, type RefObject } from 'react'
import { CommentComposer, Scrollbar, ZoomControl, type CommentComposerProps, type CommentFilter, type CommentMention, type CommentThreadData } from '@kition/tessera/ui'
import {
  Button,
  CommandTab,
  IconButton,
  HAND_TOOL,
  KitDocumentCanvas,
  ToolRail,
  KitEditorProvider,
  EditorFrame,
  createKitStrings,
  fileTab,
  useConfirm,
  useFrameFind,
  useFrameComments,
  kitLeases,
  needsParams,
  toast,
  useKitEditorState,
  useKitSession,
  type CommentAnchor,
  type ExportOptions,
  type CommentsController,
  type FrameTab,
  type HostConnection,
  type KitCanvasHandle,
  type KitCommand,
  type KitCanvasView,
  type KitViewState,
  type KitPointer,
  type KitTool,
  type Phrases,
  type ContextMenuPoint,
  TesseraIcons,
  isMac,
  type RasterRect,
  type RasterView,
  type Strings,
} from '@kition/base/editor'
import manifest from '../../kit.json'
import { engineManifest } from './engine'
import { useEngineBackdrop } from './backdrop'
import { CATALOGS } from './strings'
import { TABS, commandDefaults, describe, largestPageArea, pageWidthArea, pagesExtent, pagesPanBounds, wholePageArea, type Where } from './pdf'
import { HomeTab } from './ribbon/HomeTab'
import { SidePanel, type Panel } from './SidePanel'
import { PagesTab } from './ribbon/PagesTab'
import type { PageActions } from './Thumbnails'
import type { BookmarkDraft } from './Bookmarks'
import { pageExport } from './exportFiles'
import { PICTURE_FORMATS, exportsSeveralFiles } from './exportPages'
import { currentAfterDelete, moveParams, orderAfterDrop, pageTargets, placeAfterMove } from './organize'
import { STATUSES, commentItem, commentItems, commentRef, quoteOf, sameComment, shownDate, statusOf, type CommentItem, type Thread } from './comments'
import { ParamsDialog, paramLabel, type Asking } from './ParamsDialog'
import { AGENT_COMMANDS, FORMS, asksFirst, type Choice } from './commandForms'
import { AnswerDialog } from './AnswerDialog'
import { answerOf, propertiesAnswer, refusalOf, type Answer } from './answers'
import { shownValue } from './params'
import { pickedValue, type PickSpec } from './page/pick'
import { usePickTool } from './page/usePickTool'
import { PickBar, PickMarks } from './page/PickBar'
import { usePdfViewState, type KeptView } from './viewState'
import { useFillTool } from './page/useFillTool'
import { FillSignGroup, type FillMark } from './ribbon/FillSignGroup'
import { SelectionBar } from './SelectionBar'
import { matchRuns, selectionBounds, selectionRuns, type MarkupRun, type MarkupType } from './markup'
import { matchOf, type FoundMatch, type Match } from './searchSession'
import { FoundMatches, SearchHighlights } from './SearchHighlights'
import { searchPanTarget } from './searchGeometry'
import { SelectionHighlights } from './SelectionHighlights'
import { useTextSelection } from './useTextSelection'
import { selectionOf, selectionPoint, type SelectionRequest, type SelectionResult } from './textSelection'
import { PdfCollaboration } from './Collaboration'
import { holdItem, holdPages, usePdfCollaboration } from './liveLeases'
import { withRewriteLease } from './rewriteLease'
import { newlyDropped } from './droppedEdits'
import { newlyUndrawn, readUndrawn } from './undrawn'
import { focusPages, keyboardLost, pagesRegion, returnKeyboardLater } from './focus'
import { isTextControl } from './textSelection'
import { KEY_LINE, MAX_ZOOM, MIN_ZOOM, WHEEL_NOTCH_ZOOM, ZOOM_LADDER, clampZoom, formatZoom, ladderStep, screenStep, scrollView, wheelNotches, zoomAround } from './view'
import { ViewSwitches, type Fit } from './ViewSwitches'
import { DEFAULT_LAYOUT, rowBox, rowIndexOf, rowPanBounds, rowStep, rowsOf, wheelTurns } from './layout'
import { LayoutSwitches, PageDisplayGroup, type LayoutChange } from './PageDisplay'
import type { PageLayout } from './layout'
import { Loupe } from './Loupe'
import { PLAY_INK, PlayInk, PlayMenu, strokeNear, usePlayTool, type PlayPen, type PlayStroke } from './Play'
import { useLoupeTool, useMarqueeTool, type LoupeAt } from './page/useViewTools'
import { MARKUPS, NUDGE, NUDGE_FAR, asRect, frameOf, clientToDocument, hitTest, inRect, keptOnPage, movable, pageAt, pageDelta, pageSize, type PageComment, type PageLink, type Rect } from './page/geometry'
import { MarkupBar } from './page/MarkupBar'
import { usePageObjects } from './page/usePageObjects'
import { usePageTool, type Dragging, type Hovering } from './page/usePageTool'
import { CommentTip, NoteCard, RangeMarkers, SelectionFrame } from './page/PageOverlays'
import { CommentMenuRows, PageMenu, type PageMenuActions, type PageMenuTarget } from './page/PageMenu'
import { LinkDialog } from './page/LinkDialog'
import { FormBar, FormFields, fillableCount, type FormFieldsHandle } from './page/FormFields'
import { useDrawTool } from './page/useDrawTool'
import { ToolOptions, optionsOffered, railTools } from './page/ToolOptions'
import { DEFAULT_STYLES, fitTextBox, isToolId, rgb, styleParams, toolDef, type ToolId, type ToolStyle } from './page/tools'

/**
 * The person's history as the engine tells it (`history`): the names of the steps an undo and a
 * redo would take, and the last undo or redo with the pages (0-based) it changed.
 */
type UndoHistory = { undo: string | null; redo: string | null; last: { serial: number; undo: boolean; label: string | null; pages: number[] } | null }

export function App({ host, phrase }: { host: HostConnection; phrase: Phrases }) {
  // The Undo and Redo buttons name their step ("Undo Add highlight"): the frame asks for `undo` and
  // `redo` as it draws them, and gets the step's name while there is one.
  const historyRef = useRef<UndoHistory | null>(null)
  // The form's fields by name, with what a person knows them by (their label): a fill's step is
  // named after the field ("Fill in City", "填写“城市”").
  const fieldLabels = useRef(new Map<string, string>())
  const t = useMemo<Strings>(() => {
    const base = createKitStrings(CATALOGS, host.init.locale)
    const stepName = (step: string) => {
      const fill = /^Fill in (.+)$/s.exec(step)
      return fill ? base('fillStep', { name: fieldLabels.current.get(fill[1]) ?? fill[1] }) : phrase(step)
    }
    return (key, values) => {
      const step = key === 'undo' ? historyRef.current?.undo : key === 'redo' ? historyRef.current?.redo : null
      return step ? base(key === 'undo' ? 'undoStep' : 'redoStep', { step: stepName(step) }) : base(key, values)
    }
  }, [host, phrase])
  const engine = useMemo(engineManifest, [])
  // A viewer's document (Kit UI protocol `document.readOnly`, rule UI-K7): fixed for the session.
  // Nothing on screen invites editing: no tool options, no floating bars, no editing menu rows.
  const readOnly = host.readOnly === true
  // An agent step that rewrites the whole file takes the whole document's lease too (UI-L2).
  // A PDF changed outside Kition opens with its stored KDM state all the same: the engine records
  // what the file changed as one import, so the document keeps its identity and object ids (UI-R1).
  // The person's view (page and camera), kept by the host after each save too (viewState.ts).
  const keptViewState = useRef<() => KitViewState | undefined>(() => undefined)
  const session = useKitSession(host, engine, describe, {
    agentLeaseScope: () => null,
    viewState: () => keptViewState.current(),
  })
  const [current, setCurrent] = useState(0)
  const defaults = useMemo(() => commandDefaults({ current, click: null, selection: null }), [current])
  // A command the engine refuses for a reason that is the person's to know says it in the editor's words
  // (`refusalOf`): that there was nothing to do is no failure.
  const report = useCallback((title: string, error: unknown) => {
    const refused = refusalOf(error)
    if (refused?.nothing) toast('info', t(refused.key, refused.values))
    else toast('error', title, refused ? t(refused.key, refused.values) : error instanceof Error ? error.message : String(error))
  }, [t])
  const editor = useKitEditorState(session, host, t, 'pdf', phrase, defaults, { report })
  const { state } = session
  const { doc } = session
  // The document as the person's editor reads it now (the engine's `inspect()`, read afresh: where
  // each page lies, the view's rotation and layout, pages by number), in `ai/inspect`'s shape. The
  // browser tests read the editor's state here: an agent's `ai/inspect` answers the agent's face
  // (`agentInspect`).
  const docNow = useRef(doc)
  docNow.current = doc
  useEffect(() => {
    const hook = window as unknown as { pdfEditor?: { inspected: () => Promise<Record<string, unknown> | null> } }
    hook.pdfEditor = {
      inspected: async () => {
        const open = docNow.current
        if (!open) return null
        const { revision, dirty, canUndo, canRedo, inspected } = await open.refreshInfo()
        return { revision, dirty, canUndo, canRedo, details: inspected }
      },
    }
  }, [])
  const scene = usePdfCollaboration(host, doc, session.change.revision)
  const { objects, lines, pageQuery, refreshThread } = usePageObjects(doc, session.change.revision, session.change.gesture === true, editor.query)
  // A command that rewrites the whole file takes the whole document's lease while it runs, and no
  // edit runs while someone else holds it (`rewriteLease.ts`).
  const leases = useMemo(() => kitLeases(host), [host])
  // The comment chosen in the Comments panel: the Comments tab's commands that name one act on it.
  const [chosen, setChosen] = useState<CommentItem | null>(null)
  const chosenRef = useRef(chosen)
  chosenRef.current = chosen
  // What a parameters dialog starts from: the current page, the last press on a page, the selection.
  const where = useRef<Where>({ current: 0, click: null, selection: null })
  // The editor's own parameters dialog (`ParamsDialog.tsx`), in place of the SDK's.
  const [asking, setAsking] = useState<(Asking & { key: number }) | null>(null)
  const askCount = useRef(0)
  // What a check or a list answered (`answers.ts`), for the person to read.
  const [answered, setAnswered] = useState<{ command: KitCommand; answer: Answer } | null>(null)
  /** Tells the person what a command answered: a sentence as a notice, a list as a dialog. */
  const tell = useCallback((command: KitCommand | undefined, result: string | null) => {
    const answer = command && result != null ? answerOf(command.id, JSON.parse(result), { t, p: phrase }) : null
    if (!command || !answer) return
    if (answer.rows?.length) setAnswered({ command, answer })
    else toast(answer.level ?? 'info', answer.text)
  }, [t, phrase])
  // A dialog put away to point at the page: what it had, the field, what is picked so far.
  const [picking, setPicking] = useState<{ asking: Asking & { key: number }; spec: PickSpec; texts: Record<string, string>; /** The page (1-based) it must be on, or null for any. */ on: number | null; page: number | null; points: [number, number][] } | null>(null)
  const pickingRef = useRef(picking)
  pickingRef.current = picking
  // Apply redactions asks first (the content under the marks goes for good once saved): the frame's
  // confirm (`useConfirm`), naming the action on its button (KitCommon CM-S6).
  const confirmRef = useRef<ReturnType<typeof useConfirm> | null>(null)
  const frameFind = useRef<ReturnType<typeof useFrameFind> | null>(null)
  // What is on the pages (`usePageObjects`), for callbacks made before it is read.
  const objectsRef = useRef<{ comments: CommentItem[] }>({ comments: [] })
  const toggleFullRef = useRef<() => void>(() => undefined)
  // The editor frame's comments (its panel, the threads, the selected one), once the frame is drawn.
  const frameComments = useRef<CommentsController | null>(null)
  // The thread whose text is edited in place in the Comments panel (a double-click on its row).
  const [rowEditing, setRowEditing] = useState<string | null>(null)
  // Set while a double-click or Enter on a row is being handled: the frame's `onActivate` also
  // runs for a thread chosen in the panel (pressed, Previous, Next), which edits nothing.
  const activatingRow = useRef(false)
  // Whether the frame's find bar is open (it shows the matches on the pages while it is).
  const [finding, setFinding] = useState(false)
  // F4 puts the side panels away and brings them back; Shift+F4 the tool rail (session state).
  const [sideShown, setSideShown] = useState(true)
  const [railShown, setRailShown] = useState(true)
  /**
   * Opens `command`'s dialog with what is in front of the person, and what the document has for the fields a
   * person chooses from (`commandForms.ts`): with nothing to choose from there is no dialog, and it says so.
   */
  const openDialog = useCallback((command: KitCommand, values: Record<string, unknown> = {}, fixed?: Record<string, unknown>) => {
    askCount.current += 1
    const key = askCount.current
    const form = FORMS[command.id]
    const start = { ...commandDefaults(where.current)(command), ...form?.start }
    if (form?.everyPage) delete start.pages
    if (fixed) for (const name of Object.keys(fixed)) delete start[name]
    const open = (read: Pick<Asking, 'choices' | 'chosen' | 'note'> = {}, present: Record<string, unknown> = {}) => setAsking({ command, values: { ...start, ...present, ...values }, fixed, key, ...read })
    if (!form?.choose && !form?.present) {
      open()
      return
    }
    // Read where a failure is thrown, and told as one: the frame's `query` answers null for it, which reads as nothing there.
    const read = async (id: string, params: Record<string, unknown> = {}) => {
      const document = editor.session.doc
      if (!document) throw new Error('the document is not open')
      return JSON.parse(await document.execute(id, params)) as unknown
    }
    const say = { t, p: phrase }
    void (async () => {
      const choices: Record<string, Choice[]> = {}
      const chosen: Record<string, string> = {}
      let note: string | undefined
      for (const [name, choose] of Object.entries(form.choose ?? {})) {
        choices[name] = await choose.load(read, { page: where.current.current + 1 }, say)
        if (!choices[name].length && !choose.optional) {
          note = (await choose.otherwise?.(read, say)) ?? undefined
          if (note) continue
          toast('info', t(choose.none))
          return
        }
        // The one the caller names (a bookmark's menu, a field of the page), else the one there is now.
        const given = (choice: Choice) => Object.entries(choice.params).every(([param, value]) => JSON.stringify(values[param]) === JSON.stringify(value))
        const first = choices[name].findIndex(given)
        const now = first < 0 && choose.first ? choices[name].findIndex(await choose.first(read)) : first
        if (now >= 0) chosen[name] = String(now)
      }
      const present = (await form.present?.(read, fixed ?? {})) ?? {}
      // Another dialog was opened meanwhile.
      if (askCount.current === key) open({ choices, chosen, note }, present)
    })().catch((error: unknown) => editor.report(t('formNotRead'), error))
  }, [editor.session, editor.report, phrase, t])
  /** Runs an edit under the whole-document lease it needs; a refusal toasts and answers null. */
  const runLeased = useCallback(async (id: string, edit: () => Promise<string | null>, onRefuse?: (holder: string) => void) => {
    if (leases.available) return edit()
    const command = editor.byId.get(id)
    const scope = doc ? await doc.invoke<string>('leaseScope', id).catch(() => '') : ''
    const refuse = onRefuse ?? ((holder: string) => toast('info', t('rewriting', { name: holder || t('someone') })))
    return withRewriteLease(leases, scope, command?.mutates ?? true, edit, refuse)
  }, [doc, editor.byId, leases, t])
  // The params a New Comment started from the selection takes (`newCommentAt`); null while nothing
  // is chosen (no text selected, no press on a page).
  const newCommentAt = useRef<() => Record<string, unknown> | null>(() => null)
  const pendingNew = useRef<Record<string, unknown> | null>(null)
  // A New Comment with nothing chosen opens the panel's field at once without a place (plan 5.2 D5):
  // `placing` while that field is open, `placeless` while it still has no place (its Send is held);
  // each press on a page (`placeAsk`) or a selection made meanwhile gives it one.
  const [placing, setPlacing] = useState(false)
  const [placeless, setPlaceless] = useState(false)
  const placingRef = useRef(false)
  placingRef.current = placing
  const [placeAsk, setPlaceAsk] = useState(0)
  // Lets the selection go once a comment on it is posted (the selection stays marked while it is written).
  const clearSelectionRef = useRef<() => void>(() => undefined)
  const applyRef = useRef<(params: Record<string, unknown>) => Promise<void> | void>(() => undefined)
  const markRedactionRef = useRef<() => void>(() => undefined)
  const stepCommentRef = useRef<(command: string) => Promise<void>>(async () => undefined)
  const afterDelete = useCallback((command: string, params: Record<string, unknown> | undefined, result: string | null) => {
    // A reply named by `comment` (`comment:<its id>`) is not the thread (`thread:<id>`), whose first comment is `comment:<id>`.
    if (result == null || command !== 'comment.delete' || typeof params?.id !== 'string' || (params.comment && params.comment !== params.id.replace(/^thread:/, 'comment:'))) return
    if (chosenRef.current?.id === params.id) {
      chosenRef.current = null
      setChosen(null)
    }
    if (frameComments.current?.selected === params.id) frameComments.current.select(null)
  }, [])
  const commentWrite = useCallback(async (command: string, params: Record<string, unknown>, work: Promise<string | null>) => {
    const result = await work
    afterDelete(command, params, result)
    if (result != null && typeof params.id === 'string' && (command === 'comment.edit' || command === 'comment.move')) {
      await refreshThread(params.id)
    }
    return result
  }, [afterDelete, refreshThread])
  /**
   * The session the frame's shared parts run commands through: the engine's, except that a New
   * Comment the frame sends with no place goes on the selection the editor holds (the text
   * selected, as a highlight with the comment; else a note where the page was last pressed): an
   * anchor (CM-C3) cannot carry the highlight's quads.
   */
  const frameSession = useMemo(() => ({
    ...session,
    run: async (command: string, params: Record<string, unknown> = {}, damage?: RasterRect | null, options?: Parameters<typeof session.run>[3]) => {
      let given = params
      let onSelection = false
      if (command === 'comment.add' && !('kind' in params) && params.page === undefined && params.anchor === undefined) {
        // No place chosen: nothing is sent (the field's Send is held until there is one).
        const at = pendingNew.current ?? newCommentAt.current()
        if (!at) return null
        given = { ...at, ...params }
        pendingNew.current = null
        onSelection = given.kind === 'highlight'
      }
      const work = session.run(command, given, damage, options)
      // The Properties dialog reads its facts here.
      if (command === 'file.properties' && !params.set) return propertiesAnswer(await work, phrase)
      if (!command.startsWith('comment.') || !editor.byId.get(command)?.mutates) return work
      const result = await commentWrite(command, given, work)
      if (onSelection && result != null) clearSelectionRef.current()
      return result
    },
  }), [session, editor.byId, commentWrite, phrase])
  const leased = useMemo(
    () => {
      /** The chosen comment for a command that names one (`id`) and was given none. */
      const target = (id: string, params?: Record<string, unknown>) => {
        const item = chosenRef.current
        return COMMENT_COMMANDS.has(id) && item && !(params && 'id' in params) ? commentRef(item) : null
      }
      const ask = (id: string, values?: Record<string, unknown>) => {
        const command = editor.byId.get(id)
        if (!command) return
        // A command the frame opens itself (Find, Properties) opens it; a sticky note's own
        // parameters (More ▸ Sticky Note…) stay this editor's dialog.
        if (FRAME_OPENS.has(id) && id !== 'comment.add' && !(values && Object.keys(values).length)) {
          editor.ask(id)
          return
        }
        // A command the host or a read-only session refuses gets no dialog: running it says why.
        if (!editor.enabledByEngine(id)) {
          void editor.run(id, values ?? {})
          return
        }
        const fixed = target(id, values) ?? undefined
        openDialog(command, id === 'comment.edit' && fixed && !values ? { body: chosenRef.current?.contents ?? '' } : values, fixed)
      }
      return {
        ...editor,
        // The ribbon, the menus and the command palette hold what a person uses; an agent has every command.
        commands: editor.commands.filter((command) => !AGENT_COMMANDS.has(command.id)),
        session: frameSession,
        query: pageQuery,
        dialog: null,
        setDialog: (command: KitCommand | null, values?: Record<string, unknown>) => (command ? openDialog(command, values) : setAsking(null)),
        ask,
        // Commands that act on a comment wait for one to be chosen in the Comments panel.
        enabled: (id: string) => editor.enabled(id) && (!COMMENT_COMMANDS.has(id) || chosenRef.current != null),
        run: async (id: string, params?: Record<string, unknown>) => {
          const command = editor.byId.get(id)
          // A command the frame opens itself (Find, Properties, Print, New Comment) opens it.
          if (FRAME_OPENS.has(id) && !(params && Object.keys(params).length)) return editor.run(id)
          // Finding text is the find bar's; marking for redaction is done on the page.
          if (id === 'text.find' && !params) return editor.run('edit.find')
          if (id === 'redaction.mark' && !params && editor.enabledByEngine(id)) {
            markRedactionRef.current()
            return null
          }
          if (COMMENT_STEPS.has(id) && !params) {
            await stepCommentRef.current(id)
            return null
          }
          // Applying redactions removes what is under the marks: the person confirms it first.
          if (id === 'redaction.apply' && editor.enabledByEngine(id)) {
            void applyRef.current(params ?? {})
            return null
          }
          const fixed = target(id, params)
          // Editing the chosen comment asks what to change, starting from its text.
          if (fixed && id === 'comment.edit' && !params) {
            ask(id)
            return null
          }
          const given = fixed ? { ...fixed, ...params } : params
          // A command that needs values a person gives opens its dialog first.
          // (Files come from the host's picker, which the frame opens.)
          if (command && !takesFile(command) && (asksFirst(id, params) || (needsParams(command) && (!given || (fixed && !hasRequired(command, given)))))) {
            if (editor.enabledByEngine(id)) {
              openDialog(command, params ?? {}, fixed ?? undefined)
              return null
            }
          }
          try {
            // A command that writes an author is given the host's person (CM-C5).
            const values = { ...personOf(host, command), ...given }
            if (id.startsWith('comment.') && command?.mutates) {
              // A following pointer or agent command sees the completed page edit and its hit target together.
              const result = await editor.session.inOrder(() => runLeased(id, () => commentWrite(id, values, editor.run(id, values, { inOrder: true }))))
              if (result != null) frameComments.current?.refresh()
              return result
            }
            const result = await runLeased(id, () => (takesFile(command) && !given ? editor.run(id) : editor.run(id, values)))
            if (!params) tell(command, result)
            return result
          } finally {
            // A parameters dialog that ran (or failed) leaves the keyboard on the body: the pages take it.
            returnKeyboardLater()
          }
        },
        // A shortcut the SDK asks the engine about (Cmd+Z right after an edit) runs under its
        // lease too: an undo that crosses a rewrite takes the whole document's.
        runWhenEnabled: (id: string) =>
          editor.session.inOrder(async () => {
            const open = editor.session.doc
            if (!open) return null
            const off = await open.disabledCommands().catch(() => null)
            if (off == null || off.includes(id) || !editor.enabledByEngine(id)) return null
            return runLeased(id, () => editor.run(id, {}, { inOrder: true }))
          }),
      }
    },
    // `chosen`: the commands that act on a comment turn on and off with it.
    [editor, frameSession, pageQuery, commentWrite, openDialog, runLeased, tell, chosen],
  )
  /** The dialog's Run: the command runs under its lease; a failure stays in the dialog (it throws). */
  const runDialog = useCallback(async (command: KitCommand, params: Record<string, unknown>) => {
    let refused: string | null = null
    const result = await runLeased(command.id, () => editor.session.run(command.id, { ...personOf(host, command), ...params }), (holder) => { refused = t('rewriting', { name: holder || t('someone') }) }).catch((error: unknown) => {
      const known = refusalOf(error)
      throw known ? new Error(t(known.key, known.values)) : error
    })
    if (refused) throw new Error(refused)
    setAsking(null)
    tell(command, result)
  }, [editor.session, runLeased, t, tell])
  /** Puts the dialog away to point at the page for one field, keeping what is typed. */
  const askingRef = useRef(asking)
  askingRef.current = asking
  const startPick = useCallback((spec: PickSpec, texts: Record<string, string>, moreShown: boolean, on: number | null) => {
    const open = askingRef.current
    if (!open) return
    const next = { asking: { ...open, moreShown }, spec, texts, on, page: null, points: [] }
    pickingRef.current = next
    setAsking(null)
    setPicking(next)
    if (on != null && on !== where.current.current + 1) jumpRef.current(on - 1, null)
  }, [])
  /** Brings the dialog back: with what was picked in its field and its page in `page`, or as it was. */
  const endPick = useCallback((picked: { page: number; points: [number, number][] } | null) => {
    const open = pickingRef.current
    if (!open) return
    pickingRef.current = null
    setPicking(null)
    const texts = { ...open.texts }
    const schema = (open.asking.command.schema ?? {}) as Record<string, { type?: string }>
    const value = picked ? pickedValue(open.spec.kind, picked.points) : null
    if (picked && value) {
      texts[open.spec.key] = shownValue(schema[open.spec.key] ?? {}, value)
      if ('page' in schema && !(open.asking.fixed && 'page' in open.asking.fixed)) texts.page = String(picked.page)
    }
    askCount.current += 1
    setAsking({ ...open.asking, texts, focus: open.spec.key, key: askCount.current })
  }, [])
  // Warn once for each batch of changes lost when the file was rewritten.
  const dropped = useRef<{ doc: unknown; count: number }>({ doc: null, count: 0 })
  useEffect(() => {
    if (!doc) return
    let live = true
    doc.invoke<number>('kdmDropped').then((now) => {
      if (!live) return
      const seen = dropped.current.doc === doc ? dropped.current.count : 0
      dropped.current = { doc, count: now }
      const lost = newlyDropped(seen, now)
      if (lost > 0) toast('warning', t('droppedEdits', { count: String(lost) }))
    }).catch(() => undefined)
    return () => { live = false }
  }, [doc, session.change.revision, t])
  // Tell the person which characters a form or edit drew as "?".
  const undrawn = useRef<{ doc: unknown; edits: number }>({ doc: null, edits: 0 })
  useEffect(() => {
    if (!doc) return
    let live = true
    doc.invoke<string>('undrawn').then((answer) => {
      if (!live) return
      const now = readUndrawn(answer)
      // Opening a form can draw text before the first edit.
      const seen = undrawn.current.doc === doc ? undrawn.current.edits : -1
      undrawn.current = { doc, edits: now.edits }
      const characters = newlyUndrawn(seen, now)
      if (characters) toast('warning', t(now.edits ? 'undrawnCharacters' : 'undrawnFormCharacters', { characters }))
    }).catch(() => undefined)
    return () => { live = false }
  }, [doc, session.change.revision, t])
  const canvas = useRef<KitCanvasHandle>(null)
  /** The fit the view keeps (Cmd+0, Cmd+2, Fit), with the zoom and view size it came to. */
  const fitKept = useRef<{ to: 'page' | 'width'; zoom: number | null; width: number; height: number } | null>(null)
  const keepFitRef = useRef<(view: KitCanvasView) => void>(() => undefined)
  // The view as it was when a bar above the pages came or went: the form fields bar (`fieldsBar`),
  // which keeps the pages' place at the view's top, or the options bar (`optionsShown`), which keeps
  // them where they are on screen and keeps the zoom (`onScreen`).
  const barAnchor = useRef<{ x: number; y: number; zoom: number; height: number; at: number; onScreen: boolean } | null>(null)
  const lastView = useRef<KitCanvasView | null>(null)
  /** The open document and when it opened: its opening view is looked at for a fit. */
  const openedFit = useRef<{ doc: unknown; at: number; done: boolean }>({ doc: null, at: 0, done: false })
  // The view the person left this document at, read from the host as it opens (viewState.ts),
  // until the opening fit takes it: `undefined` while it is being read.
  const keptOpening = useRef<{ doc: unknown; view: KeptView | null } | null>(null)
  useEngineBackdrop(doc, canvas)
  const viewMemory = useRef<RasterView | null>(null)
  const region = useRef<HTMLDivElement>(null)
  const [zoom, setZoom] = useState(1)
  const [tab, setTab] = useState('home')
  // The tool on the pages, session state like the view: the page layer (Select), the
  // hand, or a comment tool; each comment tool's look; whether a one-shot tool stays on.
  const [toolId, setToolId] = useState<ToolId>('select')
  const toolRef = useRef(toolId)
  toolRef.current = toolId
  const [styles, setStyles] = useState<Record<ToolId, ToolStyle>>(DEFAULT_STYLES)
  const stylesRef = useRef(styles)
  stylesRef.current = styles
  const [keepTool, setKeepTool] = useState(false)
  // Fill & Sign (the Forms tab): text, a check or a cross put where the page is clicked.
  // Or boxes marked for redaction, a drag each (Protect ▸ Mark for redaction).
  const [fillMark, setFillMark] = useState<FillMark | 'redact' | null>(null)
  const keepRef = useRef(keepTool)
  keepRef.current = keepTool
  // The opacity and width of comments this session made or changed (comment.list answers neither).
  const knownStyles = useRef(new Map<string, { opacity?: number; width?: number }>())
  // Every match of the query, marked faintly on the pages in view.
  const [foundMatches, setFoundMatches] = useState<{ doc: unknown; revision: string; matches: Match[] } | null>(null)
  // The canvas's view and size: the search and selection highlights and the scrollbars follow it.
  const [canvasView, setCanvasView] = useState<KitCanvasView | null>(null)
  const viewportId = useId()
  const [searchMatch, setSearchMatch] = useState<{ doc: typeof doc; revision: string; match: Match } | null>(null)
  // A match chosen in the search panel, marked while the find bar is closed.
  const [panelMatch, setPanelMatch] = useState<{ doc: typeof doc; revision: number; match: Match } | null>(null)
  const [searchAsk, setSearchAsk] = useState<{ ask: number; seed: string }>({ ask: 0, seed: '' })
  // The find bar's matches stay while the pages keep their places (a comment added keeps them; a
  // page edit moves them, and the bar's next step searches again).
  const pagesKey = useMemo(() => JSON.stringify((state?.pages ?? []).map((item) => [item.area.x0, item.area.y0, item.area.x1, item.area.y1, item.area.turns])), [state?.pages])
  const selectedMatch = finding && searchMatch?.doc === doc && searchMatch.revision === pagesKey
    ? searchMatch.match
    : !finding && panelMatch?.doc === doc && panelMatch.revision === session.change.revision ? panelMatch.match : null
  const allMatches = finding && foundMatches?.doc === doc && foundMatches.revision === pagesKey ? foundMatches.matches : null
  const pages = state?.pages ?? []
  const pagesRef = useRef(pages)
  pagesRef.current = pages
  const pathRef = useRef(session.path)
  pathRef.current = session.path
  // The person's view of this document as the host keeps it (viewState.ts): read as it opens and
  // shown by the opening fit (or at once, when it arrives after the fit, before anything moved).
  const viewKeeper = useRef<{ moved: () => void }>({ moved: () => undefined })
  const keeper = usePdfViewState({
    host,
    doc,
    page: current,
    pages: state ? pages.length : null,
    camera: () => {
      const view = canvas.current?.view()
      return view ? { x: view.x, y: view.y, zoom: view.zoom } : null
    },
    restore: (view) => {
      // The opening fit waited for it (keepFit): it runs now, with the kept view to show.
      keptOpening.current = { doc, view }
      if (openedFit.current.doc === doc && !openedFit.current.done) openedFit.current.at = performance.now()
      const shown = canvas.current?.view()
      if (shown) keepFitRef.current(shown)
    },
  })
  viewKeeper.current = keeper
  keptViewState.current = keeper.current
  // The side panel shown (session state), and the one a document asks to open with (/PageMode).
  const [panel, setPanel] = useState<Panel>('pages')
  const panelFor = useRef<unknown>(null)
  useEffect(() => {
    if (!doc || !state || panelFor.current === doc) return
    panelFor.current = doc
    if (state.navigation === 'bookmarks') setPanel('bookmarks')
    else if (state.navigation === 'pages') setPanel('pages')
  }, [doc, state])
  // The pages selected in the thumbnails, for this document and page count: a change of
  // either lets them go. With none selected the current page is the one page commands act on.
  const [pageSelection, setPageSelection] = useState<{ doc: unknown; count: number; pages: number[] }>({ doc: null, count: 0, pages: [] })
  const selectedPages = pageSelection.doc === doc && pageSelection.count === pages.length ? pageSelection.pages : NO_PAGES
  const selectPages = useCallback((list: number[]) => setPageSelection({ doc, count: pages.length, pages: list }), [doc, pages.length])
  const pageTargetList = pageTargets(selectedPages, current)
  // A new bookmark asked for (Cmd+B, a menu, the Pages tab): the Bookmarks panel writes its title.
  const [bookmarkDraft, setBookmarkDraft] = useState<BookmarkDraft | null>(null)
  const draftCount = useRef(0)
  const newBookmark = (page?: number) => {
    setPanel('bookmarks')
    draftCount.current += 1
    setBookmarkDraft({ key: draftCount.current, parent: null, ...(page != null ? { page } : {}) })
  }
  // The page layout: its rows, and a row at a time, the current row is where the
  // pages stop scrolling.
  const layout = state?.layout ?? DEFAULT_LAYOUT
  const rows = useMemo(() => rowsOf(state?.pages ?? []), [state?.pages])
  const rowOfCurrent = rowIndexOf(rows, current)
  const panBounds = useMemo(
    () => rowPanBounds(state?.pages ?? [], rows, rows[rowOfCurrent]?.[0] ?? 0, layout) ?? pagesPanBounds((state?.pages ?? []).map((page) => page.area)),
    [state?.pages, rows, rowOfCurrent, layout.continuous, layout.spread, layout.gaps],
  )
  // What the event handlers outside React's render read.
  const live = useRef({ layout, rows, pages: state?.pages ?? [], current })
  live.current = { layout, rows, pages: state?.pages ?? [], current }
  const selectText = useCallback(async (request: SelectionRequest) => doc ? selectionOf(JSON.parse(await doc.execute('text.select', request))) : null, [doc])
  const selection = useTextSelection({ document: doc, revision: host.init.capabilities.includes('live-editing') ? 0 : session.change.revision, pages, execute: selectText, t,
    onStart: (at) => {
      // A press on the pages (a drag on the text too) keeps the find bar and its current match:
      // the next match is a Cmd+G away.
      setChosen(null)
      where.current.click = at
      // The panel's field waits for a place: this press gives it one.
      if (placingRef.current) setPlaceAsk((asked) => asked + 1)
    },
  })
  // While the panel's field opened without a place is open, a press on a page or a selection gives
  // it its place: the field is opened again on it (its label and quote; what was typed stays) and
  // takes the keyboard back.
  const placeSeen = useRef({ asked: placeAsk, text: '' })
  const selectedText = selection.selected?.text ?? ''
  useEffect(() => {
    const seen = placeSeen.current
    placeSeen.current = { asked: placeAsk, text: selectedText }
    if (!placing || (seen.asked === placeAsk && (seen.text === selectedText || !selectedText))) return
    const comments = frameComments.current
    if (!comments) return
    void Promise.resolve(comments.startNew()).then(() => {
      window.setTimeout(() => document.querySelector<HTMLTextAreaElement>(`${NEW_THREAD} textarea`)?.focus(), 0)
    })
  }, [placeAsk, selectedText, placing])
  // A parameters dialog starts from what is in front of the person (`commandDefaults`).
  const bounds = selectionBounds(selection.selected)
  where.current.current = current
  where.current.pages = selectedPages.length ? selectedPages.map((index) => index + 1) : undefined
  where.current.selection = bounds && selection.selected ? { ...bounds, text: selection.selected.text } : null
  // A new document starts with no comment chosen and no press remembered.
  useEffect(() => {
    setChosen(null)
    where.current.click = null
  }, [doc])
  /**
   * Marks the selection (each page of it), else the find bar's current match, as a highlight,
   * underline or strikethrough at once; answers whether there was anything to mark.
   */
  const mark = (type: MarkupType, contents?: string) => {
    const runs = selection.selected?.text ? selectionRuns(selection.selected) : matchRuns(selectedMatch)
    if (!runs.length) return false
    selection.clear()
    void markRuns(type, runs, contents)
    return true
  }
  /**
   * Marks the selected text for redaction: one `redaction.mark` over its lines on each
   * page it has lines on; the marks show outlined on the page until Protect's Apply redactions.
   */
  const redactSelection = () => {
    const runs = selectionRuns(selection.selected)
    if (!runs.length) return
    selection.clear()
    void (async () => {
      const done = await runAsOneStep(runs.map((run) => ({ command: 'redaction.mark', params: { page: run.page, quads: run.quads } })))
      if (done != null) toast('info', t('redactMarked'))
    })()
  }
  /**
   * Runs `steps` as one undo step (one command alone, else `edit.batch`: all or nothing); answers
   * the last step's result as the command alone answers it.
   */
  const runAsOneStep = async (steps: ReadonlyArray<{ command: string; params: Record<string, unknown> }>) => {
    if (!steps.length) return null
    if (steps.length === 1) return leased.run(steps[0].command, steps[0].params)
    const done = await leased.run('edit.batch', { steps })
    if (done == null) return null
    const answered = (JSON.parse(done) as { steps?: unknown[] }).steps ?? []
    return answered.length ? JSON.stringify(answered[answered.length - 1]) : null
  }
  /** One markup comment per run (a page each), in its tool's look, as one undo step; answers the last one's result. */
  const markRuns = async (type: MarkupType, runs: readonly MarkupRun[], body?: string) =>
    runAsOneStep(runs.map((run) => ({ command: 'comment.add', params: { kind: type, page: run.page, quads: run.quads, ...(body ? { body } : {}), ...styleParams(type, stylesRef.current[type]) } })))
  // The selection's bar shows once the drag is let go, until Copy puts it away.
  const [barHidden, setBarHidden] = useState<unknown>(null)
  // The thread shown beside its mark on the page (its id): the markup's own bar keeps out of its way.
  const [threadBeside, setThreadBeside] = useState<string | null>(null)
  // The comment field beside the selection is open (its Add comment, or New Comment with text selected).
  const [composing, setComposing] = useState(false)
  useEffect(() => setComposing(false), [selection.selected])
  const showBar = !!selection.selected?.text && !selection.dragging && barHidden !== selection.selected && toolId === 'select' && !picking && !fillMark

  // The current page of a view: the one in its middle.
  const pageOf = useCallback(
    (view: KitCanvasView, previous: number) => {
      const height = (region.current?.clientHeight ?? window.innerHeight) / view.zoom
      const middle = view.y + height / 2
      // The row in the middle of the view: the current page stays when it is in it, else its first.
      let row = 0
      rows.forEach((pagesOfRow, index) => {
        const box = rowBox(pages, pagesOfRow)
        if (box && box.y0 <= middle) row = index
      })
      const inRow = rows[row] ?? [0]
      return inRow.includes(previous) ? previous : inRow[0] ?? 0
    },
    [pages, rows],
  )
  const follow = useCallback(
    (drawn: KitCanvasView) => {
      setZoom(drawn.zoom)
      setCanvasView((previous) => previous?.x === drawn.x && previous.y === drawn.y && previous.zoom === drawn.zoom && previous.width === drawn.width && previous.height === drawn.height ? previous : { x: drawn.x, y: drawn.y, zoom: drawn.zoom, width: drawn.width, height: drawn.height })
      // What lies over the pages goes with what is drawn. The person is where the canvas was last asked to go: after a jump
      // past what is drawn it keeps the place left on screen until the new one is, and a render that was under way (the
      // margin round a view that came to rest) tells of that place once more.
      const view = canvas.current?.view() ?? drawn
      setCurrent((previous) => pageOf(view, previous))
      // The view the person is at, kept for the next time the document opens.
      viewKeeper.current.moved()
      // A bar above the pages has come or gone: `keepPlaceForBar` puts the pages back once the
      // canvas has taken its new size. A render that lands before that tells of the new height with
      // the pages not moved yet: pages put back now would be moved again by the canvas.
      const anchor = barAnchor.current
      if (anchor && performance.now() - anchor.at >= 1500) barAnchor.current = null
      else if (anchor && view.height !== anchor.height) return
      lastView.current = view
      keepFitRef.current(view)
    },
    [pageOf],
  )
  /** Puts a place at the view's top left: the current page is the one there at once, though it is drawn a moment later. */
  const panTo = (x: number, y: number) => {
    canvas.current?.panTo(x, y)
    const view = canvas.current?.view()
    if (view) setCurrent((previous) => pageOf(view, previous))
  }

  // A bar above the pages made the view shorter or taller: the canvas kept its middle (or refitted
  // a fitted area), which moved the pages by half the bar. They stay where they were instead: the
  // fields bar keeps the place at the view's top; the options bar, which comes and goes with a
  // click on the pages, keeps every point of the pages where it was on screen, at the same zoom
  // (a fit kept takes the new view size as its own, so it is not fitted again for the bar).
  // The options bar measures from the view just before the new size, so a jump made as it came
  // (choosing a comment in the Comments panel goes to its page) is kept; a view that moved further
  // than the bar's size could move it (a jump the canvas told of only now) is left as it is.
  const keepPlaceForBar = () => {
    const anchor = barAnchor.current
    const view = canvas.current?.view()
    if (!anchor || !view || view.height === anchor.height) return
    barAnchor.current = null
    const previous = lastView.current
    lastView.current = view
    const base = anchor.onScreen && previous && previous.height === anchor.height ? previous : anchor
    const y = anchor.onScreen ? base.y + (anchor.height - view.height) / base.zoom : base.y
    const reach = 2 * Math.abs(anchor.height - view.height) + 8
    const zoom = Math.min(view.zoom, base.zoom)
    const movedElsewhere = anchor.onScreen && (Math.abs(view.x - base.x) * zoom > reach || Math.abs(view.y - base.y) * zoom > reach)
    if (!movedElsewhere) {
      if (anchor.onScreen) {
        const kept = fitKept.current
        if (kept && kept.zoom != null) Object.assign(kept, { zoom: base.zoom, width: view.width, height: view.height })
        if (view.zoom !== base.zoom) canvas.current?.zoomTo(base.zoom)
      }
      if (view.x !== base.x || view.y !== y || (anchor.onScreen && view.zoom !== base.zoom)) {
        canvas.current?.panTo(base.x, y)
        return
      }
    }
    keepFitRef.current(view)
  }
  const keepPlaceRef = useRef(keepPlaceForBar)
  keepPlaceRef.current = keepPlaceForBar
  // Heard after the canvas hears of its size, in the same frame (observers are told in the order
  // they were made, and the canvas makes its own first, again for each document), so nothing is
  // drawn in between.
  const sizeWatch = useRef<{ doc: unknown; element: Element; observer: ResizeObserver } | null>(null)
  useEffect(() => {
    const element = region.current?.querySelector('[data-testid="kit-canvas"]') ?? null
    const watch = sizeWatch.current
    if (watch?.element === element && watch?.doc === doc) return
    watch?.observer.disconnect()
    sizeWatch.current = null
    if (!element) return
    const observer = new ResizeObserver(() => keepPlaceRef.current())
    observer.observe(element)
    sizeWatch.current = { doc, element, observer }
  })
  useEffect(() => () => {
    sizeWatch.current?.observer.disconnect()
    sizeWatch.current = null
  }, [])

  /** Goes to a page at the current zoom, its top a little below the view's top. */
  const goTo = useCallback(
    (index: number, rect: number[] | null = null) => {
      const page = pages[Math.max(0, Math.min(pages.length - 1, index))]
      const view = viewMemory.current
      if (!page) return
      if (!view) {
        canvas.current?.show(pageWidthArea(page.area)!)
        return
      }
      const to = Math.max(0, Math.min(pages.length - 1, index))
      // A row at a time, another row is shown once it is the current one (where scrolling stops),
      // fitted again when a fit is kept.
      const now = live.current
      if (!now.layout.continuous && rowIndexOf(now.rows, to) !== rowIndexOf(now.rows, now.current)) {
        setCurrent(to)
        setTurnTo({ index: to, rect })
        return
      }
      const target = searchPanTarget(page.area, rect, view, { width: region.current?.clientWidth ?? window.innerWidth, height: region.current?.clientHeight ?? window.innerHeight })
      canvas.current?.panTo(target.x, target.y)
      // A bar that comes with the jump (choosing a comment shows the options bar) keeps the place
      // jumped to, even when the canvas tells of its new size before it tells of the jump.
      lastView.current = canvas.current?.view() ?? lastView.current
      setCurrent(to)
    },
    [pages],
  )
  // The row a page at a time turned to: once its bounds are the canvas's, fitted again or shown from the top.
  const [turnTo, setTurnTo] = useState<{ index: number; rect: number[] | null } | null>(null)
  useEffect(() => {
    if (!turnTo) return
    setTurnTo(null)
    if (readingRef.current) {
      showWholePage(turnTo.index)
      return
    }
    const kept = fitKept.current
    if (kept) {
      zoomTo(kept.to)
      return
    }
    const page = pages[turnTo.index]
    const view = canvas.current?.view()
    if (!page || !view) return
    const target = searchPanTarget(page.area, turnTo.rect, view, { width: region.current?.clientWidth ?? window.innerWidth, height: region.current?.clientHeight ?? window.innerHeight })
    canvas.current?.panTo(target.x, target.y)
  }, [turnTo, panBounds])
  /**
   * Sets the page layout (`view.setLayout`): the file stays as it
   * was, the current page stays in view, and a fit the view keeps fits the new layout.
   */
  const setLayout = (change: LayoutChange) => {
    const before = state?.pages
    const page = current
    void editor.session.run('view.setLayout', change, null, { reads: true }).then((done) => {
      if (done != null) setPendingPage({ index: page, before, refit: true })
    })
    focusPages()
  }

  // The person's history, read after every change: the Undo and Redo buttons name their steps, and
  // an undo or redo that changed one page out of view brings it into view (page moves, inserts and
  // deletes show in the thumbnails and move no view).
  const [steps, setSteps] = useState<UndoHistory | null>(null)
  historyRef.current = steps
  useEffect(() => {
    if (!doc) return undefined
    let live = true
    doc.invoke<string>('history').then((text) => {
      if (live) setSteps(JSON.parse(text) as UndoHistory)
    }).catch(() => undefined)
    return () => { live = false }
  }, [doc, session.change.revision])
  const seenStep = useRef<{ doc: unknown; serial: number } | null>(null)
  useEffect(() => {
    if (!doc || !steps) return
    const serial = steps.last?.serial ?? 0
    const seen = seenStep.current?.doc === doc ? seenStep.current.serial : 0
    seenStep.current = { doc, serial }
    if (!steps.last || serial === seen) return
    const changed = steps.last.pages.filter((index) => index >= 0 && index < pages.length)
    const view = canvas.current?.view()
    if (!changed.length || !view) return
    const [x0, y0] = [view.x, view.y]
    const [x1, y1] = [x0 + view.width / view.zoom, y0 + view.height / view.zoom]
    const inView = changed.some((index) => {
      const area = pages[index]?.area
      return !!area && area.x0 < x1 && area.x1 > x0 && area.y0 < y1 && area.y1 > y0
    })
    if (!inView) goTo(changed[0])
  }, [doc, steps, pages, goTo])

  // The page to show once a page edit has been read back (a move or a delete changes which page
  // is where): the page that was current follows its page.
  // `refit`: the view was turned (view.rotate): a fit the view keeps fits the turned pages again.
  // `whole`: the show started on a page at a time: that page whole in view. `zoom`: the show ended:
  // the zoom from before, then the page.
  const [pendingPage, setPendingPage] = useState<{ index: number; before: unknown; refit?: boolean; whole?: boolean; zoom?: number } | null>(null)
  useEffect(() => {
    if (!pendingPage || state?.pages === pendingPage.before) return
    setPendingPage(null)
    const kept = fitKept.current
    if (pendingPage.whole) {
      showWholePage(pendingPage.index)
      return
    }
    if (pendingPage.zoom != null) {
      const { zoom: to, index } = pendingPage
      requestAnimationFrame(() => requestAnimationFrame(() => {
        canvas.current?.zoomTo(to)
        goTo(index)
      }))
      return
    }
    if (pendingPage.refit && kept) zoomTo(kept.to)
    else goTo(pendingPage.index)
    // zoomTo is this render's (it reads the new pages).
  }, [pendingPage, state?.pages, goTo])
  /**
   * Turns the view a quarter, clockwise (90) or back (-90): the file stays as it was (not unsaved, no undo step), the current page stays in
   * view, and a fit the view keeps fits the turned pages.
   */
  const rotateView = (angle: 90 | -90) => {
    const before = state?.pages
    const page = current
    void editor.session.run('view.rotate', { angle }, null, { reads: true }).then((done) => {
      if (done != null) setPendingPage({ index: page, before, refit: true })
    })
    focusPages()
  }
  const pageActions: PageActions = {
    hold: list => holdPages(host, doc, list.map(index => index + 1)),
    rotate: (list, degrees) => void leased.run('page.rotate', { pages: list.map((index) => index + 1), degrees }),
    remove: (list) => {
      if (!list.length || list.length >= pages.length) return
      const before = state?.pages
      const next = currentAfterDelete(current, list, pages.length)
      void leased.run('page.delete', { pages: list.map((index) => index + 1) }).then((done) => {
        if (done != null && next !== current) setPendingPage({ index: next, before })
      })
    },
    insertAfter: (page) => void leased.run('page.insertBlank', { at: page + 2 }),
    duplicate: (list) => void leased.run('page.duplicate', { pages: list.map((index) => index + 1) }),
    move: (list, gap) => {
      const count = pages.length
      const params = moveParams(list, gap, count)
      if (!params) return
      const order = orderAfterDrop(list, gap, count)
      const before = state?.pages
      const was = current
      return leased.run('page.move', params).then((done) => {
        if (done == null) return
        // The moved pages stay selected where they went; the current page follows its page.
        setPageSelection({ doc, count, pages: params.pages.map((page) => placeAfterMove(order, page - 1)).sort((a, b) => a - b) })
        const next = placeAfterMove(order, was)
        if (next !== was) setPendingPage({ index: next, before })
      })
    },
  }

  // A match the person asked for (a new query, Next, Previous) is brought into view; one a
  // document change only refreshed (an edit while the find bar is open) leaves the view alone.
  // A jump that keeps the view in the history (`jump`, set once it is made).
  const jumpRef = useRef<(index: number, rect: number[] | null) => void>(() => undefined)
  const showMatch = useCallback((match: Match | null, jump: boolean) => {
    if (match && jump) selection.clear()
    setSearchMatch(match ? { doc, revision: pagesKey, match } : null)
    if (match && jump) jumpRef.current(match.page - 1, match.rects[0] ?? null)
  }, [doc, pagesKey, selection.clear])

  /** Shows `kept`, the view the person left the document at; answers whether it changed `view`. */
  function showKept(kept: KeptView, view: KitCanvasView): boolean {
    // The page comes back whole at the zoom it was left at (the camera's place on it follows from
    // the layout, which a window of another size changes).
    const zoom = kept.camera?.zoom ?? view.zoom
    if (kept.page === 0 && Math.abs(zoom - view.zoom) <= view.zoom * 0.01) return false
    fitKept.current = null
    canvas.current?.zoomTo(clampZoom(zoom))
    requestAnimationFrame(() => {
      // A bar that came while the document opened keeps the place from before, not this page.
      barAnchor.current = null
      goTo(kept.page)
      // A bar that comes before the canvas tells of the jump keeps this place.
      lastView.current = canvas.current?.view() ?? lastView.current
    })
    return true
  }
  const zoomTo = (to: Fit, { keepPlace = false } = {}) => {
    const page = pages[current]?.area
    fitKept.current = to === 'actual' ? null : { to, zoom: null, width: 0, height: 0 }
    const row = layout.continuous ? null : rowBox(pages, rows[rowOfCurrent])
    if (to === 'actual') canvas.current?.zoomTo(1)
    else if (row) {
      // A row at a time, the fits fit the row in view: its width and 24 pt each side, or
      // the whole row and 16 pt round it.
      const handle = canvas.current
      const view = handle?.view()
      if (!handle || !view || !(view.width > 0)) return
      if (to === 'width') {
        handle.zoomTo(clampZoom(view.width / (row.x1 - row.x0 + 48)))
        handle.panTo(row.x0 - 24, keepPlace ? view.y : row.y0 - 24)
      } else handle.show({ x0: row.x0 - 16, y0: row.y0 - 16, x1: row.x1 + 16, y1: row.y1 + 16 })
    } else if (page && to === 'width') {
      // In continuous pages the widest page and a 24 pt margin each side fill
      // the view's width, whatever its height, so the zoom holds still while narrower or wider
      // pages scroll past; the current page's top (and its margin) at the view's top, or, when the
      // view changed size, the place in view kept.
      const handle = canvas.current
      const view = handle?.view()
      const extent = pagesExtent(pages.map((item) => item.area))
      if (!handle || !view || !(view.width > 0) || !extent) return
      handle.zoomTo(clampZoom(view.width / (extent.width + 48)))
      handle.panTo(extent.x0 - 24, keepPlace ? view.y : page.y0 - 24)
    } else if (page) {
      // Fit Page fits the largest page box of the document, from the current page's top.
      canvas.current?.show(largestPageArea(pages.map((item) => item.area), page)!)
    }
    // The zoom the fit came to, once the canvas has drawn it: another zoom ends the fit.
    requestAnimationFrame(() => requestAnimationFrame(() => {
      const kept = fitKept.current
      const view = canvas.current?.view()
      if (kept && kept.zoom == null && view) Object.assign(kept, { zoom: view.zoom, width: view.width, height: view.height })
    }))
  }
  // A fit stays while the view changes size: the window, a panel, the tool bar. It ends
  // with any other zoom (the keys, the status bar, the wheel, a pinch).
  const keepFit = (view: KitCanvasView) => {
    const first = pages[0]?.area
    if (openedFit.current.doc !== doc) openedFit.current = { doc, at: performance.now(), done: false }
    const extent = pagesExtent(pages.map((item) => item.area))
    // With a host that keeps the person's view, the opening fit waits until it is read.
    if (host.files.viewState !== undefined && keptOpening.current?.doc !== doc && !openedFit.current.done) return
    if (!fitKept.current && first && extent && !openedFit.current.done && performance.now() - openedFit.current.at < 2000) {
      // A document opens with its largest page box whole in view (Fit Page):
      // that fit is kept too, unless the view it opened at is another (one kept from before a newer
      // version replaced it). The frame can still be settling (Linux WebKit's view changed width
      // after the fit): a view near the fit is fitted again now.
      const fit = clampZoom(Math.min((view.width - 64) / (extent.width + 32), (view.height - 64) / (extent.height + 32)))
      const off = Math.abs(view.zoom - fit) / fit
      if (off <= 0.1) {
        openedFit.current.done = true
        // A document opened before goes back to the view the person left it at.
        const left = keptOpening.current?.doc === doc ? keptOpening.current.view : null
        if (left && showKept(left, view)) return
      }
      if (off <= 0.005) fitKept.current = { to: 'page', zoom: view.zoom, width: view.width, height: view.height }
      else if (off <= 0.1) zoomTo('page', { keepPlace: true })
      return
    }
    const kept = fitKept.current
    if (!kept || kept.zoom == null || readingRef.current) return
    const resized = view.width !== kept.width || (kept.to === 'page' && view.height !== kept.height)
    if (resized) zoomTo(kept.to, { keepPlace: true })
    else if (Math.abs(view.zoom - kept.zoom) > kept.zoom * 1e-4) fitKept.current = null
  }
  keepFitRef.current = keepFit
  const setZoomLevel = (value: number) => canvas.current?.zoomTo(clampZoom(value))
  /** Cmd+0 and Fit: the current page whole in view. */
  const fitPage = () => zoomTo('page')

  // Full screen (Cmd+L, the Zoom group's button): the pages over the whole editor with the page
  // whole in view, the arrows turning a page at a time, and the browser's full screen where the host
  // allows it; leaving goes back to the zoom from before, at the page reached. `playing` is the show
  // (Cmd+L), `reading` reading full screen (the status bar's button).
  const [fullScreen, setFullScreen] = useState<'reading' | 'playing' | null>(null)
  const fullShown = useRef(false)
  const leaveFullScreen = () => setFullScreen(null)
  const [reading, setReading] = useState(false)
  const readingRef = useRef(false)
  const beforeFocus = useRef<number | null>(null)
  const fullByUs = useRef(false)
  // Playing as slides: the layout from before (a page at a time while it plays),
  // the show's ink, its pen and colour, the magnifier, and its right-click menu.
  const beforePlay = useRef<PageLayout | null>(null)
  const beforeBlack = useRef<string | null>(null)
  const [playInk, setPlayInk] = useState<PlayStroke[]>([])
  const [playPen, setPlayPen] = useState<PlayPen>('none')
  const [playColor, setPlayColor] = useState(PLAY_INK[0])
  const [magnifier, setMagnifier] = useState(false)
  const [playMenu, setPlayMenu] = useState<ContextMenuPoint | null>(null)
  // Reading full screen (the status bar's button): continuous pages, the chrome away, a small
  // bar to zoom and leave; the zoom from before comes back.
  const [readFull, setReadFull] = useState(false)
  const readFullRef = useRef(false)
  const showWholePage = (index: number) => {
    const target = Math.max(0, Math.min(pages.length - 1, index))
    const area = pages[target]?.area
    if (!area) return
    canvas.current?.show(wholePageArea(area)!)
    setCurrent(target)
  }
  /**
   * The show starts: on black, a page at a time (the layout from before kept for leaving),
   * the page whole in view, the zoom from before kept for leaving.
   */
  const startReading = () => {
    readingRef.current = true
    setReading(true)
    // Played from reading full screen: the show takes its place, the zoom from before kept.
    readFullRef.current = false
    setReadFull(false)
    beforeFocus.current ??= canvas.current?.view()?.zoom ?? null
    // Black round the page: the canvas's own colour and the engine's pasteboard both follow the
    // root's --kit-canvas (useEngineBackdrop), given back as it was when the show ends.
    const root = document.documentElement
    beforeBlack.current = root.style.getPropertyValue('--kit-canvas')
    root.style.setProperty('--kit-canvas', '#000000')
    if (layout.continuous || layout.spread !== 'single') {
      beforePlay.current = layout
      const before = state?.pages
      const page = current
      void editor.session.run('view.setLayout', { spread: 'single', continuous: false }, null, { reads: true }).then((done) => {
        if (done != null) setPendingPage({ index: page, before, whole: true })
      })
    } else showWholePage(current)
  }
  /** Reading full screen starts: the pages fit again, continuous as they are. */
  const startReadFull = () => {
    readFullRef.current = true
    setReadFull(true)
    beforeFocus.current = canvas.current?.view()?.zoom ?? null
    requestAnimationFrame(() => requestAnimationFrame(() => zoomTo('page', { keepPlace: true })))
  }
  const focusChanged = (on: boolean) => {
    if (on) {
      if (readingRef.current) startReading()
      else if (readFullRef.current) startReadFull()
      return
    }
    const was = readingRef.current || readFullRef.current
    const played = readingRef.current
    readingRef.current = false
    readFullRef.current = false
    setReading(false)
    setReadFull(false)
    setPlayInk([])
    setPlayPen('none')
    setMagnifier(false)
    setPlayMenu(null)
    setLoupeAt(null)
    if (fullByUs.current && document.fullscreenElement) void document.exitFullscreen?.().catch(() => undefined)
    fullByUs.current = false
    const zoom = beforeFocus.current
    beforeFocus.current = null
    if (played && beforeBlack.current != null) {
      const root = document.documentElement
      if (beforeBlack.current) root.style.setProperty('--kit-canvas', beforeBlack.current)
      else root.style.removeProperty('--kit-canvas')
      beforeBlack.current = null
    }
    if (!was || zoom == null) return
    const page = current
    const restore = played ? beforePlay.current : null
    beforePlay.current = null
    if (restore) {
      // The layout from before, then the zoom, at the page reached.
      const before = state?.pages
      void editor.session.run('view.setLayout', restore, null, { reads: true }).then((done) => {
        if (done != null) setPendingPage({ index: page, before, zoom })
      })
      return
    }
    // After the frame has laid its chrome out again.
    requestAnimationFrame(() => requestAnimationFrame(() => {
      canvas.current?.zoomTo(zoom)
      goTo(page)
    }))
  }
  /** Asks the browser for its full screen too, where the host allows it. */
  const browserFullScreen = () => {
    const root = document.documentElement
    if (document.fullscreenEnabled && !document.fullscreenElement && root.requestFullscreen) {
      root.requestFullscreen().then(() => { fullByUs.current = true }, () => undefined)
    }
  }
  /**
   * The status bar's Full Screen: reading full screen, over the whole editor window but not the
   * browser's own full screen: WebKit leaves that on any Escape without telling the page, and
   * Escape here first cancels what the page holds (a selection), then leaves.
   */
  const toggleReadFull = () => {
    if (fullScreen) {
      leaveFullScreen()
      return
    }
    readFullRef.current = true
    setFullScreen('reading')
  }
  const toggleFullScreen = () => {
    if (fullScreen && readingRef.current) {
      leaveFullScreen()
      return
    }
    if (fullScreen) {
      startReading()
      setFullScreen('playing')
    } else {
      readingRef.current = true
      setFullScreen('playing')
    }
    browserFullScreen()
  }
  // The frame's find bar is put away while full screen and comes back after it: with full screen
  // itself, before the browser draws, so full screen is never drawn with the bar.
  const findBefore = useRef(false)
  useLayoutEffect(() => {
    const on = fullScreen != null
    if (fullShown.current === on) return
    const find = frameFind.current
    if (on) {
      findBefore.current = !!find?.open
      if (find?.open) find.close()
    } else if (findBefore.current) {
      findBefore.current = false
      find?.show()
    }
  }, [fullScreen])
  // Full screen begun or ended, once the pages have their new size.
  useEffect(() => {
    const on = fullScreen != null
    if (fullShown.current === on) return
    fullShown.current = on
    focusChanged(on)
    // focusChanged is this render's (it reads the pages and the layout now).
  }, [fullScreen])
  toggleFullRef.current = toggleFullScreen
  // The browser's full screen left (its own Escape): the editor's full screen goes with it.
  useEffect(() => {
    const left = () => {
      if (document.fullscreenElement || !fullByUs.current) return
      fullByUs.current = false
      setFullScreen(null)
    }
    document.addEventListener('fullscreenchange', left)
    return () => document.removeEventListener('fullscreenchange', left)
  }, [])

  // The keyboard is the pages' as soon as a document opens, before anything is clicked.
  const focusedDoc = useRef<unknown>(null)
  const ready = !!state
  useEffect(() => {
    if (!doc || !ready || focusedDoc.current === doc) return
    if (keyboardLost() && focusPages()) focusedDoc.current = doc
  }, [doc, ready])
  // A parameters dialog closed with Escape or Cancel gives the keyboard back too.
  const dialogOpen = !!asking
  const wasDialogOpen = useRef(false)
  useEffect(() => {
    if (wasDialogOpen.current && !dialogOpen) returnKeyboardLater()
    wasDialogOpen.current = dialogOpen
  }, [dialogOpen])

  // A mouse wheel's notch with Cmd (Ctrl) zooms one step around the pointer; a trackpad's small
  // steps and a pinch keep the canvas's own zoom. Heard before the canvas, in the capture phase,
  // over its whole region (a form field on the page too, as the canvas hears its wheel).
  useEffect(() => {
    const element = region.current
    if (!element) return undefined
    const wheel = (event: WheelEvent) => {
      if (!event.ctrlKey && !event.metaKey) {
        // A page at a time, a wheel's turn goes to the next or previous row once the row's edge
        // that way is in view (each turn of the wheel one row); before, the canvas
        // scrolls the row. A trackpad's run of small events turns one row and then waits.
        const now = live.current
        const view = canvas.current?.view()
        if (now.layout.continuous || !view || event.deltaY === 0 || Math.abs(event.deltaX) > Math.abs(event.deltaY)) return
        const row = rowBox(now.pages, now.rows[rowIndexOf(now.rows, now.current)])
        if (!row || !wheelTurns(view, row, event.deltaY)) return
        event.preventDefault()
        event.stopPropagation()
        const at = performance.now()
        if (at < wheelRest.current) return
        wheelRest.current = at + 250
        turnRef.current(event.deltaY > 0 ? 1 : -1)
        return
      }
      const surface = event.target instanceof Element ? event.target.closest('.kui-canvas')?.querySelector('[data-testid="kit-canvas-surface"]') ?? null : null
      const notches = wheelNotches(event, window.devicePixelRatio)
      const handle = canvas.current
      const view = handle?.view()
      if (!surface || notches === null || !handle || !view) return
      event.preventDefault()
      event.stopPropagation()
      zoomAround(handle, surface, view.zoom * WHEEL_NOTCH_ZOOM ** -notches, event.clientX, event.clientY)
    }
    element.addEventListener('wheel', wheel, { capture: true, passive: false })
    return () => element.removeEventListener('wheel', wheel, { capture: true })
  }, [doc])

  // The row turn the wheel and Space use (set once turnPage is), and when the wheel may turn again.
  const turnRef = useRef<(by: number) => void>(() => undefined)
  const wheelRest = useRef(0)
  // Space scrolls a screen when it is tapped; held while dragging, it pans (the canvas's hand).
  const spaceTap = useRef<{ up: boolean; dragged: boolean } | null>(null)
  const scrollScreen = useCallback((direction: 1 | -1) => {
    const view = canvas.current?.view()
    if (!view) return
    // A page at a time, Space turns the row once its edge is in view.
    const now = live.current
    const row = now.layout.continuous ? null : rowBox(now.pages, now.rows[rowIndexOf(now.rows, now.current)])
    if (row && wheelTurns(view, row, direction)) turnRef.current(direction)
    else scrollView(canvas.current!, 0, direction * screenStep(view.height))
  }, [])
  useEffect(() => {
    const element = region.current
    const up = (event: globalThis.KeyboardEvent) => {
      if (event.key !== ' ') return
      const tap = spaceTap.current
      spaceTap.current = null
      if (tap && !tap.dragged && !isTextControl(event.target)) scrollScreen(tap.up ? -1 : 1)
    }
    const press = () => { if (spaceTap.current) spaceTap.current.dragged = true }
    document.addEventListener('keyup', up)
    element?.addEventListener('pointerdown', press, true)
    return () => {
      document.removeEventListener('keyup', up)
      element?.removeEventListener('pointerdown', press, true)
    }
  }, [doc, scrollScreen])

  /** Goes `by` rows (pages, one a row) from the current one, its top at the view's top. */
  const turnPage = (by: number) => goTo(rowStep(rows, current, by))
  turnRef.current = turnPage

  // The page layer (web/src/page): what is on the pages, the pointer tool that sends a
  // press to it, the selected comment's frame, its tip, its menu, the card its text is written in.
  useEffect(() => {
    setChosen((item) => item && (objects.comments.find((other) => sameComment(other, item)) ?? null))
  }, [objects.comments])
  objectsRef.current = objects
  fieldLabels.current = new Map(objects.fields.map((field) => [field.name, field.label?.trim() || field.name]))
  const [drag, setDrag] = useState<Dragging | null>(null)
  const [hover, setHover] = useState<Hovering | null>(null)
  const [menu, setMenu] = useState<PageMenuTarget | null>(null)
  const [card, setCard] = useState<{ kind: 'edit'; comment: PageComment } | { kind: 'new'; tool: PlaceTool; page: number; point: [number, number]; rect: Rect | null } | null>(null)
  useEffect(() => {
    if (!scene.pages.length) return
    const exists = (id: string | null | undefined) => scene.rows.some(r => r.kind === 'comment' && r.tool === annotationId(id))
    if (chosenRef.current && !exists(chosenRef.current.id)) {
      chosenRef.current = null
      setChosen(null)
    }
    if (card?.kind === 'edit' && !exists(card.comment.id)) {
      setCard(null)
      setChosen(null)
      host.notify({ level: 'info', title: t('commentRemoved') })
      focusPages()
    }
  }, [card,scene,host,t])
  const [linkAsk, setLinkAsk] = useState<string | null>(null)
  // A drag's frame stays where the release put it until the chosen comment's new place is read back.
  const chosenPlace = chosen?.rect?.join(',') ?? ''
  useEffect(() => setDrag(null), [chosenPlace, doc])
  useEffect(() => {
    if (!drag) return undefined
    const late = window.setTimeout(() => setDrag(null), 4000)
    return () => window.clearTimeout(late)
  }, [drag])
  // A new document starts with no menu, card or link question.
  useEffect(() => {
    setMenu(null)
    setCard(null)
    setLinkAsk(null)
    setHover(null)
    setToolId('select')
    setPicking(null)
    setFillMark(null)
    knownStyles.current = new Map()
  }, [doc])
  const selectLocalComment = useCallback((item: CommentItem | null) => {
    chosenRef.current = item
    setChosen(item)
  }, [])
  /** Chooses a comment on the page: the frame's Comments panel follows (its thread selected), the view stays. */
  const choosePageComment = useCallback((item: PageComment | null) => {
    const now = chosenRef.current
    if (item && now && sameComment(now, item)) return
    if (!item && !now) return
    selectLocalComment(item as CommentItem | null)
    const comments = frameComments.current
    if (!comments) return
    if (comments.selected === (item?.id ?? null)) return
    comments.select(item?.id ?? null)
  }, [selectLocalComment])
  /** A thread selected in the frame's Comments panel (or its Previous and Next): chosen on the page too. */
  const panelSelected = useCallback((id: string | null) => {
    const now = chosenRef.current
    if (!id) {
      if (now) {
        chosenRef.current = null
        setChosen(null)
      }
      return
    }
    // A thread chosen on the page is selected in the panel to follow: the view stays.
    if (now?.id === id || !doc) return
    const reveal = (item: CommentItem) => {
      selectLocalComment(item)
      jumpRef.current(item.page - 1, item.rect ?? null)
    }
    const found = objectsRef.current.comments.find((item) => item.id === id)
    if (found) reveal(found)
    else {
      // The panel can receive a new thread before the page's hit targets refresh.
      void doc.execute('comment.goto', { id }).then((text) => {
        const { thread } = JSON.parse(text)
        if (thread && frameComments.current?.selected === id) reveal(commentItem(thread))
      }).catch(() => undefined)
    }
  }, [doc, selectLocalComment])
  /**
   * The panel's new thread field closed (sent, or cancelled with Escape): the pages take the keyboard
   * back, so the next key is the document's (H10), unless the person has gone on to another control.
   */
  const keyboardBackFromPanel = useCallback(() => {
    window.setTimeout(() => {
      const active = document.activeElement
      if (keyboardLost() || active?.classList.contains('kui-app') || active?.closest('[data-testid="pdf-comments-panel"]')) focusPages()
    }, 0)
  }, [])
  /** The panel's new thread field closed: a place it waited for is not waited for any more. */
  const newClosed = useCallback(() => {
    setPlacing(false)
    setPlaceless(false)
    keyboardBackFromPanel()
  }, [keyboardBackFromPanel])
  /** A thread's place shown again (its row pressed while it is the selected one): the page it is on, the thread chosen there. */
  const revealThread = useCallback((id: string) => {
    const found = objectsRef.current.comments.find((item) => item.id === id)
    if (!found) return
    selectLocalComment(found)
    jumpRef.current(found.page - 1, found.rect ?? null)
  }, [selectLocalComment])
  /** Next comment, Previous comment and Go to a comment: chosen and brought into view, round the end to the other one. */
  stepCommentRef.current = async (command) => {
    const from = chosenRef.current?.id
    const document = editor.session.doc
    if (!document) return
    // Read where a failure is thrown: one that is not told apart would read as there being no comments.
    const step = async (params: Record<string, unknown>) => (JSON.parse(await document.execute(command, params)) as { thread?: Thread | null }).thread
    // The thread chosen may be gone: the step is then from none.
    const found = async () => {
      if (command === 'comment.goto') return from ? step({ id: from }) : null
      return (from ? await step({ id: from }).catch(() => null) : null) ?? step({})
    }
    try {
      const thread = await found()
      if (!thread) return
      const item = commentItem(thread)
      choosePageComment(item)
      jumpRef.current(item.page - 1, item.rect ?? null)
    } catch (error) {
      editor.report(t('formNotRead'), error)
    }
  }
  /** One `comment.edit` for a resize's end; a refused or failed one puts the frame back. */
  const editComment = useCallback((item: PageComment, change: Record<string, unknown>) => {
    return leased.run('comment.edit', { ...commentRef(item), ...change, ...(typeof change.color === 'string' ? { color: rgb(change.color) } : {}) }).then((done) => { if (done == null) setDrag(null) }, () => setDrag(null))
  }, [leased])
  /** One `comment.move` for a move's end (by dx, dy on the page): its rectangle's new top-left; a refused or failed one puts the frame back. */
  const moveComment = useCallback((item: PageComment, dx: number, dy: number) => {
    const rect = asRect(item.rect)
    if (!rect) return
    const point = { x: round2(rect[0] + dx), y: round2(rect[1] + dy) }
    return leased.run('comment.move', { ...commentRef(item), anchor: { page: String(item.page), point } }).then((done) => { if (done == null) setDrag(null) }, () => setDrag(null))
  }, [leased])
  const pageTool = usePageTool({
    hold: item => holdItem(host, doc, 'comment', item.id),
    pages,
    objects,
    lines,
    zoom: () => canvas.current?.view()?.zoom ?? 1,
    text: selection.tool,
    clearText: selection.clear,
    chosen,
    choose: choosePageComment,
    move: (item, dx, dy) => moveComment(item, round2(dx), round2(dy)),
    resize: (item, rect) => editComment(item, { frame: frameOf(rect) }),
    follow: (link) => followLink(link),
    open: (item) => {
      choosePageComment(item)
      setCard({ kind: 'edit', comment: item })
    },
    onDrag: setDrag,
    onHover: (next) => setHover((now) => (now?.comment === next?.comment ? now : next)),
    readOnly,
  })

  /** Selects the comment `comment.add` answered (its page and place), remembering the look it was made with. */
  const chooseMade = async (answer: string | null, tool: ToolId) => {
    let made: { id?: string } | null = null
    try { made = (JSON.parse(answer ?? '') as { comment?: { id?: string } }).comment ?? null } catch { made = null }
    if (!doc || !made?.id) return
    const result = await editor.query<{ thread: Thread }>('comment.goto', { id: made.id })
    if (!result?.thread) return
    const found = commentItem(result.thread)
    const style = stylesRef.current[tool]
    knownStyles.current.set(styleKey(found), { opacity: style.opacity, width: style.width })
    choosePageComment(found)
  }
  /** A one-shot tool that has made its comment goes back to Select, unless it is kept. */
  const finishedWith = (tool: ToolId) => {
    if (toolRef.current === tool && toolDef(tool).oneShot && !keepRef.current) setToolId('select')
  }
  /** Turns a tool on; a markup tool chosen with text selected marks it at once (the tool stays on). */
  const chooseTool = (id: ToolId) => {
    setHover(null)
    setMenu(null)
    setFillMark(null)
    setViewTool(null)
    setLoupeAt(null)
    if (toolDef(id).kind === 'markup' && selection.selected?.text) mark(id as MarkupType)
    setToolId(id)
    focusPages()
  }
  /** A markup tool's drag over text: what it went over is marked (each page), and the last one selected. */
  const markDrag = (tool: ToolId, start: KitPointer, end: KitPointer) => {
    if (Math.hypot(end.clientX - start.clientX, end.clientY - start.clientY) < 3) return
    const anchor = selectionPoint(pages, start.x, start.y)
    if (!anchor) return
    const column = start.alt
    const focus = column ? selectionPoint([pages[anchor.page - 1]], end.x, end.y, true) : selectionPoint(pages, end.x, end.y, true)
    if (!focus) return
    const request: SelectionRequest = { page: anchor.page, anchor: anchor.point, focus: focus.point, endPage: column ? anchor.page : focus.page, mode: column ? 'column' : 'range' }
    void (async () => {
      const result = await selectText(request).catch(() => null)
      selection.clear()
      const runs = selectionRuns(result)
      if (!runs.length) return
      // A new markup is neither chosen nor opens anything: the tool goes on.
      await markRuns(tool as MarkupType, runs)
    })()
  }
  /** A shape, a drawing or an area highlight: one `comment.add`, in the tool's look; a shape is selected once made. */
  const addDrawn = (tool: ToolId, page: number, geometry: Record<string, unknown>) => {
    const def = toolDef(tool)
    if (!def.type) return
    // A shape is selected once made; an area highlight, like a text one, is not.
    const selects = def.selects && def.kind !== 'markup'
    if (!selects) choosePageComment(null)
    void leased.run('comment.add', { kind: def.type, page, ...geometry, ...styleParams(tool, stylesRef.current[tool]) }).then((answer) => {
      if (answer != null && selects) void chooseMade(answer, tool)
    })
  }
  const drawTool = useDrawTool({
    tool: toolId,
    pages,
    objects,
    lines,
    chosen,
    zoom: () => canvas.current?.view()?.zoom ?? 1,
    style: () => stylesRef.current[toolRef.current],
    pageTool,
    text: selection.tool,
    place: (tool, page, point, rect) => {
      if (tool === 'note' || tool === 'textbox' || tool === 'addText') setCard({ kind: 'new', tool, page, point, rect })
    },
    mark: markDrag,
    add: addDrawn,
  })
  const pickTool = usePickTool({
    spec: picking?.spec ?? null,
    pages,
    page: picking?.page ?? null,
    on: picking?.on ?? null,
    points: picking?.points ?? [],
    zoom: () => canvas.current?.view()?.zoom ?? 1,
    done: (page, points) => endPick({ page, points }),
    add: (page, point) => {
      const open = pickingRef.current
      if (!open || open.spec.kind !== 'points') return
      const points = [...(open.page === page ? open.points : []), point]
      const next = { ...open, page, points }
      pickingRef.current = next
      setPicking(next)
      if (points.length >= open.spec.max) endPick({ page, points })
    },
    finish: () => finishPoints(),
  })
  /** Several points end (Enter, Done, a double click) once there are enough. */
  const finishPoints = () => {
    const open = pickingRef.current
    if (!open || open.spec.kind !== 'points' || open.page == null || open.points.length < open.spec.min) return
    endPick({ page: open.page, points: open.points })
  }
  // While pointing at the page: Escape goes back to the form as it was, Enter ends several
  // points, Backspace takes the last one away. Heard first, whatever has the keyboard.
  useEffect(() => {
    if (!picking) return undefined
    const key = (event: globalThis.KeyboardEvent) => {
      if (event.metaKey || event.ctrlKey || event.altKey) return
      const open = pickingRef.current
      if (!open) return
      if (event.key === 'Escape') endPick(null)
      else if (event.key === 'Enter' && open.spec.kind === 'points') finishPoints()
      else if ((event.key === 'Backspace' || event.key === 'Delete') && open.spec.kind === 'points' && open.points.length) {
        const next = { ...open, points: open.points.slice(0, -1), page: open.points.length > 1 ? open.page : null }
        pickingRef.current = next
        setPicking(next)
      } else return
      event.preventDefault()
      event.stopPropagation()
    }
    document.addEventListener('keydown', key, true)
    return () => document.removeEventListener('keydown', key, true)
  }, [picking != null, endPick])
  /** Turns a Fill & Sign mark, or marking for redaction, on (Select underneath it) or off. */
  const chooseFill = (mark: FillMark | 'redact' | null) => {
    setFillMark(mark)
    if (mark) {
      setToolId('select')
      setMenu(null)
      setHover(null)
      choosePageComment(null)
      selection.clear()
    }
    focusPages()
  }
  /** Marks the selected text for redaction; with none, each drag over a page marks a box until Escape. */
  markRedactionRef.current = () => {
    if (selection.selected?.text) redactSelection()
    else chooseFill(fillMark === 'redact' ? null : 'redact')
  }
  const redactTool = usePickTool({
    spec: REDACT_BOX,
    pages,
    page: null,
    on: null,
    points: [],
    zoom: () => canvas.current?.view()?.zoom ?? 1,
    done: (page, points) => {
      const frame = pickedValue('rect', points)
      if (frame) void leased.run('redaction.mark', { page, frame })
    },
    add: () => undefined,
    finish: () => undefined,
  })
  const fillTool = useFillTool({
    mark: fillMark === 'redact' ? null : fillMark,
    pages,
    place: (mark, page, point) => {
      if (mark === 'text') setCard({ kind: 'new', tool: 'fillText', page, point, rect: null })
      else void leased.run('fillSign.add', { page, kind: mark, at: point })
    },
  })
  // The view's tools: Marquee Zoom and the Loupe, on over the tool in use until V or Escape.
  const [viewTool, setViewTool] = useState<'marquee' | 'loupe' | null>(null)
  const [loupeAt, setLoupeAt] = useState<LoupeAt | null>(null)
  const marqueeTool = useMarqueeTool({
    zoomToRect: (rect) => {
      fitKept.current = null
      canvas.current?.show(rect)
    },
    zoomStep: (by, pointer) => {
      const handle = canvas.current
      const view = handle?.view()
      const surface = region.current?.querySelector('[data-testid="kit-canvas-surface"]')
      if (!handle || !view || !surface) return
      fitKept.current = null
      zoomAround(handle, surface, ladderStep(view.zoom, by), pointer.clientX, pointer.clientY)
    },
  })
  const loupeTool = useLoupeTool(setLoupeAt)
  const playTool = usePlayTool({
    pen: playPen,
    color: playColor,
    zoom: () => canvas.current?.view()?.zoom ?? 1,
    turn: (by) => turnRef.current(by),
    draw: (stroke) => setPlayInk((ink) => [...ink, stroke]),
    erase: (x, y, reach) => setPlayInk((ink) => (ink.some((stroke) => strokeNear(stroke, x, y, reach)) ? ink.filter((stroke) => !strokeNear(stroke, x, y, reach)) : ink)),
  })
  const canvasTool: KitTool = reading ? (magnifier && playPen === 'none' ? loupeTool : playTool) : picking ? pickTool : fillMark === 'redact' ? redactTool : fillMark ? fillTool : viewTool === 'marquee' ? marqueeTool : viewTool === 'loupe' ? loupeTool : toolId === 'select' ? pageTool : toolId === 'hand' ? HAND_TOOL : drawTool
  /** Turns a view tool on (or off, given again); a comment tool goes back to Select under it. */
  const chooseViewTool = (id: 'marquee' | 'loupe') => {
    setViewTool((now) => (now === id ? null : id))
    setLoupeAt(null)
    setHover(null)
    setMenu(null)
    setFillMark(null)
    focusPages()
  }

  // Filling the form on the page: a control over every field, the bar a document with
  // a form opens with, and whether the fields are highlighted (on at first, then as last set).
  const formFields = useRef<FormFieldsHandle>(null)
  const [highlightFields, setHighlightFields] = useState(true)
  const [formBarClosed, setFormBarClosed] = useState<unknown>(null)
  const fieldCount = fillableCount(objects.fields)
  const fieldsBar = fieldCount > 0 && formBarClosed !== doc
  // Taken as the bar comes or goes, before the canvas hears of its new size.
  const barShown = useRef(false)
  if (barShown.current !== fieldsBar) {
    barShown.current = fieldsBar
    const view = lastView.current
    barAnchor.current = view ? { x: view.x, y: view.y, zoom: view.zoom, height: view.height, at: performance.now(), onScreen: false } : null
  }
  const fillField = useCallback((name: string, value: unknown) => leased.run('form.fill', { values: { [name]: value } }), [leased])
  /** Brings a document rectangle into view when it is not all in it: a little below the view's top. */
  const reveal = useCallback((rect: Rect) => {
    const handle = canvas.current
    const view = handle?.view()
    if (!handle || !view || !(view.zoom > 0)) return
    const width = view.width / view.zoom
    const height = view.height / view.zoom
    const margin = 16 / view.zoom
    const across = rect[0] >= view.x + margin && rect[2] <= view.x + width - margin
    const down = rect[1] >= view.y + margin && rect[3] <= view.y + height - margin
    if (across && down) return
    handle.panTo(across ? view.x : rect[0] - width * 0.2, down ? view.y : rect[1] - height * 0.3)
  }, [])
  /** A text box's width for its text: Helvetica at its size, as the engine sets it. */
  const measureContext = useRef<CanvasRenderingContext2D | null>(null)
  const measureLine = (line: string) => {
    measureContext.current ??= document.createElement('canvas').getContext('2d')
    const context = measureContext.current
    if (!context) return line.length * 6
    context.font = '12px Helvetica, Arial, sans-serif'
    return context.measureText(line).width
  }
  // The options bar: a comment tool's look for what it makes next; with Select, the selected comment's.
  // It is drawn only while it has something to offer (`optionsOffered`): with Select or the hand and
  // no comment it can change, it takes no room and the pages have it.
  const barComment = toolId === 'select' ? chosen : null
  const optionsShown = !!state && !readOnly && optionsOffered(toolId, barComment, editor.enabled('comment.edit'))
  // Taken as the bar comes or goes, before the canvas hears of its new size (in full screen the
  // pages cover the bars, so their view keeps its size).
  const optionsWere = useRef(false)
  if (optionsWere.current !== optionsShown) {
    optionsWere.current = optionsShown
    const view = lastView.current
    barAnchor.current = view && !fullScreen ? { x: view.x, y: view.y, zoom: view.zoom, height: view.height, at: performance.now(), onScreen: true } : null
  }
  const restyle = (change: Partial<ToolStyle>) => {
    const def = toolDef(toolId)
    const item = chosen
    if (def.kind !== 'view') {
      setStyles((now) => ({ ...now, [toolId]: { ...now[toolId], ...change } }))
      // A colour also goes to the selected comment of the kind this tool makes.
      if (change.color && item && !item.locked && item.kind === def.type && editor.enabled('comment.edit')) void leased.run('comment.edit', { ...commentRef(item), color: rgb(change.color) })
    } else if (item && !item.locked) {
      const key = styleKey(item)
      // The keyboard goes back to the pages after a choice in the bar, as for a tool's look.
      focusPages()
      return leased.run('comment.edit', { ...commentRef(item), ...change, ...(change.color ? { color: rgb(change.color) } : {}) }).then((done) => {
        if (done != null && (change.opacity != null || change.width != null)) knownStyles.current.set(key, { ...knownStyles.current.get(key), ...(change.opacity != null ? { opacity: change.opacity } : {}), ...(change.width != null ? { width: change.width } : {}) })
      })
    }
    focusPages()
  }
  const rail = useMemo(() => railTools(t), [t])

  // Views a link left, for Alt+Left (Cmd+[) to go back to and Alt+Right (Cmd+]) forward again.
  // Each kept view with the page (0-based) it showed: the status bar offers "Back to page N".
  type KeptPlace = { x: number; y: number; page: number }
  const history = useRef<{ back: KeptPlace[]; forward: KeptPlace[] }>({ back: [], forward: [] })
  const [historyShown, setHistoryShown] = useState<{ back: number | null; forward: number | null }>({ back: null, forward: null })
  const showHistory = () => setHistoryShown({ back: history.current.back.at(-1)?.page ?? null, forward: history.current.forward.at(-1)?.page ?? null })
  useEffect(() => {
    history.current = { back: [], forward: [] }
    setHistoryShown({ back: null, forward: null })
  }, [doc])
  /** Keeps the view in the history before a jump that changes the page: a link, a bookmark, a thumbnail, a match, a typed page. */
  const remember = (to: number) => {
    const view = canvas.current?.view()
    if (!view || to === current) return
    history.current.back = [...history.current.back.slice(-199), { x: view.x, y: view.y, page: current }]
    history.current.forward = []
    showHistory()
  }
  /** Goes to a page as a jump: the view left is kept in the history. */
  const jump = (index: number, rect: number[] | null = null) => {
    remember(Math.max(0, Math.min(pages.length - 1, index)))
    goTo(index, rect)
  }
  jumpRef.current = jump
  // The find bar's answers (`findOptions.onMatch`): its match is shown, and every match marked,
  // while the bar is open.
  const findMatched = (found: { matches?: FoundMatch[]; current?: number | null; match?: FoundMatch | null } | null) => {
    const answer = found && { ...found, matches: found.matches?.map(matchOf), match: found.match ? matchOf(found.match) : found.match }
    if (!answer) {
      setSearchMatch(null)
      setFoundMatches(null)
      // A cleared or closed search starts at the first match when its text is entered again.
      void session.run('edit.find', { text: '' }, null, { refresh: 'none' }).catch(() => undefined)
      return
    }
    setFinding(true)
    setFoundMatches(answer.matches?.length ? { doc, revision: pagesKey, matches: answer.matches } : null)
    // The match shown is one of the matches (the same object), so it is not marked twice.
    showMatch(answer.matches?.[(answer.current ?? 0) - 1] ?? answer.match ?? null, true)
  }
  const followLink = (link: PageLink) => {
    if (typeof link.toPage === 'number') {
      remember(link.toPage - 1)
      goTo(link.toPage - 1)
    } else if (link.url) setLinkAsk(link.url)
    else toast('info', t('linkOther', { kind: link.other ?? '?' }))
  }
  const stepHistory = (by: -1 | 1) => {
    const view = canvas.current?.view()
    const { back, forward } = history.current
    const to = by < 0 ? back.at(-1) : forward.at(-1)
    if (!view || !to) return
    if (by < 0) history.current = { back: back.slice(0, -1), forward: [...forward, { x: view.x, y: view.y, page: current }] }
    else history.current = { back: [...back, { x: view.x, y: view.y, page: current }], forward: forward.slice(0, -1) }
    showHistory()
    // A page at a time, another row is shown once it is the current one.
    if (!layout.continuous && rowIndexOf(rows, to.page) !== rowIndexOf(rows, current)) {
      goTo(to.page)
      return
    }
    panTo(to.x, to.y)
  }
  /** A web address goes to the host (it opens the browser); a host that opens none says so. */
  const openUrl = (url: string) => {
    setLinkAsk(null)
    focusPages()
    if (!/^(https?:|mailto:)/i.test(url)) {
      toast('info', t('linkRefused', { url }))
      return
    }
    if (!host.init.capabilities?.includes('open-url')) {
      toast('info', t('linkNoHost', { url }))
      return
    }
    void host.peer.request('host/openUrl', { url }).catch(() => toast('error', t('linkOpenFailed')))
  }

  /** The right-click on the pages: a comment's menu (it is chosen), the selection's, or the page's. */
  const contextMenu = (event: ReactMouseEvent<HTMLDivElement>) => {
    const target = event.target instanceof Element ? event.target : null
    if (pickingRef.current) {
      event.preventDefault()
      return
    }
    // The show's own menu.
    if (readingRef.current) {
      event.preventDefault()
      setPlayMenu({ x: event.clientX, y: event.clientY })
      return
    }
    // A field's own menu stays the browser's (the note card's text, the selection bar's).
    if (!target || isTextControl(target) || target.closest('.pdf-selection-bar, .pdf-note-card')) return
    event.preventDefault()
    const surface = region.current?.querySelector('[data-testid="kit-canvas-surface"]')
    const view = canvas.current?.view()
    if (!surface || !view) return
    const [x, y] = clientToDocument(event.clientX, event.clientY, surface.getBoundingClientRect(), view)
    const at = pageAt(pages, x, y)
    setHover(null)
    if (!at) {
      setMenu(null)
      return
    }
    const point = { x: event.clientX, y: event.clientY }
    const hit = hitTest(objects, chosen, at.page, at.point, view.zoom)
    if (hit.kind === 'comment' || hit.kind === 'markup' || hit.kind === 'handle') {
      choosePageComment(hit.comment)
      setMenu({ kind: 'comment', at: point, comment: hit.comment })
      return
    }
    const onSelection = selection.selected?.pages.some((item) => item.page === at.page && item.rects.some((rect) => {
      const r = asRect(rect)
      return !!r && inRect(r, at.point[0], at.point[1], 2)
    }))
    setMenu(onSelection ? { kind: 'selection', at: point } : { kind: 'page', at: point, page: at.page, point: at.point })
  }
  /**
   * The menu key (or Shift+F10) on the pages: the chosen comment's menu, else the selection's,
   * else the current page's, opened in the middle of the view.
   */
  const menuFromKeys = () => {
    const box = region.current?.getBoundingClientRect()
    if (!box) return
    const point = { x: box.left + box.width / 2, y: box.top + box.height / 2 }
    setHover(null)
    if (chosen) {
      setMenu({ kind: 'comment', at: point, comment: chosen as PageComment })
      return
    }
    if (selection.selected?.text) {
      setMenu({ kind: 'selection', at: point })
      return
    }
    const area = pages[current]?.area
    if (!area) return
    const [width, height] = pageSize(area)
    setMenu({ kind: 'page', at: point, page: current + 1, point: [width / 2, height / 2] })
  }
  /** The text under a markup (its rectangle's lines), copied as Copy text copies a comment's text. */
  const copyMarkup = async (item: PageComment) => {
    const r = asRect(item.rect)
    const result = r ? await selectText({ page: item.page, anchor: [r[0] + 0.5, r[1] + 0.5], focus: [r[2] - 0.5, r[3] - 0.5], endPage: item.page, mode: 'range' }).catch(() => null) : null
    const text = result?.text ?? ''
    if (!text) return
    try {
      await navigator.clipboard.writeText(text)
      toast('success', t('copied'))
    } catch {
      toast('error', t('commandFailed'))
    }
  }
  const menuActions: PageMenuActions = {
    copy: () => selection.copy(),
    mark: (type) => void mark(type),
    redact: () => redactSelection(),
    findSelection: () => openFind(),
    editText: (item) => setCard({ kind: 'edit', comment: item }),
    reply: (item) => {
      choosePageComment(item)
      frameComments.current?.setShown(true)
    },
    setStatus: (item) => {
      choosePageComment(item)
      leased.ask('comment.setReviewState')
    },
    color: (item, color) => void leased.run('comment.edit', { ...commentRef(item), color: rgb(color) }),
    copyText: (item) => {
      try {
        void navigator.clipboard.writeText(item.contents ?? '').then(() => toast('success', t('copied')), () => toast('error', t('commandFailed')))
      } catch { toast('error', t('commandFailed')) }
    },
    remove: (item) => {
      choosePageComment(null)
      void leased.run('comment.delete', commentRef(item))
    },
    properties: (item) => {
      choosePageComment(item)
      leased.ask('comment.edit')
    },
    addNote: (page, point) => setCard({ kind: 'new', tool: 'note', page, point, rect: null }),
    addText: (page, point) => setCard({ kind: 'new', tool: 'addText', page, point, rect: null }),
    flattenComments: () => void leased.run('file.flatten', { comments: 'flatten', fields: 'keep' }),
    tool: (id) => chooseTool(id),
    addBookmark: (page) => newBookmark(page - 1),
    rotatePage: (page, degrees) => void leased.run('page.rotate', { pages: [page], degrees }),
    deletePage: (page) => void leased.run('page.delete', { pages: [page] }),
    fit: (to) => zoomTo(to),
    rotateView: (angle) => rotateView(angle),
    find: () => openFind(),
    selectAll: () => selection.selectAll(current),
    newComment: (at) => {
      if (at) where.current.click = at
      void editor.run('comment.add')
    },
  }
  /** The card's Post: a comment's new text, or a new sticky note where the menu was asked for. */
  const postCard = (text: string) => {
    const open = card
    setCard(null)
    focusPages()
    if (!open) return
    if (open.kind === 'edit') {
      if (text !== (open.comment.contents ?? '')) void leased.run('comment.edit', { ...commentRef(open.comment), baseBody: open.comment.contents ?? '', body: text })
      return
    }
    const { tool, page, point } = open
    if (tool === 'fillText') {
      // Fill & Sign text: 10 pt at the click; empty text is nothing. The tool stays on.
      if (text.trim()) void leased.run('fillSign.add', { page, kind: 'text', at: point.map(round2), text })
      return
    }
    const style = styleParams(tool, stylesRef.current[tool])
    if (tool === 'note') {
      void leased.run('comment.add', { kind: 'note', page, at: point.map(round2), body: text, ...style }).then((answer) => { if (answer != null) void chooseMade(answer, tool) })
    } else if (tool === 'textbox') {
      // A text box without text is nothing.
      if (!text.trim()) return
      const area = pages[page - 1]?.area
      const rect = open.rect ?? fitTextBox(text, point, measureLine, ...pageSize(area))
      void leased.run('comment.add', { kind: 'textbox', page, frame: frameOf(rect), body: text, ...style }).then((answer) => { if (answer != null) void chooseMade(answer, tool) })
    } else {
      if (!text.trim()) return
      void leased.run('page.addText', { page, at: point.map(round2), text, ...(style.color ? { color: style.color } : {}) })
    }
    finishedWith(tool)
  }
  const [focusedField, setFocusedField] = useState<string | null>(null)
  const [controlRange, setControlRange] = useState<{ anchor: number; focus: number }|null>(null)
  const edited = card?.kind === 'edit' ? scene.rows.find(r => r.kind === 'comment' && r.tool === annotationId(card.comment.id)) : null
  const picked = focusedField ? scene.rows.find(row => row.kind === 'field' && row.tool === focusedField)
    : chosen && scene.rows.find(r => r.kind === 'comment' && r.tool === annotationId(chosen.id))
  const ends = selection.selected?.ends
  const endpoint = (end: NonNullable<NonNullable<typeof ends>['anchor']>) => ({ object: scene.pages[end.page-1], field: 'glyph', offset: end.glyph })
  const textRange = edited && controlRange
    ? {anchor:{object:edited.id,field:'body',offset:controlRange.anchor},focus:{object:edited.id,field:'body',offset:controlRange.focus}}
    : ends?.anchor && ends.head && scene.pages[ends.anchor.page-1] && scene.pages[ends.head.page-1] ? {anchor:endpoint(ends.anchor),focus:endpoint(ends.head)} : undefined
  const presence = { selection: picked ? [picked.id] : (selection.selected?.pages.map(p => scene.pages[p.page-1]) ?? selectedPages.map(p => scene.pages[p])).filter(Boolean),
    textRange, caret: textRange?.focus, viewport: {page:scene.pages[current],x:canvasView?.x,y:canvasView?.y,zoom:canvasView?.zoom} }
  const cardPlace: { page: number; rect: Rect } | null = card
    ? card.kind === 'edit'
      ? (() => { const rect = asRect(card.comment.rect); return rect ? { page: card.comment.page, rect } : null })()
      : { page: card.page, rect: card.rect ?? [card.point[0], card.point[1], card.point[0] + 20, card.point[1] + 20] }
    : null
  const cardTitle = !card ? '' : card.kind === 'edit' ? t('editComment') : card.tool === 'textbox' ? t('textBox') : card.tool === 'addText' ? t('pageText') : card.tool === 'fillText' ? t('fillText') : t('stickyNote')
  const canvasBox = hover ? region.current?.querySelector('.kui-canvas')?.getBoundingClientRect() ?? null : null

  /** Opens the frame's find bar (a menu's Find; Cmd+F is the frame's own key). */
  const openFind = () => void editor.run('edit.find')
  /** Closing the find bar gives the pages the keyboard back. */
  const findShown = (open: boolean) => {
    setFinding(open)
    if (!open) focusPages()
  }

  const keyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const command = event.metaKey || event.ctrlKey
    const key = event.key.length === 1 ? event.key.toLowerCase() : event.key
    const plain = !command && !event.altKey && !event.shiftKey
    // F4: the side panels away or back; Shift+F4: the tool rail.
    if (key === 'F4' && !command && !event.altKey) {
      if (event.shiftKey) setRailShown((shown) => !shown)
      else setSideShown((shown) => !shown)
      return true
    }
    // Shift+Cmd+F: the search panel, with the selected text.
    if (command && !event.altKey && event.shiftKey && key === 'f') {
      setPanel('search')
      setSideShown(true)
      setSearchAsk((now) => ({ ask: now.ask + 1, seed: selection.selected?.text?.split('\n')[0]?.slice(0, 200) ?? '' }))
      return true
    }
    // Escape goes back one layer at a time: the match chosen in the search panel, then the selection
    // (dialogs, menus and the find bar take theirs first); with nothing else to cancel it leaves full
    // screen.
    if (plain && key === 'Escape') {
      if (selectedMatch && !finding) {
        setPanelMatch(null)
        return true
      }
      // Then the comment selected on the page (or in the panel), then a comment tool (back to
      // Select), then the text selection.
      if (fillMark) {
        chooseFill(null)
        return true
      }
      if (chosen) {
        choosePageComment(null)
        return true
      }
      if (viewTool) {
        setViewTool(null)
        setLoupeAt(null)
        return true
      }
      if (toolId !== 'select' && toolId !== 'hand') {
        chooseTool('select')
        return true
      }
      if (selection.selected) {
        selection.clear()
        return true
      }
      if (fullScreen) {
        leaveFullScreen()
        return true
      }
      return false
    }
    // The menu key or Shift+F10 opens the menu a right-click would (the thumbnails and bookmarks
    // take theirs first).
    if ((key === 'ContextMenu' && !command) || (key === 'F10' && event.shiftKey && !command && !event.altKey)) {
      if (event.target instanceof Element && (isTextControl(event.target) || event.target.closest('.pdf-thumbs, .pdf-bookmark-tree, [role="menu"], [role="dialog"], .pdf-side'))) return false
      menuFromKeys()
      return true
    }
    // Shift+Cmd+N: the page field, its number chosen, to type another.
    if (command && event.shiftKey && !event.altKey && key === 'n') {
      const field = document.querySelector<HTMLInputElement>('[data-testid="pdf-page-field"]')
      if (!field) return false
      field.focus()
      field.select()
      return true
    }
    // Tab from the pages goes to the form's first field (Shift+Tab its last) from the current page on.
    if (key === 'Tab' && !command && !event.altKey && toolId === 'select' && event.target instanceof Element && (event.target === region.current || event.target.classList.contains('kui-app'))) {
      if (formFields.current?.enter(event.shiftKey, current + 1)) return true
    }
    // Cmd+B: a new bookmark at the current page, its title written in the Bookmarks panel.
    if (command && !event.altKey && !event.shiftKey && key === 'b' && !isTextControl(event.target)) {
      if (state?.editable && editor.enabled('bookmark.add')) newBookmark()
      return true
    }
    // V and H: Select and the hand (the only tools with a key of their own).
    if (plain && (key === 'v' || key === 'h') && !isTextControl(event.target) && !(event.target instanceof Element && event.target.closest('[role="menu"], [role="listbox"], [role="dialog"]'))) {
      chooseTool(key === 'v' ? 'select' : 'hand')
      return true
    }
    // Copy, wherever the keyboard is but in a field (the pages, a button, the frame): some engines
    // (WebKit on Linux) send no copy event for the key when the browser itself has nothing selected,
    // so the editor asks for one.
    if (command && !event.altKey && !event.shiftKey && key === 'c' && selection.selected?.text && !isTextControl(event.target)) {
      if (!document.execCommand('copy')) selection.copy()
      return true
    }
    // Delete takes the comment chosen in the Comments panel away, wherever the keyboard is but in
    // a field, a list or a menu of its own (the thumbnails); not while a comment tool is on.
    const viewing = toolDef(toolId).kind === 'view'
    if (plain && viewing && (key === 'Delete' || key === 'Backspace') && chosen && event.target instanceof Element && !isTextControl(event.target) && !event.target.closest('.pdf-thumbs, [role="menu"], [role="listbox"], [role="dialog"]')) {
      void leased.run('comment.delete', commentRef(chosen))
      return true
    }
    // The arrow keys move the selected comment a point (Shift or Cmd: ten) while the pages (or
    // nothing) hold the keyboard; each press is one undo step.
    const arrow = key === 'ArrowLeft' ? [-1, 0] : key === 'ArrowRight' ? [1, 0] : key === 'ArrowUp' ? [0, -1] : key === 'ArrowDown' ? [0, 1] : null
    const onPages = event.target instanceof Element && (event.target === document.body || event.target.classList.contains('kui-app') || !!region.current?.contains(event.target)) && !isTextControl(event.target)
    // Shift with the arrows moves the selected text's end a character (Alt: a word; up and down: a line).
    if (arrow && event.shiftKey && !command && onPages && toolId === 'select' && !chosen && selection.extend(arrow[0] + arrow[1], arrow[1] ? 'line' : event.altKey ? 'word' : 'glyph')) return true
    if (arrow && chosen && viewing && !event.altKey && onPages && movable(chosen)) {
      const rect = asRect(chosen.rect)
      const area = pages[chosen.page - 1]?.area
      if (rect && area && editor.enabled('comment.edit')) {
        const step = event.shiftKey || command ? NUDGE_FAR : NUDGE
        // The arrow's way on screen, on the page (the view may show it turned).
        const [mx, my] = pageDelta(area, arrow[0] * step, arrow[1] * step)
        const [dx, dy] = keptOnPage(rect, mx, my, ...pageSize(area))
        if (dx || dy) moveComment(chosen, dx, dy)
      }
      return true
    }
    // Back and forward through the views links left (Alt+Left / Alt+Right, Cmd+[ / Cmd+]).
    if ((event.altKey && !command && !event.shiftKey && (key === 'ArrowLeft' || key === 'ArrowRight')) || (command && !event.altKey && !event.shiftKey && (key === '[' || key === ']'))) {
      if (isTextControl(event.target)) return false
      stepHistory(key === 'ArrowLeft' || key === '[' ? -1 : 1)
      return true
    }
    if (command && !event.altKey && !event.shiftKey && key === 'a') {
      selection.selectAll(current)
      return true
    }
    // Shift+Cmd+plus and Shift+Cmd+minus turn the view clockwise and back, by the keys'
    // places (Shift makes = a +, and - an _ on most layouts).
    if (command && event.shiftKey && !event.altKey && ['Equal', 'Minus', 'NumpadAdd', 'NumpadSubtract'].includes(event.nativeEvent.code) && !isTextControl(event.target)) {
      rotateView(event.nativeEvent.code === 'Equal' || event.nativeEvent.code === 'NumpadAdd' ? 90 : -90)
      return true
    }
    // Zoom: Cmd+1 is 100 %, Cmd+2 fits the current page's width (Cmd+0 fits the page: the
    // shell's `onFit`); Cmd+= and Cmd+- step the ladder.
    if (command && !event.altKey && (key === '1' || key === '2')) {
      zoomTo(key === '1' ? 'actual' : 'width')
      return true
    }
    if (command && !event.altKey && (key === '=' || key === '+' || key === '-')) {
      const view = canvas.current?.view()
      if (view) setZoomLevel(ladderStep(view.zoom, key === '-' ? -1 : 1))
      return true
    }
    return scrollKey(event, command)
  }

  /** The keys that scroll and turn pages; not while a menu, list box or slider has the keyboard (they move in it), nor for a key a control took (a thumbnail's arrows). */
  const scrollKey = (event: KeyboardEvent<HTMLDivElement>, command: boolean) => {
    if (event.isDefaultPrevented() || event.nativeEvent.defaultPrevented || event.altKey) return false
    const target = event.target instanceof Element ? event.target : null
    if (target?.closest('[role="menu"], [role="listbox"], [role="slider"], [role="scrollbar"], .kui-scrollbar, input, select, textarea')) return false
    const handle = canvas.current
    const view = handle?.view()
    if (!handle || !view || !panBounds) return false
    // Full screen: the arrows, Page Up and Page Down turn a whole page; Home and End go to the first and last.
    // The show: Right, Down, Space, Page Down and Return go to the next page; Left, Up and
    // Page Up back; Home and End to the first and last.
    if (reading && !command && !event.shiftKey) {
      const by = ({ ArrowRight: 1, ArrowDown: 1, PageDown: 1, ' ': 1, Enter: 1, ArrowLeft: -1, ArrowUp: -1, PageUp: -1 } as Record<string, number>)[event.key]
      if (by != null || event.key === 'Home' || event.key === 'End') {
        const to = event.key === 'Home' ? 0 : event.key === 'End' ? pages.length - 1 : Math.max(0, Math.min(pages.length - 1, current + (by ?? 0)))
        if (to !== current) goTo(to)
        return true
      }
    }
    // A page at a time: Down, PageDown, Right go to the next row and Up, PageUp, Left back
    // once the row's edge that way is in view (a row taller than the view scrolls to it first);
    // Home and End go to the first and last row.
    if (!layout.continuous && !command && !event.shiftKey) {
      const by = ({ ArrowDown: 1, PageDown: 1, ArrowRight: 1, ArrowUp: -1, PageUp: -1, ArrowLeft: -1 } as Record<string, 1 | -1>)[event.key]
      if (event.key === 'Home' || event.key === 'End') {
        goTo(event.key === 'Home' ? rows[0]?.[0] ?? 0 : rows.at(-1)?.[0] ?? 0)
        return true
      }
      const row = rowBox(pages, rows[rowOfCurrent])
      if (by && row) {
        const sideways = event.key === 'ArrowRight' || event.key === 'ArrowLeft'
        const width = view.width / view.zoom
        const more = event.key === 'ArrowRight' ? view.x + width < panBounds.x1 - 0.5 : view.x > panBounds.x0 + 0.5
        if (sideways && panBounds.x1 - panBounds.x0 > width + 0.5 && more) scrollView(handle, by * KEY_LINE, 0)
        else if (sideways || wheelTurns(view, row, by)) turnPage(by)
        else scrollView(handle, 0, by * (event.key.startsWith('Page') ? view.height : KEY_LINE))
        return true
      }
    }
    switch (event.key) {
      case ' ':
        if (command) return false
        // Scrolls when the key comes up (a tap); a drag while it is held pans instead.
        if (!event.repeat) spaceTap.current = { up: event.shiftKey, dragged: false }
        return true
      case 'ArrowDown':
      case 'ArrowUp': {
        const down = event.key === 'ArrowDown'
        if (command) panTo(view.x, down ? panBounds.y1 : panBounds.y0)
        else if (!event.shiftKey) scrollView(handle, 0, down ? KEY_LINE : -KEY_LINE)
        else return false
        return true
      }
      case 'PageDown':
      case 'PageUp': {
        const down = event.key === 'PageDown'
        if (command) turnPage(down ? 1 : -1)
        // A whole screen.
        else scrollView(handle, 0, (down ? 1 : -1) * view.height)
        return true
      }
      case 'Home':
      case 'End':
        panTo(view.x, event.key === 'End' ? panBounds.y1 : panBounds.y0)
        return true
      case 'ArrowRight':
      case 'ArrowLeft': {
        if (event.shiftKey) return false
        const right = event.key === 'ArrowRight'
        // Sideways while the pages are wider than the view and there is more on that side; else the next page.
        const width = view.width / view.zoom
        const more = right ? view.x + width < panBounds.x1 - 0.5 : view.x > panBounds.x0 + 0.5
        if (!command && panBounds.x1 - panBounds.x0 > width + 0.5 && more) scrollView(handle, right ? KEY_LINE : -KEY_LINE, 0)
        else turnPage(right ? 1 : -1)
        return true
      }
      default:
        return false
    }
  }

  // Applying redactions removes what is under the marks for good once saved: the person confirms
  // first, the button naming the action (KitCommon CM-S6).
  // The marks are counted from the engine as it is now: the comments the page holds are read again
  // only once a row of changes pauses, so a mark made a moment before would be left out.
  applyRef.current = async (params) => {
    const confirm = confirmRef.current
    if (!confirm) return
    const listed = await pageQuery<unknown>('comment.list', {})
    const marks = (listed == null ? objects.comments : commentItems(listed)).filter((item) => item.kind === 'redaction').length
    const message = marks === 1 ? t('applyRedactionsOne') : t('applyRedactionsMany', { count: String(marks) })
    // An XFA form can lose its XFA data by this: said before, and again once it did.
    const facts = await pageQuery<{ xfa?: string | null }>('file.properties', {})
    const apply = async () => {
      const done = await editor.run('redaction.apply', params)
      if (done != null && (JSON.parse(done) as { warnings?: unknown[] }).warnings?.length) toast('info', t('xfaRemoved'))
      return done
    }
    void confirm({
      title: t('applyRedactionsTitle'),
      message: facts?.xfa ? `${message} ${t('applyRedactionsXfa')}` : message,
      confirmLabel: t('applyRedactionsRun'),
      cancelLabel: t('cancel'),
      variant: 'danger',
      testId: 'pdf-apply-redactions',
    }).then((yes) => {
      if (yes) void runLeased('redaction.apply', apply).finally(returnKeyboardLater)
      else returnKeyboardLater()
    })
  }
  // A New Comment (the frame's Mod+Alt+M, its panel, a menu's New Comment) goes on what is selected:
  // the selected text as a highlight with the comment, else a sticky note where the page was last
  // pressed; with neither there is no place yet (null), and the field waits for one (plan 5.2 D5):
  // never a place the person did not point at. The selection stays until the comment is posted.
  clearSelectionRef.current = selection.clear
  newCommentAt.current = () => {
    const runs = selection.selected?.text ? selectionRuns(selection.selected) : []
    if (runs.length) {
      return { kind: 'highlight', page: runs[0].page, quads: runs[0].quads, ...styleParams('highlight', stylesRef.current.highlight) }
    }
    const click = where.current.click
    if (!click) return null
    return { kind: 'note', page: click.page, at: click.point.map(round2), ...styleParams('note', stylesRef.current.note) }
  }
  // A comment on selected text goes on one page: a selection across pages takes none, and every
  // entry (the selection's button, the panel's New, Mod+Alt+M, the menus) says so.
  const commentRefused = selection.selected?.text && selection.selected.pages.filter((item) => item.rects.length).length > 1 ? t('commentOnePage') : null
  const selectedQuote = quoteOf(selection.selected?.text ?? '')
  /** New Comment with text selected: the field beside the selection, or why there is none. */
  const composeOnSelection = () => {
    if (commentRefused) {
      toast('info', commentRefused)
      return
    }
    setBarHidden(null)
    setComposing(true)
  }
  /** The field beside the selection posts: one comment.add on the selection, the people it mentions told, as the panel posts. */
  const postOnSelection = (body: string, mentions?: readonly CommentMention[]) => {
    pendingNew.current = newCommentAt.current()
    setComposing(false)
    const frame = frameComments.current
    if (frame) void frame.add(body, undefined, mentions)
    else void mark('highlight', body)
    focusPages()
  }
  // The frame's comments (KitCommon CM-C): the selection's place names the new thread's field, and
  // fixes where it goes (the selection may be gone by the time the comment is sent); the times as
  // the rest of the editor writes them.
  // The frame's find bar: Mod+F puts the selected text in it; while it is open its matches show.
  // Cmd+L: full screen (the pages over the editor, and the browser's full screen where the host
  // allows it); again to leave. From the find bar's field too.
  const frameKeys = [{ key: 'Cmd+L', run: () => toggleFullRef.current(), inFields: true }]
  const findOptions = {
    selectionText: () => {
      const picked = (selection.selected?.text ?? '').replace(/\s+/g, ' ').trim()
      return picked.length > 0 && picked.length <= 200 ? picked : null
    },
    onOpenChange: findShown,
    // With nothing selected the field opens empty; the last query is ArrowUp's first.
    reopen: 'empty' as const,
    onMatch: findMatched,
  }
  // The frame's zoom control, on this editor's ladder and limits (300 % among its steps).
  const zoomControl = { presets: ZOOM_LADDER, min: MIN_ZOOM, max: MAX_ZOOM, sliderMin: MIN_ZOOM, sliderMax: 8, sliderWidth: 160, step: ladderStep, onActualSize: () => zoomTo('actual') }
  const commentOptions = {
    // The engine revision tracks PDF edits and Hide All Comments, which changes the visible
    // markup rectangles without changing the KDM state. Clicking and navigating leave it alone.
    revisionKey: session.info?.revision,
    markers: 'kit' as const,
    onActivate: (thread: { id: string }) => {
      // A thread chosen in the panel: comment.goto has shown its place. Only a double-click or
      // Enter on its row edits its text in place.
      if (!activatingRow.current) return
      activatingRow.current = false
      if (!editor.enabled('comment.edit')) return
      frameComments.current?.select(thread.id)
      setRowEditing(thread.id)
    },
    selectionAnchor: (): CommentAnchor | null => {
      // A selection across pages gives the field waiting for a place none (it says why); without
      // such a field, `onNew` follows this and says it.
      const refused = placingRef.current ? commentRefused : null
      if (refused) toast('info', refused)
      const at = refused ? null : newCommentAt.current()
      pendingNew.current = at
      if (!at) {
        // Nothing chosen: the field opens at once and says to click a page; Send waits for a place.
        setPlacing(true)
        setPlaceless(true)
        return { label: t('commentPlaceField') }
      }
      setPlaceless(false)
      const page = Number(at.page)
      return { label: t('commentPlace', { page }), ...(selectedQuote && at.kind === 'highlight' ? { quote: selectedQuote } : {}) }
    },
    // With text selected, New Comment (the panel's New, Mod+Alt+M, the menus) opens the one field
    // for a comment on it, beside the selection; with none, the panel's field for a note. While the
    // panel's field waits for a place, a selection gives it its place instead.
    ...(selection.selected?.text && !placing ? { onNew: () => { pendingNew.current = null; composeOnSelection() } } : {}),
    formatTime: (created: string) => shownDate(created, host.init.locale) || created,
    // Who edits and deletes which comment: the one rule (KitCommon CM-C12), the panel's default,
    // which the kit's comment commands apply too (`CommentRole`).
    // The panel's search, its filters (open, resolved, all, the person's own and those that
    // mention them) and its order (the document's, or newest first); all threads at first.
    searchable: true,
    filters: ['open', 'resolved', 'all', 'mine'] as CommentFilter[],
    sort: 'position' as const,
    // The selected thread's review state (and its text edited in place after a double-click on its
    // row), and the comment's own menu on a right-click: what the page's comment menu has.
    threadActions: (thread: CommentThreadData) => {
      // A read-only document's thread has no review state to set and no text to edit.
      if (readOnly || chosen?.id !== thread.id) return null
      const item = chosen
      // The text edited in place is the thread's first comment: its mentions move with the text,
      // and "@" offers the host's people as in the panel's own fields (KitCommon CM-C11).
      const first = thread.comments[0]
      return (
        <>
          <select className="kui-select pdf-comment-status" aria-label={t('commentStatus')} value={statusOf(item)} disabled={!leased.enabled('comment.setReviewState')} onChange={(event) => void leased.run('comment.setReviewState', { ...commentRef(item), reviewState: event.target.value })} data-testid="pdf-comment-set-status">
            {STATUSES.map((status) => <option key={status} value={status}>{t(`status_${status}`)}</option>)}
          </select>
          {rowEditing === thread.id ? (
            <InPlaceEdit
              key={item.id}
              onGone={() => setRowEditing((id) => (id === thread.id ? null : id))}
              autoFocus
              cancelButton
              initialValue={item.contents ?? ''}
              initialMentions={first?.mentions ?? []}
              searchPeople={frameComments.current?.panelProps.searchPeople}
              placeholder={t('editComment')}
              submitLabel={t('save')}
              onCancel={() => setRowEditing(null)}
              onSubmit={(body, mentions) => {
                setRowEditing(null)
                if (body === item.contents) return
                // As the panel's own Edit: with the mentions, and the people the edit adds told.
                const frame = frameComments.current
                if (frame && first) void frame.edit(thread.id, first.id, body, mentions)
                else void leased.run('comment.edit', { ...commentRef(item), body })
              }}
              testId="pdf-comment-edit"
            />
          ) : null}
        </>
      )
    },
    threadMenu: (thread: { id: string }) => {
      const item = objects.comments.find((each) => each.id === thread.id)
      return item ? <CommentMenuRows comment={item} actions={menuActions} onClose={() => undefined} /> : null
    },
  }
  // File › Export… (KitCommon CM-F): the frame's dialog over `file.export`, with this kit's scopes.
  // A picture starts with the current page; several pictures are a file each.
  const pageCount = Math.max(1, pages.length)
  const exportStem = () => host.init.document.name.replace(/\.[^.]+$/, '') || 'Document'
  const documentFormats = ['txt', 'docx', 'html']
  const exportOptions: ExportOptions = {
    defaultScope: 'all',
    scopes: [
      { id: 'all', label: t('exportAllPages'), formats: documentFormats },
      { id: 'current', label: t('exportCurrentPage', { page: current + 1 }), params: () => ({ pages: String(current + 1) }) },
      { id: 'allPictures', label: t('exportAllPages'), formats: PICTURE_FORMATS, params: () => ({ pages: `1-${pageCount}` }) },
      { id: 'range', label: t('exportPageRange'), range: true },
    ],
    // A PDF page is measured in points: 1× is 72 pixels an inch.
    ppi: 72,
    fields: { scale: { default: 2 } },
    formatLabels: { jpg: 'JPEG', txt: t('exportText'), docx: t('exportWord'), html: t('exportWebPage') },
    baseName: (_, scope) => (scope === 'current' && pageCount > 1 ? `${exportStem()} ${current + 1}` : exportStem()),
    multipleFiles: (value, scope) => exportsSeveralFiles(value.format, scope, value.pages, pageCount),
    run: pageExport(exportStem, () => pageCount, t),
  }
  // The File menu (KitCommon CM-S1): Export…, Print… where the host prints, then Properties….
  const tabs: FrameTab[] = [fileTab(editor), ...TABS.map((item) => ({
    id: item.id,
    label: phrase(item.label),
    view: item.id === 'home' || item.id === 'comment',
    ribbon:
      item.id === 'home' ? (
        state ? <HomeTab info={state} current={current} targets={pageTargetList} onPage={(index) => jump(index)} onZoom={zoomTo} onFullScreen={toggleFullScreen} onRotateView={rotateView} viewTool={viewTool} onViewTool={chooseViewTool} pageDisplay={<PageDisplayGroup layout={layout} onLayout={setLayout} />} selectionAvailable={!!selection.selected?.text} onCopySelection={selection.copy} onMark={mark} tool={toolId} onTool={chooseTool} /> : null
      ) : item.id === 'forms' ? (
        <>
          <FillSignGroup mark={fillMark === 'redact' ? null : fillMark} editable={!!state?.editable} onMark={chooseFill} />
          {item.menus.map((menu) => (
            <CommandTab key={menu} menu={menu} />
          ))}
        </>
      ) : item.id === 'pages' ? (
        state ? <PagesTab info={state} targets={pageTargetList} onNewBookmark={() => newBookmark()} /> : null
      ) : (
        <>
          {item.menus.map((menu) => (
            <CommandTab key={menu} menu={menu} />
          ))}
        </>
      ),
  }))]
  const active = TABS.find((item) => item.id === tab) ?? TABS[0]

  return (
    <KitEditorProvider editor={leased}>
      <EditorFrame
        tabs={tabs}
        tab={active.id}
        onTab={setTab}
        canvas={canvas}
        autosave
        zoom={canvasView ? zoom : null}
        onKeyDown={keyDown}
        onFit={fitPage}
        onFitWidth={() => zoomTo('width')}
        keyboardHome={pagesRegion}
        exportOptions={exportOptions}
        commentOptions={commentOptions}
        findOptions={findOptions}
        frameKeys={frameKeys}
        ownKeys={manifest.ui.keys}
        zoomControl={zoomControl}
        rail={state && railShown ? <ToolRail tools={rail} active={toolId} onSelect={(id) => { if (isToolId(id)) chooseTool(id) }} /> : null}
        options={optionsShown ? (
          <ToolOptions
            tool={toolId}
            style={styles[toolId]}
            comment={barComment}
            known={barComment ? knownStyles.current.get(styleKey(barComment)) ?? null : null}
            keep={keepTool}
            onColor={(color) => restyle({ color })}
            onOpacity={(opacity) => restyle({ opacity })}
            onWidth={(width) => restyle({ width })}
            onKeep={setKeepTool}
          />
        ) : null}
        status={
          state ? (
            <>
              <IconButton icon={ChevronLeft} iconSize={14} label={t('previousView')} title={`${t('previousView')} (Alt+←)`} disabled={historyShown.back == null} onClick={() => { stepHistory(-1); focusPages() }} data-testid="pdf-view-back" />
              <IconButton icon={ChevronRight} iconSize={14} label={t('nextView')} title={`${t('nextView')} (Alt+→)`} disabled={historyShown.forward == null} onClick={() => { stepHistory(1); focusPages() }} data-testid="pdf-view-forward" />
              <span data-testid="pdf-status">{t('pageOf', { page: current + 1, pages: pages.length })}</span>
              {historyShown.back != null ? (
                <Button variant="link" className="pdf-status-link" onClick={() => { stepHistory(-1); focusPages() }} data-testid="pdf-history-back">{t('backToPage', { page: historyShown.back + 1 })}</Button>
              ) : historyShown.forward != null ? (
                <Button variant="link" className="pdf-status-link" onClick={() => { stepHistory(1); focusPages() }} data-testid="pdf-history-forward">{t('forwardToPage', { page: historyShown.forward + 1 })}</Button>
              ) : null}
              {!state.editable && state.readOnlyReason ? <span>{t('readOnly', { reason: state.readOnlyReason })}</span> : null}
            </>
          ) : null
        }
        statusEnd={canvasView ? <ViewSwitches rotation={state?.viewRotation ?? 0} onRotateView={rotateView} onFullScreen={toggleReadFull} layout={<LayoutSwitches layout={layout} onLayout={setLayout} />} /> : null}
        sidebar={state && sideShown ? <SidePanel info={state} current={current} onPage={(index) => jump(index)} panel={panel} onPanel={setPanel} selectedPages={selectedPages} onSelectPages={selectPages} pageActions={pageActions} bookmarkDraft={bookmarkDraft} onBookmarkDraftTaken={() => setBookmarkDraft(null)} revision={session.change.revision} search={{ ...searchAsk, onChoose: (match) => { setPanelMatch({ doc, revision: session.change.revision, match }); jump(match.page - 1, match.rects[0] ?? null) } }} /> : null}
      >
        <ConfirmWatch into={confirmRef} />
        <FindHandle into={frameFind} />
        <CommentsWatch into={frameComments} activating={activatingRow} onSelected={panelSelected} onRowPressed={revealThread} onNewClosed={newClosed} holdSend={placing && placeless} />
        {fieldsBar && !fullScreen ? (
          // Above the pages, not over them: the view is shorter while it shows, so it hides no line
          // of a page and takes no press meant for one.
          <FormBar count={fieldCount} highlight={highlightFields} onHighlight={setHighlightFields} onClose={() => setFormBarClosed(doc)} />
        ) : null}
        <div className="pdf-workspace" data-full-screen={fullScreen ?? undefined} data-testid="pdf-workspace">
          <div ref={region} id={viewportId} className="pdf-pages" tabIndex={-1} onContextMenu={contextMenu} data-playing={reading || undefined} data-read-only={readOnly || undefined}>
            <KitDocumentCanvas canvas={canvas} viewMemory={viewMemory} initialArea={largestPageArea(pages.map((item) => item.area), pages[0]?.area)} panBounds={panBounds} framed={false} onView={follow} tool={canvasTool}>
              {reading ? <PlayInk strokes={playInk} view={canvasView} /> : null}
              {(viewTool === 'loupe' && !reading) || (reading && magnifier) ? <Loupe doc={doc} at={loupeAt} zoom={canvasView?.zoom ?? 1} /> : null}
              {allMatches ? <FoundMatches matches={allMatches} current={selectedMatch} pages={pages} view={canvasView} /> : null}
              {selectedMatch ? <SearchHighlights page={pages[selectedMatch.page - 1]?.area} pageNumber={selectedMatch.page} rects={selectedMatch.rects} view={canvasView} /> : null}
              <PdfCollaboration scene={scene} pages={pages} view={canvasView} local={presence} />
              <SelectionHighlights selected={selection.selected} pages={pages} view={canvasView} />
              {picking?.page != null ? <PickMarks area={pages[picking.page - 1]?.area} points={picking.points} view={canvasView} /> : null}
              {!reading ? (
                // The commented text shows with every tool; only the Select tool lets them be pressed
                // (another tool, a pick or a view tool needs the pointer for itself).
                <RangeMarkers items={objects.comments} pages={pages} view={canvasView} onPress={selectLocalComment} inert={toolId !== 'select' || !!picking || !!fillMark || !!viewTool} open={threadBeside} onOpen={setThreadBeside} />
              ) : null}
              <FormFields
                fields={objects.fields}
                pages={pages}
                view={canvasView}
                active={toolId === 'select' && !picking && !fillMark}
                highlight={highlightFields}
                canFill={leased.enabled('form.fill')}
                fill={fillField}
                hold={name => holdItem(host, doc, 'field', name)}
                onEnter={name => {
                  setFocusedField(name)
                  if (!name) return
                  selection.clear()
                  choosePageComment(null)
                  setMenu(null)
                }}
                onReadOnly={(field) => toast('info', t('fieldReadOnly', { name: field.label || field.name }))}
                reveal={reveal}
                handle={formFields}
              />
              {chosen?.rect ? <SelectionFrame comment={chosen} area={pages[chosen.page - 1]?.area} view={canvasView} drag={drag} /> : null}
              {hover && !drag && !menu && !card ? <CommentTip hover={hover} box={canvasBox} /> : null}
              {card && cardPlace ? (
                <NoteCard
                  key={card.kind === 'edit' ? `edit-${card.comment.id ?? card.comment.index}` : `new-${card.tool}-${card.page}-${card.point.join(',')}`}
                  area={pages[cardPlace.page - 1]?.area}
                  rect={cardPlace.rect}
                  view={canvasView}
                  title={cardTitle}
                  initial={card.kind === 'edit' ? card.comment.contents ?? '' : ''}
                  onRange={setControlRange}
                  onPost={postCard}
                  onCancel={() => { setCard(null); focusPages() }}
                />
              ) : null}
              {!readOnly && toolId === 'select' && chosen && MARKUPS.has(chosen.kind) && !drag && !menu && !card && !picking && !fillMark && !selection.selected?.text && !threadBeside ? (
                <MarkupBar
                  comment={chosen as PageComment}
                  pages={pages}
                  view={canvasView}
                  onCopy={() => void copyMarkup(chosen as PageComment)}
                  onDelete={() => {
                    const item = chosen
                    choosePageComment(null)
                    void leased.run('comment.delete', commentRef(item))
                    focusPages()
                  }}
                  onColor={(color) => void leased.run('comment.edit', { ...commentRef(chosen), color: rgb(color) })}
                  onClose={() => {
                    choosePageComment(null)
                    focusPages()
                  }}
                />
              ) : null}
              {showBar && (!readOnly || leased.enabled('comment.add')) && selection.selected ? (
                <SelectionBar
                  key={JSON.stringify(selection.selected.pages.map((item) => item.rects))}
                  selectFromBar={pageTool.selectFromBar}
                  selected={selection.selected}
                  pages={pages}
                  view={canvasView}
                  onMark={(type) => void mark(type)}
                  onRedact={redactSelection}
                  onCopy={() => {
                    selection.copy()
                    setBarHidden(selection.selected)
                    focusPages()
                  }}
                  composing={composing}
                  onCompose={(open) => {
                    if (open) composeOnSelection()
                    else {
                      setComposing(false)
                      focusPages()
                    }
                  }}
                  onComment={postOnSelection}
                  quote={selectedQuote}
                  refused={commentRefused}
                  searchPeople={frameComments.current?.panelProps.searchPeople}
                  commentOnly={readOnly}
                />
              ) : null}
            </KitDocumentCanvas>
          </div>
          {picking ? (
            <PickBar spec={picking.spec} on={picking.on} field={paramLabel(picking.asking.command.id, picking.spec.key, phrase)} count={picking.points.length} onDone={finishPoints} onCancel={() => endPick(null)} />
          ) : fillMark ? (
            <div className="kui-bar pdf-form-bar pdf-pick-bar" data-testid="pdf-fill-bar" role="status">
              <span>{t(fillMark === 'redact' ? 'redactHelp' : fillMark === 'text' ? 'fillHelpText' : fillMark === 'check' ? 'fillHelpCheck' : 'fillHelpCross')}</span>
              <Button onClick={() => chooseFill(null)} data-testid="pdf-fill-stop">{t('fillStop')}</Button>
            </div>
          ) : null}
          <PageMenu target={menu} onClose={() => setMenu(null)} actions={menuActions} hasSelection={!!selection.selected?.text} pageCount={pages.length} hasComments={objects.comments.length > 0} />
          {reading && playMenu ? (
            <PlayMenu
              at={playMenu}
              onClose={() => setPlayMenu(null)}
              pages={pages.length}
              pen={playPen}
              magnifier={magnifier}
              hasInk={playInk.length > 0}
              actions={{
                go: (to) => {
                  const target = to === 'first' ? 0 : to === 'last' ? pages.length - 1 : Math.max(0, Math.min(pages.length - 1, current + (to === 'next' ? 1 : -1)))
                  if (target !== current) goTo(target)
                },
                goToPage: (n) => { if (n - 1 !== current) goTo(n - 1) },
                magnifier: () => {
                  setMagnifier((on) => !on)
                  setPlayPen('none')
                  setLoupeAt(null)
                },
                pen: (pen) => {
                  setPlayPen(pen)
                  setMagnifier(false)
                  setLoupeAt(null)
                },
                color: (color) => {
                  setPlayColor(color)
                  setPlayPen('pen')
                  setMagnifier(false)
                },
                eraseAll: () => setPlayInk([]),
                end: leaveFullScreen,
              }}
            />
          ) : null}
          {readFull ? (
            <div className="kui-bar pdf-read-bar" role="toolbar" aria-label={t('fullScreen')} data-testid="pdf-read-bar">
              <ZoomControl
                zoom={zoom}
                onZoom={setZoomLevel}
                onFit={() => zoomTo('page')}
                fitIcon={FitPageIcon}
                step={readStep}
                iconSize={14}
                labels={{ out: t('zoomOut'), in: t('zoomIn'), fit: t('fitPage') }}
                shortcuts={{ out: `${zoomMod}-`, in: `${zoomMod}=`, fit: `${zoomMod}0` }}
                parts={['fit', 'out', 'value', 'in']}
                renderValue={() => <span className="pdf-read-zoom" data-testid="pdf-read-zoom">{formatZoom(zoom)}</span>}
                className="pdf-read-zoom-row"
                testId="pdf-read"
              />
              <Button onClick={leaveFullScreen} data-testid="pdf-read-exit">{t('exitFullScreen')}</Button>
            </div>
          ) : null}
          {linkAsk ? <LinkDialog url={linkAsk} onOpen={() => openUrl(linkAsk)} onClose={() => { setLinkAsk(null); focusPages() }} /> : null}
          {asking ? <ParamsDialog key={asking.key} asking={asking} onRun={(params) => runDialog(asking.command, params)} onClose={() => setAsking(null)} onPick={startPick} /> : null}
          {answered ? <AnswerDialog command={answered.command} answer={answered.answer} onClose={() => { setAnswered(null); returnKeyboardLater() }} /> : null}
          {canvasView && panBounds ? <PageScrollbars view={canvasView} bounds={panBounds} controls={viewportId} canvas={canvas} vertical={t('verticalScroll')} horizontal={t('horizontalScroll')} /> : null}
        </div>
      </EditorFrame>
    </KitEditorProvider>
  )
}

const ChevronLeft = TesseraIcons.ChevronLeftIcon
const ChevronRight = TesseraIcons.ChevronRightIcon
const FitPageIcon = TesseraIcons.ScanIcon
/**
 * The reading bar's + and −: the next step of the zoom ladder that changes the zoom visibly (5 % or
 * more): a fitted zoom just under a step (97 %) goes past it.
 */
function readStep(zoom: number, by: 1 | -1): number {
  const next = ladderStep(zoom, by)
  return Math.abs(next / zoom - 1) < 0.05 ? ladderStep(next, by) : next
}

/** The zoom keys' modifier as the tooltips write it. */
const zoomMod = isMac() ? '⌘' : 'Ctrl+'

/** The editor frame's confirm (`useConfirm`, its `ConfirmProvider`), handed to the editor. */
/** The frame's find (`useFrameFind`), handed to the editor: full screen puts the bar away and back. */
function FindHandle({ into }: { into: RefObject<ReturnType<typeof useFrameFind> | null> }) {
  into.current = useFrameFind()
  return null
}

function ConfirmWatch({ into }: { into: RefObject<ReturnType<typeof useConfirm> | null> }) {
  into.current = useConfirm()
  return null
}

/** The comments panel's new thread and its Send button. */
const NEW_THREAD = '[data-testid="pdf-comments-panel-new-thread"]'
const NEW_SEND = `${NEW_THREAD} [data-testid$="-composer-send"]`

/**
 * While the panel's new thread has no place (plan 5.2 D5), its Send is held: disabled (again
 * whenever the panel draws it enabled, as typing does), and Mod+Enter in the field sends nothing;
 * the field's own Escape cancels it (it keeps the keyboard: a press on a page gives it back). The
 * panel has no prop for this, so the editor holds the button itself. Once a place is chosen, Send
 * is as the text says.
 */
function useHoldSend(hold: boolean) {
  useEffect(() => {
    if (!hold) return undefined
    const disable = () => {
      const send = document.querySelector<HTMLButtonElement>(NEW_SEND)
      if (send && !send.disabled) send.disabled = true
    }
    disable()
    const watch = new MutationObserver(disable)
    watch.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['disabled'] })
    const keys = (event: globalThis.KeyboardEvent) => {
      if (event.key === 'Enter' && (event.metaKey || event.ctrlKey) && event.target instanceof Element && event.target.closest(NEW_THREAD)) {
        event.preventDefault()
        event.stopPropagation()
      }
    }
    window.addEventListener('keydown', keys, true)
    return () => {
      watch.disconnect()
      window.removeEventListener('keydown', keys, true)
      const send = document.querySelector<HTMLButtonElement>(NEW_SEND)
      const field = document.querySelector<HTMLTextAreaElement>(`${NEW_THREAD} textarea`)
      if (send) send.disabled = !field?.value.trim()
    }
  }, [hold])
}

/**
 * The editor frame's comments (`useFrameComments`), handed to the editor: its page acts on the
 * thread selected in the panel, and selects there the comment chosen on the page.
 */
function CommentsWatch({ into, activating, onSelected, onRowPressed, onNewClosed, holdSend }: {
  into: RefObject<CommentsController | null>
  /** Set while a double-click or Enter on a row is handled, so `onActivate` edits it in place. */
  activating: { current: boolean }
  onSelected: (id: string | null) => void
  /** A thread's row pressed while it is the selected one already: its place is shown again (H7). */
  onRowPressed: (id: string) => void
  /** The panel's new thread field closed (sent or cancelled): the keyboard goes back to the pages (H10). */
  onNewClosed: () => void
  /** The panel's new thread field has no place yet: its Send is held (plan 5.2 D5). */
  holdSend: boolean
}) {
  const comments = useFrameComments()
  into.current = comments
  useHoldSend(holdSend)
  const selected = comments?.selected ?? null
  const report = useRef(onSelected)
  report.current = onSelected
  useEffect(() => report.current(selected), [selected])
  const pressed = useRef(onRowPressed)
  pressed.current = onRowPressed
  const closed = useRef(onNewClosed)
  closed.current = onNewClosed
  const composing = !!comments?.panelProps.newThread
  const wasComposing = useRef(composing)
  useEffect(() => {
    if (wasComposing.current && !composing) closed.current()
    wasComposing.current = composing
  }, [composing])
  const shown = comments?.available && comments.shown
  useEffect(() => {
    const panel = shown ? document.querySelector<HTMLElement>('[data-testid="pdf-comments-panel"]') : null
    if (!panel) return undefined
    // Expanding a collapsed row can put its reply field or a different row under the second
    // click. Keep the thread the first click selected. A double-click begun in a field stays there.
    let first: { id: string; x: number; y: number; at: number } | null = null
    let activated = false
    const click = (event: MouseEvent) => {
      const previous = first
      first = null
      activated = false
      if (event.button !== 0 || event.detail === 0 || !(event.target instanceof Element)) return
      const frame = into.current
      if (previous && frame?.selected === previous.id && event.timeStamp - previous.at <= 500 &&
          Math.abs(event.clientX - previous.x) <= 6 && Math.abs(event.clientY - previous.y) <= 6) {
        const thread = frame.threads.find((item) => item.id === previous.id)
        if (thread && frame.panelProps.onActivate) {
          event.preventDefault()
          event.stopPropagation()
          activating.current = true
          try {
            frame.panelProps.onActivate(thread)
          } finally {
            activating.current = false
          }
          activated = true
        }
        return
      }
      const inField = !!event.target.closest('textarea, input, select, button, [role="menu"]')
      const row = event.target.closest<HTMLElement>('[data-thread][data-compact]')
      if (row?.dataset.thread && !inField) {
        first = { id: row.dataset.thread, x: event.clientX, y: event.clientY, at: event.timeStamp }
      }
      // Choosing the thread that is selected already (its row open) changes no selection: its place
      // is shown here.
      const thread = event.target.closest<HTMLElement>('[data-thread]')?.dataset.thread
      if (thread && !inField && frame?.selected === thread) pressed.current(thread)
    }
    // A double-click on a row (not in a field) and Enter on a row itself activate it: the panel's
    // `onActivate` runs while this event is handled and edits the row in place. It also runs for a
    // thread chosen in the panel, later, which must not edit it.
    const byHand = () => {
      activating.current = true
      setTimeout(() => { activating.current = false })
    }
    const twice = (event: MouseEvent) => {
      if (activated) {
        event.stopPropagation()
        return
      }
      if (event.target instanceof Element && event.target.closest('[data-thread]') && !event.target.closest('textarea, input, button, [role="menu"]')) byHand()
    }
    const key = (event: globalThis.KeyboardEvent) => {
      if (event.key === 'Enter' && !event.isComposing && event.target instanceof HTMLElement && event.target.dataset.thread !== undefined) byHand()
    }
    panel.addEventListener('click', click, true)
    panel.addEventListener('dblclick', twice, true)
    panel.addEventListener('keydown', key, true)
    return () => {
      panel.removeEventListener('click', click, true)
      panel.removeEventListener('dblclick', twice, true)
      panel.removeEventListener('keydown', key, true)
    }
  }, [activating, into, shown])
  return null
}

/**
 * A thread's text edited in place in the Comments panel (a double-click on its row). When its row
 * goes away before the edit is sent or cancelled (a search or a filter hides it, another thread is
 * chosen), the edit ends: the row comes back without the field, which would otherwise take the
 * keyboard from wherever the person is typing.
 */
function InPlaceEdit({ onGone, ...composer }: CommentComposerProps & { onGone: () => void }) {
  const gone = useRef(onGone)
  gone.current = onGone
  useEffect(() => () => gone.current(), [])
  return <CommentComposer {...composer} />
}

/** No pages selected (one array, so the selection keeps its identity between renders). */
const NO_PAGES: number[] = []

/** A point value as a command takes it: to 1/100 pt. */
const round2 = (value: number) => Math.round(value * 100) / 100

/** The tools that open a card where they are clicked. */
type PlaceTool = 'note' | 'textbox' | 'addText' | 'fillText'

/**
 * The annotation's own id a thread (`thread:<id>`) or a comment (`comment:<id>`) names: what the
 * collaboration scene's rows hold as `tool`.
 */
const annotationId = (id: string | null | undefined) => id?.replace(/^(thread|comment):/, '') ?? null

/** What the editor remembers a comment's look under: its id, else its page and place. */
const styleKey = (item: Pick<PageComment, 'id' | 'page' | 'index'>) => item.id ?? `${item.page}/${item.index}`

/** The Comments tab's commands that act on one comment thread (`id`). */
const COMMENT_COMMANDS = new Set(['comment.delete', 'comment.edit', 'comment.reply', 'comment.resolve', 'comment.setReviewState', 'comment.move', 'comment.mark', 'comment.lock', 'comment.previewImage', 'comment.goto'])

/** The commands that go to a comment, and answer which. */
const COMMENT_STEPS = new Set(['comment.next', 'comment.previous', 'comment.goto'])

/** The box a drag over a page marks for redaction. */
const REDACT_BOX: PickSpec = { key: 'frame', kind: 'rect', min: 1, max: 1 }

/** Whether `command` needs a file, which the host's picker gives. */
const takesFile = (command: KitCommand | undefined) => Object.values((command?.schema ?? {}) as Record<string, { type?: string; required?: boolean }>).some((node) => node.type === 'file' && node.required)

/** The commands the editor frame opens itself when run without parameters (KitCommon 1.0). */
const FRAME_OPENS = new Set(['edit.find', 'edit.replace', 'file.properties', 'file.print', 'file.export', 'comment.add', 'view.comments'])

/**
 * The host's person for a command that writes an author (KitCommon CM-C5): `author` (the
 * identity) and `name` (the name shown), where the command takes them; nothing for a command that
 * only reads (`comment.list`'s `author` filters), or whose `name` is another thing's (a form field's, a scale's).
 */
function personOf(host: HostConnection, command: KitCommand | undefined): Record<string, string> {
  const schema = (command?.schema ?? {}) as Record<string, unknown>
  if (!command?.mutates || !('author' in schema)) return {}
  const access = host.init?.document?.comments
  return {
    ...(access?.me ? { author: access.me } : {}),
    ...('name' in schema && access?.name ? { name: access.name } : {}),
  }
}

/** Whether `params` gives every value `command` requires. */
function hasRequired(command: KitCommand, params: Record<string, unknown>) {
  return Object.entries((command.schema ?? {}) as Record<string, { required?: boolean }>).every(([key, node]) => !node.required || params[key] !== undefined)
}

/** Scrollbars over the pages' bounds: the vertical one always (where the pages are in a long document), the horizontal one when the pages are wider than the view. */
function PageScrollbars({ view, bounds, controls, canvas, vertical, horizontal }: {
  view: KitCanvasView
  bounds: RasterRect
  controls: string
  canvas: RefObject<KitCanvasHandle | null>
  vertical: string
  horizontal: string
}) {
  const height = view.height / view.zoom
  const width = view.width / view.zoom
  const verticalMax = Math.max(0, bounds.y1 - bounds.y0 - height)
  const horizontalMax = Math.max(0, bounds.x1 - bounds.x0 - width)
  return (
    <>
      <Scrollbar label={vertical} controls={controls} value={view.y - bounds.y0} max={verticalMax} page={height} onChange={(value) => canvas.current?.panTo(view.x, bounds.y0 + value)} />
      {horizontalMax > 0.5 ? <Scrollbar label={horizontal} controls={controls} orientation="horizontal" value={view.x - bounds.x0} max={horizontalMax} page={width} onChange={(value) => canvas.current?.panTo(bounds.x0 + value, view.y)} /> : null}
    </>
  )
}
