// react-reconciler 0.34.0 host config (mutation mode). Render-phase hooks only build JS objects;
// ops are emitted by commit-phase mutations, so renders that never commit never reach the host.
import * as React from 'react';
import ReactReconciler from 'react-reconciler';
import { DefaultEventPriority } from 'react-reconciler/constants';
import { createElementFor, instances, KarElement, KarText, type Container } from './elements';
import { beginBatch, containerChildren, diffProps, emit, encodeProps, endBatch, nextId, type Props } from './ops';

type Node = KarElement | KarText;
type Parent = KarElement | Container;

const isElement = (p: Parent | Node): p is KarElement => p instanceof KarElement;
const parentId = (p: Parent): number => (isElement(p) ? p.id : p.__karuiContainer);
/** Containers are always live in the host; elements only once their create op was sent. */
const isLive = (p: Parent): boolean => !isElement(p) || p.sent;

/** Emit a not-yet-sent subtree pre-order: create the node, then each child's subtree and its append. */
function emitSubtree(node: Node): void {
  if (node.sent) return;
  node.sent = true;
  if (node instanceof KarText) {
    emit(['t', node.id, node.text]);
    return;
  }
  instances.set(node.id, node);
  emit(['c', node.id, node.tagName, encodeProps(node.props)]);
  for (const child of node.children) {
    emitSubtree(child);
    emit(['a', node.id, child.id]);
  }
}

function markFreed(node: Node): void {
  node.sent = false;
  node.parent = null;
  if (node instanceof KarElement) {
    instances.delete(node.id);
    // A removed node that had focus leaves `document.body` focused, as in a browser.
    const doc = (globalThis as { document?: { activeElement?: unknown; body?: unknown } }).document;
    if (doc && doc.activeElement === node) doc.activeElement = doc.body ?? null;
    node.children.forEach(markFreed);
  }
}

// Children attached per container id. React calls clearContainer on a root's first commit to wipe
// pre-existing content; that must not become a "clear" op when the container holds nothing.
const bump = (c: Container, by: number) =>
  containerChildren.set(c.__karuiContainer, (containerChildren.get(c.__karuiContainer) ?? 0) + by);

function detach(child: Node): void {
  const old = child.parent;
  if (!old) return;
  if (isElement(old)) {
    const i = old.children.indexOf(child);
    if (i >= 0) old.children.splice(i, 1);
  } else bump(old, -1);
}

function attach(parent: Parent, child: Node, before: Node | null): void {
  detach(child); // an attached child moves
  child.parent = parent;
  if (!isElement(parent)) bump(parent, 1);
  if (isElement(parent)) {
    const i = before ? parent.children.indexOf(before) : -1;
    if (i >= 0) parent.children.splice(i, 0, child);
    else parent.children.push(child);
  }
  if (!isLive(parent)) return; // emitted later with the parent's subtree
  emitSubtree(child);
  emit(before ? ['i', parentId(parent), child.id, before.id] : ['a', parentId(parent), child.id]);
}

function remove(parent: Parent, child: Node): void {
  detach(child);
  if (isLive(parent) && child.sent) emit(['r', parentId(parent), child.id]);
  markFreed(child);
}

/** The tags the host draws. Anything else is a host `div` fallback with a warning. */
const KNOWN_TAGS = new Set([
  'div', 'span', 'p', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'header', 'main', 'section', 'aside', 'ul', 'ol', 'li',
  'label', 'button', 'input', 'img', 'svg', 'path', 'rect', 'circle', 'dialog', 'a', 'form', 'fieldset', 'legend',
  'output', 'pre', 'code', 'textarea', 'select', 'option', 'details', 'summary',
  // A Markdown document (`source`), drawn natively; link clicks come as `onLinkClick`.
  'karui-markdown',
]);

/**
 * Only an explicit 'production' is a release build: the renderer realm may have no `process`, and
 * a bundler may have replaced `process.env.NODE_ENV` by its literal (so no `typeof process` guard).
 */
declare const process: { env: { NODE_ENV?: string } };

function isProduction(): boolean {
  try {
    return process.env.NODE_ENV === 'production';
  } catch {
    return false;
  }
}

function createInstance(type: string, props: Props): KarElement {
  if (!KNOWN_TAGS.has(type) && !isProduction()) throw new Error(`KarUI: ${type} is not supported`);
  return createElementFor(nextId(), type, props);
}

let currentUpdatePriority: number = DefaultEventPriority;

const noop = () => {};

export const hostConfig = {
  supportsMutation: true,
  supportsPersistence: false,
  supportsHydration: false,
  supportsResources: false,
  supportsSingletons: false,
  supportsTestSelectors: false,
  isPrimaryRenderer: true,

  rendererVersion: '0.0.0',
  rendererPackageName: '@karui/react-dom',

  getRootHostContext: () => null,
  getChildHostContext: (parent: unknown) => parent,
  getPublicInstance: (instance: unknown) => instance,
  prepareForCommit: () => {
    beginBatch();
    return null;
  },
  resetAfterCommit: () => endBatch(),

  createInstance,
  createTextInstance: (text: string) => new KarText(nextId(), text),
  appendInitialChild: (parent: KarElement, child: Node) => {
    child.parent = parent;
    parent.children.push(child);
  },
  finalizeInitialChildren: () => false,
  shouldSetTextContent: () => false,

  appendChild: (parent: KarElement, child: Node) => attach(parent, child, null),
  appendChildToContainer: (container: Container, child: Node) => attach(container, child, null),
  insertBefore: (parent: KarElement, child: Node, before: Node) => attach(parent, child, before),
  insertInContainerBefore: (container: Container, child: Node, before: Node) => attach(container, child, before),
  removeChild: (parent: KarElement, child: Node) => remove(parent, child),
  removeChildFromContainer: (container: Container, child: Node) => remove(container, child),
  clearContainer: (container: Container) => {
    if (!containerChildren.get(container.__karuiContainer)) return;
    containerChildren.set(container.__karuiContainer, 0);
    emit(['clear', container.__karuiContainer]);
  },

  commitUpdate: (instance: KarElement, _type: string, oldProps: Props, newProps: Props) => {
    instance.props = newProps;
    instance.propsChanged(oldProps);
    if (!instance.sent) return;
    const d = diffProps(oldProps, newProps);
    if (d && 'value' in d.set && instance.answering !== null) {
      // The handler's own answer to what was typed: the host puts later typing on top of it.
      d.set.__answer = instance.answering;
      instance.answered = d.set.value;
    }
    if (d) emit(['p', instance.id, d.set, d.unset]);
  },
  commitTextUpdate: (text: KarText, _old: string, next: string) => {
    text.text = next;
    if (text.sent) emit(['x', text.id, next]);
  },
  commitMount: noop,
  resetTextContent: noop,

  // Suspense hide/unhide of already-committed content: spike approximation with a __hidden prop
  // (elements) and empty text (text nodes). The Rust side may ignore these.
  hideInstance: (i: KarElement) => i.sent && emit(['p', i.id, { __hidden: true }, []]),
  unhideInstance: (i: KarElement) => i.sent && emit(['p', i.id, {}, ['__hidden']]),
  hideTextInstance: (t: KarText) => t.sent && emit(['x', t.id, '']),
  unhideTextInstance: (t: KarText, text: string) => t.sent && emit(['x', t.id, text]),

  setCurrentUpdatePriority: (p: number) => {
    currentUpdatePriority = p;
  },
  getCurrentUpdatePriority: () => currentUpdatePriority,
  resolveUpdatePriority: () => currentUpdatePriority,

  // Required no-ops: transition commits call these.
  trackSchedulerEvent: noop,
  resolveEventType: () => null,
  resolveEventTimeStamp: () => -1.1,
  shouldAttemptEagerTransition: () => false,
  maySuspendCommit: noop,
  maySuspendCommitOnUpdate: noop,
  maySuspendCommitInSyncRender: () => false,
  preloadInstance: () => true,
  startSuspendingCommit: () => null,
  suspendInstance: noop,
  suspendOnActiveViewTransition: noop,
  waitForCommitToBeReady: () => null,
  getSuspendedCommitReason: () => null,
  NotPendingTransition: null,
  HostTransitionContext: React.createContext<unknown>(null),
  resetFormInstance: noop,
  detachDeletedInstance: noop,
  preparePortalMount: noop,
  requestPostPaintCallback: noop,
  getInstanceFromNode: () => null,
  beforeActiveInstanceBlur: noop,
  afterActiveInstanceBlur: noop,
  prepareScopeUpdate: noop,
  getInstanceFromScope: () => null,
  bindToConsole: (methodName: string, args: unknown[]) =>
    (console as unknown as Record<string, (...a: unknown[]) => void>)[methodName]!.bind(console, ...args),

  scheduleTimeout: setTimeout,
  cancelTimeout: clearTimeout,
  noTimeout: -1,
  supportsMicrotasks: true,
  scheduleMicrotask:
    typeof queueMicrotask === 'function' ? queueMicrotask : (fn: () => void) => void Promise.resolve().then(fn),
};

export const reconciler = ReactReconciler(hostConfig as never) as any;
