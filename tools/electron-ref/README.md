# electron-ref

Regenerates the expected outputs (`tests/electron/**/*.out`) with a real Electron 44.8.0, the
reference version of Rustron's Electron layer.

```
node tools/electron-ref/run.mjs --electron ~/Documents/GitHub/hml/node_modules/electron/dist/electron \
  [--case <area>/<name>]... [--check]
```

Needs a display (or `--ozone-platform=headless`, which not every case survives). Cases marked
`// rustron-only` are skipped. Commit regenerated outputs only when the change is intended.

Electron shows a blocking dialog for an uncaught main-process exception, so cases that throw
replace `dialog.showErrorBox` with a no-op first.
