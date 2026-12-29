// Host objects React renders into. Spike stubs are documented inline.
import { getBridge, type KarLayout } from './bridge';
import { queuePseudo } from './ops';

export interface Container {
  __karuiContainer: number;
}

/** Elements the host knows (created and not freed), by node id: where host events land. */
export const instances = new Map<number, KarElement>();

export class KarText {
  id: number;
  text: string;
  parent: KarElement | Container | null = null;
  sent = false;
  constructor(id: number, text: string) {
    this.id = id;
    this.text = text;
  }
}

/** Attributes whose `false` React writes out as the string; other booleans are present or absent. */
const BOOLEANISH = new Set(['contenteditable', 'draggable', 'spellcheck']);
/** React props that are the attributes of another name. */
const ATTRIBUTE_PROPS: Record<string, string> = { class: 'classname', for: 'htmlfor' };

/** The tags whose `tabIndex` is 0 without the attribute. */
const TAB_STOPS = new Set(['a', 'button', 'input', 'select', 'summary', 'textarea']);

export class KarElement {
  id: number;
  tagName: string;
  props: Record<string, unknown>;
  parent: KarElement | Container | null = null;
  children: (KarElement | KarText)[] = [];
  sent = false; // true once its create op was emitted in a commit
  isContentEditable: false = false;
  /** What the user typed, set while an `input` event is dispatched (see `dispatchHostEvent`). */
  typed: string | null = null;
  /** The `seq` of the `input` event being handled, for the commits it causes, and the `value` they set. */
  answering: number | null = null;
  answered: unknown = undefined;

  constructor(id: number, tagName: string, props: Record<string, unknown>) {
    this.id = id;
    this.tagName = tagName;
    this.props = props;
  }

  /** `inert` as the page last set it (HML's modal layers do); `null` follows React's prop. */
  private inertSet: boolean | null = null;
  get inert(): boolean {
    return this.inertSet ?? !!this.props.inert;
  }
  set inert(value: boolean) {
    this.inertSet = !!value;
    if (this.sent) queuePseudo(value ? ['p', this.id, { inert: true }, []] : ['p', this.id, {}, ['inert']]);
  }

  /** `tabIndex` as the page last set it; `null` follows React's prop. */
  private tabIndexSet: number | null = null;
  get tabIndex(): number {
    const set = this.tabIndexSet ?? Number.parseInt(String(this.props.tabIndex), 10);
    return Number.isNaN(set) ? (TAB_STOPS.has(this.tagName) ? 0 : -1) : set;
  }
  set tabIndex(value: number) {
    this.tabIndexSet = Math.trunc(Number(value)) || 0;
    if (this.sent) queuePseudo(['p', this.id, { tabIndex: this.tabIndexSet }, []]);
  }

  /** React changed this element's props (`old` are the previous ones; `this.props` the new). */
  propsChanged(old: Record<string, unknown>): void {
    // A change of React's `inert` prop wins over what the page set.
    if (!!old.inert !== !!this.props.inert) this.inertSet = null;
    if (old.tabIndex !== this.props.tabIndex) this.tabIndexSet = null;
  }

  private pseudo(key: '__focus' | '__blur' | '__select' | '__scrollIntoView'): void {
    if (this.sent) queuePseudo(['p', this.id, { [key]: true }, []]);
  }
  focus(): void {
    this.pseudo('__focus');
  }
  blur(): void {
    this.pseudo('__blur');
  }
  select(): void {
    this.pseudo('__select');
  }
  scrollIntoView(): void {
    this.pseudo('__scrollIntoView');
  }

  /**
   * The host's layout of this node, read synchronously: the host answers once it has drawn
   * everything this page committed so far (or gives up: after 100 ms without a frame, 1 s in
   * all). `null` for a node the host does not know (not sent yet, freed, or not attached).
   */
  private layout(): KarLayout | null {
    if (!this.sent) return null;
    const read = getBridge().layout;
    return read ? read(this.id) : null;
  }

  getBoundingClientRect(): { x: number; y: number; width: number; height: number; top: number; left: number; right: number; bottom: number } {
    const l = this.layout();
    const [x, y, width, height] = l ? [l.x, l.y, l.width, l.height] : [0, 0, 0, 0];
    return { x, y, width, height, top: y, left: x, right: x + width, bottom: y + height };
  }
  get offsetWidth(): number {
    return Math.round(this.layout()?.width ?? 0);
  }
  get offsetHeight(): number {
    return Math.round(this.layout()?.height ?? 0);
  }
  /** The parent for a node that is drawn; `null` when it is hidden (as for `display: none`). */
  get offsetParent(): KarElement | Container | null {
    return this.layout()?.visible ? this.parent : null;
  }
  get scrollTop(): number {
    return this.layout()?.scrollTop ?? 0;
  }
  /** Scrolls the node (the host clamps to its scroll range). Reads see it once the host drew it. */
  set scrollTop(value: number) {
    if (this.sent) queuePseudo(['p', this.id, { __scrollTop: Number(value) || 0 }, []]);
  }
  get scrollHeight(): number {
    return this.layout()?.scrollHeight ?? 0;
  }
  get clientWidth(): number {
    return this.layout()?.clientWidth ?? 0;
  }
  get clientHeight(): number {
    return this.layout()?.clientHeight ?? 0;
  }

  /** Attached, through its parents, to a container. */
  get isConnected(): boolean {
    for (let n: KarElement | Container | null = this; n; n = n instanceof KarElement ? n.parent : null) {
      if (!(n instanceof KarElement)) return true;
    }
    return false;
  }

  /** `data-*` props, camel-cased (`data-row-index` -> `rowIndex`). A fresh copy each time. */
  get dataset(): Record<string, string> {
    const out: Record<string, string> = {};
    for (const [k, v] of Object.entries(this.props)) {
      if (k.startsWith('data-') && v != null) {
        out[k.slice(5).replace(/-([a-z])/g, (_, c: string) => c.toUpperCase())] = String(v);
      }
    }
    return out;
  }

  /**
   * The attribute as the DOM would have it, read from the props: names ignore case, a `true`
   * boolean is `''` and a `false` one absent (`aria-*` and `data-*` keep "false"). Children,
   * functions and objects (`style`, `ref`) are never attributes here.
   */
  getAttribute(name: string): string | null {
    const asked = String(name).toLowerCase();
    if (asked === 'children' || asked === 'classname' || asked === 'htmlfor') return null;
    const wanted = ATTRIBUTE_PROPS[asked] ?? asked;
    const key = Object.keys(this.props).find((k) => k.toLowerCase() === wanted);
    const v = key === undefined ? null : this.props[key];
    if (v == null || typeof v === 'function' || typeof v === 'object') return null;
    if (typeof v === 'boolean' && !/^(aria|data)-/.test(wanted) && !BOOLEANISH.has(wanted)) return v ? '' : null;
    return String(v);
  }

  contains(node: unknown): boolean {
    for (let n = node as { parent?: unknown } | null; n; n = n.parent as typeof n) {
      if (n === this) return true;
    }
    return false;
  }
}

/** A form control: it has `disabled` (its own; a disabled `fieldset` around it does not show). */
class KarControlElement extends KarElement {
  get disabled(): boolean {
    return !!this.props.disabled;
  }
}

const BUTTON_TYPES = new Set(['submit', 'reset', 'button']);
class KarButtonElement extends KarControlElement {
  get type(): string {
    const type = String(this.props.type ?? '').toLowerCase();
    return BUTTON_TYPES.has(type) ? type : 'submit';
  }
}

class KarValueElement extends KarControlElement {
  /** The controlled value as the field holds it; `null` without a `value` prop. */
  get controlled(): string | null {
    const v = this.props.value;
    return v == null ? null : String(v);
  }
  get value(): string {
    return this.typed ?? this.controlled ?? '';
  }
}
/** The `input` types there are; any other reads as `text`. */
const INPUT_TYPES = new Set(
  ('button checkbox color date datetime-local email file hidden image month number password radio range ' +
    'reset search submit tel text time url week').split(' '),
);
/** `input` types that have a selection; the others report `null`, as in the DOM. */
const SELECTABLE = new Set(['text', 'search', 'url', 'tel', 'password']);

/** An `<input>` or `<textarea>`: `readOnly` and the selection the host last reported. */
class KarTextFieldElement extends KarValueElement {
  /** UTF-16 offsets, and the value they are in (`undefined`: an uncontrolled field). */
  private selected: { start: number; end: number; value: string | undefined } | null = null;

  noteSelection(start: number, end: number, value: string | null = this.controlled): void {
    this.selected = { start, end, value: value ?? undefined };
  }

  private selection(edge: 'start' | 'end'): number | null {
    if (this instanceof KarInputElement && !SELECTABLE.has(this.type)) return null;
    const now = this.typed ?? this.controlled;
    const known = this.selected;
    // A value the host has not reported a selection for (the first, or one the page set since)
    // has the caret at its end.
    if (!known || (now !== null && known.value !== undefined && now !== known.value)) return this.value.length;
    // The host may be ahead of a controlled value.
    return now === null ? known[edge] : Math.min(known[edge], now.length);
  }
  get selectionStart(): number | null {
    return this.selection('start');
  }
  get selectionEnd(): number | null {
    return this.selection('end');
  }
  get readOnly(): boolean {
    return !!this.props.readOnly;
  }
  select(): void {
    super.select();
    // What the handler reads; an uncontrolled field's text is only known during its `input`.
    const value = this.typed ?? this.controlled;
    if (value !== null) this.noteSelection(0, value.length, value);
  }
}
export class KarInputElement extends KarTextFieldElement {
  /** The state a checkbox or radio was clicked to, set while its `change` event is dispatched. */
  typedChecked: boolean | null = null;
  get type(): string {
    const type = String(this.props.type ?? '').toLowerCase();
    return INPUT_TYPES.has(type) ? type : 'text';
  }
  get checked(): boolean {
    if (this.typedChecked !== null) return this.typedChecked;
    return this.props.checked === true;
  }
}
export class KarTextAreaElement extends KarTextFieldElement {
  get type(): string {
    return 'textarea';
  }
  /** Its line breaks are `\n` whatever the prop has, as in the DOM (and in the host). */
  get controlled(): string | null {
    return super.controlled?.replace(/\r\n?/g, '\n') ?? null;
  }
}
export class KarSelectElement extends KarValueElement {}

/** A `details` or `dialog`: `open`, as the page or the user last set it, else React's prop. */
export class KarOpenElement extends KarElement {
  /** `null` until the page writes `open` or the user toggles it; React's `open` prop resets it. */
  shown: boolean | null = null;
  get open(): boolean {
    return this.shown ?? !!this.props.open;
  }
  set open(value: boolean) {
    this.shown = !!value;
    if (this.sent) queuePseudo(['p', this.id, { __open: this.shown }, []]);
  }
  propsChanged(old: Record<string, unknown>): void {
    super.propsChanged(old);
    if (!!old.open !== !!this.props.open) this.shown = null;
  }
}

/** A non-modal `dialog`: `show()` and `close()` (which dispatches `close`) set `open`. */
class KarDialogElement extends KarOpenElement {
  show(): void {
    this.open = true;
  }
  /** Closes an open dialog; the host sends the `close` event. */
  close(): void {
    if (!this.open) return;
    this.shown = false;
    if (this.sent) queuePseudo(['p', this.id, { __open: false, __close: true }, []]);
  }
  showModal(): void {
    throw new Error('showModal() is not supported; use modal layers');
  }
}

export function createElementFor(id: number, type: string, props: Record<string, unknown>): KarElement {
  switch (type) {
    case 'input':
      return new KarInputElement(id, type, props);
    case 'textarea':
      return new KarTextAreaElement(id, type, props);
    case 'select':
      return new KarSelectElement(id, type, props);
    case 'button':
      return new KarButtonElement(id, type, props);
    case 'details':
      return new KarOpenElement(id, type, props);
    case 'dialog':
      return new KarDialogElement(id, type, props);
    case 'fieldset':
      return new KarControlElement(id, type, props);
    default:
      return new KarElement(id, type, props);
  }
}

// HML's focusSearch uses `instanceof HTMLInputElement` etc.; install only when absent.
const g = globalThis as Record<string, unknown>;
g.HTMLElement ??= KarElement;
g.Element ??= KarElement;
// A text node is a `Node` but not an `Element`, as in the DOM.
g.Node ??= { [Symbol.hasInstance]: (v: unknown) => v instanceof KarElement || v instanceof KarText };
g.HTMLInputElement ??= KarInputElement;
g.HTMLTextAreaElement ??= KarTextAreaElement;
g.HTMLSelectElement ??= KarSelectElement;
g.HTMLDetailsElement ??= KarOpenElement;
g.HTMLDialogElement ??= KarDialogElement;
