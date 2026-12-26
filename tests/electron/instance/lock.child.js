// The second instance of lock.js: not a case on its own.
const { app } = require('electron');

app.setPath('userData', process.env.KARUI_LOCK_TEST_DIR);
console.log('child lock:', app.requestSingleInstanceLock({ from: 'second' }));
app.exit(0);
