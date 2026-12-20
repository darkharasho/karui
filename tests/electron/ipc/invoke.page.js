(async () => {
  const result = await window.api.invoke('echo', { a: [1, 2, { b: new Date(5) }], t: new Uint8Array([9]) }, 'text');
  console.log(result);
  await window.api.invoke('finish');
})();
