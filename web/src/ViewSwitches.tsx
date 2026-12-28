/**
 * The status bar's view row before the frame's zoom control: the page layout's switches
 * (Continuous, One Page, Two Page), Full Screen, and turning the view. Zoom itself (out, the
 * slider, in, the percentage and its menu with Fit, Fit Width and Actual Size) is the editor
 * frame's `ZoomControl` at the bar's right end (KitCommon CM-S2).
 */
import type { ReactNode } from 'react'
import { IconButton, TesseraIcons, useKitEditor } from '@kition/base/editor'
import { ROTATE_VIEW_KEYS } from './ribbon/HomeTab'

const Fullscreen = TesseraIcons.FullscreenIcon
const RotateCcw = TesseraIcons.RotateCcwIcon
const RotateCw = TesseraIcons.RotateCwIcon

export type Fit = 'page' | 'width' | 'actual'

export function ViewSwitches({ rotation, onRotateView, onFullScreen, layout }: {
  /** Full screen (Cmd+L). */
  onFullScreen: () => void
  /** The page layout's switches, first in the row. */
  layout?: ReactNode
  /** The view's rotation now (degrees clockwise), and turning it a quarter (the view, not the file). */
  rotation: number
  onRotateView: (degrees: 90 | -90) => void
}) {
  const { t } = useKitEditor()
  return (
    <span className="pdf-view-switches" data-testid="pdf-view-switches">
      {layout}
      <IconButton icon={Fullscreen} iconSize={14} label={t('fullScreen')} title={t('fullScreen')} onClick={onFullScreen} data-testid="pdf-status-full-screen" />
      <span className="pdf-status-gap" aria-hidden="true" />
      <IconButton icon={RotateCcw} iconSize={14} label={t('rotateViewLeft')} title={`${t('rotateViewLeft')} (${ROTATE_VIEW_KEYS.left})`} onClick={() => onRotateView(-90)} data-testid="pdf-status-rotate-view-left" />
      <IconButton icon={RotateCw} iconSize={14} label={t('rotateViewRight')} title={`${t('rotateViewRight')} (${ROTATE_VIEW_KEYS.right})`} onClick={() => onRotateView(90)} data-rotation={rotation} data-testid="pdf-status-rotate-view-right" />
      {rotation ? <span className="kui-muted pdf-view-turned" data-testid="pdf-view-turned">{t('viewTurned', { degrees: rotation })}</span> : null}
    </span>
  )
}
