import { useEffect, useState } from 'react'
import { CollaborationOverlay, useKitEditor, usePresence, type CollaborationLocate, type KitPresence, type RasterView } from '@kition/base/editor'
import type { PdfInfo } from './pdf'
import { asRect, pageSize, screenBox, type Rect } from './page/geometry'
import { parseScope, type Scene } from './leaseScopes'
import { selectionOf, type SelectionResult } from './textSelection'

type Target = Parameters<CollaborationLocate>[0]
type Place = { page: number; rect: Rect }
export function PdfCollaboration({scene, pages, view, local}: {scene: Scene; pages: PdfInfo['pages']; view: RasterView|null; local: KitPresence}) {
  const {host, session} = useKitEditor()
  const {peers} = usePresence(host, local)
  const [glyphs, setGlyphs] = useState<Map<string,Place[]>>(new Map())
  const positions = JSON.stringify(peers.flatMap(p => [p.caret ?? p.textRange?.focus, p.textRange]).filter(Boolean))
  useEffect(() => {
    const doc = session.doc
    if (!doc) return
    let current = true
    const read = async (target: Exclude<Target,string>): Promise<[string,Place[]]> => {
      const [a,b] = 'anchor' in target ? [target.anchor,target.focus] : [target,target]
      const key = JSON.stringify(target)
      const page = scene.pages.indexOf(a.object)+1, endPage = scene.pages.indexOf(b.object)+1
      if (!page || !endPage || a.field !== 'glyph') return [key,[]]
      try {
        const r: SelectionResult = selectionOf(JSON.parse(await doc.execute('text.select',{page,endPage,mode:'range',anchorGlyph:a.offset,focusGlyph:b.offset})))
        return [key,r.pages.flatMap(p => p.rects.flatMap(r => { const rect = asRect(r); return rect ? [{page:p.page,rect}] : [] }))]
      } catch { return [key,[]] }
    }
    void Promise.all((JSON.parse(positions) as Exclude<Target,string>[]).map(read)).then(entries => { if (current) setGlyphs(new Map(entries)) })
    return () => { current = false }
  }, [session.doc,scene,positions])
  const pageRect = (index: number): Place[] => {
    const area = pages[index]?.area
    if (!area) return []
    const [w,h] = pageSize(area)
    return [{page:index+1,rect:[0,0,w,h]}]
  }
  const locate: CollaborationLocate = target => {
    let id = typeof target === 'string' ? target : ('anchor' in target ? target.focus.object : target.object)
    const scope = parseScope(id)
    if (scope) id = scope.type === 'object' ? scope.id : scope.page
    let places = glyphs.get(JSON.stringify(target)) ?? []
    if (!places.length) {
      if (id === 'pdf' || id === '*' || id === 'pdf.pages') places = pages.flatMap((_,i) => pageRect(i))
      else if (scene.pages.includes(id)) places = pageRect(scene.pages.indexOf(id))
      else places = scene.rows.filter(r => r.id === id).flatMap(r => { const rect = asRect(r.frame); return rect ? [{page:r.page,rect}] : pageRect(r.page-1) })
    }
    const caret = typeof target !== 'string' && !('anchor' in target)
    return places.flatMap(p => {
      const box = screenBox(pages[p.page-1]?.area,p.rect,view)
      return box ? [{x:box.left,y:box.top,width:caret ? 2 : box.width,height:box.height}] : []
    })
  }
  return <CollaborationOverlay locate={locate}/>
}
