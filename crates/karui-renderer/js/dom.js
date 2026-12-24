'use strict';
// The small DOM a KarUI page gets (spec §5.6): enough for React, @karui/react-dom and HML's
// renderer. `querySelector`, `querySelectorAll` and `MutationObserver` are deliberately absent.
// Installs `window` (the global object), `document`, `localStorage`, `navigator`, animation frames
// and the `__karui` bridge, and `__karuiDispatch`, the single entry point for host events.

const define = (target, key, value) =>
  Object.defineProperty(target, key, { value, writable: true, enumerable: true, configurable: true });

function listeners(report) {
  const byType = new Map();
  return {
    add(type, fn) {
      if (fn === null || fn === undefined) return;
      let set = byType.get(type);
      if (!set) byType.set(type, (set = new Set()));
      set.add(fn);
    },
    remove(type, fn) {
      const set = byType.get(type);
      if (set) set.delete(fn);
    },
    dispatch(event) {
      const set = byType.get(event && event.type);
      if (set) {
        for (const fn of [...set]) {
          try {
            if (typeof fn === 'function') fn.call(undefined, event);
            else if (fn && typeof fn.handleEvent === 'function') fn.handleEvent(event);
          } catch (err) {
            // One listener's error must not stop the others.
            report(err);
          }
        }
      }
      return true;
    },
  };
}

function eventTarget(target, report) {
  const store = listeners(report);
  define(target, 'addEventListener', (type, fn) => store.add(String(type), fn));
  define(target, 'removeEventListener', (type, fn) => store.remove(String(type), fn));
  define(target, 'dispatchEvent', (event) => store.dispatch(event));
  return target;
}

function install({ viewport, platform, title, commit, layout, setTitle, report }) {
  const win = globalThis;
  eventTarget(win, report);
  define(win, 'innerWidth', viewport[0]);
  define(win, 'innerHeight', viewport[1]);

  const properties = new Map();
  const body = { __karuiContainer: 1 };
  const root = { __karuiContainer: 0 };
  let documentTitle = title;
  const doc = eventTarget(
    {
      // DOMPurify (HML's renderer) only registers its hooks when it sees a document and an
      // `Element`; it then reports itself unsupported (no `implementation`), which the grid
      // screen never reaches.
      nodeType: 9,
      createElement: (tag) => ({ tagName: String(tag).toUpperCase(), nodeType: 1 }),
      body,
      documentElement: {
        style: {
          setProperty: (name, value) => void properties.set(String(name), String(value)),
          removeProperty(name) {
            const old = properties.get(String(name)) ?? '';
            properties.delete(String(name));
            return old;
          },
          getPropertyValue: (name) => properties.get(String(name)) ?? '',
        },
        dataset: {},
      },
      getElementById: (id) => (id === 'root' ? root : null),
    activeElement: null,
    visibilityState: 'visible',
    },
    report,
  );
  Object.defineProperty(doc, 'title', {
    get: () => documentTitle,
    set(value) {
      documentTitle = String(value);
      setTitle(documentTitle);
    },
    enumerable: true,
    configurable: true,
  });
  define(win, 'document', doc);

  const store = new Map();
  define(win, 'localStorage', {
    getItem: (key) => (store.has(String(key)) ? store.get(String(key)) : null),
    setItem: (key, value) => void store.set(String(key), String(value)),
    removeItem: (key) => void store.delete(String(key)),
    clear: () => store.clear(),
    key: (index) => [...store.keys()][index] ?? null,
    get length() {
      return store.size;
    },
  });
  define(win, 'navigator', { platform });
  define(win, 'Element', function Element() {});
  // The renderer runtime's frameless-window handling asks for the computed app region.
  define(win, 'getComputedStyle', () => ({ getPropertyValue: () => '' }));
  define(win, 'requestAnimationFrame', (callback) =>
    setTimeout(() => callback(typeof performance !== 'undefined' ? performance.now() : Date.now()), 16),
  );
  define(win, 'cancelAnimationFrame', (handle) => clearTimeout(handle));
  // HML's ContextMenu.tsx calls it; spec §5.6 lists it as not provided, so this is a spike stub.
  define(win, 'getSelection', () => null);

  let dispatcher = null;
  define(win, '__karui', {
    commit: (text) => commit(String(text)),
    // A node's layout once the host drew this page's last commit (waits up to 100 ms), or null.
    layout: (id) => layout(Number(id)),
    setDispatcher(fn) {
      dispatcher = typeof fn === 'function' ? fn : null;
    },
  });
  define(win, '__karuiDispatch', (json) => {
    const event = JSON.parse(json);
    if (event && event.type === 'resize') {
      win.innerWidth = event.width;
      win.innerHeight = event.height;
      win.dispatchEvent(event);
    } else if (dispatcher !== null) {
      dispatcher(json);
    } else if (event && event.target === null) {
      doc.dispatchEvent(event);
      win.dispatchEvent(event);
    }
  });
}

module.exports = { install };
