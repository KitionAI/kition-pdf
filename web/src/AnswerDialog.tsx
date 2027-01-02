import { Button, Dialog, useKitEditor, type KitCommand } from '@kition/base/editor'
import type { Answer } from './answers'

/** What a command answered (`answers.ts`), for a person: a sentence, the rows it is about, and what to do next. */
export function AnswerDialog({ command, answer, onClose }: { command: KitCommand; answer: Answer; onClose: () => void }) {
  const { t, phrase: p } = useKitEditor()
  return (
    <Dialog title={p(command.title)} onClose={onClose} testId="pdf-answer" actions={<Button variant="primary" onClick={onClose} data-testid="pdf-answer-close">{t('close')}</Button>}>
      <p data-testid="pdf-answer-text">{answer.text}</p>
      {answer.rows?.length ? (
        <dl className="pdf-answer-rows" tabIndex={0} aria-label={p(command.title)} data-testid="pdf-answer-rows">
          {answer.rows.map((row, i) => (
            <div key={i}>
              <dt>{row.name}</dt>
              {row.value ? <dd>{row.value}</dd> : null}
            </div>
          ))}
        </dl>
      ) : null}
      {answer.next ? <p className="kui-muted" data-testid="pdf-answer-next">{answer.next}</p> : null}
    </Dialog>
  )
}
