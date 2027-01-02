/**
 * A command's parameters dialog, in place of the SDK's general one (whose form closes on any
 * failure, drops what was typed and names every field by its parameter): the fields have people's
 * names and say what to type; lists, points and rectangles are typed as `3, 5`, `2-4` or
 * `300, 400` (`params.ts`); a value that is not one is refused at its field before anything runs,
 * and an error the command answers stays in the dialog, under the field it names, with everything
 * typed kept. Field ids are the SDK form's (`param-<name>`), and the Run button's test id too.
 * A point, a rectangle or a list of points of a command that takes a page has a button beside it:
 * the dialog goes away while the person points at the page (`page/pick.ts`), and comes
 * back with the value and the page filled in and everything else as it was typed.
 * A form that shows how a thing is says so where it does not know (Leave as it is), and a value that is
 * emptied is sent as none, or refused at its field where there is no such thing.
 * Which fields a command has for a person, their names, what must be given and what is chosen from the
 * document is in `commandForms.ts`.
 */
import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { Button, Checkbox, Dialog, Disclosure, PasswordInput, Select, TextInput, useKitEditor, type KitCommand } from '@kition/base/editor'
import { FORMS, type Choice } from './commandForms'
import { CHOICE_LABELS, PARAM_LABELS, errorField, humanize, initialText, isColor, isOptions, isShare, isSides, isSidesShare, parseValue, withBounds, type ParamError, type ParamNode } from './params'
import { pickSpec, type PickSpec } from './page/pick'

/** A long form shows what must be (or was) given first, the rest under "More options". */
const FOLD_AFTER = 6

export type Asking = {
  command: KitCommand
  values: Record<string, unknown>
  /** Values the dialog passes on without a field (the selected comment's id). */
  fixed?: Record<string, unknown>
  /** What the document has to choose from, for the fields of `choose`, and the one (its place in the list) each starts with. */
  choices?: Record<string, Choice[]>
  chosen?: Record<string, string>
  /** What the form says in place of its own note: there is nothing to choose from, and the command does this all the same. */
  note?: string
  /** What was typed before the dialog went away to point at the page (it wins over `values`). */
  texts?: Record<string, string>
  /** The field to give the keyboard to as the dialog opens (the one just picked). */
  focus?: string
  /** More options was open before the dialog went away to point at the page. */
  moreShown?: boolean
}

/** A field's label as `command`'s dialog shows it, in the editor's language. */
export function paramLabel(command: string, key: string, phrase: (text: string) => string) {
  return phrase(FORMS[command]?.names?.[key] ?? PARAM_LABELS[key] ?? humanize(key))
}

/** The English name of a choice of `command`'s field. */
export const choiceLabel = (command: string, key: string, choice: string) => FORMS[command]?.choices?.[key]?.[choice] ?? CHOICE_LABELS[choice] ?? humanize(choice)

const words = (text: string) => text.split(',').filter(Boolean)

export function ParamsDialog({ asking, onRun, onClose, onPick }: {
  asking: Asking
  onRun: (params: Record<string, unknown>) => Promise<unknown>
  onClose: () => void
  /**
   * Puts the dialog away to point at the page for `spec`'s field, with what is typed now and whether More options is open;
   * `on` is the page (1-based) it must be on, where it is not any.
   */
  onPick?: (spec: PickSpec, texts: Record<string, string>, moreShown: boolean, on: number | null) => void
}) {
  const { t, phrase: p } = useKitEditor()
  const { command, fixed = {}, choices = {} } = asking
  const form = FORMS[command.id]
  const schema = useMemo(() => Object.fromEntries(Object.entries((command.schema ?? {}) as Record<string, ParamNode>).filter(([key]) => !(key in fixed)).map(([key, node]) => {
    const bounded = withBounds(node)
    const named = form?.choices?.[key]
    // A value of several types that a person picks one of (the zoom a file opens with).
    return [key, named && !bounded.enum ? { ...bounded, enum: Object.keys(named) } : bounded]
  })), [command, fixed, form])
  const entries: [string, ParamNode][] = form
    ? form.fields.filter((key) => (form.choose?.[key] ? !choices[key] || choices[key].length > 0 || form.choose[key].optional : key in schema)).map((key) => [key, form.choose?.[key] ? { required: !form.choose[key].optional } : schema[key]])
    : Object.entries(schema)
  /** What the fields start with: the values given, and how the thing chosen from the document is now. */
  const startOf = (typed: Record<string, string>) => {
    const given: Record<string, unknown> = { ...asking.values }
    for (const key of Object.keys(choices)) if (!form?.choose?.[key].several) Object.assign(given, choices[key][Number(typed[key] || NaN)]?.now)
    return given
  }
  const textsOf = (typed: Record<string, string>) => {
    const given = startOf(typed)
    // How a thing is, as far as it is known: what is not is empty here, and its field says so.
    return Object.fromEntries(entries.map(([key, node]) => [key, form?.choose?.[key] ? (typed[key] ?? '') : form?.changes && given[key] === undefined ? '' : initialText(node, given[key])]))
  }
  /** `current` with the other ways to say it empty, now that `key` says it. */
  const alone = (current: Record<string, string>, key: string | undefined) => {
    const mine = key && form?.either?.find((way) => way.includes(key))
    if (!mine || !(current[key] ?? '').trim()) return current
    return { ...current, ...Object.fromEntries(form!.either!.filter((way) => way !== mine).flat().map((other) => [other, ''])) }
  }
  const firstChosen = useMemo(() => Object.fromEntries(Object.entries(choices).map(([key, list]) => [key, form?.choose?.[key].several ? list.map((_, i) => i).join(',') : asking.chosen?.[key] ?? (form?.choose?.[key].optional ? '' : '0')])), [choices, asking.chosen, form])
  const [texts, setTexts] = useState<Record<string, string>>(() => alone({ ...textsOf({ ...firstChosen, ...asking.texts }), ...asking.texts }, asking.focus))
  const [again, setAgain] = useState<Record<string, string>>({})
  const given = startOf(texts)
  const started = textsOf(texts)
  const [errors, setErrors] = useState<Record<string, string>>({})
  const [failure, setFailure] = useState<string | null>(null)
  const [running, setRunning] = useState(false)
  const element = useRef<HTMLFormElement>(null)

  // The fields that belong with what is typed (the password that protects the limits is there before they are).
  const typed = { ...Object.fromEntries(Object.entries(given).map(([key, value]) => [key, String(value ?? '')])), ...texts }
  const belongs = entries.filter(([key]) => form?.when?.[key]?.(typed) ?? true)
  // A form that shows how things are shows all of it.
  const fold = !form?.changes && belongs.length > FOLD_AFTER
  const required = ([key, node]: [string, ParamNode]) => !!node.required || !!form?.needs?.includes(key)
  const askedFor = (entry: [string, ParamNode]) => required(entry) || given[entry[0]] !== undefined || !!form?.oneOf?.includes(entry[0]) || !!form?.either?.some((way) => way.includes(entry[0]))
  const pickable = ([key, node]: [string, ParamNode]) => !!onPick && pickSpec(command.id, key, node, schema) != null
  // A command whose place is none of the fields shown first (a redaction's box) shows its
  // fields that can be picked on the page first too.
  const placeFirst = !belongs.some((entry) => askedFor(entry) && pickable(entry))
  const shownFirst = (entry: [string, ParamNode]) => !fold || askedFor(entry) || (placeFirst && pickable(entry))
  const main = belongs.filter(shownFirst)
  const more = belongs.filter((entry) => !shownFirst(entry))
  const moreOpen = more.some(([key]) => errors[key] || key === asking.focus)
  // More options folded (as people leave it), or as it was before pointing at the page; a field
  // there with an error or picked on the page opens it.
  const [moreShown, setMoreShown] = useState(!!asking.moreShown)

  const label = (key: string) => paramLabel(command.id, key, p)
  const hint = (key: string, node: ParamNode): string | null => {
    if (isSides(node)) return t(isSidesShare(node) ? 'hintSidesShare' : 'hintSides')
    if (isShare(node)) return t('hintShare')
    if (isColor(node)) return t('hintColor')
    if (isOptions(node)) return t('hintWords')
    if (node.type !== 'array') return null
    if (node.items?.type === 'integer') return t(key === 'pages' && form?.everyPage ? 'hintEveryPage' : 'hintPages')
    if (node.items?.type === 'number') return node.maxItems === 2 && node.minItems === 2 ? t('hintPoint') : node.maxItems === 4 && node.minItems === 4 ? t('hintRect') : t('hintNumbers')
    if (node.items?.type === 'array') return t('hintPoints')
    if (node.items?.type === 'string') return t('hintWords')
    return null
  }
  const message = (error: ParamError): string => {
    switch (error.kind) {
      case 'pages': return t('errorPages')
      case 'numbers': return error.count ? t('errorNumbersCount', { count: error.count }) : t('errorNumbers')
      case 'points': return t('errorPoints')
      case 'number': return t('errorNumber')
      case 'whole': return t('errorWhole')
      case 'empty': return t('errorEmpty')
      case 'json': return t('errorJson')
      case 'count': return error.max === error.min ? t('errorCountExact', { count: error.min }) : error.max === null ? t('errorCountMin', { min: error.min }) : t('errorCountRange', { min: error.min, max: error.max })
    }
  }
  const focusField = (key: string) => requestAnimationFrame(() => element.current?.querySelector<HTMLElement>(`#param-${CSS.escape(key)}`)?.focus())
  // Back from the page: the keyboard on the field that was picked (after the dialog's own focus).
  useEffect(() => {
    if (!asking.focus) return undefined
    const late = window.setTimeout(() => focusField(asking.focus!), 0)
    return () => window.clearTimeout(late)
  }, [asking.focus])

  const empty = (key: string) => (texts[key] ?? '').trim() === ''
  /** Something the document does not tell, in a form that shows how things are. */
  const unknown = (key: string) => !!form?.changes && !form.choose?.[key] && given[key] === undefined
  // A way that is half given is none; a thing that was not said in any way before may stay so.
  const said = (of: Record<string, string>) => !!form?.either?.some((way) => way.every((key) => (of[key] ?? '').trim() !== ''))
  /** The page (1-based) a place is pointed at on, where it is not any: the one of the thing chosen, or of the places given already. */
  const pageOf = (key: string): number | null => {
    for (const [name, list] of Object.entries(choices)) {
      const page = list[Number(texts[name] || NaN)]?.params.page
      if (typeof page === 'number') return page
    }
    return form?.onePage && belongs.some((entry) => entry[0] !== key && pickable(entry) && !empty(entry[0])) ? Number(texts.page) || null : null
  }
  const missing =
    belongs.some((entry) => required(entry) && empty(entry[0])) ||
    (!!form?.oneOf && form.oneOf.every(empty)) ||
    (!!form?.either && !said(texts) && (!form.changes || said(started))) ||
    (!!form?.changes && belongs.every(([key]) => !!form.choose?.[key] || texts[key] === started[key]))
  const submit = async () => {
    if (missing || running) return
    const params: Record<string, unknown> = { ...fixed }
    const refused: Record<string, string> = {}
    for (const [key, node] of belongs) {
      const text = texts[key] ?? ''
      const choose = form?.choose?.[key]
      if (choose) {
        const picked = words(text).map((at) => choices[key]?.[Number(at)]?.params ?? {})
        if (choose.several) for (const one of picked) for (const [name, value] of Object.entries(one)) params[name] = [...((params[name] as unknown[]) ?? []), value]
        else Object.assign(params, ...picked)
        continue
      }
      if (form?.changes && text === started[key]) continue
      if (form?.secret?.includes(key) && text !== (again[key] ?? '')) {
        refused[key] = p("The passwords don't match.")
        continue
      }
      const parsed = parseValue(node, text, given[key])
      if ('error' in parsed) refused[key] = message(parsed.error)
      else if (parsed.value !== undefined) params[key] = parsed.value
      // What had a value and has none any more: none is sent, unless another way says it now.
      else if (form?.changes && !form.either?.some((way) => way.includes(key))) {
        if (form.emptied && key in form.emptied) params[key] = form.emptied[key]
        else refused[key] = t('errorEmpty')
      }
    }
    for (const [key, others] of Object.entries(form?.along ?? {})) if (key in params) {
      for (const other of others) if (!(other in params) && !empty(other)) params[other] = (parseValue(schema[other], texts[other]) as { value: unknown }).value
    }
    setErrors(refused)
    setFailure(null)
    const first = Object.keys(refused)[0]
    if (first) {
      focusField(first)
      return
    }
    setRunning(true)
    try {
      await onRun(params)
    } catch (error) {
      const text = error instanceof Error ? error.message : String(error)
      const key = errorField(text, belongs.map(([name]) => name))
      if (key) {
        setErrors({ [key]: text })
        focusField(key)
      } else setFailure(text)
    } finally {
      setRunning(false)
    }
  }

  const field = ([key, node]: [string, ParamNode]): ReactNode[] => {
    const choose = form?.choose?.[key]
    const set = (value: string) => {
      // Another thing chosen: the other fields show how that one is.
      setTexts((current) => (choose && !choose.optional && !choose.several ? { ...textsOf({ ...current, [key]: value }), [key]: value } : alone({ ...current, [key]: value }, key)))
      // A password taken away takes its second typing with it.
      if (!value && again[key]) setAgain(({ [key]: _gone, ...rest }) => rest)
      if (errors[key]) setErrors(({ [key]: _gone, ...rest }) => rest)
    }
    const id = `param-${key}`
    const help = choose ? null : hint(key, node)
    const error = errors[key]
    const described = error ? `${id}-error` : help ? `${id}-hint` : undefined
    const asItIs = unknown(key) ? { placeholder: p('Leave as it is') } : {}
    const typing = { id, size: 'xs' as const, value: texts[key], 'aria-invalid': !!error, 'aria-describedby': described, onChange: (event: { target: { value: string } }) => set(event.target.value) }
    const control = choose?.several ? (
      <div id={id} role="group" aria-label={label(key)} className="pdf-param-checks">
        {(choices[key] ?? []).map((choice, i) => (
          <Checkbox key={choice.label} size="xs" label={choice.label} checked={words(texts[key]).includes(String(i))} onChange={(on) => set((choices[key] ?? []).map((_, at) => String(at)).filter((at) => (at === String(i) ? on : words(texts[key]).includes(at))).join(','))} />
        ))}
      </div>
    ) : choose ? (
      <Select {...typing}>
        {choose.optional ? <option value="">{p('None')}</option> : null}
        {(choices[key] ?? []).map((choice, i) => (
          <option key={i} value={String(i)}>{choice.label}</option>
        ))}
      </Select>
    ) : form?.secret?.includes(key) ? (
      <>
        <PasswordInput {...typing} autoComplete="new-password" />
        {texts[key] ? <PasswordInput size="xs" value={again[key] ?? ''} placeholder={t('passwordAgain')} aria-label={t('passwordAgain')} autoComplete="new-password" data-testid={`pdf-param-again-${key}`} onChange={(event) => setAgain((current) => ({ ...current, [key]: event.target.value }))} /> : null}
      </>
    ) : isColor(node) ? (
      <div className="pdf-param-color">
        <TextInput {...typing} {...asItIs} type="text" />
        <input type="color" aria-label={label(key)} value={/^#[0-9a-f]{6}$/i.test(texts[key] ?? '') ? texts[key].toLowerCase() : '#000000'} onChange={(event) => set(event.target.value.toUpperCase())} data-testid={`pdf-param-color-${key}`} />
      </div>
    ) : node.enum?.length ? (
      <Select {...typing}>
        {required([key, node]) || (texts[key] && form?.start?.[key] !== undefined) || (form?.changes && started[key] !== '') ? null : <option value="">{unknown(key) ? p('Leave as it is') : ''}</option>}
        {texts[key] && !node.enum.map(String).includes(texts[key]) ? <option value={texts[key]}>{/^\d/.test(texts[key]) ? `${texts[key]}%` : texts[key]}</option> : null}
        {node.enum.map((choice) => (
          <option key={String(choice)} value={String(choice)}>
            {p(choiceLabel(command.id, key, String(choice)))}
          </option>
        ))}
      </Select>
    ) : node.type === 'boolean' && unknown(key) ? (
      <Select {...typing}>
        <option value="">{p('Leave as it is')}</option>
        <option value="true">{p('Yes')}</option>
        <option value="false">{p('No')}</option>
      </Select>
    ) : node.type === 'boolean' ? (
      <Checkbox id={id} size="xs" checked={texts[key] === 'true'} onChange={(checked) => set(String(checked))} />
    ) : (
      <TextInput {...typing} {...asItIs} type={node.type === 'number' || node.type === 'integer' ? 'number' : 'text'} />
    )
    const pick = onPick ? pickSpec(command.id, key, node, schema) : null
    const pickLabel = pick ? t(pick.kind === 'point' ? 'pickPoint' : pick.kind === 'rect' ? 'pickRect' : 'pickPoints') : ''
    const picked = pick ? (
      <div className="pdf-param-pick">
        {control}
        <Button onClick={() => onPick?.(pick, texts, moreShown || moreOpen, pageOf(key))} disabled={running} data-testid={`pdf-param-pick-${key}`}>{pickLabel}</Button>
      </div>
    ) : control
    return [
      <label key={`${key}-label`} htmlFor={id}>
        {label(key)}
        {required([key, node]) ? <span title={t('required')}> *</span> : null}
      </label>,
      <div key={key} className="pdf-param">
        {picked}
        {error ? (
          <span id={`${id}-error`} className="pdf-param-error" role="alert" data-testid={`pdf-param-error-${key}`}>{error}</span>
        ) : help ? (
          <span id={`${id}-hint`} className="pdf-param-hint kui-muted">{help}</span>
        ) : null}
      </div>,
    ]
  }

  return (
    <Dialog
      title={p(command.title)}
      onClose={onClose}
      testId="pdf-params-dialog"
      actions={
        <>
          <Button onClick={onClose}>{t('cancel')}</Button>
          <Button variant="primary" disabled={missing || running} onClick={() => void submit()} data-testid="command-dialog-run">
            {t('run')}
          </Button>
        </>
      }
    >
      <form
        ref={element}
        onSubmit={(event) => {
          event.preventDefault()
          void submit()
        }}
      >
        {asking.note ?? form?.note ? <p className="pdf-params-note kui-muted" data-testid="pdf-params-note">{asking.note ?? t(form!.note!)}</p> : null}
        {failure ? <p className="pdf-param-error pdf-param-failure" role="alert" data-testid="pdf-param-failure">{failure}</p> : null}
        <div className="kui-param-grid">{main.flatMap(field)}</div>
        {more.length ? (
          <Disclosure title={t('moreOptions')} open={moreShown || moreOpen} onOpenChange={setMoreShown} className="pdf-params-more" testId="pdf-params-more">
            <div className="kui-param-grid">{more.flatMap(field)}</div>
          </Disclosure>
        ) : null}
        <button type="submit" hidden />
      </form>
    </Dialog>
  )
}
