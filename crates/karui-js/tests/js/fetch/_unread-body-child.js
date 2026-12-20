'use strict';

const base = process.env.RUSTRON_TEST_HTTP;
const tick = () => new Promise((resolve) => setImmediate(resolve));
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const openBig = async () => Number(await (await fetch(`${base}/open-big`)).text());

async function main() {
  // One signal for every fetch, as an app-wide signal would be.
  const controller = new AbortController();
  const fetches = 10;
  for (let i = 0; i < fetches; i++) {
    const res = await fetch(`${base}/big`, { signal: controller.signal });
    if (!res.ok) throw new Error(`status ${res.status}`);
  }
  // The finalization callbacks run as tasks after the GC.
  gc();
  await tick();
  await tick();
  // The last response may still be reachable from this frame (Node keeps it too), so at most
  // one of the ten stays open.
  let open = await openBig();
  for (let tries = 0; open > 1 && tries < 200; tries++) {
    await sleep(10);
    open = await openBig();
  }
  console.log('unread bodies closed', open <= 1);
}

main();
