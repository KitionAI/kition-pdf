import type { KitModuleManifest } from '@kition/sdk/editor'
import { canvasColor } from './backdrop'
import kit from '../../kit.json'

/** The engine, from this package's own folder, on the host's canvas color. Called after the theme is applied. */
export function engineManifest(): KitModuleManifest {
  const canvas = canvasColor()
  return {
    kitId: 'kit.pdf',
    base: new URL('./engine/', document.baseURI).href,
    module: 'kition_pdf_kit',
    documentClass: 'PdfDocument',
    // For Chinese a PDF or an edit has no font for (build-engine.sh copies it from kition-fonts); the engine asks for it.
    packageFonts: new URL('./fonts/', document.baseURI).href,
    setup: canvas ? [{ method: 'setBackdrop', args: [canvas] }] : [],
    // What a commenter's read-only session runs, and the annotation objects and fields a comment
    // command changes besides its thread (kit.json `collaboration.comments`).
    commentCommands: kit.collaboration.comments.commands,
    commentObjects: kit.collaboration.comments.objects,
  }
}
