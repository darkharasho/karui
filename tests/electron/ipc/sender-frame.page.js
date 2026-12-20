// Waits so the main script has the window by the time the handler runs.
setTimeout(async () => {
  console.log(await window.api.invoke('check'));
  await window.api.invoke('finish');
}, 200);
