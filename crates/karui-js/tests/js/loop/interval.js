let count = 0;
const interval = setInterval(() => {
  count += 1;
  console.log('tick', count);
  if (count === 3) clearInterval(interval);
}, 5);
