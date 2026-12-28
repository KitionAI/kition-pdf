# Dashed hairlines in the editor's worker

`tests/dash.mjs` renders the dashed zero-width stroke fixtures of `kition-pdf-render` in the real
editor's worker, in Chromium and WebKit, at scales 1, 2 and 4, and checks each sample against its
control. The fixtures and what they cover are described in
[docs/features/mixed-dash-caps.md](../../docs/features/mixed-dash-caps.md).

`pnpm test:dash` runs it as CI does (`tests/ci.mjs dash`): it exports the fixtures from the Rust
test `dashed_hairline` into `target/kit-ci/dash`, pins their SHA-256 (`tests/dash-manifest.mjs`)
and runs the harness against the engine in `public/engine`. `pnpm test:dash-unit` runs the
helpers' unit tests. By hand:

```sh
cd web
node tests/dash-manifest.mjs --raw <fixture-dir>/manifest.raw.json --out <fixture-dir>/manifest-pinned.json
node tests/dash.mjs --manifest <fixture-dir>/manifest-pinned.json --engine-dir public/engine \
  --out <report.json> --browser chromium
```

`--shared-dir` runs against another copy of `@kition/base` instead of the installed one.

- Each PDF opens in a fresh browser context; an operation has 20 seconds and its cleanup 60.
  Passed, failed, timed-out and untested results are reported apart.
- Straight lines are checked against dash intervals computed from the pattern, phase and length,
  then transformed: an on-run is 0.65 to 1.5 device pixels wide, centred within 0.65 pixels and
  continuous, a gap at most 0.1 pixel wide; two device pixels at each end are left out.
- Curves, closed paths, clips and zero gaps are checked with written ink and white probes, and
  each sample is compared with its control over the whole image (at most 2 per channel apart,
  opaque alpha; exact equality is reported on its own).
- The report keeps hashes and measurements, not pixels.
