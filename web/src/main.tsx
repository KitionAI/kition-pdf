import { createRoot } from 'react-dom/client'
import { connectHost, createKitStrings, loadPhrases, withPhrases } from '@kition/base/editor'
import '@kition/base/editor/styles.css'
import './app.css'
import { App } from './App'
import { CATALOGS, PHRASES } from './strings'
import { keepCommentsInFile } from './hostComments'
import manifest from '../../kit.json'
import './commandIcons'

const root = createRoot(document.getElementById('root')!)

// Opened outside a host, the page says where it belongs instead of waiting forever.
const alone = window.setTimeout(() => {
  const t = createKitStrings(CATALOGS, navigator.language)
  root.render(<div className="kui-alone">{t('noHost')}</div>)
}, 3000)

// The upstream editor's translations of its English labels and command titles, and this editor's own.
const UPSTREAM = import.meta.glob('./i18n/upstream/*.tsv', { query: '?raw', import: 'default' })

// `agent`: the kit's agent declarations, so the editor refuses on the agent path the parameters the
// kit keeps for a person (`agent.editorOnly` `<command>#<parameter>`), as its headless kit does.
const kit = { id: 'kit.pdf', version: '0.2.2027010100', capabilities: ['ai', 'kdm-state', 'lease', 'presence', 'history-authors'], brand: manifest.ui.brand, display: manifest.ui.display, exports: manifest.exports, exportData: manifest.agent.export.data, agent: manifest.agent }
void connectHost(kit).then(async (host) => {
  window.clearTimeout(alone)
  // Comments are the PDF's annotations on every host, Kition One too (no `comment-anchors`).
  keepCommentsInFile(host)
  const phrase = withPhrases(await loadPhrases(UPSTREAM, host.init.locale), PHRASES, host.init.locale)
  // No StrictMode: its doubled effects would open the document twice, in two engine workers.
  root.render(<App host={host} phrase={phrase} />)
})
