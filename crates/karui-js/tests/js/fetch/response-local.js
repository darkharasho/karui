// Response, Headers, Request, Blob, File, FormData and the web streams, with no network.
'use strict';

async function main() {
  // A Response built in JS, as test mocks do.
  const res = new Response('{"a":1}', { status: 201, headers: { 'X-A': '1' } });
  console.log('status', res.status, res.ok, JSON.stringify(res.statusText), res.type, JSON.stringify(res.url));
  console.log('x-a', res.headers.get('x-a'), res.headers.get('content-type'));
  console.log('bodyUsed before', res.bodyUsed, res.body instanceof ReadableStream);
  console.log('json', JSON.stringify(await res.json()));
  console.log('bodyUsed after', res.bodyUsed);
  try {
    await res.text();
  } catch (err) {
    console.log('read twice:', err instanceof TypeError);
  }

  const json = Response.json({ b: 2 }, { status: 202 });
  console.log('Response.json', json.status, json.headers.get('content-type'));
  const copy = json.clone();
  console.log('clone', await json.text(), await copy.text(), json.bodyUsed, copy.bodyUsed);

  const empty = new Response();
  console.log('empty body', empty.body, JSON.stringify(await empty.text()), empty.status);

  const err = Response.error();
  console.log('error', err.type, err.status, err.ok);
  const redirect = Response.redirect('http://example.com/next', 301);
  console.log('redirect', redirect.status, redirect.headers.get('location'));
  try {
    Response.redirect('http://example.com/', 200);
  } catch (e) {
    console.log('bad redirect status:', e.name);
  }
  try {
    new Response('x', { status: 99 });
  } catch (e) {
    console.log('bad status:', e.name);
  }

  // A body from a ReadableStream.
  const encoder = new TextEncoder();
  const parts = ['al', 'pha', ' beta'];
  const stream = new ReadableStream({
    pull(controller) {
      if (parts.length === 0) controller.close();
      else controller.enqueue(encoder.encode(parts.shift()));
    },
  });
  const streamed = new Response(stream);
  console.log('stream body', await streamed.text());

  // Reading a body chunk by chunk.
  const reader = new Response('chunked text').body.getReader();
  let total = '';
  const decoder = new TextDecoder();
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    total += decoder.decode(value, { stream: true });
  }
  console.log('reader', total);

  // arrayBuffer, bytes and blob.
  const bytes = await new Response(new Uint8Array([1, 2, 3])).bytes();
  console.log('bytes', bytes instanceof Uint8Array, [...bytes].join(','));
  const ab = await new Response('abc').arrayBuffer();
  console.log('arrayBuffer', ab instanceof ArrayBuffer, ab.byteLength);
  const blob = await new Response('blob!', { headers: { 'content-type': 'text/x-test' } }).blob();
  console.log('blob', blob instanceof Blob, blob.size, blob.type, await blob.text());

  // Headers: case-insensitive, sorted, combined, with getSetCookie.
  const headers = new Headers([['B', '2'], ['a', '1'], ['Set-Cookie', 'x=1'], ['set-cookie', 'y=2']]);
  headers.append('b', '3');
  console.log('headers', JSON.stringify([...headers]));
  console.log('get b', headers.get('B'), headers.has('A'), headers.get('nope'));
  console.log('getSetCookie', JSON.stringify(headers.getSetCookie()));
  headers.delete('a');
  headers.set('C', 'x');
  console.log('keys', JSON.stringify([...headers.keys()]));
  try {
    headers.set('bad name', 'v');
  } catch (e) {
    console.log('bad header name:', e.name);
  }

  // Request.
  const req = new Request('http://example.com/path?q=1', {
    method: 'post',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ hello: 'world' }),
  });
  console.log('request', req.method, req.url, req.headers.get('content-type'), req.redirect);
  console.log('request signal', req.signal instanceof AbortSignal, req.signal.aborted);
  const reqCopy = req.clone();
  console.log('request json', JSON.stringify(await req.json()), await reqCopy.text());
  try {
    new Request('http://example.com/', { method: 'GET', body: 'x' });
  } catch (e) {
    console.log('GET with body:', e.name);
  }
  const textReq = new Request('http://example.com/', { method: 'PUT', body: 'plain' });
  console.log('string body type', textReq.headers.get('content-type'));

  // Blob, File and FormData.
  const b = new Blob(['hello ', new Uint8Array([119, 111]), new Blob(['rld'])], { type: 'Text/Plain' });
  console.log('Blob', b.size, b.type, await b.text(), await b.slice(6, 8).text(), await b.slice(-3).text());
  console.log('Blob stream', b.stream() instanceof ReadableStream);
  const file = new File(['file body'], 'a.txt', { type: 'text/plain', lastModified: 42 });
  console.log('File', file instanceof Blob, file.name, file.size, file.lastModified, await file.text());

  const form = new FormData();
  form.append('name', 'value');
  form.append('file', new Blob(['data']), 'd.bin');
  form.append('name', 'second');
  console.log('FormData', form.get('name'), JSON.stringify(form.getAll('name')), form.has('file'));
  const entry = form.get('file');
  console.log('FormData file', entry instanceof File, entry.name, await entry.text());
  form.set('name', 'only');
  form.delete('file');
  console.log('FormData entries', JSON.stringify([...form]));
  const formRes = new Response(form);
  const ct = formRes.headers.get('content-type');
  console.log('form content-type', ct.startsWith('multipart/form-data; boundary='));
  const parsed = await formRes.formData();
  console.log('form round trip', JSON.stringify([...parsed]));
  const params = new Response(new URLSearchParams({ x: '1', y: 'two words' }));
  console.log('params', params.headers.get('content-type'), await params.text());

  // TransformStream, WritableStream and the text streams.
  const upper = new TransformStream({
    transform(chunk, controller) {
      controller.enqueue(chunk.toUpperCase());
    },
  });
  const seen = [];
  const sink = new WritableStream({
    write(chunk) {
      seen.push(chunk);
    },
  });
  const source = new Response('some text').body.pipeThrough(new TextDecoderStream()).pipeThrough(upper);
  await source.pipeTo(sink);
  console.log('pipeline', JSON.stringify(seen));
  const encoded = new Response(
    new ReadableStream({
      start(controller) {
        controller.enqueue('é');
        controller.close();
      },
    }).pipeThrough(new TextEncoderStream()),
  );
  console.log('TextEncoderStream', [...(await encoded.bytes())].join(','));
  const chunks = [];
  for await (const chunk of new Response('iterate').body) chunks.push(chunk.length);
  console.log('async iteration', JSON.stringify(chunks));
}

main();
