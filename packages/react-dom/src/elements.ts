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

  constructor(id: number, tagName: string, props: Record<string, unknown>) {
    this.id = id;
    this.tagName = tagName;
    this.props = props;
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
   * everything this page committed so far (or after 100 ms). `null` for a node the host does not
   * know (not sent yet, freed, or not attached).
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

  contains(node: unknown): boolean {
    for (let n = node as { parent?: unknown } | null; n; n = n.parent as typeof n) {
      if (n === this) return true;
    }
    return false;
  }
}

class KarValueElement extends KarElement {
  get value(): string {
    if (this.typed !== null) return this.typed;
    const v = this.props.value;
    return v == null ? '' : String(v);
  }
}
/** `input` types that have a selection; the others report `null`, as in the DOM. */
const SELECTABLE = new Set(['', 'text', 'search', 'url', 'tel', 'password']);

/** An `<input>` or `<textarea>`: `readOnly` and the selection the host last reported. */
class KarTextFieldElement extends KarValueElement {
  /** UTF-16 offsets, and the value they are in (`undefined`: an uncontrolled field). */
  private selected: { start: number; end: number; value: string | undefined } | null = null;

  noteSelection(start: number, end: number, value: unknown = this.props.value): void {
    this.selected = { start, end, value: value == null ? undefined : String(value) };
  }

  private selection(edge: 'start' | 'end'): number | null {
    if (this.tagName === 'input' && !SELECTABLE.has(String(this.props.type ?? ''))) return null;
    const now = this.typed ?? this.props.value;
    const known = this.selected;
    // A value the host has not reported a selection for (the first, or one the page set since)
    // has the caret at its end.
    if (!known || (now != null && known.value !== undefined && String(now) !== known.value)) return this.value.length;
    return known[edge];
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
    this.noteSelection(0, this.value.length);
  }
}
export class KarInputElement extends KarTextFieldElement {
  /** The state a checkbox or radio was clicked to, set while its `change` event is dispatched. */
  typedChecked: boolean | null = null;
  get checked(): boolean {
    if (this.typedChecked !== null) return this.typedChecked;
    return this.props.checked === true;
  }
}
export class KarTextAreaElement extends KarTextFieldElement {}
export class KarSelectElement extends KarValueElement {}

export function createElementFor(id: number, type: string, props: Record<string, unknown>): KarElement {
  switch (type) {
    case 'input':
      return new KarInputElement(id, type, props);
    case 'textarea':
      return new KarTextAreaElement(id, type, props);
    case 'select':
      return new KarSelectElement(id, type, props);
    default:
      return new KarElement(id, type, props);
  }
}

// HML's focusSearch uses `instanceof HTMLInputElement` etc.; install only when absent.
const g = globalThis as Record<string, unknown>;
g.HTMLElement ??= KarElement;
g.HTMLInputElement ??= KarInputElement;
g.HTMLTextAreaElement ??= KarTextAreaElement;
g.HTMLSelectElement ??= KarSelectElement;
