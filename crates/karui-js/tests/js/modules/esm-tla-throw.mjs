// exit: 1
// stderr-contains: thrown after await
console.log('before');
await new Promise((resolve) => setTimeout(resolve, 1));
throw new Error('thrown after await');
