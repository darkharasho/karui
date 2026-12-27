// The app relaunch.js starts: not a case on its own.
const fs = require('node:fs');
const { app } = require('electron');

const { KARUI_RELAUNCH_FILE: file, KARUI_RELAUNCH_MODE: mode, KARUI_RELAUNCH_FIRST: first } = process.env;
const say = (line) => fs.appendFileSync(file, `${line}\n`);

// The state of process `pid`: `Z` or `X` once it has exited but nobody has waited for it.
function hasExited(pid) {
  try {
    const stat = fs.readFileSync(`/proc/${pid}/stat`, 'utf8');
    return /^[ZX]/.test(stat.slice(stat.lastIndexOf(')') + 2));
  } catch {
    return true;
  }
}

// The same check in sh: `$1` is the pid, `$2` the file, `$3` an argument to print.
const script = `
read -r _ _ state _ </proc/$1/stat
case "$state" in ""|Z|X) state=exited;; esac
printf '%s: the old process has %s\\nend\\n' "$3" "$state" >>"$2"`;

app.whenReady().then(() => {
  if (first !== undefined) {
    say(`second: the first has exited: ${hasExited(first)}`);
    say(`second: another process: ${String(process.pid) !== first}`);
    say(`second: ${process.argv.at(-1)}`);
    say('end');
    app.exit(0);
    return;
  }
  process.env.KARUI_RELAUNCH_FIRST = String(process.pid);
  if (mode === 'default') {
    say(`first: relaunch ${app.relaunch()}`);
  } else {
    // Each call starts a process.
    const start = (name) => app.relaunch({ execPath: '/bin/sh', args: ['-c', script, 'sh', String(process.pid), file, name] });
    start('one "quoted" argument');
    start('one "quoted" argument');
  }
  app.on('quit', () => say('first: quit'));
  // Long enough for a process that does not wait to show itself.
  setTimeout(() => app.quit(), 700);
});
