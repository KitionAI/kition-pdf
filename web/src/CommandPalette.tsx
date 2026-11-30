/**
 * The command palette (Cmd+K): every command of the editor's menus, found by what is typed (its
 * name in the editor's language or in English, or its id); ↑ ↓ choose, Enter runs (a command that
 * needs values opens its dialog), Escape closes. While it is open the editor's other keys wait.
 * The keyboard stays in the field: the list (Tessera's SuggestionList) hears its keys from it and
 * names the chosen row with aria-activedescendant. A command that cannot run now is listed, muted,
 * and passed over by the keys and the pointer.
 */
import { useMemo, useRef, useState } from 'react'
import { Button, Dialog, TextInput, useKitEditor, type KitCommand } from '@kition/sdk/editor'
import { SuggestionList } from '@kition/tessera/ui'
import { paletteMatches } from './finding'

/** How many commands the list shows at once (typing narrows it). */
const SHOWN = 60

export function CommandPalette({ commands, onRun, onClose }: {
  commands: readonly KitCommand[]
  onRun: (id: string) => void
  onClose: () => void
}) {
  const { t, phrase: p, enabled } = useKitEditor()
  const [typed, setTyped] = useState('')
  const field = useRef<HTMLInputElement>(null)
  const named = useMemo(
    () => commands.filter((command) => command.menu?.length && command.title).map((command) => ({ id: command.id, title: command.title, shown: p(command.title) })),
    [commands, p],
  )
  const found = paletteMatches(named, typed).slice(0, SHOWN)
  const run = (id: string) => {
    if (!enabled(id)) return
    onClose()
    onRun(id)
  }
  return (
    <Dialog title={t('commandPalette')} onClose={onClose} testId="pdf-palette" actions={<Button onClick={onClose}>{t('cancel')}</Button>}>
      <TextInput
        ref={field}
        size="xs"
        className="pdf-palette-field"
        autoFocus
        value={typed}
        placeholder={t('commandPaletteHint')}
        aria-label={t('commandPalette')}
        onChange={(event) => setTyped(event.target.value)}
        data-testid="pdf-palette-field"
      />
      <SuggestionList
        id="pdf-palette-list"
        className="pdf-palette-list"
        label={t('commandPalette')}
        keysFrom={field}
        resetKey={typed}
        maxHeight={320}
        rows={found.map((command) => {
          const off = !enabled(command.id)
          return {
            key: command.id,
            label: command.shown,
            disabled: off,
            trailing: off ? <span className="kui-muted pdf-palette-off">{t('commandUnavailable')}</span> : undefined,
            testId: 'pdf-palette-item',
            data: { command: command.id },
          }
        })}
        onActivate={run}
        empty={<p className="kui-muted pdf-empty" data-testid="pdf-palette-empty">{t('commandPaletteNone')}</p>}
        testId="pdf-palette-list"
      />
    </Dialog>
  )
}
