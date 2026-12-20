(async () => {
  const good = await fetch('test-art://x/1.png');
  console.log('good:', good.status, good.headers.get('content-type'), (await good.arrayBuffer()).byteLength);
  try {
    const bad = await fetch('test-art://x/boom');
    console.log('boom ok:', bad.ok);
  } catch (err) {
    console.log('boom ok: false');
  }
  console.log('page done');
})();
