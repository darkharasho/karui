navigator.clipboard
  .writeText('hml://share/abc')
  .then(() => navigator.clipboard.readText())
  .then((text) => console.info('clipboard:' + text));
