// Op encoding shared with karui-tree. A batch is the JSON text of an array of ops:
//   ["c", id, tag, props]        create element
//   ["t", id, text]              create text node
//   ["p", id, set, unset]        set changed props / unset removed keys
//   ["x", id, text]              set text
//   ["a", parent, child]         append (an already-attached child moves)
//   ["i", parent, child, before] insert before (an already-attached child moves)
//   ["r", parent, child]         remove, freeing the subtree
//   ["clear", container]         clear a container
//   ["l", type, on]              page-wide listener: the host sends `type` for any node
//   ["rattr", name, value|null]  document root attribute set / removed (dom.js, `data-*` only)
//   ["v", name, value|null]      document root CSS variable set / removed (dom.js,
//                                `documentElement.style.setProperty`; the value is CSS text)
// Container ids: 0 is the root, 1 is the body layer. Instance ids start at 2.
// Pseudo-props (in "p" sets, never stored by the host; see `queuePseudo`): `__focus`, `__blur`,
// `__select` and `__scrollIntoView` (`true`), `__scrollTop` (a number, CSS px), `__restoreValue`
// (a string), `__answer` (the `seq` of an `input` event: this op's `value` or `__restoreValue` is
// what the page made of that event's text), `__restoreChecked` (a boolean: a controlled checkbox or radio's `checked` to show
// again), `__press` with `__prevented` (the `press` of a
// `mousedown` and whether the page prevented it: the host then moves focus, or not),
// `__open` (a boolean: a `details` or `dialog`'s open state, set by the page), `__close` (`true`
// with `__open: false`: a dialog's `close()`, so the host sends its `close` event),
// `__focusNext` (1 or -1: a Tab or Shift+Tab the page did not prevent) and `__hidden`.
import { getBridge } from './bridge';

export type Op = unknown[];
export type Props = Record<string, unknown>;

let idCounter = 2;
export const nextId = (): number => idCounter++;

export const containerChildren = new Map<number, number>();

let batch: Op[] | null = null; // non-null while inside a commit
let pending: Op[] = []; // pseudo-ops issued outside a commit
let flushScheduled = false;

/** Test hook: restart ids at 2 and drop any queued ops. */
export function resetForTests(): void {
  idCounter = 2;
  containerChildren.clear();
  batch = null;
  pending = [];
  flushScheduled = false;
}

const defer: (fn: () => void) => void =
  typeof queueMicrotask === 'function' ? queueMicrotask : (fn) => void Promise.resolve().then(fn);

export function beginBatch(): void {
  batch = pending; // pseudo-ops queued before this commit go first
  pending = [];
}

export function endBatch(): void {
  const b = batch;
  batch = null;
  if (b && b.length > 0) getBridge().commit(JSON.stringify(b));
}

export function emit(op: Op): void {
  if (batch) batch.push(op);
  else queuePseudo(op);
}

/** Pseudo-ops (focus, blur, select, scroll): join the current commit, else commit alone in a microtask. */
export function queuePseudo(op: Op): void {
  if (batch) {
    batch.push(op);
    return;
  }
  pending.push(op);
  if (flushScheduled) return;
  flushScheduled = true;
  defer(() => {
    flushScheduled = false;
    const ops = pending;
    pending = [];
    if (ops.length > 0) getBridge().commit(JSON.stringify(ops));
  });
}

const isHandlerName = (k: string): boolean => /^on[A-Z]/.test(k);

/** Wire form of React props: no children/ref/key, handlers as `true`, other functions dropped. */
export function encodeProps(props: Props): Props {
  const out: Props = {};
  for (const k of Object.keys(props)) {
    if (k === 'children' || k === 'ref' || k === 'key') continue;
    const v = props[k];
    if (v === undefined) continue;
    if (typeof v === 'function') {
      if (isHandlerName(k)) out[k] = true;
      continue;
    }
    out[k] = v;
  }
  return out;
}

const sameValue = (a: unknown, b: unknown): boolean =>
  a === b || (typeof a === 'object' && a !== null && typeof b === 'object' && b !== null && JSON.stringify(a) === JSON.stringify(b));

export function diffProps(oldProps: Props, newProps: Props): { set: Props; unset: string[] } | null {
  const o = encodeProps(oldProps);
  const n = encodeProps(newProps);
  const set: Props = {};
  const unset: string[] = [];
  for (const k of Object.keys(n)) if (!(k in o) || !sameValue(o[k], n[k])) set[k] = n[k];
  for (const k of Object.keys(o)) if (!(k in n)) unset.push(k);
  return Object.keys(set).length || unset.length ? { set, unset } : null;
}
