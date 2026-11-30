/**
 * The status bar's view row: the page layout's switches (Continuous, One
 * Page, Two Page), 1:1, Fit Page (the current page; the canvas's own Fit fitted every page at
 * once: a thin strip at 7 % for a long document), Fit Width, the percentage (click it and type
 * one) with a list of the ladder's steps and the three fits, out by the zoom ladder, a slider, in,
 * and Full Screen; then turning the view.
 */
import { Fragment, useState, type ReactNode } from 'react'
import { IconButton, MenuButton, MenuItem, MenuSeparator, TesseraIcons, TextInput, isMac, useKitEditor } from '@kition/sdk/editor'
import { ZoomControl } from '@kition/tessera/ui'
import { MIN_ZOOM, ZOOM_LADDER, formatZoom, ladderStep, parseZoom } from './view'
import { focusPages, selectOnFocus } from './focus'
import { ROTATE_VIEW_KEYS } from './ribbon/HomeTab'

const ChevronDown = TesseraIcons.ChevronDownIcon
const ActualSize = TesseraIcons.ScanSearchIcon
const FitPage = TesseraIcons.ScanIcon
const FitWidth = TesseraIcons.StretchHorizontalIcon
const Fullscreen = TesseraIcons.FullscreenIcon
const RotateCcw = TesseraIcons.RotateCcwIcon
const RotateCw = TesseraIcons.RotateCwIcon

export type Fit = 'page' | 'width' | 'actual'

/** The top of the zoom slider's range (800 %). */
const SLIDER_MAX = 8

export function ZoomBar({ zoom, onZoom, onFit, rotation, onRotateView, onFullScreen, layout }: {
  zoom: number
  /** Full screen (Cmd+L). */
  onFullScreen: () => void
  /** The page layout's switches, first in the row. */
  layout?: ReactNode
  onZoom: (zoom: number) => void
  onFit: (to: Fit) => void
  /** The view's rotation now (degrees clockwise), and turning it a quarter (the view, not the file). */
  rotation: number
  onRotateView: (degrees: 90 | -90) => void
}) {
  const { t } = useKitEditor()
  const [draft, setDraft] = useState<string | null>(null)
  const mod = isMac() ? '⌘' : 'Ctrl+'
  // The slider moves on a log scale from the lowest zoom to 800 % (ZoomControl's min and max):
  // across the whole range a few pixels jumped hundreds of percent. Higher zooms are on − / +, the
  // field and the list (the slider rests at its end).
  const typed = () => {
    const value = draft == null ? null : parseZoom(draft)
    setDraft(null)
    if (value != null) onZoom(value)
  }
  const icon = (id: string, label: string, keys: string | null, Icon: typeof FitPage, onClick: () => void, key: string) => (
    <IconButton key={key} icon={Icon} iconSize={14} label={label} title={keys ? `${label} (${keys})` : label} onClick={onClick} data-testid={id} />
  )
  // Tessera's ZoomControl draws the row, with the kit's own pieces between: its out,
  // in (by the zoom ladder), Fit Page and slider, the shortcuts in their tooltips, 14 px icons.
  const percent = (
    <Fragment key="percent">
      <TextInput
        size="xs"
        width={64}
        className="pdf-zoom-field"
        value={draft ?? formatZoom(zoom)}
        aria-label={t('zoomPercent')}
        title={t('zoomPercent')}
        {...selectOnFocus}
        onChange={(event) => setDraft(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === 'Enter') {
            event.preventDefault()
            typed()
            focusPages()
          } else if (event.key === 'Escape') {
            event.preventDefault()
            setDraft(null)
            focusPages()
          }
        }}
        onBlur={(event) => {
          setDraft(null)
          delete event.currentTarget.dataset.selecting
        }}
        data-testid="pdf-zoom-field"
      />
      <MenuButton
        align="end"
        placement="auto"
        trigger={({ open, toggle }) => (
          <IconButton icon={ChevronDown} iconSize={14} label={t('zoomLevels')} aria-haspopup="menu" aria-expanded={open} onClick={toggle} data-testid="pdf-zoom-menu" />
        )}
      >
        <MenuItem label={t('fitPage')} shortcut={`${mod}0`} onSelect={() => onFit('page')} testId="pdf-zoom-fit-page" />
        <MenuItem label={t('actualSize')} shortcut={`${mod}1`} onSelect={() => onFit('actual')} testId="pdf-zoom-actual" />
        <MenuItem label={t('fitWidth')} shortcut={`${mod}2`} onSelect={() => onFit('width')} testId="pdf-zoom-fit-width" />
        <MenuSeparator />
        {ZOOM_LADDER.map((step) => (
          <MenuItem key={step} label={formatZoom(step)} checked={Math.abs(step - zoom) < step * 0.001} onSelect={() => onZoom(step)} testId={`pdf-zoom-${Math.round(step * 100)}`} />
        ))}
      </MenuButton>
    </Fragment>
  )
  return (
    <ZoomControl
      zoom={zoom}
      onZoom={onZoom}
      onFit={() => onFit('page')}
      fitIcon={FitPage}
      step={ladderStep}
      min={MIN_ZOOM}
      max={SLIDER_MAX}
      sliderWidth={160}
      iconSize={14}
      labels={{ out: t('zoomOut'), in: t('zoomIn'), fit: t('fitPage'), slider: t('zoom') }}
      shortcuts={{ out: `${mod}-`, in: `${mod}=`, fit: `${mod}0` }}
      className="pdf-zoom"
      testId="pdf-zoom"
      parts={[
        <Fragment key="layout">{layout}</Fragment>,
        icon('pdf-status-actual', t('actualSize'), `${mod}1`, ActualSize, () => onFit('actual'), 'actual'),
        'fit',
        icon('pdf-status-fit-width', t('fitWidth'), `${mod}2`, FitWidth, () => onFit('width'), 'fit-width'),
        percent,
        'out',
        'slider',
        'in',
        icon('pdf-status-full-screen', t('fullScreen'), null, Fullscreen, onFullScreen, 'full-screen'),
        <span key="gap" className="pdf-status-gap" aria-hidden="true" />,
        icon('pdf-status-rotate-view-left', t('rotateViewLeft'), ROTATE_VIEW_KEYS.left, RotateCcw, () => onRotateView(-90), 'rotate-left'),
        <IconButton key="rotate-right" icon={RotateCw} iconSize={14} label={t('rotateViewRight')} title={`${t('rotateViewRight')} (${ROTATE_VIEW_KEYS.right})`} onClick={() => onRotateView(90)} data-rotation={rotation} data-testid="pdf-status-rotate-view-right" />,
        ...(rotation ? [<span key="turned" className="kui-muted pdf-view-turned" data-testid="pdf-view-turned">{t('viewTurned', { degrees: rotation })}</span>] : []),
      ]}
    />
  )
}
