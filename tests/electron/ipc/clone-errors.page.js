(async () => {
  for (const [label, arg] of [['function', () => 1], ['symbol', Symbol('s')], ['object with function', { f() {} }]]) {
    try {
      console.log(label, 'resolved', await window.api.invoke('take', arg));
    } catch (e) {
      console.log(label, 'rejected:', e.message);
    }
  }
  await window.api.invoke('finish');
})();
