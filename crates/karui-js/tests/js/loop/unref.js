// An unref'd interval does not keep the process alive: it exits after the 10 ms timeout.
const interval = setInterval(() => console.log('never'), 10_000);
interval.unref();
setTimeout(() => console.log('done'), 10);
