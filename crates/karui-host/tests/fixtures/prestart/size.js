const report = () => console.info(`size:${window.innerWidth}x${window.innerHeight}`);
window.addEventListener('resize', report);
report();
