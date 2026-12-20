const { app, nativeImage } = require('electron');

const TWO_BY_ONE = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAADklEQVR4nGP4z8DwHwQBEPgD/U6VwW8AAAAASUVORK5CYII=', 'base64');
const FOUR_BY_TWO = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAQAAAACCAYAAAB/qH1jAAAAEUlEQVR4nGPgEpH7j4wZ0AUAm9YJ2fnbyjgAAAAASUVORK5CYII=', 'base64');

app.whenReady().then(() => {
  const image = nativeImage.createFromBuffer(TWO_BY_ONE);
  console.log('isEmpty:', image.isEmpty(), 'size:', JSON.stringify(image.getSize()));
  console.log('bitmap (BGRA):', [...image.toBitmap()].join(','));
  console.log('aspect:', image.getAspectRatio());
  const png = image.toPNG();
  console.log('toPNG starts with PNG magic:', png.subarray(0, 4).toString('hex'));
  console.log('round trip size:', JSON.stringify(nativeImage.createFromBuffer(png).getSize()));
  console.log('dataURL prefix:', image.toDataURL().slice(0, 30));
  const big = nativeImage.createFromBuffer(FOUR_BY_TWO);
  console.log('resize width 2:', JSON.stringify(big.resize({ width: 2 }).getSize()));
  console.log('resize height 1:', JSON.stringify(big.resize({ height: 1 }).getSize()));
  console.log('resize both:', JSON.stringify(big.resize({ width: 3, height: 3 }).getSize()));
  const bad = nativeImage.createFromBuffer(Buffer.from('nope'));
  console.log('bad isEmpty:', bad.isEmpty(), JSON.stringify(bad.getSize()));
  const empty = nativeImage.createEmpty();
  console.log('empty isEmpty:', empty.isEmpty());
  app.exit(0);
});
