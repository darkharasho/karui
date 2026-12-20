# JavaScript adapted from Node.js

Not generated; `npm run vendor` writes only `js/vendor/`.

These files are adapted from Node.js v24.22.3 (`lib/`), MIT licence (Copyright Node.js
contributors). Each starts with the MIT header of its Node file (Node's own, or the older Joyent
or narwhal.js one it carries) and a note saying what changed.

| File | From |
|---|---|
| `js/internal/primordials.js` | `lib/internal/per_context/primordials.js` |
| `js/internal/constants.js` | `lib/internal/constants.js` |
| `js/internal/querystring.js` | `lib/internal/querystring.js` |
| `js/internal/util/inspect.js` | `lib/internal/util/inspect.js` |
| `js/internal/util/comparisons.js` | `lib/internal/util/comparisons.js` |
| `js/internal/validators.js` | part of `lib/internal/validators.js` |
| `js/internal/assert/assertion_error.js` | part of `lib/internal/assert/assertion_error.js` |
| `js/internal/errors.js` (the `codes` section and `systemError`) | part of `lib/internal/errors.js` |
| `js/node/assert.js` | `lib/assert.js` |
| `js/node/events.js` | `lib/events.js` |
| `js/node/path.js` | `lib/path.js` |
| `js/node/querystring.js` | `lib/querystring.js` |
| `js/node/url.js` | `lib/url.js` and part of `lib/internal/url.js` |
| `js/node/util.js` | parts of `lib/util.js` and `lib/internal/util.js` |
| `js/internal/console.js` (`formatTime`) | part of `lib/internal/console/constructor.js` |
| `js/node/buffer.js` (`Buffer.prototype[inspect.custom]`, the checks in alloc, compare, equals and copy) | part of `lib/buffer.js` |
| `js/internal/buffer_rw.js` | part of `lib/internal/buffer.js` |
| `js/internal/fs/utils.js` (`Stats`, `Dirent`, flags, options, timestamps) | part of `lib/internal/fs/utils.js` |
| `js/node/os.js` (`tmpdir`) | part of `lib/os.js` |
| `js/node/crypto.js` (`Hash`, `Hmac`, `randomBytes`, `randomInt`) | parts of `lib/internal/crypto/hash.js` and `lib/internal/crypto/random.js` |
| `js/node/zlib.js` (option checks, `constants`) | part of `lib/zlib.js` |
| `js/internal/fs/cp.js` | `lib/internal/fs/cp/cp.js`, `lib/internal/fs/cp/cp-sync.js` and part of `lib/internal/fs/utils.js` |
| `js/node/child_process.js` | `lib/child_process.js` and part of `lib/internal/child_process.js` |
| `js/internal/errors.js` (`errnoException`) | part of `lib/internal/errors.js` (`ErrnoException`) |
