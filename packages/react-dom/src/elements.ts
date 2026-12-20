// Host objects React renders into. Spike stubs are documented inline.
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

  private pseudo(key: '__focus' | '__blur' | '__select'): void {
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

  // Spike stubs: no layout information is available to JS.
  get offsetWidth(): number {
    return 0;
  }
  get offsetHeight(): number {
    return 0;
  }
  get offsetParent(): object | null {
    return {};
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
export class KarInputElement extends KarValueElement {}
export class KarTextAreaElement extends KarValueElement {}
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
