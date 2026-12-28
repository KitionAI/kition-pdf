import { useContext } from 'react'
import { RibbonButton, RibbonPresentationContext, Tooltip, TooltipContent, TooltipTrigger, type RibbonButtonProps } from '@kition/base/editor'

/**
 * A ribbon button that, in Single line's row (where it is its icon alone), names itself with the
 * kit's tooltip as the pointer rests on it, not the browser's title; a hint the button has (its
 * `title`, when other than its name) shows under the name, and its shortcut (`keys`) beside it.
 */
export function NamedButton({ keys, ...props }: RibbonButtonProps & { keys?: string }) {
  const presentation = useContext(RibbonPresentationContext)
  if (presentation !== 'primary') return <RibbonButton {...props} />
  const hint = typeof props.title === 'string' && props.title !== props.label ? props.title : null
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <RibbonButton {...props} title={undefined} />
      </TooltipTrigger>
      <TooltipContent side="bottom" data-testid="pdf-ribbon-tip">
        {props.label}
        {keys ? <span className="pdf-ribbon-tip-keys"> ({keys})</span> : null}
        {hint ? <span className="pdf-ribbon-tip-hint">{hint}</span> : null}
      </TooltipContent>
    </Tooltip>
  )
}
