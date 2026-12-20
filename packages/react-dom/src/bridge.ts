// The renderer runtime (Task 8) provides globalThis.__karui; tests provide a fake.
export interface KarBridge {
  commit(batch: string): void;
  setDispatcher(fn: (eventJson: string) => void): void;
}

export function getBridge(): KarBridge {
  const b = (globalThis as { __karui?: KarBridge }).__karui;
  if (!b) throw new Error('karui: globalThis.__karui bridge is missing');
  return b;
}
