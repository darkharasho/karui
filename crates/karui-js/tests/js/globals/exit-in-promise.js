// exit: 6
process.on('exit', (code) => console.log('exit', code));
setTimeout(() => {
  Promise.resolve().then(() => {
    process.exitCode = 6;
    process.exit();
  });
  Promise.resolve().then(() => console.log('later job never'));
}, 1);
