// The main process of tests/dialog.rs: asks for one dialog, prints its answer and exits.
// argv: <open|save> <folder for the save dialog's defaultPath>
const { app, dialog } = require('electron')
const path = require('path')

const [kind, folder] = process.argv.slice(2)

app.whenReady().then(async () => {
  const answer =
    kind === 'save'
      ? await dialog.showSaveDialog({ defaultPath: path.join(folder, 'export.zip') })
      : await dialog.showOpenDialog({ properties: ['openFile', 'multiSelections'] })
  console.log('answer: ' + JSON.stringify(answer))
  app.exit(0)
})
