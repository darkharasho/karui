import { beforeEach, describe, expect, it } from 'vitest';
import * as React from 'react';
import * as client from '../src/client';
import { dispatchHostEvent } from '../src/events';
import { resetForTests } from '../src/ops';

type Batch = unknown[][];
const tick = () => new Promise<void>((r) => setTimeout(r, 20));

let batches: Batch[];
let dispatcher: ((json: string) => void) | null;
let docListeners: Map<string, ((e: any) => void)[]>;
let winListeners: Map<string, ((e: any) => void)[]>;

const target = (store: Map<string, ((e: any) => void)[]>) => ({
  addEventListener: (type: string, fn: (e: any) => void) => store.set(type, [...(store.get(type) ?? []), fn]),
  dispatchEvent: (e: any) => void (store.get(e.type) ?? []).forEach((fn) => fn(e)),
});

beforeEach(() => {
  resetForTests();
  batches = [];
  dispatcher = null;
  docListeners = new Map();
  winListeners = new Map();
  (globalThis as any).__karui = {
    commit: (b: string) => batches.push(JSON.parse(b)),
    setDispatcher: (fn: (json: string) => void) => (dispatcher = fn),
  };
  (globalThis as any).document = { body: { __karuiContainer: 1 }, activeElement: null, ...target(docListeners) };
  Object.assign(globalThis, target(winListeners));
});

const mount = async (el: React.ReactNode) => {
  const root = client.createRoot({ __karuiContainer: 0 });
  root.render(el);
  await tick();
  return root;
};

const send = (event: Record<string, unknown>) => dispatchHostEvent(JSON.stringify(event));
const click = (id: number | null) => send({ type: 'click', target: id, clientX: 1, clientY: 2, button: 0 });

describe('host events', () => {
  it('createRoot registers the dispatcher', async () => {
    await mount(<div />);
    expect(dispatcher).toBe(dispatchHostEvent);
  });

  it('click_bubbles_with_currentTarget', async () => {
    const seen: { who: string; current: unknown; target: unknown; x: number }[] = [];
    await mount(
      <div onClick={(e) => seen.push({ who: 'parent', current: e.currentTarget, target: e.target, x: e.clientX })}>
        <span onClick={(e) => seen.push({ who: 'child', current: e.currentTarget, target: e.target, x: e.clientX })}>
          hi
        </span>
      </div>,
    );
    click(3); // span: ids are assigned depth-first, text 2, span 3, div 4
    expect(seen.map((s) => s.who)).toEqual(['child', 'parent']);
    expect(seen[0]!.current).not.toBe(seen[1]!.current);
    expect(seen[0]!.target).toBe(seen[1]!.target);
    expect(seen[0]!.x).toBe(1);
  });

  it('stopPropagation_stops_parent', async () => {
    const seen: string[] = [];
    await mount(
      <div onClick={() => seen.push('parent')}>
        <span
          onClick={(e) => {
            e.stopPropagation();
            seen.push('child');
          }}
        />
      </div>,
    );
    docListeners.set('click', [() => seen.push('document')]);
    click(2);
    expect(seen).toEqual(['child']);
  });

  it('preventDefault_sets_defaultPrevented', async () => {
    let after = false;
    let before = true;
    await mount(
      <div
        onClick={(e) => {
          before = e.defaultPrevented;
          e.preventDefault();
          after = e.defaultPrevented;
        }}
      />,
    );
    click(2);
    expect([before, after]).toEqual([false, true]);
  });

  it('window_listener_runs_after_react', async () => {
    const order: string[] = [];
    await mount(<div onKeyDown={() => order.push('react')} />);
    winListeners.set('keydown', [(e) => order.push(`window:${e.key}`)]);
    send({ type: 'keydown', target: 2, key: 'a', code: 'KeyA' });
    expect(order).toEqual(['react', 'window:a']);
    // A window-level key (no target) reaches the window listener alone.
    order.length = 0;
    send({ type: 'keydown', target: null, key: 'b', code: 'KeyB' });
    expect(order).toEqual(['window:b']);
  });

  it('document_listener_runs_before_window', async () => {
    const order: string[] = [];
    await mount(<div onContextMenu={() => order.push('react')} />);
    docListeners.set('contextmenu', [() => order.push('document')]);
    winListeners.set('contextmenu', [() => order.push('window')]);
    send({ type: 'contextmenu', target: 2, clientX: 5, clientY: 6, button: 2 });
    expect(order).toEqual(['react', 'document', 'window']);
  });

  it('stopPropagation in onContextMenu stops document and window', async () => {
    const order: string[] = [];
    docListeners.set('contextmenu', [() => order.push('document')]);
    winListeners.set('contextmenu', [() => order.push('window')]);
    await mount(
      <div
        onContextMenu={(e) => {
          e.stopPropagation();
          order.push('react');
        }}
      />,
    );
    send({ type: 'contextmenu', target: 2, clientX: 5, clientY: 6, button: 2 });
    expect(order).toEqual(['react']);
  });

  it('error_does_not_bubble', async () => {
    const seen: string[] = [];
    await mount(
      <div onError={() => seen.push('parent')}>
        <img onError={() => seen.push('img')} />
      </div>,
    );
    send({ type: 'error', target: 2 });
    expect(seen).toEqual(['img']);
  });

  it('focus_bubbles_and_tracks_activeElement', async () => {
    const seen: string[] = [];
    await mount(
      <div onFocus={() => seen.push('parent focus')} onBlur={() => seen.push('parent blur')}>
        <input onFocus={() => seen.push('input focus')} />
      </div>,
    );
    send({ type: 'focus', target: 2 });
    const doc = (globalThis as any).document;
    expect(doc.activeElement?.tagName).toBe('input');
    send({ type: 'blur', target: 2 });
    expect(doc.activeElement).toBe(null);
    expect(seen).toEqual(['input focus', 'parent focus', 'parent blur']);
  });

  it('controlled_input_sends_new_value', async () => {
    const seen: string[] = [];
    const Box = () => {
      const [v, setV] = React.useState('');
      return <input value={v} onChange={(e) => (seen.push(e.target.value), setV(e.target.value))} />;
    };
    await mount(<Box />);
    batches.length = 0;
    send({ type: 'input', target: 2, value: 'le' });
    await tick();
    expect(seen).toEqual(['le']);
    expect(batches).toEqual([[['p', 2, { value: 'le' }, []]]]);
  });

  it('controlled_input_same_value_sends_nothing', async () => {
    const Box = () => {
      const [v, setV] = React.useState('le');
      return <input value={v} onChange={(e) => setV(e.target.value)} />;
    };
    await mount(<Box />);
    batches.length = 0;
    send({ type: 'input', target: 2, value: 'le' });
    await tick();
    expect(batches).toEqual([]);
  });

  it('unknown_target_is_ignored', async () => {
    const seen: string[] = [];
    await mount(<div onClick={() => seen.push('x')} />);
    expect(() => click(999)).not.toThrow();
    expect(seen).toEqual([]);
  });

  it('a removed node is no longer a target', async () => {
    const seen: string[] = [];
    const root = await mount(<div onClick={() => seen.push('x')} />);
    root.render(<span />);
    await tick();
    click(2);
    expect(seen).toEqual([]);
  });

  it('modal_backdrop_pattern_sees_target_differ_from_currentTarget', async () => {
    const closed: string[] = [];
    await mount(
      <div onClick={(e) => e.target === e.currentTarget && closed.push('closed')}>
        <p>dialog</p>
      </div>,
    );
    click(3); // the inner <p> (ids: text 2, p 3, div 4)
    expect(closed).toEqual([]);
    click(4); // the backdrop itself
    expect(closed).toEqual(['closed']);
  });

  it('controlled_input_that_keeps_the_old_value_is_restored', async () => {
    const Limited = () => {
      const [v, setV] = React.useState('ab');
      return <input value={v} onChange={(e) => e.target.value.length <= 2 && setV(e.target.value)} />;
    };
    await mount(<Limited />);
    batches.length = 0;
    send({ type: 'input', target: 2, value: 'abc' });
    await tick();
    expect(batches).toEqual([[['p', 2, { __restoreValue: 'ab' }, []]]]);
    // A change the handler accepts commits the prop and needs no restore.
    batches.length = 0;
    send({ type: 'input', target: 2, value: 'a' });
    await tick();
    expect(batches).toEqual([[['p', 2, { value: 'a' }, []]]]);
  });
});
