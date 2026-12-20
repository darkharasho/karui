//! The op boundary, through test bootstraps: `(ops, sources) => (arg) => result`.

use std::path::Path;

use super::*;
use crate::ops::OpError;
use crate::RuntimeOptions;

fn echo(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    Ok(OpValue::Array(args))
}

fn empty_bytes(_: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    Ok(OpValue::Bytes(Vec::new()))
}

/// `bigBytes(n)`: n bytes counting up mod 256, large enough to go to JS without a copy.
fn big_bytes(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let Some(OpValue::Number(n)) = args.first() else {
        panic!("want a length")
    };
    Ok(OpValue::Bytes((0..*n as usize).map(|i| i as u8).collect()))
}

fn fail_open(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let Some(OpValue::String(path)) = args.first() else {
        panic!("want a path")
    };
    let err = std::io::Error::from(std::io::ErrorKind::NotFound);
    Err(OpError::from_io(&err, "open", Some(Path::new(path))))
}

fn count(state: &mut OpState, _: Vec<OpValue>) -> Result<OpValue, OpError> {
    let id = state.resources.add(());
    Ok(OpValue::Number(id.into()))
}

/// Runs `bootstrap`, a `(ops, sources) => (arg) => result` expression, as the `main` hook.
fn run(bootstrap: &str, arg: OpValue) -> Result<OpValue, JsError> {
    let mut registry = OpRegistry::default();
    registry.sync("echo", echo);
    registry.sync("emptyBytes", empty_bytes);
    registry.sync("bigBytes", big_bytes);
    registry.sync("failOpen", fail_open);
    registry.sync("count", count);
    let options = RuntimeOptions {
        argv: vec![],
        exec_path: "x".into(),
        cwd: ".".into(),
        errors: Default::default(),
    };
    let mut engine = Engine::new(registry, OpState::new(options)).unwrap();
    let source = format!("(ops, sources) => ({{ main: ({bootstrap})(ops, sources) }})");
    engine.bootstrap(&source, "test-bootstrap", crate::JS_SOURCES)?;
    engine.call_hook("main", arg)
}

fn s(v: &str) -> OpValue {
    OpValue::String(v.into())
}

#[test]
fn values_round_trip() {
    let result = run(
        "(ops) => (arg) => ops.echo(arg, 'é\\uD800x', new Uint8Array([0, 255]), [1, { a: null }], \
         2n ** 40n, -1.5, true, undefined, { 'k-1': [], 2: 'two' })",
        OpValue::Object(vec![(
            "nested".into(),
            OpValue::Array(vec![OpValue::BigInt(-7), OpValue::Bytes(vec![1, 2])]),
        )]),
    )
    .unwrap();
    let expected = OpValue::Array(vec![
        OpValue::Object(vec![(
            "nested".into(),
            OpValue::Array(vec![OpValue::BigInt(-7), OpValue::Bytes(vec![1, 2])]),
        )]),
        s("é\u{FFFD}x"),
        OpValue::Bytes(vec![0, 255]),
        OpValue::Array(vec![
            OpValue::Number(1.0),
            OpValue::Object(vec![("a".into(), OpValue::Null)]),
        ]),
        OpValue::BigInt(1 << 40),
        OpValue::Number(-1.5),
        OpValue::Bool(true),
        OpValue::Undefined,
        OpValue::Object(vec![
            ("2".into(), s("two")),
            ("k-1".into(), OpValue::Array(vec![])),
        ]),
    ]);
    assert_eq!(result, expected);
}

#[test]
fn large_bytes_arrive_whole_and_stay_usable() {
    let result = run(
        "(ops) => () => { const b = ops.bigBytes(1 << 20); \
         let ok = b instanceof Uint8Array && b.length === 1 << 20 && b.byteOffset === 0; \
         for (let i = 0; i < b.length; i += 4093) ok &&= b[i] === (i & 255); \
         b[5] = 99; const copy = b.slice(0, 8); \
         const moved = b.buffer.transfer(); \
         return [ok, copy[5], b.length, moved.byteLength, ops.echo(new Uint8Array(moved, 1 << 19, 2))[0]]; }",
        OpValue::Undefined,
    )
    .unwrap();
    let n = |x: f64| OpValue::Number(x);
    assert_eq!(
        result,
        OpValue::Array(vec![
            OpValue::Bool(true),
            n(99.0),
            n(0.0),
            n((1 << 20) as f64),
            OpValue::Bytes(vec![0, 1]),
        ])
    );
}

#[test]
fn empty_bytes_are_an_empty_uint8array() {
    let result = run(
        "(ops) => () => { const b = ops.emptyBytes(); \
         return [b instanceof Uint8Array, b.length, ops.echo(new Uint8Array(0))[0].length]; }",
        OpValue::Undefined,
    )
    .unwrap();
    let n = |x: f64| OpValue::Number(x);
    assert_eq!(
        result,
        OpValue::Array(vec![OpValue::Bool(true), n(0.0), n(0.0)])
    );
}

#[test]
fn negative_zero_survives() {
    let result = run(
        "(ops) => () => Object.is(ops.echo(-0)[0], -0)",
        OpValue::Undefined,
    )
    .unwrap();
    assert_eq!(result, OpValue::Bool(true));
}

#[test]
fn op_errors_become_node_errors() {
    let result = run(
        "(ops, sources) => () => {
           const module = { exports: {} };
           ops.compileFunction(sources['internal/errors.js'], 'node:internal/errors', ['exports', 'require', 'module', 'internal'])
             (module.exports, null, module, { ops });
           try { ops.failOpen('/nope'); } catch (raw) {
             const e = module.exports.fromOpError(raw);
             return [e instanceof Error, e.message, Object.keys(e).join(), e.code, e.errno, e.syscall, e.path];
           }
         }",
        OpValue::Undefined,
    )
    .unwrap();
    let errno = if cfg!(windows) { -4058.0 } else { -2.0 };
    assert_eq!(
        result,
        OpValue::Array(vec![
            OpValue::Bool(true),
            s("ENOENT: no such file or directory, open '/nope'"),
            s("errno,code,syscall,path"),
            s("ENOENT"),
            OpValue::Number(errno),
            s("open"),
            s("/nope"),
        ])
    );
}

#[test]
fn unconvertible_arguments_throw() {
    let result = run(
        "(ops) => () => [() => 1, Symbol('s'), 2n ** 64n].map((v) => { try { ops.echo(v); return 'no throw'; } catch (e) { return e.message; } })",
        OpValue::Undefined,
    )
    .unwrap();
    assert_eq!(
        result,
        OpValue::Array(vec![
            s("ops.echo: argument 0: cannot pass a function"),
            s("ops.echo: argument 0: cannot pass a symbol"),
            s("ops.echo: argument 0: BigInt does not fit in 64 bits"),
        ])
    );
}

#[test]
fn cyclic_arguments_throw() {
    let result = run(
        "(ops) => () => { const a = []; a.push(a); try { ops.echo(a); } catch (e) { return e.message; } }",
        OpValue::Undefined,
    )
    .unwrap();
    assert_eq!(
        result,
        s("ops.echo: argument 0: object nested too deeply (or cyclic)")
    );
}

#[test]
fn ops_share_state() {
    let result = run(
        "(ops) => () => [ops.count(), ops.count()]",
        OpValue::Undefined,
    )
    .unwrap();
    assert_eq!(
        result,
        OpValue::Array(vec![OpValue::Number(1.0), OpValue::Number(2.0)])
    );
}

#[test]
fn compile_function_names_the_file() {
    let result = run(
        "(ops) => () => { const f = ops.compileFunction('return [a + b, new Error().stack];', 'virtual.js', ['a', 'b']); return f(1, 2); }",
        OpValue::Undefined,
    )
    .unwrap();
    let OpValue::Array(items) = result else {
        panic!()
    };
    assert_eq!(items[0], OpValue::Number(3.0));
    let OpValue::String(stack) = &items[1] else {
        panic!()
    };
    // The engine writes V8's form: `Error` then `    at virtual.js:1:…`.
    assert!(
        stack.starts_with("Error\n    at virtual.js:1:"),
        "stack: {stack}"
    );
}

#[test]
fn compile_function_keeps_a_pending_exception() {
    let result = run(
        "(ops) => () => { const params = ['a']; Object.defineProperty(params, 0, { get() { throw new Error('boom'); } }); \
         try { ops.compileFunction('', 'f.js', params); } catch (e) { return e.message; } }",
        OpValue::Undefined,
    )
    .unwrap();
    assert_eq!(result, s("boom"));
}

#[test]
fn uncaught_exceptions_are_formatted_like_node() {
    let err = run("(ops) => function runMain() { function inner() { throw new RangeError('boom'); } inner(); }", OpValue::Undefined)
        .unwrap_err();
    let mut lines = err.message().lines();
    assert_eq!(lines.next(), Some("RangeError: boom"));
    assert!(
        lines
            .next()
            .unwrap()
            .starts_with("    at inner (test-bootstrap:1:"),
        "{}",
        err.message()
    );
    assert!(
        lines
            .next()
            .unwrap()
            .starts_with("    at runMain (test-bootstrap:1:"),
        "{}",
        err.message()
    );
}

#[test]
fn thrown_primitives_are_printed() {
    let err = run("(ops) => () => { throw 42; }", OpValue::Undefined).unwrap_err();
    assert_eq!(err.message(), "42");
}

#[test]
fn syntax_errors_name_the_file_and_line() {
    let err = run("(ops) => () => {", OpValue::Undefined).unwrap_err();
    assert!(
        err.message().starts_with("test-bootstrap:1\nSyntaxError: "),
        "{}",
        err.message()
    );
    let err = run(
        "(ops) => () => ops.compileFunction('\\n\\nlet x = ;', 'bad.js', [])",
        OpValue::Undefined,
    )
    .unwrap_err();
    assert!(
        err.message().starts_with("bad.js:3\nSyntaxError: "),
        "{}",
        err.message()
    );
}

#[test]
fn op_panics_become_js_errors() {
    let result = run(
        "(ops) => () => { try { ops.failOpen(1); } catch (e) { return e.message; } }",
        OpValue::Undefined,
    )
    .unwrap();
    assert_eq!(result, s("internal error in failOpen: want a path"));
}

/// The module hooks and primitives without the loader: in-memory sources, with full GCs between
/// the steps to check the module records JS hands to Rust stay alive.
#[test]
fn modules_load_link_and_evaluate() {
    let bootstrap = r#"(ops) => {
      const files = {
        a: "import d, { b } from 'b'; globalThis.seen = [b, d];",
        b: "export const b = 'B'; export default import.meta.url;",
        c: "export const c = 'C';",
        bad: "import { missing } from 'c';",
      };
      const records = new Map();
      const record = (name) => {
        if (!records.has(name)) records.set(name, ops.compileModule(files[name], name));
        return records.get(name);
      };
      return {
        importModule: (specifier, referrer, dynamic) => {
          globalThis.referrers = [...(globalThis.referrers || []), referrer];
          if (dynamic) ops.moduleLoad(record(specifier));
          return record(specifier);
        },
        importMeta(module, meta) {
          meta.url = `meta:${[...records].find(([, r]) => r === module)[0]}`;
        },
        main() {
          ops.moduleLink(record('a'));
          const promise = ops.moduleEvaluate(record('a'));
          return [ops.promiseState(promise), ...globalThis.seen];
        },
        later() {
          import('c').then((ns) => { globalThis.dynamic = ns.c; });
          return 0;
        },
        errors() {
          const caught = [];
          for (const f of [() => ops.moduleLink({}), () => ops.moduleLink(record('bad'))]) {
            try { f(); } catch (e) { caught.push(e instanceof Error ? e.constructor.name : String(e)); }
          }
          return caught;
        },
        result: () => [globalThis.dynamic, ...globalThis.referrers],
      };
    }"#;
    let options = RuntimeOptions {
        argv: vec![],
        exec_path: "x".into(),
        cwd: ".".into(),
        errors: Default::default(),
    };
    let mut engine = Engine::new(OpRegistry::default(), OpState::new(options)).unwrap();
    engine
        .bootstrap(bootstrap, "test-bootstrap", crate::JS_SOURCES)
        .unwrap();
    let main = engine.call_hook("main", OpValue::Undefined).unwrap();
    assert_eq!(
        main,
        OpValue::Array(vec![s("fulfilled"), s("B"), s("meta:b")])
    );
    engine.gc();
    engine.call_hook("later", OpValue::Undefined).unwrap();
    engine.gc();
    engine.checkpoint().unwrap();
    let errors = engine.call_hook("errors", OpValue::Undefined).unwrap();
    assert_eq!(errors, OpValue::Array(vec![s("Error"), s("SyntaxError")]));
    let result = engine.call_hook("result", OpValue::Undefined).unwrap();
    assert_eq!(
        result,
        OpValue::Array(vec![s("C"), s("a"), s("test-bootstrap"), s("bad")])
    );
}

#[test]
fn binary_views_and_buffers_convert_to_their_bytes() {
    let result = run(
        "(ops) => () => { const ab = new Uint8Array([1, 2, 3, 4]).buffer; \
         return ops.echo(ab, new DataView(ab, 1, 2), new Uint16Array([0x0201]), new Uint8Array(ab, 3), new Float32Array(0)); }",
        OpValue::Undefined,
    )
    .unwrap();
    assert_eq!(
        result,
        OpValue::Array(vec![
            OpValue::Bytes(vec![1, 2, 3, 4]),
            OpValue::Bytes(vec![2, 3]),
            OpValue::Bytes(vec![1, 2]),
            OpValue::Bytes(vec![4]),
            OpValue::Bytes(vec![]),
        ])
    );
}

#[test]
fn detached_buffers_throw() {
    let result = run(
        "(ops) => () => { const view = new Uint8Array([1]); const buffer = view.buffer; buffer.transfer(); \
         return [view, buffer].map((v) => { try { ops.echo(v); return 'no throw'; } catch (e) { return e.message; } }); }",
        OpValue::Undefined,
    )
    .unwrap();
    assert_eq!(
        result,
        OpValue::Array(vec![
            s("ops.echo: argument 0: cannot pass a detached ArrayBuffer"),
            s("ops.echo: argument 0: cannot pass a detached ArrayBuffer"),
        ])
    );
}

#[test]
fn terminate_stops_js_with_its_exit_code() {
    let err = run(
        "(ops) => () => { try { ops.terminate(3); } catch { return 'caught'; } finally { return 'finally'; } }",
        OpValue::Undefined,
    )
    .unwrap_err();
    assert!(matches!(err, JsError::Exit(3)), "{err:?}");
}

#[test]
fn terminate_in_a_promise_job_stops_the_checkpoint() {
    let mut engine = Engine::new(
        OpRegistry::default(),
        OpState::new(RuntimeOptions {
            argv: vec![],
            exec_path: "x".into(),
            cwd: ".".into(),
            errors: Default::default(),
        }),
    )
    .unwrap();
    engine
        .bootstrap(
            "(ops) => ({ main() { Promise.resolve().then(() => ops.terminate(4)); globalThis.after = Promise.resolve().then(() => 'ran'); } })",
            "test-bootstrap",
            &[],
        )
        .unwrap();
    engine.call_hook("main", OpValue::Undefined).unwrap();
    assert!(matches!(engine.checkpoint(), Err(JsError::Exit(4))));
}

#[test]
fn structured_clone_copies_and_reports_data_clone_errors() {
    let result = run(
        "(ops) => () => { const m = new Map([[1, { a: [2] }]]); const c = ops.structuredClone(m); \
         let error; try { ops.structuredClone({ f() {} }); } catch (e) { error = e; } \
         return [c instanceof Map, c !== m, c.get(1).a[0], typeof error.dataCloneError]; }",
        OpValue::Undefined,
    )
    .unwrap();
    assert_eq!(
        result,
        OpValue::Array(vec![
            OpValue::Bool(true),
            OpValue::Bool(true),
            OpValue::Number(2.0),
            s("string"),
        ])
    );
}

#[test]
fn builtin_class_reads_internal_slots() {
    let out = run(
        "(ops) => () => [1, {}, [], new Map(), new Set(), Promise.resolve(), new TypeError(), \
         (function () { return arguments; })(), new Number(1), Object(1n), new Map().keys(), \
         /x/, new Date(), () => {}, new ArrayBuffer(1), Object.create(Map.prototype)] \
         .map((v) => String(ops.builtinClass(v)))",
        OpValue::Undefined,
    )
    .unwrap();
    let names = [
        "undefined",
        "Object",
        "Array",
        "Map",
        "Set",
        "Promise",
        "Error",
        "Arguments",
        "Number",
        "BigInt",
        "MapIterator",
        "RegExp",
        "Date",
        "Function",
        "ArrayBuffer",
        // A Map prototype is not a Map.
        "Object",
    ];
    assert_eq!(out, OpValue::Array(names.iter().map(|n| s(n)).collect()));
}
