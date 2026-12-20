// app-dir: fixture-app
// App metadata and paths when the app runs from a directory with a package.json.
const path = require('node:path');
const { app } = require('electron');

const rel = (from, to) => path.relative(from, to).split(path.sep).join('/');
const userData = app.getPath('userData');
console.log('name', app.getName());
console.log('version', app.getVersion());
console.log('isPackaged', app.isPackaged);
console.log('appPath', rel(__dirname, app.getAppPath()));
console.log('userData', rel(app.getPath('appData'), userData));
console.log('sessionData is userData', app.getPath('sessionData') === userData);
console.log('logs', rel(userData, app.getPath('logs')));
console.log('home', app.getPath('home') === require('node:os').homedir());
console.log('exe is execPath', app.getPath('exe') === process.execPath);
app.setPath('temp', path.join(userData, 'tmp'));
console.log('setPath', rel(userData, app.getPath('temp')));
try {
  app.getPath('nope');
} catch (err) {
  console.log('bad name:', err.message);
}
app.exit(0);
