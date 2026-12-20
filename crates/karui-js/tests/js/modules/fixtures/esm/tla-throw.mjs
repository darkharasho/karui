console.log('tla: before await');
await 0;
console.log('tla: after await');
throw new Error('thrown after the await');
