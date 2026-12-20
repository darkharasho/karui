'use strict';
// `nativeImage`: an image is its size and a BGRA bitmap. Decoding, resizing and PNG encoding are
// ops (the `image` crate).

const { ops } = internal;

class NativeImage {
  constructor(width = 0, height = 0, bitmap = null) {
    this._width = width;
    this._height = height;
    this._bitmap = bitmap;
  }

  isEmpty() {
    return this._width === 0 || this._height === 0;
  }

  getSize() {
    return { width: this._width, height: this._height };
  }

  getAspectRatio() {
    return this.isEmpty() ? 1 : this._width / this._height;
  }

  // A copy of the BGRA pixels.
  toBitmap() {
    return this.isEmpty() ? Buffer.alloc(0) : Buffer.from(this._bitmap);
  }

  toPNG() {
    if (this.isEmpty()) return Buffer.alloc(0);
    return Buffer.from(ops.imagePng(this._bitmap, this._width, this._height));
  }

  toDataURL() {
    if (this.isEmpty()) return 'data:image/png;base64,';
    return `data:image/png;base64,${this.toPNG().toString('base64')}`;
  }

  // One side given keeps the aspect ratio.
  resize({ width, height, quality = 'good' } = {}) {
    if (this.isEmpty()) return this;
    let w = width;
    let h = height;
    if (w === undefined && h === undefined) return this;
    if (w === undefined) w = Math.round((h * this._width) / this._height);
    if (h === undefined) h = Math.round((w * this._height) / this._width);
    w = Math.max(1, Math.round(w));
    h = Math.max(1, Math.round(h));
    const bitmap = ops.imageResize(this._bitmap, this._width, this._height, w, h, quality);
    return new NativeImage(w, h, Buffer.from(bitmap));
  }
}

function fromEncoded(buffer) {
  const decoded = ops.imageDecode(buffer);
  if (decoded === null) return new NativeImage();
  return new NativeImage(decoded.width, decoded.height, Buffer.from(decoded.bitmap));
}

const nativeImage = {
  createEmpty: () => new NativeImage(),
  createFromBuffer: (buffer) => fromEncoded(buffer),
  createFromPath(path) {
    try {
      return fromEncoded(require('node/fs').readFileSync(String(path)));
    } catch {
      return new NativeImage();
    }
  },
  createFromDataURL(url) {
    const match = /^data:[^,]*;base64,(.*)$/.exec(String(url));
    return match ? fromEncoded(Buffer.from(match[1], 'base64')) : new NativeImage();
  },
};

module.exports = { nativeImage, NativeImage };
