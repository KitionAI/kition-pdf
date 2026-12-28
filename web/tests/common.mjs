// The shared editor test of KitCommon 1.0 (@kition/base/dev-host/common-smoke) on the sample
// document, through the development host: the frame's status bar, File menu order, comments button
// and Mod+Alt+M, the command palette, the find bar (Mod+F), the zoom control, and File › Export…
// with its dialog and every format of kit.json's `exports`.
// node tests/common.mjs [chromium|webkit]
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'
import { runCommonSmoke } from '@kition/base/dev-host/common-smoke'
import manifest from '../../kit.json' with { type: 'json' }

await runCommonSmoke({
  kit: 'kit.pdf',
  config: new URL('../vite.config.ts', import.meta.url).pathname,
  browser: process.argv[2] === 'webkit' ? webkit : chromium,
  createServer,
  expect: { exports: manifest.exports.length, comments: true, find: true, zoom: true },
})
