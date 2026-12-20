// app-dir: fixture-process
const { app } = require('electron');
console.log('type', process.type);
console.log('electron', /^44\./.test(process.versions.electron));
console.log('argv0 is execPath', process.argv[0] === process.execPath);
console.log('resourcesPath', typeof process.resourcesPath);
console.log('dock', typeof app.dock);
console.log('locale', typeof app.getLocale());
app.exit(0);
