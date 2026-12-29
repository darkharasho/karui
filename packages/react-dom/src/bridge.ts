// The renderer runtime (Task 8) provides globalThis.__karui; tests provide a fake.
/** A node's layout as the host last drew it: window coordinates, CSS px. */
export interface KarLayout {
  x: number;
  y: number;
  width: number;
  height: number;
  scrollTop: number;
  scrollHeight: number;
  clientWidth: number;
  clientHeight: number;
  /** False when the node is not drawn (hidden, or under a hidden ancestor). */
  visible: boolean;
}

export interface KarBridge {
  commit(batch: string): void;
  setDispatcher(fn: (eventJson: string) => void): void;
  /** Hands a link the user clicked (http, https or mailto) to the desktop. */
  openExternal?(url: string): void;
  /**
   * The host's layout of node `id` (op `karuiLayout`); blocks up to 100 ms for a pending frame to
   * start, 1 s in all.
   */
  layout?(id: number): KarLayout | null;
}

export function getBridge(): KarBridge {
  const b = (globalThis as { __karui?: KarBridge }).__karui;
  if (!b) throw new Error('karui: globalThis.__karui bridge is missing');
  return b;
}
