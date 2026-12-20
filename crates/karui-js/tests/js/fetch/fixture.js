// rustron-only
// fetch against the local HTTP server the test harness starts (tests/support/http_fixture.rs),
// whose URL is in RUSTRON_TEST_HTTP.
'use strict';

const base = process.env.RUSTRON_TEST_HTTP;

async function main() {
  const text = await fetch(`${base}/text`);
  console.log('GET', text.status, text.ok, text.statusText, text.url === `${base}/text`, text.redirected, text.type);
  console.log('GET headers', text.headers.get('content-type'), text.headers.get('x-fixture'));
  console.log('GET body', await text.text());

  const echo = await fetch(new URL('/echo', base), {
    method: 'POST',
    headers: { 'Content-Type': 'application/json', 'X-Custom': 'yes' },
    body: JSON.stringify({ n: 1, s: 'two' }),
  });
  console.log('POST', echo.status, JSON.stringify(await echo.json()));

  const missing = await fetch(`${base}/missing`);
  console.log('404', missing.status, missing.ok, missing.statusText, await missing.text());

  const redirected = await fetch(`${base}/redirect`);
  console.log('redirect', redirected.status, redirected.redirected, redirected.url === `${base}/text`);
  console.log('redirect body', await redirected.text());
  const manual = await fetch(`${base}/redirect`, { redirect: 'manual' });
  console.log('manual redirect', manual.status, manual.redirected, manual.headers.get('location'));
  await fetch(`${base}/redirect`, { redirect: 'error' }).catch((err) => {
    console.log('redirect error', err instanceof TypeError, err.message);
  });

  const gzip = await fetch(`${base}/gzip`);
  console.log('gzip', await gzip.text());

  const cookies = await fetch(`${base}/cookies`);
  console.log('cookies', JSON.stringify(cookies.headers.getSetCookie()));

  const head = await fetch(`${base}/text`, { method: 'HEAD' });
  console.log('HEAD', head.status, head.body);

  const chunked = await fetch(`${base}/chunks`);
  const reader = chunked.body.getReader();
  const decoder = new TextDecoder();
  const parts = [];
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    parts.push(decoder.decode(value));
  }
  console.log('chunks', JSON.stringify(parts));

  const controller = new AbortController();
  setTimeout(() => controller.abort(), 50);
  const started = Date.now();
  await fetch(`${base}/slow`, { signal: controller.signal }).catch((err) => {
    console.log('abort', err.name, err instanceof DOMException, Date.now() - started < 5000);
  });
  const reason = new Error('my reason');
  await fetch(`${base}/slow`, { signal: AbortSignal.abort(reason) }).catch((err) => {
    console.log('abort reason', err === reason);
  });

  // Abort while the body is streaming: the read rejects with the reason.
  const midway = new AbortController();
  const streaming = await fetch(`${base}/chunks`, { signal: midway.signal });
  const midReader = streaming.body.getReader();
  await midReader.read();
  midway.abort();
  await midReader.read().catch((err) => console.log('abort mid-body', err.name));

  const closedPort = await (await fetch(`${base}/closed-port`)).text();
  await fetch(`http://127.0.0.1:${closedPort}/`).catch((err) => {
    const { cause } = err;
    console.log('closed port', err instanceof TypeError, err.message, cause instanceof Error, cause.code, cause.syscall);
    console.log('closed port cause', cause.message === `connect ECONNREFUSED 127.0.0.1:${closedPort}`);
  });
  // A port the Fetch Standard blocks is refused before connecting.
  await fetch('http://127.0.0.1:1/').catch((err) => {
    console.log('bad port', err.message, err.cause.message);
  });
  await fetch('not a url').catch((err) => console.log('bad url', err instanceof TypeError));
}

main();
