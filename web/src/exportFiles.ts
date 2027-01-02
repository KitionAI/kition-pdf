import { exportedFiles, type ExportRun, type ExportedFile, type Strings } from '@kition/base/editor'
import { PICTURE_FORMATS, exportLacks, exportNotice, pagesNamed } from './exportPages'

/**
 * Runs `file.export`: pictures of several pages page by page, so the dialog shows how far it is and
 * stops between two pages (KitCommon CM-F5); anything else, a malformed range too, in one call,
 * which the engine answers or refuses. An export that could not read a page in full is made all the
 * same: its file says what it may lack (`warnings`) in the editor's language, which the frame's one
 * notice of the export shows under the file's name; the console gets the page, and nothing of the document.
 */
export function pageExport(baseName: () => string, pageCount: () => number, t: Strings): ExportRun {
  return async (params, { editor, signal, progress }) => {
    const format = String(params.format)
    const one = async (given: Record<string, unknown>, name: string): Promise<ExportedFile[]> => {
      signal.throwIfAborted()
      const text = await editor.session.run('file.export', given)
      if (text === null) throw new Error('the export did not run')
      signal.throwIfAborted()
      const doc = editor.session.doc
      const answer: unknown = JSON.parse(text)
      const why = exportNotice(answer)
      if (why) console.warn(`file.export: ${why}`)
      const warnings = exportLacks(answer, t)
      const files = await exportedFiles(answer, { format, baseName: name, dataField: 'data', ...(doc ? { takeOutput: (id: string) => doc.takeOutput(id) } : {}) })
      return files.map(({ warnings: _engine, ...file }, index) => (index === 0 && warnings.length ? { ...file, warnings } : file))
    }
    const pages = PICTURE_FORMATS.includes(format) ? pagesNamed(params.pages, pageCount()) : []
    if (pages.length < 2) return one(params, baseName())
    const files: ExportedFile[] = []
    for (const [done, page] of pages.entries()) {
      progress({ fraction: done / pages.length })
      files.push(...(await one({ ...params, pages: String(page) }, `${baseName()} ${page}`)))
    }
    return files
  }
}
