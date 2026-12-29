import { beforeEach, describe, expect, it } from 'vitest';
import * as React from 'react';
import * as client from '../src/client';
import type { KarElement } from '../src/elements';
import { resetForTests } from '../src/ops';

type Batch = unknown[][];
type Layout = {
  x: number;
  y: number;
  width: number;
  height: number;
  scrollTop: number;
  scrollHeight: number;
  clientWidth: number;
  clientHeight: number;
  visible: boolean;
};
// A ref React fills with a host instance (a KarElement; React's types say an HTML element).
const createRef = () => React.createRef<any>();
const tick = () => new Promise<void>((r) => setTimeout(r, 20));

let batches: Batch[];
let layouts: Map<number, Layout>;
let asked: number[];

beforeEach(() => {
  resetForTests();
  batches = [];
  layouts = new Map();
  asked = [];
  (globalThis as any).__karui = {
    commit: (b: string) => batches.push(JSON.parse(b)),
    setDispatcher: () => {},
    layout: (id: number) => {
      asked.push(id);
      return layouts.get(id) ?? null;
    },
  };
  (globalThis as any).document = { body: { __karuiContainer: 1 } };
});

const box = (over: Partial<Layout> = {}): Layout => ({
  x: 10,
  y: 20,
  width: 100.4,
  height: 40.6,
  scrollTop: 0,
  scrollHeight: 40.6,
  clientWidth: 100.4,
  clientHeight: 40.6,
  visible: true,
  ...over,
});

const mount = async (el: React.ReactNode) => {
  const root = client.createRoot({ __karuiContainer: 0 });
  root.render(el);
  await tick();
  return root;
};

describe('element measurement', () => {
  it('getBoundingClientRect returns host layout', async () => {
    const ref = createRef();
    await mount(<div ref={ref} data-row-index="7" />);
    const el: KarElement = ref.current;
    layouts.set(el.id, box());
    expect(el.getBoundingClientRect()).toMatchObject({
      x: 10,
      y: 20,
      width: 100.4,
      height: 40.6,
      left: 10,
      top: 20,
      right: 110.4,
      bottom: 60.6,
    });
    expect(asked).toEqual([el.id]);
    expect(el.offsetWidth).toBe(100);
    expect(el.offsetHeight).toBe(41);
    expect(el.dataset).toEqual({ rowIndex: '7' });
    // Not laid out (the host knows nothing of it): an empty rect.
    layouts.clear();
    expect(el.getBoundingClientRect()).toMatchObject({ x: 0, y: 0, width: 0, height: 0 });
  });

  it('offsetParent is null for hidden nodes', async () => {
    const outer = createRef();
    const inner = createRef();
    await mount(
      <div ref={outer}>
        <span ref={inner} />
      </div>,
    );
    layouts.set(inner.current!.id, box());
    expect(inner.current!.offsetParent).toBe(outer.current);
    layouts.set(inner.current!.id, box({ visible: false }));
    expect(inner.current!.offsetParent).toBeNull();
    layouts.delete(inner.current!.id);
    expect(inner.current!.offsetParent).toBeNull();
  });

  it('contains follows the instance tree', async () => {
    const outer = createRef();
    const inner = createRef();
    const other = createRef();
    await mount(
      <>
        <div ref={outer}>
          <p>
            <span ref={inner} />
          </p>
        </div>
        <div ref={other} />
      </>,
    );
    expect(outer.current!.contains(inner.current)).toBe(true);
    expect(outer.current!.contains(outer.current)).toBe(true);
    expect(inner.current!.contains(outer.current)).toBe(false);
    expect(outer.current!.contains(other.current)).toBe(false);
    expect(outer.current!.contains(null)).toBe(false);
  });

  it('isConnected is false after removal', async () => {
    const ref = createRef();
    const root = await mount(
      <div>
        <span ref={ref} />
      </div>,
    );
    const el: KarElement = ref.current;
    expect(el.isConnected).toBe(true);
    root.render(<div />);
    await tick();
    expect(el.isConnected).toBe(false);
    // A freed node is not measured: the host has forgotten it, so its layout is never asked for
    // (a stale box would be returned if it were).
    layouts.set(el.id, box());
    asked.length = 0;
    expect(el.getBoundingClientRect().width).toBe(0);
    expect(asked).not.toContain(el.id);
  });

  it('scrollTop setter queues __scrollTop', async () => {
    const ref = createRef();
    await mount(<div ref={ref} />);
    const el: KarElement = ref.current;
    batches.length = 0;
    layouts.set(el.id, box({ scrollTop: 120, scrollHeight: 1000, clientWidth: 90, clientHeight: 200 }));
    expect(el.scrollTop).toBe(120);
    expect(el.scrollHeight).toBe(1000);
    expect(el.clientWidth).toBe(90);
    expect(el.clientHeight).toBe(200);
    el.scrollTop = 300;
    el.scrollIntoView();
    await tick();
    expect(batches).toEqual([
      [
        ['p', el.id, { __scrollTop: 300 }, []],
        ['p', el.id, { __scrollIntoView: true }, []],
      ],
    ]);
  });

  it('the inert property sets and unsets the host prop (modal layers make covered nodes inert)', async () => {
    const ref = createRef();
    const root = await mount(<div ref={ref} />);
    const el: KarElement = ref.current;
    batches.length = 0;
    expect(el.inert).toBe(false);
    el.inert = true;
    expect(el.inert).toBe(true);
    await tick();
    el.inert = false;
    await tick();
    expect(el.inert).toBe(false);
    expect(batches).toEqual([[['p', el.id, { inert: true }, []]], [['p', el.id, {}, ['inert']]]]);
    // React's prop wins once it changes.
    el.inert = true;
    root.render(<div ref={ref} inert={false} />);
    await tick();
    expect(el.inert).toBe(true);
    root.render(<div ref={ref} inert />);
    await tick();
    root.render(<div ref={ref} inert={false} />);
    await tick();
    expect(el.inert).toBe(false);
  });
});
