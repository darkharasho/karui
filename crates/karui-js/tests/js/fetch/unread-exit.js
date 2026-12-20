// rustron-only
// A response whose body is never read does not keep the process alive, with or without a signal.
'use strict';

const base = process.env.RUSTRON_TEST_HTTP;

async function main() {
  const plain = await fetch(`${base}/big`);
  const controller = new AbortController();
  const signalled = await fetch(`${base}/big`, { signal: controller.signal });
  console.log('unread', plain.ok, signalled.ok);
}

main();
