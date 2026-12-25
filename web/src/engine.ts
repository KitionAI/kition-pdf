import type { KitModuleManifest } from '@kition/sdk/editor'
import { canvasColor } from './backdrop'
import kit from '../../kit.json'

/**
 * The engine, from this package's own folder, on the host's canvas color. Called after the theme is applied.
 * Its Chinese, Japanese and Arabic fonts are files the kit brings (`resources.lock.json`): the engine names
 * the ones a PDF needs, and a PDF without such text reads none.
 */
export function engineManifest(): KitModuleManifest {
  const canvas = canvasColor()
  return {
    kitId: 'kit.pdf',
    base: new URL('./engine/', document.baseURI).href,
    module: 'kition_pdf_kit',
    documentClass: 'PdfDocument',
    locked: true,
    setup: canvas ? [{ method: 'setBackdrop', args: [canvas] }] : [],
    // What a commenter's read-only session runs, and the annotation objects and fields a comment
    // command changes besides its thread (kit.json `collaboration.comments`).
    commentCommands: kit.collaboration.comments.commands,
    commentObjects: kit.collaboration.comments.objects,
  }
}
