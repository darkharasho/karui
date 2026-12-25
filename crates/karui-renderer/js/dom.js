'use strict';
// The small DOM a KarUI page gets (spec §5.6): enough for React, @karui/react-dom and HML's
// renderer. `querySelector`, `querySelectorAll` and `MutationObserver` are deliberately absent.
// Installs `window` (the global object), `document`, `localStorage`, `navigator`, animation frames
// and the `__karui` bridge, and `__karuiDispatch`, the single entry point for host events.

const define = (target, key, value) =>
  Object.defineProperty(target, key, { value, writable: true, enumerable: true, configurable: true });

// Listeners of one target: capture and bubble sets per event type. `add` and `remove` say
// whether the set changed, which is what the page-wide listener count follows.
function listeners(report) {
  const phases = { capture: new Map(), bubble: new Map() };
  const setOf = (capture, type, create) => {
    const byType = capture ? phases.capture : phases.bubble;
    let set = byType.get(type);
    if (!set && create) byType.set(type, (set = new Set()));
    return set;
  };
  const run = (set, event) => {
    if (!set) return;
    for (const fn of [...set]) {
      try {
        if (typeof fn === 'function') fn.call(undefined, event);
        else if (fn && typeof fn.handleEvent === 'function') fn.handleEvent(event);
      } catch (err) {
        // One listener's error must not stop the others.
        report(err);
      }
    }
  };
  return {
    add(type, fn, capture) {
      if (fn === null || fn === undefined) return false;
      const set = setOf(capture, type, true);
      if (set.has(fn)) return false;
      set.add(fn);
      return true;
    },
    remove(type, fn, capture) {
      const set = setOf(capture, type, false);
      return set ? set.delete(fn) : false;
    },
    // `phase` is 'capture' or 'bubble' (the page's event layer runs them one at a time, with
    // React's handlers in between); without one, both run, capture first.
    dispatch(event, phase) {
      const type = event && event.type;
      if (phase !== 'bubble') run(phases.capture.get(type), event);
      if (phase !== 'capture') run(phases.bubble.get(type), event);
      return true;
    },
  };
}

// `capture` as addEventListener takes it: `true` or `{ capture: true }`.
const isCapture = (options) => options === true || (options !== null && typeof options === 'object' && options.capture === true);

// `onChange(type, on)` runs when a type gains its first listener or loses its last one, counted
// over every target that shares `counts`.
function eventTarget(target, report, counts, onChange) {
  const store = listeners(report);
  define(target, 'addEventListener', (type, fn, options) => {
    type = String(type);
    if (!store.add(type, fn, isCapture(options))) return;
    const n = (counts.get(type) ?? 0) + 1;
    counts.set(type, n);
    if (n === 1) onChange(type, true);
  });
  define(target, 'removeEventListener', (type, fn, options) => {
    type = String(type);
    if (!store.remove(type, fn, isCapture(options))) return;
    const n = (counts.get(type) ?? 1) - 1;
    if (n <= 0) counts.delete(type);
    else counts.set(type, n);
    if (n <= 0) onChange(type, false);
  });
  define(target, 'dispatchEvent', (event, phase) => store.dispatch(event, phase));
  return target;
}

// `document.documentElement`'s attributes. `data-*` ones are page state the host's styles read
// (`[:root[data-x]_&]:` variants): each change is sent as `["rattr", name, value | null]`.
function rootAttributes(commit) {
  const attrs = new Map();
  const set = (name, value) => {
    name = String(name).toLowerCase();
    value = String(value);
    if (attrs.get(name) === value) return;
    attrs.set(name, value);
    if (name.startsWith('data-')) commit(JSON.stringify([['rattr', name, value]]));
  };
  const remove = (name) => {
    name = String(name).toLowerCase();
    if (!attrs.delete(name)) return;
    if (name.startsWith('data-')) commit(JSON.stringify([['rattr', name, null]]));
  };
  // `dataset.fooBar` is attribute `data-foo-bar`.
  const toAttr = (key) => 'data-' + String(key).replace(/[A-Z]/g, (c) => '-' + c.toLowerCase());
  const toKey = (name) => name.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase());
  const dataset = new Proxy(
    {},
    {
      get: (_, key) => (typeof key === 'string' ? attrs.get(toAttr(key)) : undefined),
      set(_, key, value) {
        if (typeof key === 'string') set(toAttr(key), value);
        return true;
      },
      deleteProperty(_, key) {
        if (typeof key === 'string') remove(toAttr(key));
        return true;
      },
      has: (_, key) => typeof key === 'string' && attrs.has(toAttr(key)),
      ownKeys: () => [...attrs.keys()].filter((n) => n.startsWith('data-')).map(toKey),
      getOwnPropertyDescriptor(_, key) {
        if (typeof key !== 'string' || !attrs.has(toAttr(key))) return undefined;
        return { value: attrs.get(toAttr(key)), writable: true, enumerable: true, configurable: true };
      },
    },
  );
  return {
    dataset,
    setAttribute: set,
    removeAttribute: remove,
    getAttribute: (name) => attrs.get(String(name).toLowerCase()) ?? null,
    hasAttribute: (name) => attrs.has(String(name).toLowerCase()),
  };
}

function install({
  viewport, platform, title, commit, layout, openExternal, setTitle, report, clipboard, storage, warn,
}) {
  const win = globalThis;
  // The page-wide listener mask: the host sends any node's events of a type that `document` or
  // `window` listens for, so those listeners see events on nodes with no `onX` of their own.
  const counts = new Map();
  const listening = (type, on) => commit(JSON.stringify([['l', type, on]]));
  eventTarget(win, report, counts, listening);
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
        // CSS variables the page sets on the root (HML's gameTheme.ts accent tokens): each change
        // of a `--*` property is sent as `["v", name, value | null]`, and the host restyles the
        // colours that reference it. Values are read back from here.
        style: {
          setProperty(name, value) {
            // As the CSSOM: a null or empty value removes the property.
            if (value === null || value === undefined || value === '') {
              this.removeProperty(name);
              return;
            }
            name = String(name);
            value = String(value);
            if (properties.get(name) === value) return;
            properties.set(name, value);
            if (name.startsWith('--')) commit(JSON.stringify([['v', name, value]]));
          },
          removeProperty(name) {
            name = String(name);
            if (!properties.has(name)) return '';
            const old = properties.get(name);
            properties.delete(name);
            if (name.startsWith('--')) commit(JSON.stringify([['v', name, null]]));
            return old;
          },
          getPropertyValue: (name) => properties.get(String(name)) ?? '',
        },
        ...rootAttributes(commit),
      },
      getElementById: (id) => (id === 'root' ? root : null),
      activeElement: body,
    },
    report,
    counts,
    listening,
  );
  // The last `visibilitychange` the host sent.
  let visibility = 'visible';
  Object.defineProperty(doc, 'visibilityState', { get: () => visibility, enumerable: true, configurable: true });
  Object.defineProperty(doc, 'hidden', { get: () => visibility === 'hidden', enumerable: true, configurable: true });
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

  // `localStorage`: a synchronous map, loaded when the page starts. Changes go to the store file
  // 250 ms after the last one (and when the page closes) as a patch of the keys this page touched,
  // which the file's writer merges into what the file holds, so a window never clobbers keys it
  // did not change.
  const store = new Map();
  const loaded = storage.load();
  if (loaded !== null) {
    for (const [k, v] of loaded.items) store.set(k, v);
    if (loaded.warning !== null) warn(loaded.warning);
  }
  const STORAGE_DELAY_MS = 250;
  let dirty = new Map(); // key -> value, or null for a removal
  let cleared = false;
  let storageTimer = null;
  const flushStorage = () => {
    if (storageTimer !== null) clearTimeout(storageTimer);
    storageTimer = null;
    if (loaded === null || (dirty.size === 0 && !cleared)) return;
    const patch = { clear: cleared, set: {}, remove: [] };
    for (const [k, v] of dirty) {
      if (v === null) patch.remove.push(k);
      else patch.set[k] = v;
    }
    dirty = new Map();
    cleared = false;
    const failure = storage.save(JSON.stringify(patch));
    if (failure !== null) {
      // Keep the changes for the next flush: newer changes to a key win over the failed patch.
      // (A `clear()` since then already wipes what the failed patch held.)
      if (!cleared) {
        cleared = patch.clear;
        for (const k of patch.remove) if (!dirty.has(k)) dirty.set(k, null);
        for (const [k, v] of Object.entries(patch.set)) if (!dirty.has(k)) dirty.set(k, v);
      }
      warn(`localStorage: could not save: ${failure}`);
      changed();
    }
  };
  const changed = () => {
    if (loaded === null) return;
    if (storageTimer !== null) clearTimeout(storageTimer);
    storageTimer = setTimeout(flushStorage, STORAGE_DELAY_MS);
  };
  define(win, 'localStorage', {
    getItem: (key) => (store.has(String(key)) ? store.get(String(key)) : null),
    setItem(key, value) {
      key = String(key);
      value = String(value);
      store.set(key, value);
      dirty.set(key, value);
      changed();
    },
    removeItem(key) {
      key = String(key);
      if (!store.delete(key)) return;
      dirty.set(key, null);
      changed();
    },
    clear() {
      if (store.size === 0 && !cleared && dirty.size === 0) return;
      store.clear();
      dirty = new Map();
      cleared = true;
      changed();
    },
    key: (index) => [...store.keys()][index] ?? null,
    get length() {
      return store.size;
    },
  });
  // `navigator.clipboard`: the UI thread owns the clipboard; each call waits for its answer.
  const pendingClipboard = new Map();
  const askClipboard = (kind, text) =>
    new Promise((resolve) => pendingClipboard.set(clipboard(kind, text), resolve));
  const navigatorClipboard = {
    writeText: (text) => askClipboard('write', String(text)).then(() => undefined),
    readText: () => askClipboard('read', '').then((text) => text ?? ''),
  };
  define(win, 'navigator', { platform, clipboard: navigatorClipboard });
  define(win, 'Element', function Element() {});
  // The renderer runtime's frameless-window handling asks for the computed app region.
  define(win, 'getComputedStyle', () => ({ getPropertyValue: () => '' }));
  define(win, 'requestAnimationFrame', (callback) =>
    setTimeout(() => callback(typeof performance !== 'undefined' ? performance.now() : Date.now()), 16),
  );
  define(win, 'cancelAnimationFrame', (handle) => clearTimeout(handle));
  // Owner decision O1 (spec §5.4): the selection in the focused text block, as the host's last
  // `selectionchange` said. HML's context menu offers Copy when its text is not empty.
  let selected = '';
  const selection = {
    toString: () => selected,
    get rangeCount() {
      return selected === '' ? 0 : 1;
    },
    get isCollapsed() {
      return selected === '';
    },
  };
  define(win, 'getSelection', () => selection);

  let dispatcher = null;
  define(win, '__karui', {
    commit: (text) => commit(String(text)),
    // A node's layout once the host drew this page's last commit (waits up to 100 ms), or null.
    layout: (id) => layout(Number(id)),
    // A clicked link (`@karui/react-dom` has checked the scheme): the host opens it.
    openExternal: (url) => openExternal(String(url)),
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
    } else if (event && event.type === 'visibilitychange') {
      visibility = event.state === 'hidden' ? 'hidden' : 'visible';
      // As in a browser: `document` first, then up to `window`.
      doc.dispatchEvent(event);
      win.dispatchEvent(event);
    } else if (event && event.type === 'selectionchange') {
      selected = typeof event.text === 'string' ? event.text : '';
      // As in a browser, it fires at `document` (no React prop has it).
      doc.dispatchEvent(event);
    } else if (event && event.target === null && (event.type === 'focus' || event.type === 'blur')) {
      // The window gained or lost focus: only `window` hears it.
      win.dispatchEvent(event);
    } else if (dispatcher !== null) {
      dispatcher(json);
    } else if (event && event.target === null) {
      doc.dispatchEvent(event);
      win.dispatchEvent(event);
    }
  });
  return {
    flushStorage,
    // The host's answer to a clipboard request.
    clipboardAnswer(id, text) {
      const resolve = pendingClipboard.get(id);
      pendingClipboard.delete(id);
      if (resolve) resolve(text);
    },
  };
}

module.exports = { install };
