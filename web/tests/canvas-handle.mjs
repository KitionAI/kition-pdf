/**
 * The handle of the editor's canvas (`KitCanvasHandle` of @kition/base/editor: `view`, `zoomTo`,
 * `panTo`), found on the running editor's own React tree; null before the canvas is mounted.
 * It runs in the editor's page and uses nothing outside itself: a page imports it through Vite, or
 * a harness sends its source.
 */
export function canvasHandle() {
  const element = document.querySelector('[data-testid="kit-canvas"]')
  if (!element) return null
  const key = Object.keys(element).find((name) => name.startsWith('__reactFiber'))
  for (let fiber = element[key], i = 0; fiber && i < 80; fiber = fiber.return, i += 1) {
    const handle = fiber.memoizedProps?.ref?.current ?? fiber.memoizedProps?.canvas?.current
    if (handle && typeof handle.view === 'function') return handle
  }
  return null
}
