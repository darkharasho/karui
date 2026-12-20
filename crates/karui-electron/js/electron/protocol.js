'use strict';
// `protocol`: privileged schemes (registered before `ready`) and `handle`. A request from the page
// comes as a `protocolRequest` event; the handler's `Response` goes back as `protocolResponse`.

const pump = require('electron/pump');
const { app } = require('electron/app');

const handlers = new Map();

function schemeOf(url) {
  const colon = url.indexOf(':');
  return colon < 0 ? '' : url.slice(0, colon).toLowerCase();
}

class Protocol {
  registerSchemesAsPrivileged(customSchemes) {
    if (app.isReady()) {
      throw new Error('protocol.registerSchemesAsPrivileged should be called before app is ready');
    }
    if (!Array.isArray(customSchemes)) throw new TypeError('Invalid argument');
    for (const entry of customSchemes) {
      const privileges = entry.privileges || {};
      pump.schemes.push({
        scheme: String(entry.scheme).toLowerCase(),
        standard: Boolean(privileges.standard),
        secure: Boolean(privileges.secure),
        supportFetchApi: Boolean(privileges.supportFetchAPI),
        corsEnabled: Boolean(privileges.corsEnabled),
      });
    }
  }

  handle(scheme, handler) {
    scheme = String(scheme).toLowerCase();
    if (typeof handler !== 'function') throw new TypeError('handler must be a function');
    if (handlers.has(scheme)) throw new Error(`The scheme '${scheme}' has been registered`);
    handlers.set(scheme, handler);
  }

  unhandle(scheme) {
    handlers.delete(String(scheme).toLowerCase());
  }

  isProtocolHandled(scheme) {
    return handlers.has(String(scheme).toLowerCase());
  }
}

async function answer(e) {
  const reply = (status, headers, body) =>
    pump.send({ type: 'protocolResponse', requestId: e.requestId, status, headers, body });
  const handler = handlers.get(schemeOf(e.url));
  if (!handler) {
    reply(404, [], new Uint8Array(0));
    return;
  }
  try {
    const request = new Request(e.url, { method: e.method, headers: e.headers });
    let response = await handler(request);
    if (!(response instanceof Response)) response = new Response(response);
    const body = new Uint8Array(await response.arrayBuffer());
    reply(response.status, [...response.headers], body);
  } catch (err) {
    console.error(`Error handling the request for ${e.url}:`, err);
    reply(500, [], new Uint8Array(0));
  }
}

pump.on('protocolRequest', (e) => {
  answer(e);
});

module.exports = { protocol: new Protocol() };
