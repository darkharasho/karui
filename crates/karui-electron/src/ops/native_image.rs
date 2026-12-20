//! Pixel work for `nativeImage`: decode, resize and PNG-encode. Pixels travel as BGRA, the layout
//! of Electron's `toBitmap()`.

use std::io::Cursor;

use image::imageops::{resize, FilterType};
use image::{ImageFormat, RgbaImage};
use karui_js::{OpError, OpRegistry, OpState, OpValue};

pub(crate) fn register(registry: &mut OpRegistry) {
    registry.sync("imageDecode", image_decode);
    registry.sync("imageResize", image_resize);
    registry.sync("imagePng", image_png);
}

fn number(args: &[OpValue], i: usize) -> u32 {
    match args.get(i) {
        Some(OpValue::Number(n)) if *n >= 0.0 => *n as u32,
        _ => 0,
    }
}

fn bytes(args: &[OpValue], i: usize) -> &[u8] {
    match args.get(i) {
        Some(OpValue::Bytes(b)) => b,
        _ => &[],
    }
}

/// Swaps the red and blue bytes of every pixel (RGBA and BGRA are each other's swap).
fn swap_rb(mut pixels: Vec<u8>) -> Vec<u8> {
    for px in pixels.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    pixels
}

fn invalid(what: &str) -> OpError {
    OpError::with_code("ERR_INVALID_ARG_VALUE", format!("bad image: {what}"))
}

/// `imageDecode(bytes)`: `{ width, height, bitmap }`, or `null` for data that is not an image.
fn image_decode(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let Ok(decoded) = image::load_from_memory(bytes(&args, 0)) else {
        return Ok(OpValue::Null);
    };
    let rgba = decoded.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(OpValue::Object(vec![
        ("width".into(), OpValue::Number(f64::from(width))),
        ("height".into(), OpValue::Number(f64::from(height))),
        ("bitmap".into(), OpValue::Bytes(swap_rb(rgba.into_raw()))),
    ]))
}

/// `imageResize(bitmap, width, height, newWidth, newHeight, quality)`: a BGRA bitmap.
fn image_resize(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let (width, height) = (number(&args, 1), number(&args, 2));
    let (new_width, new_height) = (number(&args, 3).max(1), number(&args, 4).max(1));
    let filter = match args.get(5) {
        Some(OpValue::String(q)) if q == "best" => FilterType::Lanczos3,
        Some(OpValue::String(q)) if q == "better" => FilterType::CatmullRom,
        _ => FilterType::Triangle,
    };
    // The filters treat the four channels alike, so BGRA resizes as if it were RGBA.
    let source = RgbaImage::from_raw(width, height, bytes(&args, 0).to_vec())
        .ok_or_else(|| invalid("bitmap length does not match its size"))?;
    let resized = resize(&source, new_width, new_height, filter);
    Ok(OpValue::Bytes(resized.into_raw()))
}

/// `imagePng(bitmap, width, height)`: PNG bytes.
fn image_png(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let (width, height) = (number(&args, 1), number(&args, 2));
    let rgba = swap_rb(bytes(&args, 0).to_vec());
    let image = RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| invalid("bitmap length does not match its size"))?;
    let mut out = Cursor::new(Vec::new());
    image
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| invalid(&e.to_string()))?;
    Ok(OpValue::Bytes(out.into_inner()))
}
