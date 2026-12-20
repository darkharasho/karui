const got = [];
window.api.on('n', (i) => {
  got.push(i);
  if (got.length === 100) {
    console.log('count:', got.length);
    console.log('in order:', got.every((v, i) => v === i));
    window.api.invoke('finish');
  }
});
