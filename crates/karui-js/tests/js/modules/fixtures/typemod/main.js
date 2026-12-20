import { how } from './esm.js';
import old from './old.cjs';
console.log(how, old.how, import.meta.url.endsWith('/typemod/main.js'));
