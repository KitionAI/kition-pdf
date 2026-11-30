# Browser performance baseline

`tests/performance.mjs` opens PDFs from a local corpus in the real editor and measures navigation,
zoom, a comment's refresh and memory. It needs a corpus that is never committed, so it is not part
of the kit's CI run (`.github/kit-ci.json`). Run one benchmark at a time, after the other tests:

```sh
cd web && pnpm engine
node tests/performance.mjs --manifest <manifest.json> --out <report.json> --browser chromium
```

The manifest has `cases`, each with an absolute `path`, `pages` (at least two), an optional
`sha256` and an ASCII `group`. Paths and document text are never copied into the report; corpus
files are never saved or modified. `KITION_ENGINE_REVISION` and `KITION_ENGINE_PROFILE` record the
engine build the report describes (without them the report says the profile is unspecified).

- By default each case runs 100 two-page round trips after a 40-page sequential window and jumps
  to the first, middle and last pages, three zoom operations and one comment refresh through the
  host. `--cycles` and `--window-pages` shorten a run for a check of the harness.
- `--scroll-pages 20` measures scrolling instead: at device pixel ratio 2 and Fit Width, a wheel
  event of 60 pixels every 16 ms down past page 21 and back up. The report gives repaints per
  second, wheel event to next repaint (p50, p95) and the worker render requests it cost.
- A sample completes only when the render dispatched after the action is drawn on the live
  canvas for the requested page and stays there for two animation frames; a timeout is never
  counted as a fast result. Percentiles are nearest rank over the completed samples, with the
  planned, completed, failed, timed-out and untested counts beside them.
- Memory is reported as the browser process tree's RSS (sampled every two seconds), the worker's
  WebAssembly linear-memory capacity and the canvases' pixel bytes. These are numbers only: nothing
  passes or fails on a duration or a size.
