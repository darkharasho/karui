(async () => {
  for (const channel of ['throws', 'throws-string', 'throws-type', 'rejects', 'rejects-value', 'nope', 'twice']) {
    try {
      console.log(channel, 'resolved', await window.api.invoke(channel));
    } catch (e) {
      console.log(channel, 'rejected:', e.message);
    }
  }
  await window.api.invoke('finish');
})();
