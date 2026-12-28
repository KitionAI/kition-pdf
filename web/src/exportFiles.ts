import { exportedFiles, type ExportRun, type ExportedFile } from '@kition/base/editor'
import { PICTURE_FORMATS, pagesNamed } from './exportPages'

/**
 * Runs `file.export`: pictures of several pages page by page, so the dialog shows how far it is and
 * stops between two pages (KitCommon CM-F5); anything else, a malformed range too, in one call,
 * which the engine answers or refuses.
 */
export function pageExport(baseName: () => string, pageCount: () => number): ExportRun {
  return async (params, { editor, signal, progress }) => {
    const format = String(params.format)
    const one = async (given: Record<string, unknown>, name: string): Promise<ExportedFile[]> => {
      signal.throwIfAborted()
      const text = await editor.session.run('file.export', given)
      if (text === null) throw new Error('the export did not run')
      signal.throwIfAborted()
      const doc = editor.session.doc
      return exportedFiles(JSON.parse(text), { format, baseName: name, dataField: 'data', ...(doc ? { takeOutput: (id: string) => doc.takeOutput(id) } : {}) })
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
