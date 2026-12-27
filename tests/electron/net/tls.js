// linux-only: makes a certificate and an HTTPS server with openssl
// A certificate nobody vouches for ends the request before anything is sent.
const { app } = require('electron');
const { execFileSync, spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { exchange } = require('./_exchange');

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'karui-net-tls-'));
const files = ['-keyout', path.join(dir, 'key.pem'), '-out', path.join(dir, 'cert.pem')];
const san = ['-addext', 'subjectAltName=DNS:localhost'];
execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '2', '-subj', '/CN=localhost', ...san, ...files], { stdio: 'ignore' });

app.whenReady().then(async () => {
  // `-www` answers every request; the port is printed as `ACCEPT 127.0.0.1:<port>`.
  const server = spawn('openssl', ['s_server', '-accept', '127.0.0.1:0', '-www', '-key', path.join(dir, 'key.pem'), '-cert', path.join(dir, 'cert.pem')], { stdio: ['pipe', 'pipe', 'ignore'] });
  const port = await new Promise((resolve) => {
    let text = '';
    server.stdout.on('data', (chunk) => {
      text += chunk;
      const m = /ACCEPT [^\n]*:(\d+)\n/.exec(text);
      if (m) resolve(m[1]);
    });
  });
  await exchange('self-signed', `https://localhost:${port}/`);
  server.kill();
  fs.rmSync(dir, { recursive: true });
  app.exit(0);
});
