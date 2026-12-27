import { beforeEach, describe, expect, it } from 'vitest';
import * as React from 'react';
import * as client from '../src/client';
import { dispatchHostEvent } from '../src/events';
import { resetForTests } from '../src/ops';

type Batch = unknown[][];
const tick = () => new Promise<void>((r) => setTimeout(r, 20));

let batches: Batch[];
let dispatcher: ((json: string) => void) | null;
type Listeners = Map<string, ((e: any) => void)[]>;
let docListeners: Listeners;
let winListeners: Listeners;
let docCapture: Listeners;
let winCapture: Listeners;

// A stand-in for dom.js's event target: `dispatchEvent(event, phase)` runs one phase, or both.
const target = (store: Listeners, capture: Listeners) => ({
  addEventListener: (type: string, fn: (e: any) => void, options?: boolean | { capture?: boolean }) => {
    const into = options === true || (typeof options === 'object' && options?.capture) ? capture : store;
    into.set(type, [...(into.get(type) ?? []), fn]);
  },
  dispatchEvent: (e: any, phase?: 'capture' | 'bubble') => {
    if (phase !== 'bubble') (capture.get(e.type) ?? []).forEach((fn) => fn(e));
    if (phase !== 'capture') (store.get(e.type) ?? []).forEach((fn) => fn(e));
  },
});

beforeEach(() => {
  resetForTests();
  batches = [];
  dispatcher = null;
  docListeners = new Map();
  winListeners = new Map();
  docCapture = new Map();
  winCapture = new Map();
  (globalThis as any).__karui = {
    commit: (b: string) => batches.push(JSON.parse(b)),
    setDispatcher: (fn: (json: string) => void) => (dispatcher = fn),
  };
  (globalThis as any).document = { body: { __karuiContainer: 1 }, activeElement: null, ...target(docListeners, docCapture) };
  (globalThis as any).document.activeElement = (globalThis as any).document.body;
  Object.assign(globalThis, target(winListeners, winCapture));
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
    expect(doc.activeElement).toBe(doc.body);
    expect(seen).toEqual(['input focus', 'parent focus', 'parent blur']);
  });

  it("an element's focus and blur do not bubble to document and window", async () => {
    const seen: string[] = [];
    await mount(
      <div onFocus={() => seen.push('parent focus')} onBlur={() => seen.push('parent blur')}>
        <input />
      </div>,
    );
    for (const type of ['focus', 'blur']) {
      winCapture.set(type, [() => seen.push(`window capture ${type}`)]);
      docListeners.set(type, [() => seen.push(`document ${type}`)]);
      winListeners.set(type, [() => seen.push(`window ${type}`)]);
      send({ type, target: 2 });
    }
    // As in the DOM: React's own handlers bubble, a capture listener sees it, a bubble one does not.
    expect(seen).toEqual(['window capture focus', 'parent focus', 'window capture blur', 'parent blur']);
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

  it('numbered_input_events_are_answered_with_their_number', async () => {
    // A textarea whose handler rewrites what it gets (uppercases it), and one that refuses keys.
    const Upper = () => {
      const [v, setV] = React.useState('');
      return <textarea value={v} onChange={(e) => setV(e.target.value.toUpperCase())} />;
    };
    await mount(<Upper />);
    batches.length = 0;
    send({ type: 'input', target: 2, value: 'a', seq: 1 });
    await tick();
    expect(batches).toEqual([[['p', 2, { value: 'A', __answer: 1 }, []]]]);
    // The host is ahead: the next event carries text typed before the answer arrived.
    batches.length = 0;
    send({ type: 'input', target: 2, value: 'ab', seq: 2 });
    await tick();
    expect(batches).toEqual([[['p', 2, { value: 'AB', __answer: 2 }, []]]]);
  });

  it('two commits in one input event both carry __answer', async () => {
    const Twice = () => {
      const [v, setV] = React.useState('');
      React.useLayoutEffect(() => {
        if (v === 'X') setV('Xy');
      }, [v]);
      return <textarea value={v} onChange={(e) => setV(e.target.value.toUpperCase())} />;
    };
    await mount(<Twice />);
    batches.length = 0;
    send({ type: 'input', target: 2, value: 'x', seq: 5 });
    await tick();
    expect(batches.flat()).toEqual([
      ['p', 2, { value: 'X', __answer: 5 }, []],
      ['p', 2, { value: 'Xy', __answer: 5 }, []],
    ]);
  });

  it('numbered_input_events_on_a_single_line_input_are_answered', async () => {
    const Upper = () => {
      const [v, setV] = React.useState('');
      return <input value={v} onChange={(e) => setV(e.target.value.toUpperCase())} />;
    };
    await mount(<Upper />);
    batches.length = 0;
    send({ type: 'input', target: 2, value: 'a', seq: 1 });
    await tick();
    expect(batches).toEqual([[['p', 2, { value: 'A', __answer: 1 }, []]]]);
    // Ahead of the page: the second key's event carries the field's own text.
    batches.length = 0;
    send({ type: 'input', target: 2, value: 'ab', seq: 2 });
    await tick();
    expect(batches).toEqual([[['p', 2, { value: 'AB', __answer: 2 }, []]]]);
  });

  it('numbered_input_a_textarea_refuses_is_restored_with_its_number', async () => {
    const Digits = () => {
      const [v, setV] = React.useState('12');
      return <textarea value={v} onChange={(e) => /^\d*$/.test(e.target.value) && setV(e.target.value)} />;
    };
    await mount(<Digits />);
    batches.length = 0;
    send({ type: 'input', target: 2, value: '12x', seq: 7 });
    await tick();
    expect(batches).toEqual([[['p', 2, { __restoreValue: '12', __answer: 7 }, []]]]);
    // An event the handler takes as it is needs no answer beyond the prop.
    batches.length = 0;
    send({ type: 'input', target: 2, value: '123', seq: 8 });
    await tick();
    expect(batches).toEqual([[['p', 2, { value: '123', __answer: 8 }, []]]]);
  });

  it('checkbox change exposes target.checked', async () => {
    const seen: boolean[] = [];
    function Box() {
      const [on, setOn] = React.useState(false);
      return (
        <input
          type="checkbox"
          checked={on}
          onChange={(e) => {
            seen.push((e.target as any).checked);
            setOn((e.target as any).checked);
          }}
        />
      );
    }
    await mount(<Box />);
    batches.length = 0;
    send({ type: 'change', target: 2, checked: true });
    await tick();
    expect(seen).toEqual([true]);
    // The handler took the new state: the commit carries the prop, no restore is needed.
    expect(batches).toEqual([[['p', 2, { checked: true }, []]]]);
  });

  it('a controlled checkbox that keeps its state is put back', async () => {
    const seen: boolean[] = [];
    await mount(<input type="checkbox" checked={false} onChange={(e) => seen.push((e.target as any).checked)} />);
    batches.length = 0;
    send({ type: 'change', target: 2, checked: true });
    await tick();
    expect(seen).toEqual([true]);
    expect(batches).toEqual([[['p', 2, { __restoreChecked: false }, []]]]);
  });

  it('a controlled range whose numeric value is kept is put back', async () => {
    await mount(<input type="range" value={30} onChange={() => {}} />);
    batches.length = 0;
    send({ type: 'input', target: 2, value: '40' });
    await tick();
    expect(batches).toEqual([[['p', 2, { __restoreValue: '30' }, []]]]);
  });
  it('a select change reads the chosen value, and a controlled select that keeps its value is put back', async () => {
    const seen: string[] = [];
    await mount(
      <select value="a" onChange={(e) => seen.push((e.target as any).value)}>
        <option value="a">A</option>
        <option value="b">B</option>
      </select>,
    );
    batches.length = 0;
    send({ type: 'change', target: 6, value: 'b' });
    await tick();
    expect(seen).toEqual(['b']);
    expect(batches).toEqual([[['p', 6, { __restoreValue: 'a' }, []]]]);
  });

  it('a controlled select that takes the choice needs no restore', async () => {
    function Pick() {
      const [v, setV] = React.useState('a');
      return (
        <select value={v} onChange={(e) => setV(e.target.value)}>
          <option value="a">A</option>
          <option value="b">B</option>
        </select>
      );
    }
    await mount(<Pick />);
    batches.length = 0;
    send({ type: 'change', target: 6, value: 'b' });
    await tick();
    expect(JSON.stringify(batches)).not.toContain('__restoreValue');
  });

  it('document capture keydown runs before element handler', async () => {
    const order: string[] = [];
    await mount(<div onKeyDown={() => order.push('react')} />);
    docCapture.set('keydown', [() => order.push('document capture')]);
    winCapture.set('keydown', [() => order.push('window capture')]);
    docListeners.set('keydown', [() => order.push('document')]);
    winListeners.set('keydown', [() => order.push('window')]);
    send({ type: 'keydown', target: 2, key: 'a', code: 'KeyA' });
    expect(order).toEqual(['window capture', 'document capture', 'react', 'document', 'window']);
  });

  it('a capture listener can stop the event before React sees it', async () => {
    const order: string[] = [];
    await mount(<div onKeyDown={() => order.push('react')} />);
    docCapture.set('keydown', [(e) => (e.stopPropagation(), order.push('capture'))]);
    docListeners.set('keydown', [() => order.push('document')]);
    send({ type: 'keydown', target: 2, key: 'a', code: 'KeyA' });
    expect(order).toEqual(['capture']);
  });

  it('window bubble listener sees defaultPrevented from React', async () => {
    const seen: boolean[] = [];
    await mount(<div onKeyDown={(e) => e.preventDefault()} />);
    docCapture.set('keydown', [(e) => seen.push(e.defaultPrevented)]);
    winListeners.set('keydown', [(e) => seen.push(e.defaultPrevented)]);
    send({ type: 'keydown', target: 2, key: 'a', code: 'KeyA' });
    expect(seen).toEqual([false, true]);
  });

  it('mouseenter does not bubble', async () => {
    const seen: string[] = [];
    await mount(
      <div onMouseEnter={() => seen.push('parent')} onMouseLeave={() => seen.push('parent leave')}>
        <span onMouseEnter={() => seen.push('child')} />
      </div>,
    );
    docListeners.set('mouseenter', [() => seen.push('document')]);
    send({ type: 'mouseenter', target: 2 });
    send({ type: 'mouseleave', target: 3 });
    expect(seen).toEqual(['child', 'parent leave']);
  });

  it('mousemove, keyup, wheel, submit and drop reach their handlers', async () => {
    const seen: string[] = [];
    await mount(
      <div
        onMouseMove={(e) => seen.push(`move ${e.clientX}`)}
        onKeyUp={(e) => seen.push(`up ${e.key}`)}
        onWheel={() => seen.push('wheel')}
        onSubmit={() => seen.push('submit')}
        onDrop={() => seen.push('drop')}
        onDragOver={(e) => {
          e.preventDefault();
          seen.push('over');
        }}
      >
        <span />
      </div>,
    );
    send({ type: 'mousemove', target: 2, clientX: 7, clientY: 8 });
    send({ type: 'keyup', target: 2, key: 'a', code: 'KeyA' });
    send({ type: 'wheel', target: 2 });
    send({ type: 'submit', target: 2 });
    send({ type: 'dragover', target: 2 });
    send({ type: 'drop', target: 2 });
    expect(seen).toEqual(['move 7', 'up a', 'wheel', 'submit', 'over', 'drop']);
  });

  it('scroll does not bubble but window capture sees it', async () => {
    const seen: string[] = [];
    await mount(
      <div onScroll={() => seen.push('parent')}>
        <span onScroll={() => seen.push('child')} />
      </div>,
    );
    winCapture.set('scroll', [() => seen.push('window capture')]);
    winListeners.set('scroll', [() => seen.push('window')]);
    send({ type: 'scroll', target: 2 });
    expect(seen).toEqual(['window capture', 'child']);
  });

  it('regression pin: onScroll currentTarget reads the store, which the host updates before sending', async () => {
    // The host publishes the new layout to the store before it sends the event.
    const layouts = new Map<number, unknown>();
    (globalThis as any).__karui.layout = (id: number) => layouts.get(id) ?? null;
    const seen: { top: number; atBottom: boolean; payload: number }[] = [];
    await mount(
      <div
        onScroll={(e) => {
          const el = e.currentTarget as unknown as { scrollTop: number; scrollHeight: number; clientHeight: number };
          seen.push({
            top: el.scrollTop,
            atBottom: el.scrollHeight - el.scrollTop - el.clientHeight < 4,
            payload: (e.nativeEvent as any).scrollTop,
          });
        }}
      />,
    );
    const layout = (scrollTop: number) => ({ x: 0, y: 0, width: 100, height: 200, scrollTop, scrollHeight: 1000, clientHeight: 200, visible: true });
    layouts.set(2, layout(120));
    send({ type: 'scroll', target: 2, scrollTop: 120, scrollHeight: 1000, clientHeight: 200 });
    layouts.set(2, layout(800));
    send({ type: 'scroll', target: 2, scrollTop: 800, scrollHeight: 1000, clientHeight: 200 });
    expect(seen).toEqual([
      { top: 120, atBottom: false, payload: 120 },
      { top: 800, atBottom: true, payload: 800 },
    ]);
  });

  it('scroll is target-only: ancestors miss it, window capture sees it, payload metrics are on nativeEvent', async () => {
    const seen: string[] = [];
    await mount(
      <div onScroll={() => seen.push('parent')}>
        <span onScroll={(e) => seen.push(`child ${(e.nativeEvent as any).scrollTop}`)} />
      </div>,
    );
    winCapture.set('scroll', [(e: any) => seen.push(`capture ${e.nativeEvent.scrollHeight}`)]);
    send({ type: 'scroll', target: 2, scrollTop: 5, scrollHeight: 90, clientHeight: 10 });
    expect(seen).toEqual(['capture 90', 'child 5']);
  });

  it('onWheel gets deltaX and deltaY and bubbles', async () => {
    const seen: number[][] = [];
    await mount(
      <div onWheel={(e) => seen.push([e.deltaX, e.deltaY])}>
        <span />
      </div>,
    );
    send({ type: 'wheel', target: 3, deltaX: 2, deltaY: -40 });
    expect(seen).toEqual([[2, -40]]);
  });

  it('a prevented mousedown answers __press with __prevented', async () => {
    await mount(
      <div>
        <input />
        <button onMouseDown={(e) => e.preventDefault()} />
      </div>,
    );
    // ids: input 2, button 3
    batches.length = 0;
    send({ type: 'mousedown', target: 3, clientX: 1, clientY: 1, button: 0, press: 7 });
    await tick();
    expect(batches).toEqual([[['p', 0, { __press: 7, __prevented: true }, []]]]);
    // A press the host does not wait on has no answer.
    batches.length = 0;
    send({ type: 'mousedown', target: 3, clientX: 1, clientY: 1, button: 0 });
    await tick();
    expect(batches).toEqual([]);
  });

  it('the press answer survives the mousedown target unmounting in its own handler', async () => {
    const Chips = () => {
      const [shown, setShown] = React.useState(true);
      return (
        <div>
          <input />
          {shown && (
            <button
              onMouseDown={(e) => {
                e.preventDefault();
                setShown(false);
              }}
            />
          )}
        </div>
      );
    };
    await mount(<Chips />);
    batches.length = 0;
    send({ type: 'mousedown', target: 3, clientX: 1, clientY: 1, button: 0, press: 1 });
    await tick();
    const ops = batches.flat();
    expect(ops).toContainEqual(['r', 4, 3]);
    // The answer names the page container, not the freed button.
    expect(ops).toContainEqual(['p', 0, { __press: 1, __prevented: true }, []]);
    expect(ops.some((op) => op[0] === 'p' && op[1] === 3)).toBe(false);
  });

  it('a mousedown nobody prevented answers so, and so does one on a freed node', async () => {
    await mount(<button onMouseDown={() => {}} />);
    batches.length = 0;
    send({ type: 'mousedown', target: 2, clientX: 1, clientY: 1, button: 0, press: 3 });
    await tick();
    send({ type: 'mousedown', target: 99, clientX: 1, clientY: 1, button: 0, press: 4 });
    await tick();
    expect(batches).toEqual([
      [['p', 0, { __press: 3, __prevented: false }, []]],
      [['p', 0, { __press: 4, __prevented: false }, []]],
    ]);
  });

  it("an element's focus and blur reach document and window as focusin and focusout", async () => {
    await mount(<input />);
    const seen: string[] = [];
    for (const type of ['focusin', 'focusout']) {
      docListeners.set(type, [() => seen.push(`document ${type}`)]);
      winListeners.set(type, [() => seen.push(`window ${type}`)]);
    }
    send({ type: 'focus', target: 2 });
    send({ type: 'blur', target: 2 });
    expect(seen).toEqual(['document focusin', 'window focusin', 'document focusout', 'window focusout']);
  });

  it('an unprevented Tab queues __focusNext', async () => {
    await mount(<input />);
    batches.length = 0;
    send({ type: 'keydown', target: 2, key: 'Tab' });
    await tick();
    send({ type: 'keydown', target: 2, key: 'Tab', shiftKey: true });
    await tick();
    // With nothing focused too.
    send({ type: 'keydown', target: null, key: 'Tab' });
    await tick();
    const next = (n: number) => [['p', 0, { __focusNext: n }, []]];
    expect(batches).toEqual([next(1), next(-1), next(1)]);
    batches.length = 0;
    for (const mod of ['ctrlKey', 'altKey', 'metaKey']) send({ type: 'keydown', target: 2, key: 'Tab', [mod]: true });
    send({ type: 'keyup', target: 2, key: 'Tab' });
    await tick();
    expect(batches).toEqual([]);
  });

  it('prevented_tab_keydown_does_not_move_focus', async () => {
    await mount(<input onKeyDown={(e) => e.preventDefault()} />);
    batches.length = 0;
    send({ type: 'keydown', target: 2, key: 'Tab' });
    await tick();
    expect(batches).toEqual([]);
  });

  it('tabIndex reads the prop or the tag default, and writing it tells the host', async () => {
    const els: any[] = [];
    const ref = (el: unknown) => void (el && els.push(el));
    await mount(
      <div ref={ref}>
        <button ref={ref} />
        <span ref={ref} tabIndex={3} />
      </div>,
    );
    expect(els.map((e) => e.tabIndex).sort()).toEqual([-1, 0, 3]);
    batches.length = 0;
    els[0].tabIndex = -1;
    await tick();
    expect(batches).toEqual([[['p', els[0].id, { tabIndex: -1 }, []]]]);
  });

  it('removing_focused_node_resets_active_element', async () => {
    const root = await mount(<input />);
    send({ type: 'focus', target: 2 });
    const doc = (globalThis as any).document;
    expect(doc.activeElement?.tagName).toBe('input');
    root.render(<span />);
    await tick();
    expect(doc.activeElement).toBe(doc.body);
  });
  describe('text field selection', () => {
    it('input event updates selectionStart/End', async () => {
      const seen: [number | null, number | null][] = [];
      let field: any;
      const Field = () => {
        const [value, setValue] = React.useState('');
        return (
          <input
            ref={(el) => void (field = el)}
            value={value}
            onChange={(e: any) => {
              seen.push([e.target.selectionStart, e.target.selectionEnd]);
              setValue(e.target.value);
            }}
          />
        );
      };
      await mount(<Field />);
      send({ type: 'input', target: field.id, value: 'a\u{1f600}', selectionStart: 3, selectionEnd: 3 });
      expect(seen).toEqual([[3, 3]]);
      send({ type: 'keyup', target: field.id, key: 'ArrowLeft', selectionStart: 1, selectionEnd: 3 });
      expect([field.selectionStart, field.selectionEnd]).toEqual([1, 3]);
      send({ type: 'contextmenu', target: field.id, selectionStart: 0, selectionEnd: 1 });
      expect([field.selectionStart, field.selectionEnd]).toEqual([0, 1]);
      field.select();
      expect([field.selectionStart, field.selectionEnd]).toEqual([0, 3]);
    });

    it('a value the page changed puts the selection at its end', async () => {
      let field: any;
      const at = () => [field.selectionStart, field.selectionEnd];
      const root = await mount(<input ref={(el) => void (field = el)} value="abc" />);
      expect(at()).toEqual([3, 3]);
      send({ type: 'keyup', target: field.id, key: 'Home', selectionStart: 0, selectionEnd: 0 });
      expect(at()).toEqual([0, 0]);
      root.render(<input ref={(el) => void (field = el)} value="abcdef" />);
      await tick();
      expect(at()).toEqual([6, 6]);
    });

    it('instanceof HTMLInputElement and HTMLTextAreaElement; readOnly; no selection outside text fields', async () => {
      const refs: any[] = [];
      const ref = (el: unknown) => void (el && refs.push(el));
      await mount(
        <div>
          <input ref={ref} readOnly />
          <textarea ref={ref} />
          <input ref={ref} type="number" />
          <input ref={ref} type="checkbox" />
        </div>,
      );
      const [text, area, number, box] = refs;
      const g = globalThis as any;
      expect(text instanceof g.HTMLInputElement).toBe(true);
      expect(area instanceof g.HTMLTextAreaElement).toBe(true);
      expect(area instanceof g.HTMLInputElement).toBe(false);
      expect(text.isContentEditable).toBe(false);
      expect([text.readOnly, area.readOnly]).toEqual([true, false]);
      expect([text.selectionStart, area.selectionEnd]).toEqual([0, 0]);
      expect([number.selectionStart, box.selectionStart]).toEqual([null, null]);
    });

    it("the DOM globals HML's instanceof checks use: HTMLElement, Element, Node, HTMLSelectElement, KeyboardEvent, MouseEvent", async () => {
      let div: any;
      let select: any;
      await mount(
        <div ref={(el) => void (div = el)}>
          <select ref={(el) => void (select = el)} />
          text
        </div>,
      );
      const g = globalThis as any;
      expect([div instanceof g.HTMLElement, div instanceof g.Element, div instanceof g.Node]).toEqual([true, true, true]);
      expect(select instanceof g.HTMLSelectElement).toBe(true);
      expect(div instanceof g.HTMLSelectElement).toBe(false);
      expect(div.children[1] instanceof g.Node).toBe(true);
      expect(div.children[1] instanceof g.Element).toBe(false);
      // ui.tsx's Modal: the page body is not an element there, so focus has nowhere to return to.
      const active = g.document.activeElement;
      expect(active instanceof g.HTMLElement ? active : null).toBe(null);
      // ui.tsx's Menu closes on Escape or on a press outside it, from one document listener.
      const seen: string[] = [];
      g.document.addEventListener('keydown', (e: any) => seen.push(`key ${e instanceof g.KeyboardEvent} ${e instanceof g.MouseEvent}`));
      g.document.addEventListener('mousedown', (e: any) => seen.push(`mouse ${e instanceof g.KeyboardEvent} ${e instanceof g.MouseEvent}`));
      send({ type: 'keydown', target: div.id, key: 'Escape' });
      send({ type: 'mousedown', target: div.id, button: 0 });
      expect(seen).toEqual(['key true false', 'mouse false true']);
      expect({} instanceof g.KeyboardEvent).toBe(false);
    });

    it('select() inside onChange selects the text just typed', async () => {
      let field: any;
      const seen: unknown[] = [];
      await mount(
        <input
          ref={(el) => void (field = el)}
          value=""
          onChange={(e: any) => {
            e.target.select();
            seen.push([e.target.selectionStart, e.target.selectionEnd]);
          }}
        />,
      );
      send({ type: 'input', target: field.id, value: 'abc', selectionStart: 3, selectionEnd: 3 });
      expect(seen).toEqual([[0, 3]]);
    });

    it('select() on an uncontrolled field keeps what the host reported', async () => {
      let field: any;
      await mount(<input ref={(el) => void (field = el)} />);
      send({ type: 'keyup', target: field.id, key: 'ArrowLeft', selectionStart: 1, selectionEnd: 3 });
      field.select();
      expect([field.selectionStart, field.selectionEnd]).toEqual([1, 3]);
    });

    it('offsets never pass the end of a controlled value', async () => {
      let field: any;
      await mount(<input ref={(el) => void (field = el)} value="abc" />);
      // The host is ahead of the page: its text is longer than the committed value.
      send({ type: 'keyup', target: field.id, key: 'End', selectionStart: 2, selectionEnd: 5 });
      expect([field.selectionStart, field.selectionEnd]).toEqual([2, 3]);
    });
  });

  describe('attributes', () => {
    // The logic of HML's ContextMenu.tsx, unchanged.
    const TEXT_INPUTS = new Set(['', 'text', 'search', 'url', 'email', 'password', 'number', 'tel']);
    function textField(target: any): any {
      const g = globalThis as any;
      if (target instanceof g.HTMLTextAreaElement) return target;
      if (target instanceof g.HTMLInputElement && TEXT_INPUTS.has(target.getAttribute('type') ?? '')) return target;
      return null;
    }
    function fieldHasSelection(field: any): boolean {
      try {
        return field.selectionStart !== field.selectionEnd;
      } catch {
        return field.value !== '';
      }
    }
    function enabled(target: unknown): string[] | null {
      const field = textField(target);
      if (!field) return null;
      const writable = !field.readOnly && !field.disabled;
      const selected = fieldHasSelection(field);
      const secret = field instanceof (globalThis as any).HTMLInputElement && field.type === 'password';
      const items = [
        { label: 'Cut', disabled: !writable || !selected || secret },
        { label: 'Copy', disabled: !selected || secret },
        { label: 'Paste', disabled: !writable },
        { label: 'Select all', disabled: field.value === '' },
      ];
      return items.filter((i) => !i.disabled).map((i) => i.label);
    }

    it("HML's context menu offers the right items on text, password, read-only and disabled fields", async () => {
      const refs: any[] = [];
      const ref = (el: unknown) => void (el && refs.push(el));
      await mount(
        <div>
          <input ref={ref} value="hello" />
          <input ref={ref} type="password" value="hello" />
          <input ref={ref} type="text" readOnly value="hello" />
          <input ref={ref} disabled value="hello" />
          <textarea ref={ref} value="hello" />
          <input ref={ref} type="checkbox" />
        </div>,
      );
      for (const el of refs.slice(0, 5)) {
        send({ type: 'contextmenu', target: el.id, selectionStart: 1, selectionEnd: 3 });
      }
      expect(refs.map(enabled)).toEqual([
        ['Cut', 'Copy', 'Paste', 'Select all'],
        ['Paste', 'Select all'],
        ['Copy', 'Select all'],
        ['Copy', 'Select all'],
        ['Cut', 'Copy', 'Paste', 'Select all'],
        null,
      ]);
    });

    it('getAttribute reads props as the DOM reads attributes', async () => {
      let el: any;
      await mount(
        <input
          ref={(e) => void (el = e)}
          className="a b"
          readOnly
          disabled={false}
          tabIndex={0}
          aria-hidden={false}
          aria-label="Name"
          data-on={true}
          data-none={undefined}
          title={undefined}
          spellCheck={false}
          style={{ width: 1 }}
          onClick={() => {}}
        />,
      );
      const read = (name: string) => el.getAttribute(name);
      expect(['class', 'readonly', 'READONLY', 'tabindex'].map(read)).toEqual(['a b', '', '', '0']);
      expect(['aria-hidden', 'ARIA-LABEL', 'data-on', 'spellcheck'].map(read)).toEqual(['false', 'Name', 'true', 'false']);
      const absent = ['type', 'disabled', 'title', 'data-none', 'style', 'onclick', 'children', 'ref', 'classname', 'nope'];
      expect(absent.map(read)).toEqual(absent.map(() => null));
      let label: any;
      await mount(
        <label ref={(e) => void (label = e)} htmlFor="x">
          text
        </label>,
      );
      expect([label.getAttribute('for'), label.getAttribute('children')]).toEqual(['x', null]);
    });

    it('type and disabled have the DOM defaults', async () => {
      const refs: any[] = [];
      const ref = (el: unknown) => void (el && refs.push(el));
      await mount(
        <div>
          <input ref={ref} />
          <input ref={ref} type="PassWord" />
          <input ref={ref} type="bogus" />
          <button ref={ref} />
          <button ref={ref} type="button" disabled />
          <textarea ref={ref} disabled />
          <select ref={ref} />
          <fieldset ref={ref} disabled />
        </div>,
      );
      expect(refs.slice(0, 5).map((e) => e.type)).toEqual(['text', 'password', 'text', 'submit', 'button']);
      expect(refs.map((e) => e.disabled)).toEqual([false, false, false, false, true, true, false, true]);
    });
  });

  describe('forms and links', () => {
    const keydown = (id: number, key: string) => send({ type: 'keydown', target: id, key, code: key });

    it('button click inside form dispatches submit', async () => {
      const seen: { target: unknown; current: unknown }[] = [];
      await mount(
        <form onSubmit={(e) => seen.push({ target: e.target, current: e.currentTarget })}>
          <button />
        </form>,
      );
      click(2); // button 2, form 3
      expect(seen).toHaveLength(1);
      expect((seen[0]!.target as { tagName: string }).tagName).toBe('form');
    });

    it('type=button does not submit', async () => {
      let submits = 0;
      await mount(
        <form onSubmit={() => submits++}>
          <button type="button" />
          <button type="reset" />
        </form>,
      );
      click(2);
      click(3);
      expect(submits).toBe(0);
    });

    it('a disabled button does not submit, and a button outside a form does nothing', async () => {
      let submits = 0;
      await mount(
        <div onSubmit={() => submits++}>
          <form onSubmit={() => submits++}>
            <button disabled />
          </form>
          <button />
        </div>,
      );
      click(2);
      click(4);
      expect(submits).toBe(0);
    });

    it('Enter in input submits enclosing form', async () => {
      let submits = 0;
      await mount(
        <form onSubmit={() => submits++}>
          <input />
          <input type="checkbox" />
        </form>,
      );
      keydown(2, 'a');
      expect(submits).toBe(0);
      keydown(2, 'Enter');
      expect(submits).toBe(1);
      keydown(3, 'Enter'); // a checkbox does not submit
      expect(submits).toBe(1);
    });

    it('Enter in a textarea never submits its form', async () => {
      let submits = 0;
      await mount(
        <form onSubmit={() => submits++}>
          <textarea />
          <input />
        </form>,
      );
      keydown(2, 'Enter');
      expect(submits).toBe(0);
      // The input in the same form still submits it, so the form is wired.
      keydown(3, 'Enter');
      expect(submits).toBe(1);
    });

    it('prevented click does not submit', async () => {
      let submits = 0;
      await mount(
        <form onSubmit={() => submits++}>
          <button onClick={(e) => e.preventDefault()} />
          <input onKeyDown={(e) => e.preventDefault()} />
        </form>,
      );
      click(2);
      keydown(3, 'Enter');
      expect(submits).toBe(0);
    });

    it('a submit handler can preventDefault and document hears the submit', async () => {
      const order: string[] = [];
      docListeners.set('submit', [() => order.push('document')]);
      await mount(
        <form onSubmit={(e) => (e.preventDefault(), order.push('form'))}>
          <button />
        </form>,
      );
      click(2);
      expect(order).toEqual(['form', 'document']);
    });

    const openLog = () => {
      const opened: string[] = [];
      (globalThis as any).__karui.openExternal = (url: string) => opened.push(url);
      return opened;
    };

    it('a click on a[href] opens http, https and mailto links', async () => {
      const opened = openLog();
      await mount(
        <div>
          <a href="https://example.com/x">
            <span>go</span>
          </a>
          <a href="mailto:a@b.c" />
          <a href="javascript:alert(1)" />
          <a href="file:///etc/passwd" />
          <a />
        </div>,
      );
      // ids: text 2, span 3, a 4, a 5, a 6, a 7, a 8, div 9
      click(3); // a click on the span inside the link counts
      click(5);
      click(6);
      click(7);
      click(8);
      expect(opened).toEqual(['https://example.com/x', 'mailto:a@b.c']);
    });

    it('a prevented link click opens nothing', async () => {
      const opened = openLog();
      await mount(<a href="https://example.com" onClick={(e) => e.preventDefault()} />);
      click(2);
      expect(opened).toEqual([]);
    });

    it('a karui-markdown link click reaches onLinkClick with e.href and opens nothing', async () => {
      const opened = openLog();
      const hrefs: string[] = [];
      const parentHeard: string[] = [];
      await mount(
        <div onClick={() => parentHeard.push('click')}>
          {React.createElement('karui-markdown', {
            source: '[docs](https://example.com/docs)',
            onLinkClick: (e: any) => hrefs.push(e.href),
          })}
        </div>,
      );
      // ids: karui-markdown 2, div 3
      expect(batches.flat()).toContainEqual(['c', 2, 'karui-markdown', { source: '[docs](https://example.com/docs)', onLinkClick: true }]);
      send({ type: 'linkclick', target: 2, href: 'https://example.com/docs' });
      expect(hrefs).toEqual(['https://example.com/docs']);
      expect(opened).toEqual([]);
      expect(parentHeard).toEqual([]);
    });
  });

  it('details.open = false queues open pseudo-prop', async () => {
    const ref = React.createRef<any>();
    const toggled: boolean[] = [];
    await mount(
      <details ref={ref} onToggle={(e) => toggled.push((e.currentTarget as any).open)}>
        <summary>menu</summary>
      </details>,
    );
    const el = ref.current;
    expect(el.open).toBe(false);
    // The user opened it: the handler reads the new state.
    send({ type: 'toggle', target: el.id, open: true });
    expect(toggled).toEqual([true]);
    expect(el.open).toBe(true);
    batches.length = 0;
    el.open = false;
    await tick();
    expect(batches).toEqual([[['p', el.id, { __open: false }, []]]]);
    expect(el.open).toBe(false);
  });

  it('a changed open prop replaces what the page wrote', async () => {
    const ref = React.createRef<any>();
    const root = await mount(<details ref={ref} open={false} />);
    ref.current.open = true;
    expect(ref.current.open).toBe(true);
    root.render(<details ref={ref} open={false} className="x" />);
    await tick();
    expect(ref.current.open).toBe(true); // `open` itself did not change
    root.render(<details ref={ref} open={true} className="x" />);
    await tick();
    expect(ref.current.open).toBe(true);
    root.render(<details ref={ref} open={false} className="x" />);
    await tick();
    expect(ref.current.open).toBe(false);
  });

  it('dialog show and close set open, close only when open, and showModal throws', async () => {
    const ref = React.createRef<any>();
    const closed: unknown[] = [];
    await mount(<dialog ref={ref} onClose={(e) => closed.push(e.type)} />);
    const el = ref.current;
    batches.length = 0;
    el.close(); // not open: nothing
    el.show();
    expect(el.open).toBe(true);
    el.close();
    expect(el.open).toBe(false);
    await tick();
    expect(batches).toEqual([
      [
        ['p', el.id, { __open: true }, []],
        ['p', el.id, { __open: false, __close: true }, []],
      ],
    ]);
    expect(() => el.showModal()).toThrow('not supported; use modal layers');
    // The host's `close` event reaches onClose and does not bubble.
    send({ type: 'close', target: el.id });
    expect(closed).toEqual(['close']);
  });
  it('drop exposes dataTransfer.files with path', async () => {
    const seen: any[] = [];
    await mount(
      <div
        onDragOver={(e) => {
          e.preventDefault();
          e.dataTransfer.dropEffect = 'copy';
          seen.push(['over', e.dataTransfer.dropEffect, e.clientX, e.clientY]);
        }}
        onDrop={(e) => {
          e.preventDefault();
          seen.push(['drop', e.dataTransfer.files, e.dataTransfer.types]);
        }}
      />,
    );
    const paths = ['/tmp/mods/a.zip', '/tmp/b b.zip'];
    send({ type: 'dragover', target: 2, paths, x: 5, y: 6 });
    send({ type: 'drop', target: 2, paths, x: 5, y: 6 });
    expect(seen[0]).toEqual(['over', 'copy', 5, 6]);
    const [, files, types] = seen[1];
    expect(files).toEqual([
      { name: 'a.zip', path: '/tmp/mods/a.zip', size: 0, type: '' },
      { name: 'b b.zip', path: '/tmp/b b.zip', size: 0, type: '' },
    ]);
    expect(types).toEqual(['Files']);
  });

  it('drop without dragover preventDefault reaches window only', async () => {
    const seen: string[] = [];
    await mount(<div onDrop={() => seen.push('node')} />);
    winListeners.set('drop', [() => seen.push('window')]);
    docListeners.set('drop', [() => seen.push('document')]);
    send({ type: 'drop', target: 2, paths: ['/a.zip'], x: 1, y: 1 });
    expect(seen).toEqual(['window']);
    // A dragover that was not prevented does not make a target either.
    send({ type: 'dragover', target: 2, paths: ['/a.zip'], x: 1, y: 1 });
    send({ type: 'drop', target: 2, paths: ['/a.zip'], x: 1, y: 1 });
    expect(seen).toEqual(['window', 'window']);
  });

  it('a prevented dragover (by the node or a window listener) makes the drop reach the node', async () => {
    const seen: string[] = [];
    await mount(<div onDrop={() => seen.push('node')} />);
    winListeners.set('dragover', [(e) => e.preventDefault()]);
    send({ type: 'dragover', target: 2, paths: ['/a.zip'], x: 1, y: 1 });
    send({ type: 'drop', target: 2, paths: ['/a.zip'], x: 1, y: 1 });
    expect(seen).toEqual(['node']);
    // The drop ends the drag: the next one needs a new prevented dragover.
    send({ type: 'drop', target: 2, paths: ['/a.zip'], x: 1, y: 1 });
    expect(seen).toEqual(['node']);
  });
  it('a dragenter between the prevented dragover and the drop does not cancel the drop', async () => {
    const seen: string[] = [];
    await mount(<div onDragOver={(e) => e.preventDefault()} onDragEnter={() => seen.push('enter')} onDrop={() => seen.push('node')} />);
    send({ type: 'dragover', target: 2, paths: ['/a.zip'], x: 1, y: 1 });
    send({ type: 'dragenter', target: 2, paths: ['/a.zip'], x: 1, y: 1 });
    send({ type: 'drop', target: 2, paths: ['/a.zip'], x: 1, y: 1 });
    expect(seen).toEqual(['enter', 'node']);
  });

  it('a drop only counts for the node whose dragover was prevented, and leaving it clears that', async () => {
    const seen: string[] = [];
    await mount(
      <div>
        <p onDragOver={(e) => e.preventDefault()} onDrop={() => seen.push('p')} />
        <span onDrop={() => seen.push('span')} />
      </div>,
    );
    // ids: p 2, span 3
    send({ type: 'dragover', target: 2, paths: ['/a'], x: 1, y: 1 });
    send({ type: 'drop', target: 3, paths: ['/a'], x: 1, y: 1 });
    expect(seen).toEqual([]);
    send({ type: 'dragover', target: 2, paths: ['/a'], x: 1, y: 1 });
    send({ type: 'dragleave', target: 2, paths: ['/a'], x: 1, y: 1 });
    send({ type: 'drop', target: 2, paths: ['/a'], x: 1, y: 1 });
    expect(seen).toEqual([]);
  });

  it('a dragleave for a node that is gone is dropped', async () => {
    await mount(<div />);
    expect(() => send({ type: 'dragleave', target: 999, paths: [], x: 0, y: 0 })).not.toThrow();
  });
});
