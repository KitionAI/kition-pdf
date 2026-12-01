// The shared editor test of KitCommon 1.0 (@kition/sdk/dev-host/common-smoke) on the sample
// document, through the development host: the frame's status bar, File menu order, comments button
// and Mod+Alt+M, the command palette, the find bar (Mod+F) and the zoom control. The kit has no
// export formats, so it has no export button.
// node tests/common.mjs [chromium|webkit]
import { chromium, webkit } from 'playwright'
import { createServer } from 'vite'
import { runCommonSmoke } from '@kition/sdk/dev-host/common-smoke'

await runCommonSmoke({
  kit: 'kit.pdf',
  config: new URL('../vite.config.ts', import.meta.url).pathname,
  browser: process.argv[2] === 'webkit' ? webkit : chromium,
  createServer,
  expect: { exports: 0, comments: true, find: true, zoom: true },
})
