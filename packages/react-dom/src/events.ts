// Host events (JSON from the GPUI host) -> React-style synthetic events. The host sends
// `{"type": ..., "target": <node id> | null, ...}`; `dispatchHostEvent` bubbles it from the target
// through its parents' `onXxx` props, with `window` and `document` capture listeners before that
// and `document` and `window` bubble listeners after it (spec §5.6).
import { instances, KarElement, KarOpenElement, KarInputElement, KarSelectElement, KarTextAreaElement } from './elements';
import { reconciler } from './hostConfig';
import { getBridge } from './bridge';
import { queuePseudo } from './ops';

type Handler = (e: SyntheticEvent) => void;

/** React prop names per event type. `input` runs both `onChange` and `onInput`. */
const HANDLERS: Record<string, string[]> = {
  click: ['onClick'],
  contextmenu: ['onContextMenu'],
  mousedown: ['onMouseDown'],
  mouseup: ['onMouseUp'],
  input: ['onChange', 'onInput'],
  /** A checkbox or radio was clicked (`checked` is its new state). */
  change: ['onChange'],
  keydown: ['onKeyDown'],
  error: ['onError'],
  load: ['onLoad'],
  focus: ['onFocus'],
  blur: ['onBlur'],
  mouseenter: ['onMouseEnter'],
  mouseleave: ['onMouseLeave'],
  mousemove: ['onMouseMove'],
  keyup: ['onKeyUp'],
  wheel: ['onWheel'],
  scroll: ['onScroll'],
  submit: ['onSubmit'],
  toggle: ['onToggle'],
  close: ['onClose'],
  dragenter: ['onDragEnter'],
  dragover: ['onDragOver'],
  dragleave: ['onDragLeave'],
  drop: ['onDrop'],
  /** A link in a `karui-markdown` was clicked (`href` is its target). The host never navigates. */
  linkclick: ['onLinkClick'],
};

/** React doesn't bubble these (`document` and `window` bubble listeners don't see them either). */
const TARGET_ONLY = new Set(['error', 'load', 'mouseenter', 'mouseleave', 'scroll', 'toggle', 'close', 'linkclick']);

const FOCUS_EVENTS: Record<string, string> = { focus: 'focusin', blur: 'focusout' };

/** Events React runs at discrete priority. */
const DISCRETE = new Set(['click', 'keydown', 'keyup', 'input', 'change', 'focus', 'blur', 'mousedown', 'mouseup', 'submit', 'drop', 'linkclick']);

/** What a dropped file is to the page: its name and the full path `webUtils.getPathForFile` returns. */
export interface FileLike {
  name: string;
  path: string;
  size: number;
  type: string;
}

/** `dataTransfer` of an OS file drag: the files (with paths), `types: ['Files']` and `dropEffect`. */
export interface DragData {
  files: FileLike[];
  types: string[];
  dropEffect: string;
}

const DRAG_TYPES = new Set(['dragenter', 'dragover', 'dragleave', 'drop']);

function dragData(native: Record<string, unknown>): DragData {
  const paths = Array.isArray(native.paths) ? native.paths.map(String) : [];
  const files = paths.map((path) => ({ name: path.slice(path.search(/[^/\\]*$/)), path, size: 0, type: '' }));
  return { files, types: ['Files'], dropEffect: 'none' };
}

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
  /** `wheel`: how far the wheel moved the view (down and right are positive). */
  deltaX: number;
  deltaY: number;
  key: string;
  code: string;
  /** `linkclick`: the clicked link's target. */
  href: string;
  /** The drag events: the dragged files. */
  dataTransfer!: DragData;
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
    this.clientX = Number(native.clientX ?? native.x ?? 0);
    this.clientY = Number(native.clientY ?? native.y ?? 0);
    if (DRAG_TYPES.has(this.type)) this.dataTransfer = dragData(native);
    this.button = Number(native.button ?? 0);
    this.deltaX = Number(native.deltaX ?? 0);
    this.deltaY = Number(native.deltaY ?? 0);
    this.key = String(native.key ?? '');
    this.code = String(native.code ?? '');
    this.href = String(native.href ?? '');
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

// `e instanceof KeyboardEvent` / `MouseEvent` (HML's Menu tells Escape from a press with one
// listener): every event is a SyntheticEvent, so these globals match by type. Wheel and drag
// events are mouse events, as in the DOM. Installed only when absent.
const KEY_TYPES = new Set(['keydown', 'keyup', 'keypress']);
const MOUSE_TYPES = new Set(
  ('click dblclick auxclick contextmenu mousedown mouseup mousemove mouseenter mouseleave mouseover mouseout ' +
    'wheel drag dragstart dragend dragenter dragover dragleave drop').split(' '),
);
const eventGlobal = (types: Set<string>) => ({
  [Symbol.hasInstance]: (v: unknown) => v instanceof SyntheticEvent && types.has(v.type),
});
const eventGlobals = globalThis as Record<string, unknown>;
eventGlobals.KeyboardEvent ??= eventGlobal(KEY_TYPES);
eventGlobals.MouseEvent ??= eventGlobal(MOUSE_TYPES);

type Listening = { dispatchEvent?: (e: unknown, phase?: 'capture' | 'bubble') => unknown };

/** Sets `document.activeElement` on focus/blur (`document.body` when nothing has focus). */
function trackFocus(type: string, target: KarElement | null): void {
  const doc = (globalThis as { document?: { activeElement?: unknown; body?: unknown } }).document;
  if (!doc) return;
  if (type === 'focus') doc.activeElement = target;
  else if (type === 'blur' && doc.activeElement === target) doc.activeElement = doc.body ?? null;
}

/** Runs `document` and `window` listeners of one phase: `window` first when capturing. */
function runGlobal(event: SyntheticEvent, phase: 'capture' | 'bubble'): void {
  const g = globalThis as { document?: Listening } & Listening;
  for (const listening of phase === 'capture' ? [g, g.document] : [g.document, g]) {
    if (!listening || typeof listening.dispatchEvent !== 'function') continue;
    event.currentTarget = listening;
    listening.dispatchEvent(event, phase);
    if (event.isPropagationStopped()) return;
  }
}

/**
 * The node the last `dragover` was for, and whether the page prevented it: only a drop on that
 * node then reaches its handlers. Cleared by the drop and by the drag leaving that node.
 */
let dragTarget: { id: unknown; prevented: boolean } | null = null;

/** A drop on something that never prevented `dragover`: `window` listeners alone hear it. */
function runWindowOnly(event: SyntheticEvent): void {
  const g = globalThis as Listening;
  if (typeof g.dispatchEvent !== 'function') return;
  event.currentTarget = g;
  g.dispatchEvent(event, 'capture');
  if (!event.isPropagationStopped()) g.dispatchEvent(event, 'bubble');
}

function run(event: SyntheticEvent, target: KarElement | null): void {
  const names = HANDLERS[event.type] ?? [];
  runGlobal(event, 'capture');
  if (event.isPropagationStopped()) return;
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
  // An element's focus and blur bubble through React's handlers only, as in the DOM: a
  // `window` `blur` listener means the window lost focus. `document` and `window` hear them as
  // `focusin` and `focusout`.
  const focus = target ? FOCUS_EVENTS[event.type] : undefined;
  if (focus) {
    const type = focus;
    const inward = new SyntheticEvent({ type, target: target!.id }, target);
    runGlobal(inward, 'capture');
    if (!inward.isPropagationStopped()) runGlobal(inward, 'bubble');
    return;
  }
  if (!event.bubbles) return;
  runGlobal(event, 'bubble');
}

/** `el` or its nearest ancestor with tag `tag`. */
function closest(el: unknown, tag: string): KarElement | null {
  for (let n = el; n instanceof KarElement; n = n.parent) if (n.tagName === tag) return n;
  return null;
}

/** Links the host opens in the desktop's browser or mail client. */
const OPENABLE = /^(https?|mailto):/i;

/** `input` types that are not a single-line text field: Enter in them does not submit. */
const NOT_TEXT = new Set(['checkbox', 'radio', 'button', 'submit', 'reset', 'file', 'image', 'range', 'color', 'hidden']);

/** The browser's default actions of a click, an Enter or a Tab, for what no handler prevented. */
function defaultAction(event: SyntheticEvent, target: KarElement | null): void {
  if (event.defaultPrevented) return;
  // Tab moves focus with or without a focused node. The host, which knows what is drawn, picks
  // the next one. Addressed to the page container, which is always live.
  if (event.type === 'keydown' && event.key === 'Tab' && !event.ctrlKey && !event.altKey && !event.metaKey) {
    queuePseudo(['p', 0, { __focusNext: event.shiftKey ? -1 : 1 }, []]);
    return;
  }
  if (!target) return;
  if (event.type === 'click') {
    const link = closest(target, 'a');
    const href = link?.props.href;
    if (typeof href === 'string' && OPENABLE.test(href.trim())) getBridge().openExternal?.(href.trim());
    const button = closest(target, 'button');
    if (button && !button.props.disabled && (button.props.type ?? 'submit') === 'submit') submitForm(closest(button, 'form'));
  } else if (event.type === 'keydown' && event.key === 'Enter' && target instanceof KarInputElement) {
    if (!target.props.disabled && !NOT_TEXT.has(String(target.props.type ?? 'text'))) submitForm(closest(target, 'form'));
  }
}

/** A synthetic `submit` on `form` (its handlers decide what to do; there is no navigation). */
function submitForm(form: KarElement | null): void {
  if (!form) return;
  run(new SyntheticEvent({ type: 'submit', target: form.id }, form), form);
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
  // The host holds the focus change of this press until the page says whether it prevented it.
  const press = type === 'mousedown' && typeof native.press === 'number' ? native.press : null;
  const answerPress = (prevented: boolean) => {
    // Addressed to the page container (always live): the target may be freed by now.
    if (press !== null) queuePseudo(['p', 0, { __press: press, __prevented: prevented }, []]);
  };
  if (typeof id === 'number' && !container && !target) {
    answerPress(false);
    return;
  }

  if (type === 'input' && target && typeof native.value === 'string') {
    // The value the handler reads back, until the next commit carries the prop.
    target.typed = native.value;
    if (typeof native.seq === 'number') target.answering = native.seq;
  }
  if (type === 'change' && target instanceof KarSelectElement && typeof native.value === 'string') {
    // A select's choice, read back by the handler until the next commit carries the prop.
    target.typed = native.value;
  }
  if (type === 'toggle' && target instanceof KarOpenElement && typeof native.open === 'boolean') {
    // What the user made it; the handler reads `el.open`.
    target.shown = native.open;
  }
  const { selectionStart, selectionEnd } = native;
  if (
    (target instanceof KarInputElement || target instanceof KarTextAreaElement) &&
    typeof selectionStart === 'number' &&
    typeof selectionEnd === 'number'
  ) {
    // An `input` event's offsets are in the value it carries.
    target.noteSelection(selectionStart, selectionEnd, type === 'input' && typeof native.value === 'string' ? native.value : undefined);
  }
  if (type === 'change' && target instanceof KarInputElement && typeof native.checked === 'boolean') {
    target.typedChecked = native.checked;
  }
  const doc = (globalThis as { document?: { body?: unknown; activeElement?: unknown } }).document;
  const event = new SyntheticEvent(native, target ?? (container ? doc?.body : doc) ?? null);
  const go = () => {
    trackFocus(type, target);
    const allowed = type === 'drop' && dragTarget?.prevented === true && dragTarget.id === id;
    if (type === 'drop' && !allowed) runWindowOnly(event);
    else run(event, target);
    if (type === 'dragover') dragTarget = { id, prevented: event.defaultPrevented };
    else if (type === 'drop' || (type === 'dragleave' && dragTarget?.id === id)) dragTarget = null;
    defaultAction(event, target);
  };
  try {
    try {
      if (DISCRETE.has(type)) reconciler.discreteUpdates(go);
      else go();
    } finally {
      if (target) target.typed = null;
      if (target instanceof KarInputElement) target.typedChecked = null;
    }
    try {
      reconciler.flushSyncWork();
    } finally {
      if (target) target.answering = null;
    }
  } finally {
    // After the handlers' commit, and even when one threw.
    answerPress(event.defaultPrevented);
  }
  // React DOM puts a controlled input's value back after every event (restoreControlledState):
  // when the handler kept the old value no commit follows, so tell the host what to show.
  // A range's `value` is usually a number: compare it as the text the host shows. A commit that
  // set the value has told the host already, when it numbers its events.
  if (type === 'input' && (target instanceof KarInputElement || target instanceof KarTextAreaElement)) {
    const value = target.controlled;
    const told = target.answered !== undefined && String(target.answered) === String(target.props.value);
    target.answered = undefined;
    if (value !== null && value !== native.value && !told) {
      const answer = typeof native.seq === 'number' ? { __answer: native.seq } : {};
      queuePseudo(['p', target.id, { __restoreValue: value, ...answer }, []]);
    }
  }
  // The same for a controlled select: the host shows the option its `value` prop names again.
  if (type === 'change' && target instanceof KarSelectElement && target.controlled !== null) {
    if (target.controlled !== native.value) queuePseudo(['p', target.id, { __restoreValue: target.controlled }, []]);
  }
  // The same for a controlled checkbox or radio's `checked`.
  if (type === 'change' && target instanceof KarInputElement && typeof target.props.checked === 'boolean') {
    if (target.props.checked !== native.checked) queuePseudo(['p', target.id, { __restoreChecked: target.props.checked }, []]);
  }
}
