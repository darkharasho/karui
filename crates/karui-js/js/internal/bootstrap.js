// Evaluated as a function expression and called by the engine with:
//   ops     - the ops, `ops.<name>(...args)` (async ones return a Promise), plus the engine
//             primitives `ops.compileFunction(source, filename, params)` and the module ones
//             (src/engine/modules.rs);
//   sources - every embedded file under js/, keyed by path (`internal/console.js`).
// It returns the hooks the runtime calls:
//   runMain({ kind, filename, source, cwd, windows, builtins, setup, prefixes })
//                                            - runs the main script (`kind` 'file') or `-e` code
//                                              (`kind` 'eval'); `windows` says whether paths are
//                                              Windows paths;
//   runTimer(id), runImmediate(id)           - called by the event loop (internal/timers.js);
//   processTicksAndRejections()              - the checkpoint after each of those;
//   emitBeforeExit(), emitExit()             - when the loop is empty; emitExit returns the exit
//                                              code (internal/process.js);
//   onUncaughtException(error)               - an exception a hook threw (internal/process.js);
//   importModule(specifier, referrer),
//   importMeta(module, meta)                 - the module hooks (internal/loader.js).
(function bootstrap(ops, sources) {
  'use strict';

  // Built-ins captured before user code can replace them, named as in Node
  // (internal/primordials.js).
  const primordials = {};
  ops.compileFunction(sources['internal/primordials.js'], 'node:internal/primordials', ['primordials'])(primordials);

  // The engine writes stacks in V8's form (src/engine/mod.rs). SpiderMonkey's
  // Error.captureStackTrace leaves out V8's first line, `Name: message`, so it is added here.
  const nativeCaptureStackTrace = Error.captureStackTrace;
  if (typeof nativeCaptureStackTrace === 'function') {
    Object.defineProperty(Error, 'captureStackTrace', {
      value: function captureStackTrace(object, constructorOpt) {
        Reflect.apply(nativeCaptureStackTrace, Error, [object, constructorOpt]);
        let header;
        try {
          const name = object.name === undefined ? 'Error' : String(object.name);
          const message = object.message === undefined ? '' : String(object.message);
          header = name === '' ? message : message === '' ? name : `${name}: ${message}`;
        } catch {
          header = 'Error';
        }
        const frames = object.stack;
        Object.defineProperty(object, 'stack', {
          value: typeof frames === 'string' && frames !== '' ? `${header}\n${frames.replace(/\n$/, '')}` : header,
          writable: true,
          enumerable: false,
          configurable: true,
        });
      },
      writable: true,
      enumerable: false,
      configurable: true,
    });
  }

  // What internal modules and built-ins get as `internal`.
  const internal = { ops, errors: undefined, primordials };

  const cache = new Map();

  // Internal modules are CommonJS-shaped: (exports, require, module, internal).
  function internalRequire(id) {
    const cached = cache.get(id);
    if (cached) return cached.exports;
    const source = sources[`${id}.js`];
    if (typeof source !== 'string') throw new Error(`No such built-in module: ${id}`);
    const module = { id, exports: {} };
    cache.set(id, module);
    const fn = ops.compileFunction(source, `node:${id}`, ['exports', 'require', 'module', 'internal']);
    fn.call(module.exports, module.exports, internalRequire, module, internal);
    return module.exports;
  }

  internal.errors = internalRequire('internal/errors');

  // The globals, with Node's property attributes.
  function defineValue(name, value, enumerable) {
    Object.defineProperty(globalThis, name, { value, writable: true, enumerable, configurable: true });
  }
  // An accessor whose setter replaces it with a plain value, as Node's `process` and `Buffer`.
  function defineAccessor(name, get, enumerable) {
    Object.defineProperty(globalThis, name, {
      get,
      set(value) {
        Object.defineProperty(globalThis, name, { value, writable: true, enumerable, configurable: true });
      },
      enumerable,
      configurable: true,
    });
  }

  // `global`, as in Node: writable, enumerable and configurable.
  defineValue('global', globalThis, true);
  defineValue('console', internalRequire('internal/console').console, false);

  // Writable, enumerable and configurable, as in Node, so fake-timer libraries can replace them.
  const timers = internalRequire('internal/timers');
  for (const [name, value] of Object.entries(timers.globals)) defineValue(name, value, true);

  const proc = internalRequire('internal/process');
  defineAccessor('process', () => proc.process, false);

  const loader = internalRequire('internal/loader');
  // Loaded on first use: built-ins need the loader initialised by runMain.
  defineAccessor('Buffer', () => loader.requireBuiltin('buffer').Buffer, false);

  const web = {
    text: internalRequire('internal/web/text'),
    url: internalRequire('internal/web/url'),
    events: internalRequire('internal/web/event_target'),
    abort: internalRequire('internal/web/abort'),
    base64: internalRequire('internal/web/base64'),
  };
  defineValue('TextEncoder', web.text.TextEncoder, false);
  defineValue('TextDecoder', web.text.TextDecoder, false);
  defineValue('URL', web.url.URL, false);
  defineValue('URLSearchParams', web.url.URLSearchParams, false);
  defineValue('Event', web.events.Event, false);
  defineValue('EventTarget', web.events.EventTarget, false);
  defineValue('CustomEvent', web.events.CustomEvent, false);
  defineValue('AbortController', web.abort.AbortController, false);
  defineValue('AbortSignal', web.abort.AbortSignal, false);
  defineValue('DOMException', internalRequire('internal/web/dom_exception').DOMException, false);
  defineValue('atob', web.base64.atob, true);
  defineValue('btoa', web.base64.btoa, true);
  defineValue('structuredClone', internalRequire('internal/web/structured_clone').structuredClone, true);
  const { performance } = internalRequire('internal/web/performance');
  defineAccessor('performance', () => performance, true);
  const { crypto } = internalRequire('internal/web/crypto');
  Object.defineProperty(globalThis, 'crypto', { get: () => crypto, enumerable: true, configurable: true });

  // Loaded on first use, as Node's lazy globals: the web streams (the vendored
  // web-streams-polyfill), Blob and File, FormData, and fetch with its classes.
  const lazy = (id) => () => internalRequire(id);
  const lazyGlobals = {
    'internal/web/streams': [
      'ReadableStream',
      'ReadableStreamDefaultReader',
      'ReadableStreamBYOBReader',
      'ReadableStreamBYOBRequest',
      'ReadableByteStreamController',
      'ReadableStreamDefaultController',
      'TransformStream',
      'TransformStreamDefaultController',
      'WritableStream',
      'WritableStreamDefaultWriter',
      'WritableStreamDefaultController',
      'ByteLengthQueuingStrategy',
      'CountQueuingStrategy',
      'TextEncoderStream',
      'TextDecoderStream',
    ],
    'internal/web/blob': ['Blob', 'File'],
    'internal/web/form_data': ['FormData'],
    'internal/web/headers': ['Headers'],
    'internal/web/fetch': ['Request', 'Response'],
  };
  for (const [id, names] of Object.entries(lazyGlobals)) {
    const load = lazy(id);
    for (const name of names) {
      // The first read replaces the accessor with the plain value Node shows.
      defineAccessor(
        name,
        () => {
          const value = load()[name];
          defineValue(name, value, false);
          return value;
        },
        false,
      );
    }
  }
  // A plain function, as in Node, that loads fetch on its first call.
  defineValue(
    'fetch',
    function fetch(input, init = undefined) {
      return internalRequire('internal/web/fetch').fetch(input, init);
    },
    true,
  );

  // Node's --expose-gc, for tests: a full GC.
  if (ops.envGet('RUSTRON_EXPOSE_GC') === '1') {
    defineValue('gc', ops.gc, false);
    defineValue('gcShrink', ops.gcShrink, false);
  }

  function runMain({ kind, filename, source, cwd, windows, builtins, setup, prefixes }) {
    loader.init({ sources, internalRequire, internalCached: (id) => cache.get(id), cwd, windows });
    // Extensions (src/extension.rs): their built-in modules, then their setup scripts.
    if (prefixes) for (const prefix of prefixes) loader.registerInternalPrefix(prefix);
    if (builtins) for (const [name, file] of builtins) loader.registerBuiltin(name, file);
    if (setup) for (const path of setup) internalRequire(path.replace(/\.js$/, ''));
    if (kind === 'eval') {
      loader.runEval(source);
    } else {
      proc.setMainFilename(filename);
      loader.runMain(filename);
    }
  }

  return {
    runMain,
    runTimer: timers.runTimer,
    runImmediate: timers.runImmediate,
    processTicksAndRejections: proc.processTicksAndRejections,
    emitBeforeExit: proc.emitBeforeExit,
    emitExit: () => proc.emitExit(loader.unsettledMain()),
    onUncaughtException: (error) => proc.triggerUncaughtException(error, false),
    importModule: loader.importModule,
    importMeta: loader.importMeta,
  };
});
