### Task 4: `@karui/react-dom`: host config and batched ops

**Files:**
- Create: `package.json` (root, `"private": true`, `"workspaces": ["packages/*", "apps/*"]`), `package-lock.json` (root, committed; CI runs `npm ci`), `packages/react-dom/package.json` (with an `exports` map for `.` and `./client`), `tsconfig.json`, `src/index.ts`, `src/client.ts`, `src/hostConfig.ts`, `src/ops.ts`, `src/elements.ts`, `src/bridge.ts`
- Test: `packages/react-dom/test/hostConfig.test.tsx`

**Interfaces:**
- Produces (op encoding, the contract with `karui-tree`). A batch is the JSON text of an array of ops:
  - `["c", id, tag, props]` creates an element
  - `["t", id, text]` creates a text node
  - `["p", id, set, unset]` sets props: `set` is an object of changed props, `unset` an array of removed keys
  - `["x", id, text]` sets text
  - `["a", parent, child]` appends
  - `["i", parent, child, before]` inserts before
  - `["r", parent, child]` removes, freeing the subtree
  - `["clear", container]` clears a container
- Container ids: `0` is the root and `1` is the body layer. Instance ids start at 2.
- Container objects: in JS a container is a plain object `{ __karuiContainer: 0 | 1 }`. Task 8's `dom.js` returns these for `getElementById('root')` and `document.body`; react-dom reads the field to get the id (it can't share classes with `dom.js`, which runs before the bundle). Tests build the same shape.
- Props encoding:
  - `children` is never sent.
  - Function props named `on[A-Z]*` are sent as `true` (meaning "has a handler"); other function props are dropped.
  - `style` is sent as an object, and `className` as a string.
  - `ref` and `key` are never sent.
- Bridge: `globalThis.__karui: { commit(batch: string): void; setDispatcher(fn: (eventJson: string) => void): void }`. The renderer runtime provides it (Task 8), and tests provide a fake.
- Element objects: `class KarElement { id: number; tagName: string; props: Record<string, unknown>; parent: KarElement | Container | null; value?: string; focus(): void; blur(): void; select(): void; offsetWidth: number; offsetHeight: number; offsetParent: object | null; isContentEditable: false; contains(node): boolean }`.
  - Subclasses `KarInputElement`, `KarTextAreaElement`, `KarSelectElement`.
  - `src/elements.ts` installs `globalThis.HTMLElement`, `HTMLInputElement`, `HTMLTextAreaElement` and `HTMLSelectElement` as these classes when they're absent. HML's `focusSearch` uses `instanceof`.
  - In the spike, `focus()`/`blur()`/`select()` send `["p", id, {"__focus": true}, []]` (or `__blur`/`__select`). During a commit they join that commit's batch. Outside a commit they queue a microtask that commits a batch holding only the pending pseudo-ops (HML's Ctrl+F calls `focus()`+`select()` with no state change, so no commit follows). `offsetWidth`/`offsetHeight` return 0 and `offsetParent` returns `{}`. Documented as spike stubs.
- Exports:
  - `@karui/react-dom`: `createPortal(children, container, key?)` and `flushSync(fn)`
  - `@karui/react-dom/client`: `createRoot(container: unknown): { render(el): void; unmount(): void }`, which ignores `container` and always uses container 0
  - `document.body` (provided by the Task 8 shim) maps to container 1.

- [ ] **Step 1: Write the failing tests** (vitest, Node environment, fake `__karui` capturing batches):
  - `first_render_is_one_batch`: rendering `<div className="flex"><span>hi</span></div>` commits exactly one batch, equal to `[["c",4,"div",{"className":"flex"}],["c",3,"span",{}],["t",2,"hi"],["a",3,2],["a",4,3],["a",0,4]]`. React creates instances bottom-up, so the text node gets id 2. Ops are emitted pre-order at attach time (see Step 3).
  - `update_sends_only_changed_props`: re-rendering with `className="grid"` and an `onClick` added sends `[["p",4,{"className":"grid","onClick":true},[]]]`.
  - `discarded_render_sends_nothing`: an instance created by a render that never commits (a `startTransition` update superseded by a sync update) never appears in any batch.
  - `removed_prop_is_unset`: dropping `title` sends `["p",id,{},["title"]]`.
  - `text_update`: `{"a"}` → `{"b"}` sends `["x",id,"b"]`.
  - `keyed_reorder_uses_insert`: swapping two keyed `li` sends an `"i"` op.
  - `portal_to_body_targets_container_1`: `createPortal(<div/>, document.body)` (with a stub `document.body = { __karuiContainer: 1 }` in the test) appends to parent `1`.
  - `unmount_removes_from_root`: `root.unmount()` sends `["r",0,4]`.
  - `focus_outside_commit_is_sent`: calling `focus()` on a mounted input outside any render produces, after a microtask, exactly one batch `[["p",id,{"__focus":true},[]]]`.
- [ ] **Step 2: Run them and see them fail.** Run: `nice -n 19 taskset -c 0-3 npm i -w packages/react-dom react@19.3.1 react-reconciler@0.34.0 scheduler@0.28.0 && nice -n 19 taskset -c 0-3 npm i -D -w packages/react-dom vitest typescript @types/react && timeout 600 nice -n 19 taskset -c 0-3 npx vitest run --maxWorkers=2 packages/react-dom`. Expected: FAIL (the modules don't exist yet).
- [ ] **Step 3: Implement the host config** against react-reconciler 0.34.0's actual field list (`cjs/react-reconciler.development.js` lines 18544–18723; its README is out of date).
  - Mode flags: `supportsMutation: true`; `supportsPersistence`, `supportsHydration`, `supportsResources`, `supportsSingletons` and `supportsTestSelectors` all `false`. `isPrimaryRenderer: true`.
  - Commit signatures:
    - `commitUpdate(instance, type, oldProps, newProps, internalHandle)` computes the prop diff itself (there is no `prepareUpdate` in React 19).
    - `finalizeInitialChildren(instance, type, props, hostContext)` returns `false`.
    - `shouldSetTextContent` always returns `false`.
  - Priority: `setCurrentUpdatePriority`/`getCurrentUpdatePriority`/`resolveUpdatePriority` keep a module variable that defaults to `DefaultEventPriority` (32).
  - Required no-ops (not `undefined`), because transition commits call them: `trackSchedulerEvent`, `resolveEventType` (→ `null`), `resolveEventTimeStamp` (→ `-1.1`), `shouldAttemptEagerTransition` (→ `false`), `maySuspendCommit`, `maySuspendCommitOnUpdate`, `maySuspendCommitInSyncRender` (→ `false`), `preloadInstance` (→ `true`), `startSuspendingCommit` (→ `null`), `suspendInstance`, `suspendOnActiveViewTransition`, `waitForCommitToBeReady` (→ `null`), `getSuspendedCommitReason` (→ `null`), `NotPendingTransition: null`, `HostTransitionContext: React.createContext(null)`, `resetFormInstance`, `detachDeletedInstance`, `preparePortalMount`, `bindToConsole` (→ `console[methodName].bind(console, ...args)`).
  - Scheduling: `scheduleTimeout = setTimeout`, `cancelTimeout = clearTimeout`, `noTimeout = -1`, `supportsMicrotasks: true`, `scheduleMicrotask = queueMicrotask` (with a `Promise.resolve().then` fallback).
  - Render-phase hooks (`createInstance`, `createTextInstance`, `appendInitialChild`) only build JS objects, with `sent = false`. Ops are emitted only by commit-phase mutations (`appendChild*`, `insert*`, `remove*`, `commitUpdate`, `commitTextUpdate`, `clearContainer`). When an unsent instance is attached, first emit its subtree in pre-order: create the node, then for each child emit the child's subtree and append it to the node. Mark them sent, then emit the attach op. This keeps renders that never commit out of the host.
  - `prepareForCommit` starts a batch array. `resetAfterCommit` calls `__karui.commit(JSON.stringify(batch))` only when the batch is non-empty.
  - Root: `createContainer(container0, 1 /*ConcurrentRoot*/, null, false, null, '', onUncaught, onCaught, onRecoverable, null)`, with the three error callbacks calling `console.error`. Render with `updateContainer`; unmount with `updateContainerSync(null, …)` + `flushSyncWork()`.
- [ ] **Step 4: Run the tests and see them pass.** Same command as Step 2. Expected: 9 passed.
- [ ] **Step 5: Commit** (including the root `package-lock.json`). Add the CI step `npm ci && npx vitest run --maxWorkers=2 packages/react-dom` to `ci.yml`. Message: `feat(react-dom): react-reconciler host config sending one op batch per commit`.

