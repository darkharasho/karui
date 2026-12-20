const seen = [];
setTimeout(() => {
  window.api.subscribe((...args) => seen.push(args.join(':')));
  console.log('replayed:', seen.join(','));
  window.api.finish();
}, 100);
