import { useEffect, useState } from 'react'
import { useKitEditor } from '@kition/base/editor'
import { refusalOf } from './answers'

/**
 * What the command `id` lists of the document, asked again after every change, and what a person is told in its place where
 * the engine could not look for it. The frame's own query answers null for a refusal, which reads as nothing there.
 */
export function useListing<R>(id: string, params: Record<string, unknown> = {}): { list: R | null; refused: string | null } {
  const { query, session, t } = useKitEditor()
  const [found, setFound] = useState<{ list: R | null; refused: string | null }>({ list: null, refused: null })
  const key = JSON.stringify(params)
  const { doc } = session
  useEffect(() => {
    if (!doc) return undefined
    let stale = false
    const ask = async () => {
      const asked = JSON.parse(key) as Record<string, unknown>
      const list = await query<R>(id, asked)
      const why = list === null ? refusalOf(await doc.execute(id, asked).then(() => null, (error: unknown) => error)) : null
      if (!stale) setFound({ list, refused: why && t(why.key, why.values) })
    }
    void ask()
    return () => {
      stale = true
    }
  }, [doc, id, key, query, session.change.revision, t])
  return found
}
