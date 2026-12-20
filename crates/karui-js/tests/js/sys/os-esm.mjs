import os, { EOL, platform } from 'node:os';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
console.log(os === require('os'));
console.log(EOL === os.EOL, platform === os.platform);
