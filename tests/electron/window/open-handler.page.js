setTimeout(() => {
  const result = window.open('https://example.com');
  console.log('window.open returned null:', result === null);
}, 150);
