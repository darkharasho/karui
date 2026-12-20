import './elements';
import { getBridge } from './bridge';
import { dispatchHostEvent } from './events';
import { reconciler } from './hostConfig';
import type { Container } from './elements';

const ConcurrentRoot = 1;
const logError = (...args: unknown[]) => console.error(...args);

/** Always renders into container 0 (the root); `container` is accepted for react-dom compatibility. */
export function createRoot(_container?: unknown): { render(el: unknown): void; unmount(): void } {
  getBridge().setDispatcher(dispatchHostEvent);
  const container: Container = { __karuiContainer: 0 };
  const fiberRoot = reconciler.createContainer(
    container, ConcurrentRoot, null, false, null, '', logError, logError, logError, null,
  );
  return {
    render(el) {
      reconciler.updateContainer(el, fiberRoot, null, null);
    },
    unmount() {
      reconciler.updateContainerSync(null, fiberRoot, null, null);
      reconciler.flushSyncWork();
    },
  };
}
