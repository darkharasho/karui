# Task 4 report: @karui/react-dom host config and batched ops

Status: DONE_WITH_CONCERNS. Commit 58744a3 (pushed to m1-spike). CI run 50659753321 green on linux and windows, including the new react-dom step on each.

## Implemented
Root package.json (workspaces), package-lock.json, packages/react-dom/{package.json (exports "." and "./client", exact pins react 19.3.1, react-reconciler 0.34.0, scheduler 0.28.0), tsconfig.json, src/{index,client,hostConfig,ops,elements,bridge}.ts, src/react-reconciler.d.ts (minimal module typings), test/hostConfig.test.tsx}. CI steps added (Linux under nice, Windows plain), each `npm ci` then vitest --maxWorkers=2.

## TDD
RED: first run, all 9 failed (modules missing). GREEN: `npx vitest run --maxWorkers=2 packages/react-dom` -> 9 passed; `tsc --noEmit` clean.

## Decisions and deviations (please review)
1. clearContainer: React calls it on a root's first commit, which would put a `["clear",0]` in the first batch and break the required exact batch. It now emits `clear` only if the container currently holds attached children (count tracked per container id).
2. Test resets: instance ids restart via an exported test hook `resetForTests()` in ops.ts (vi.resetModules would load a second React copy).
3. keyed_reorder_uses_insert uses three keyed li ([a,b,c] -> [b,a,c]). Swapping only two moves one node to the end, which React emits as append, not insert.
4. discarded_render test: a transition render that suspends (React.use on a never-resolving promise inside an already-mounted Suspense) plus a flushSync update; asserts "ghost" never appears and only the sync batch commits.
5. Move semantics: `a`/`i` for a child that is already attached means a move; the Rust tree must handle it (React reorders via insertBefore/append without a remove).
6. Beyond the brief: hideInstance/unhideInstance send `["p",id,{"__hidden":true},[]]` / unset `__hidden`; hide/unhideTextInstance send `["x",id,""]`/the text. Without them React throws when a Suspense boundary re-suspends committed content. Rust side can ignore them for the spike.
7. Pseudo-ops (focus/blur/select): join the current commit batch; outside one they queue and flush in a microtask. Ones queued before a commit are placed at the front of that commit's batch. Calls on not-yet-sent elements are dropped. `value` getter exists on input/textarea/select (from props.value); `offsetWidth/Height` 0, `offsetParent` `{}`.
8. Props: undefined values dropped; style object compared by JSON for diffs.
9. createRoot ignores its argument and uses `{__karuiContainer: 0}`. root.render is async (default-lane scheduling), tests await a short timeout.

## Concerns
- react-reconciler has no bundled types; used `any` for the reconciler handle and a small d.ts.
- hostConfig.ts is ~190 lines, one responsibility; not split.
- tsconfig.json lives in packages/react-dom (the brief's file list was ambiguous about root vs package).
