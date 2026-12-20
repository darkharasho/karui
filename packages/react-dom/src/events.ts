// Host events (JSON from the GPUI host) -> React-style synthetic events. The host sends
// `{"type": ..., "target": <node id> | null, ...}`; `dispatchHostEvent` bubbles it from the target
// through its parents' `onXxx` props, then through `document` and `window` listeners (spec §5.6).
import { instances, KarElement, KarInputElement } from './elements';
import { reconciler } from './hostConfig';
import { queuePseudo } from './ops';

type Handler = (e: SyntheticEvent) => void;

/** React prop names per event type. `input` runs both `onChange` and `onInput`. */
const HANDLERS: Record<string, string[]> = {
  click: ['onClick'],
  contextmenu: ['onContextMenu'],
  mousedown: ['onMouseDown'],
  mouseup: ['onMouseUp'],
  input: ['onChange', 'onInput'],
  keydown: ['onKeyDown'],
  error: ['onError'],
  load: ['onLoad'],
  focus: ['onFocus'],
  blur: ['onBlur'],
};

/** React doesn't bubble these. */
const TARGET_ONLY = new Set(['error', 'load']);

/** Events React runs at discrete priority. */
const DISCRETE = new Set(['click', 'keydown', 'input', 'focus', 'blur', 'mousedown', 'mouseup']);

export class SyntheticEvent {
  type: string;
  target: unknown;
  currentTarget: unknown = null;
  nativeEvent: Record<string, unknown>;
  defaultPrevented = false;
  bubbles: boolean;
  clientX: number;
  clientY: number;
  button: number;
  key: string;
  code: string;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: boolean;
  metaKey: boolean;
  private stopped = false;

  constructor(native: Record<string, unknown>, target: unknown) {
    this.nativeEvent = native;
    this.type = String(native.type);
    this.target = target;
    this.bubbles = !TARGET_ONLY.has(this.type);
    this.clientX = Number(native.clientX ?? 0);
    this.clientY = Number(native.clientY ?? 0);
    this.button = Number(native.button ?? 0);
    this.key = String(native.key ?? '');
    this.code = String(native.code ?? '');
    this.ctrlKey = native.ctrlKey === true;
    this.shiftKey = native.shiftKey === true;
    this.altKey = native.altKey === true;
    this.metaKey = native.metaKey === true;
  }

  stopPropagation(): void {
    this.stopped = true;
  }
  isPropagationStopped(): boolean {
    return this.stopped;
  }
  preventDefault(): void {
    this.defaultPrevented = true;
  }
  isDefaultPrevented(): boolean {
    return this.defaultPrevented;
  }
  persist(): void {}
}

type Listening = { dispatchEvent?: (e: unknown) => unknown };

/** Sets `document.activeElement` on focus/blur. */
function trackFocus(type: string, target: KarElement | null): void {
  const doc = (globalThis as { document?: { activeElement?: unknown } }).document;
  if (!doc) return;
  if (type === 'focus') doc.activeElement = target;
  else if (type === 'blur' && doc.activeElement === target) doc.activeElement = null;
}

function run(event: SyntheticEvent, target: KarElement | null): void {
  const names = HANDLERS[event.type] ?? [];
  // Bubble through the parent links; a container (no `props`) ends the chain.
  for (let node: unknown = target; node instanceof KarElement; node = node.parent) {
    const props = node.props;
    event.currentTarget = node;
    for (const name of names) {
      const fn = props[name];
      if (typeof fn === 'function') (fn as Handler).call(node, event);
    }
    if (event.isPropagationStopped() || !event.bubbles) return;
  }
  if (!event.bubbles) return;
  const g = globalThis as { document?: Listening } & Listening;
  for (const listening of [g.document, g]) {
    if (!listening || typeof listening.dispatchEvent !== 'function') continue;
    event.currentTarget = listening;
    listening.dispatchEvent(event);
  }
}

/** The one entry point for host events (registered with `__karui.setDispatcher`). */
export function dispatchHostEvent(json: string): void {
  const native = JSON.parse(json) as Record<string, unknown>;
  const type = String(native.type);
  const id = native.target;
  const target = typeof id === 'number' ? (instances.get(id) ?? null) : null;
  // A target that is gone (freed since the host sent it) is dropped. Ids 0 and 1 are the page and
  // body layers: an event on bare page reaches `document` and `window` with `document.body`.
  const container = typeof id === 'number' && id < 2;
  if (typeof id === 'number' && !container && !target) return;

  if (type === 'input' && target && typeof native.value === 'string') {
    // The value the handler reads back, until the next commit carries the prop.
    target.typed = native.value;
  }
  const doc = (globalThis as { document?: { body?: unknown } }).document;
  const event = new SyntheticEvent(native, target ?? (container ? doc?.body : doc) ?? null);
  const go = () => {
    trackFocus(type, target);
    run(event, target);
  };
  try {
    if (DISCRETE.has(type)) reconciler.discreteUpdates(go);
    else go();
  } finally {
    if (target) target.typed = null;
  }
  reconciler.flushSyncWork();
  // React DOM puts a controlled input's value back after every event (restoreControlledState):
  // when the handler kept the old value no commit follows, so tell the host what to show.
  if (type === 'input' && target instanceof KarInputElement && typeof target.props.value === 'string') {
    if (target.props.value !== native.value) queuePseudo(['p', target.id, { __restoreValue: target.props.value }, []]);
  }
}
