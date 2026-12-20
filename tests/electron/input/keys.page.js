for (const type of ['keydown', 'keyup']) {
  window.addEventListener(type, (e) => console.log(`${type}: ${e.key} ${e.code} ctrl=${e.ctrlKey}`));
}
