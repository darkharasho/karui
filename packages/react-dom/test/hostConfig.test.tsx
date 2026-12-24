import { beforeEach, describe, expect, it } from 'vitest';
import * as React from 'react';
import * as client from '../src/client';
import * as dom from '../src/index';
import { resetForTests } from '../src/ops';
import { hostConfig } from '../src/hostConfig';

type Batch = unknown[][];
const tick = () => new Promise<void>((r) => setTimeout(r, 20));

let batches: Batch[];
beforeEach(() => {
  resetForTests(); // instance ids restart at 2
  batches = [];
  (globalThis as any).__karui = {
    commit: (b: string) => batches.push(JSON.parse(b)),
    setDispatcher: () => {},
  };
  (globalThis as any).document = { body: { __karuiContainer: 1 } };
});

const mount = async (el: React.ReactNode) => {
  const root = client.createRoot({ __karuiContainer: 0 });
  root.render(el);
  await tick();
  return root;
};

describe('react-dom host config', () => {
  it('first_render_is_one_batch', async () => {
    await mount(
      <div className="flex">
        <span>hi</span>
      </div>,
    );
    expect(batches).toEqual([
      [
        ['c', 4, 'div', { className: 'flex' }],
        ['c', 3, 'span', {}],
        ['t', 2, 'hi'],
        ['a', 3, 2],
        ['a', 4, 3],
        ['a', 0, 4],
      ],
    ]);
  });

  it('update_sends_only_changed_props', async () => {
    const root = await mount(
      <div className="flex">
        <span>hi</span>
      </div>,
    );
    batches.length = 0;
    root.render(
      <div className="grid" onClick={() => {}}>
        <span>hi</span>
      </div>,
    );
    await tick();
    expect(batches).toEqual([[['p', 4, { className: 'grid', onClick: true }, []]]]);
  });

  it('discarded_render_sends_nothing', async () => {
    const never = new Promise<void>(() => {});
    function Suspender(): null {
      React.use(never);
      return null;
    }
    let setShow!: (v: boolean) => void;
    let setN!: (v: number) => void;
    function App() {
      const [show, s1] = React.useState(false);
      const [n, s2] = React.useState(0);
      setShow = s1;
      setN = s2;
      return (
        <React.Suspense fallback={null}>
          <span>{n}</span>
          {show ? (
            <>
              <p>ghost</p>
              <Suspender />
            </>
          ) : null}
        </React.Suspense>
      );
    }
    await mount(<App />);
    batches.length = 0;
    React.startTransition(() => setShow(true));
    dom.flushSync(() => setN(1));
    await tick();
    const all = JSON.stringify(batches);
    expect(all).not.toContain('ghost');
    expect(all).not.toContain('"p"');
    expect(batches.length).toBe(1); // only the sync update committed
  });

  it('removed_prop_is_unset', async () => {
    const root = await mount(<div title="x" />);
    batches.length = 0;
    root.render(<div />);
    await tick();
    expect(batches).toEqual([[['p', 2, {}, ['title']]]]);
  });

  it('text_update', async () => {
    const root = await mount(<div>{'a'}</div>);
    batches.length = 0;
    root.render(<div>{'b'}</div>);
    await tick();
    expect(batches).toEqual([[['x', 2, 'b']]]);
  });

  it('keyed_reorder_uses_insert', async () => {
    const list = (keys: string[]) => (
      <ul>
        {keys.map((k) => (
          <li key={k} />
        ))}
      </ul>
    );
    const root = await mount(list(['a', 'b', 'c']));
    batches.length = 0;
    root.render(list(['b', 'a', 'c']));
    await tick();
    expect(batches.length).toBe(1);
    expect(batches[0]!.map((o) => o[0])).toEqual(['i']);
  });

  it('portal_to_body_targets_container_1', async () => {
    await mount(dom.createPortal(<div />, (globalThis as any).document.body));
    expect(batches).toEqual([[['c', 2, 'div', {}], ['a', 1, 2]]]);
  });

  it('unmount_removes_from_root', async () => {
    const root = await mount(
      <div className="flex">
        <span>hi</span>
      </div>,
    );
    batches.length = 0;
    root.unmount();
    expect(batches).toEqual([[['r', 0, 4]]]);
  });

  it('focus_outside_commit_is_sent', async () => {
    let el: any;
    await mount(<input ref={(e) => void (el = e)} />);
    batches.length = 0;
    el.focus();
    expect(batches).toEqual([]);
    await Promise.resolve();
    await Promise.resolve();
    expect(batches).toEqual([[['p', el.id, { __focus: true }, []]]]);
  });
  it('unknown tag throws in development', () => {
    expect(() => hostConfig.createInstance('marquee', {})).toThrow('KarUI: marquee is not supported');
    for (const tag of ['div', 'h4', 'h5', 'h6', 'ol', 'a', 'form', 'aside', 'fieldset', 'legend', 'output', 'pre', 'code', 'textarea', 'select', 'option', 'details', 'summary', 'svg', 'dialog']) {
      expect(() => hostConfig.createInstance(tag, {})).not.toThrow();
    }
  });

  it('unknown tag keeps the host fallback in a production build', () => {
    const env = (globalThis as any).process?.env;
    const before = env.NODE_ENV;
    env.NODE_ENV = 'production';
    try {
      expect(hostConfig.createInstance('marquee', {}).tagName).toBe('marquee');
    } finally {
      env.NODE_ENV = before;
    }
  });

  it('an unset NODE_ENV (the renderer realm has no process) counts as development', () => {
    const g = globalThis as any;
    const saved = g.process;
    g.process = undefined;
    try {
      expect(() => hostConfig.createInstance('marquee', {})).toThrow('not supported');
    } finally {
      g.process = saved;
    }
  });
});
