/**
 * The page layout's switches, twice, in the ribbon and in the status bar: Continuous, One Page,
 * Two Page (with Separate Cover), and Show Gaps. Each runs `view.setLayout`, which changes no file.
 */
import { IconButton, RibbonGroup, RibbonStack, TesseraIcons, useKitEditor } from '@kition/sdk/editor'
import type { PageLayout } from './layout'
import { NamedButton } from './ribbon/NamedButton'

const OnePage = TesseraIcons.FileIcon
const TwoPage = TesseraIcons.Columns2Icon
const Cover = TesseraIcons.BookOpenIcon
const Continuous = TesseraIcons.Rows2Icon
const Gaps = TesseraIcons.SeparatorHorizontalIcon

export type LayoutChange = Partial<PageLayout>

/** The Home tab's Page Display group. */
export function PageDisplayGroup({ layout, onLayout }: { layout: PageLayout; onLayout: (change: LayoutChange) => void }) {
  const { t } = useKitEditor()
  const two = layout.spread !== 'single'
  return (
    <RibbonGroup label={t('pageDisplay')} icon={TwoPage}>
      <RibbonStack>
        <NamedButton icon={OnePage} label={t('onePage')} pressed={!two} onClick={() => onLayout({ spread: 'single' })} data-testid="pdf-layout-one" primary />
        <NamedButton icon={TwoPage} label={t('twoPage')} pressed={two} onClick={() => onLayout({ spread: layout.spread === 'cover' ? 'cover' : 'two' })} data-testid="pdf-layout-two" primary />
        <NamedButton icon={Cover} label={t('separateCover')} pressed={layout.spread === 'cover'} onClick={() => onLayout({ spread: layout.spread === 'cover' ? 'two' : 'cover' })} data-testid="pdf-layout-cover" />
      </RibbonStack>
      <RibbonStack>
        <NamedButton icon={Continuous} label={t('continuousReading')} pressed={layout.continuous} onClick={() => onLayout({ continuous: !layout.continuous })} data-testid="pdf-layout-continuous" primary />
        <NamedButton icon={Gaps} label={t('pageGaps')} pressed={layout.gaps} onClick={() => onLayout({ gaps: !layout.gaps })} data-testid="pdf-layout-gaps" />
      </RibbonStack>
    </RibbonGroup>
  )
}

/** The status bar's switches: Continuous, One Page, Two Page, at the start of the status bar's row. */
export function LayoutSwitches({ layout, onLayout }: { layout: PageLayout; onLayout: (change: LayoutChange) => void }) {
  const { t } = useKitEditor()
  const two = layout.spread !== 'single'
  const button = (id: string, label: string, Icon: typeof OnePage, pressed: boolean, change: LayoutChange) => (
    <IconButton icon={Icon} iconSize={14} label={label} pressed={pressed} data-pressed={pressed || undefined} onClick={() => onLayout(change)} data-testid={id} />
  )
  return (
    <span className="pdf-layout-switches" role="group" aria-label={t('pageDisplay')}>
      {button('pdf-status-continuous', t('continuousReading'), Continuous, layout.continuous, { continuous: !layout.continuous })}
      {button('pdf-status-one-page', t('onePage'), OnePage, !two, { spread: 'single' })}
      {button('pdf-status-two-page', t('twoPage'), TwoPage, two, { spread: layout.spread === 'cover' ? 'cover' : 'two' })}
    </span>
  )
}
