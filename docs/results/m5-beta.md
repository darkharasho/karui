# M5, part 1: results of the beta's preparation

Milestone 5's first part gives HML on KarUI to friends as an opt-in download beside HML's normal release. This page has what was
checked before anything was published. Spec: [2026-12-29-karui-m5-beta-design.md](../superpowers/specs/2026-12-29-karui-m5-beta-design.md).
Plan: [2026-12-29-karui-m5-beta.md](../superpowers/plans/2026-12-29-karui-m5-beta.md). Before it: [M4](m4.md).

Commits: KarUI `98fda06` (branch `m5-beta`), HML `76377f6` (branch `karui`), Electron 44.8.0.

## What changed

- **Scrollbars,** drawn as HML's CSS says, taking the space Chromium gives them. Dialogs scroll and hover as the page does.
- **The way back checks who signed** the Electron installer, on Windows.
- **A message when KarUI won't start** because the old HML is still closing, on Linux.
- **Licences.** Every KarUI build carries the texts of what it contains.
- **HML says "KarUI beta"** after its version, and hides the setting for a window KarUI doesn't have.
- **Publishing.** KarUI can be released from a green CI run. HML's release waits for its owner's approval.

## Two faults that CI on `main` showed

- **A link could get lost while HML went from KarUI back to Electron.** A KarUI that quits answered all waiting launches at once.
  Electron takes its lock 0.1 to 0.5 ms before it listens, and turned the second launch away in that gap. KarUI now lets them go
  one at a time. With the order forced, the old build lost the link 3 of 3 times and the new one delivered it 3 of 3; `overlap`
  then passed 10 times in a row, and in every CI run since. Electron alone has the same gap.
- **The Thunderstore toolbar wrapped in a test on Windows.** The test measured text with a stand-in font. With real fonts it
  fits, as in Electron.

## Tests

| | |
|---|---|
| KarUI CI, push | run 52731681131: every job green |
| KarUI CI with the Windows bench job | run 52723418422: that job green; the packager's test was then corrected |
| Linux update chain | 13 of 13, with two new cases |
| HML | 1959 tests |
| HML's signed test build | run 52735316005: Windows update chain 15 of 15, seven signatures `Valid`, no line of the log names the publisher |

The new cases: `stays-on-electron` updates the published 1.12.3 twice on the default channel and finds nothing of KarUI's in the
install, the data or the requests. `by-hand` follows HML's README step by step, to KarUI and back (Linux only). `signed-back` lets the
rescue install the signed Electron version with the publisher the signed app itself names, and refuses it under another name (Windows only).

## The build everybody gets

HML's default Linux build, against the published 1.12.3. It was packed as 1.90.0 for the tests.

- The same 95 files, links and Electron fuses; Electron's own files have the same hashes. The AppImage is 132.0 MB, against 132.8.
- `app.asar` is 12.6 MB, against 13.1: HML's new code, and without the folder of HML's website, which 1.12.3 had packed by mistake.
- `7za` may now be executed; it couldn't be before.
- `package.json` and the desktop entry differ in the version only.

The Windows build is compared on the release's draft, before it is approved: the signed packages of a test build never leave the runner.

## Bench

KarUI alone, the version M4 ended with against this one. Six warm runs each, interleaved, on Saturn (Linux), in a headless session.
Medians, with the range in brackets.

| | M4 | M5 beta |
|---|---|---|
| launch (ms) | 482.5 (467-493) | 486 (469-491) |
| scroll frame p95 (ms) | 16.04 | 16.03 |
| long frames | 0 | 0 |
| layout per scroll frame (ms) | 1.73 (1.68-1.80) | 1.52 (1.47-1.59) |
| work per scroll frame, p95 (ms) | 6.05 (5.73-7.14) | 5.89 (5.34-6.74) |
| typing (ms) | 28.5 (27.9-28.6) | 28.3 (28.0-28.8) |
| memory (MB), first seven runs | 185.4-188.2 | 187.9-189.3 |
| memory (MB), last five runs | 172.7-174.3 | 174.3-175.5 |

No worse than the spread between equal runs, but for memory: 1 to 2 MB more. The two groups of runs were made hours apart and are not
comparable with each other. The owner was using the computer during the first.

Each version ran its own build of HML, so the difference is of both.

## Open

- Launch of the packaged app is still about 70 ms later than M3's build, unexplained.
- The [known gaps](../notes/known-gaps.md).
