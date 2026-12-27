'use strict';
// Runs one `net.request` and prints its events in order, until the request has failed, was
// aborted, or its response has closed.
const { net } = require('electron');

// `setup(request)` runs before `end()`. `respond(response, request)` replaces reading the body
// to its end. `show` changes a printed text (to hide ports). The body is returned, and printed
// when it is short.
function exchange(name, options, { body, setup, respond, show = (text) => text } = {}) {
  console.log(`-- ${name}`);
  return new Promise((resolve) => {
    let request;
    const chunks = [];
    // Later events belong to this exchange too.
    const done = () => setTimeout(() => resolve(Buffer.concat(chunks)), 100);
    try {
      request = net.request(options);
      setup?.(request);
    } catch (err) {
      console.log(`throws ${err.name}: ${err.message}`);
      resolve();
      return;
    }
    request.on('error', (err) => {
      console.log('request error', err.message);
      done();
    });
    request.on('abort', () => {
      console.log('request abort');
      done();
    });
    request.on('aborted', () => console.log('request aborted'));
    request.on('finish', () => console.log('request finish'));
    request.on('close', () => console.log('request close'));
    request.on('redirect', (status, method, url) => console.log('redirect', status, method, show(url)));
    request.on('response', (response) => {
      console.log('response', response.statusCode, response.statusMessage);
      response.on('aborted', () => console.log('response aborted'));
      response.on('error', (err) => console.log('response error', err.message));
      response.on('end', () => {
        const text = show(Buffer.concat(chunks).toString());
        console.log('response end', text.length, text.length < 200 ? JSON.stringify(text) : '');
      });
      response.on('close', () => {
        console.log('response close');
        done();
      });
      if (respond) respond(response, request);
      else response.on('data', (chunk) => chunks.push(chunk));
    });
    if (body !== undefined) request.write(body);
    request.end();
  });
}

module.exports = { exchange };
