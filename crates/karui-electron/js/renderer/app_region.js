'use strict';
// Frameless windows (decision D8): the app protocol copies `-webkit-app-region: drag|no-drag` into
// the custom property `--rustron-app-region` (Servo drops the original, keeps custom properties,
// and they inherit like `app-region`). A primary-button press on an element whose computed value
// is `drag` asks the host to move the window; a double click asks it to toggle maximize. The host
// answers these plain-text posts itself; they never reach main-process JS.

function install(window, post) {
  const getComputedStyle = window.getComputedStyle.bind(window);
  window.addEventListener(
    'mousedown',
    (event) => {
      if (event.button !== 0) return;
      let region = '';
      try {
        region = getComputedStyle(event.target).getPropertyValue('--rustron-app-region').trim();
      } catch (err) {
        return;
      }
      if (region === 'drag') post(event.detail === 2 ? 'toggleMaximize' : 'drag');
    },
    true,
  );
}

module.exports = { install };
