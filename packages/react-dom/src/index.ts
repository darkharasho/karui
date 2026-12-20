import './elements';
import type { ReactNode } from 'react';
import { reconciler } from './hostConfig';

export function createPortal(children: ReactNode, container: unknown, key?: string | null): ReactNode {
  return reconciler.createPortal(children, container, null, key ?? null);
}

export function flushSync<T>(fn: () => T): T {
  return reconciler.flushSyncFromReconciler(fn);
}
