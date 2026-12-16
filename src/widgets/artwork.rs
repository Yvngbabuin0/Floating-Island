//! Album art: decodes a player's thumbnail into a small square of pixels.

use std::path::Path;
use windows::Storage::Streams::IRandomAccessStreamReference;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom,
    WICDecodeMetadataCacheOnDemand, WICRect,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream};
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;

use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{DeleteObject, HPALETTE};
use windows::Win32::Graphics::Imaging::{IWICBitmapSource, WICBitmapUsePremultipliedAlpha};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
};
use windows::core::{HSTRING, Interface, Result};

/// Side of the decoded square in pixels: sharp at 64 DIP on a 200% screen.
pub const ARTWORK_SIZE: u32 = 128;

/// Premultiplied BGRA pixels, [`ARTWORK_SIZE`] on each side.
#[derive(Debug, PartialEq, Eq)]
pub struct Artwork {
    pub pixels: Vec<u8>,
}

impl Artwork {
    /// Reads and decodes a thumbnail. COM must be initialized on this thread.
    pub fn load(thumbnail: &IRandomAccessStreamReference) -> Result<Self> {
        let stream = thumbnail.OpenReadAsync()?.join()?;
        // SAFETY: wraps a valid stream; the result is checked.
        let stream: IStream = unsafe { CreateStreamOverRandomAccessStream(&stream)? };
        Self::decode(&stream)
    }

    fn decode(stream: &IStream) -> Result<Self> {
        // SAFETY: standard WIC pipeline over valid interfaces; the output
        // buffer has exactly the size passed to CopyPixels.
        unsafe {
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let frame = wic
                .CreateDecoderFromStream(stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?
                .GetFrame(0)?;
            Self::from_source(&wic, &frame.cast()?)
        }
    }

    /// A file's thumbnail, or its icon, as Explorer shows it. COM must be
    /// initialized on this thread.
    pub fn of_file(path: &Path) -> Result<Self> {
        // SAFETY: plain shell and WIC calls; the bitmap is deleted below.
        unsafe {
            let item: IShellItemImageFactory =
                SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None)?;
            let side = ARTWORK_SIZE as i32;
            let bitmap = item.GetImage(SIZE { cx: side, cy: side }, SIIGBF_BIGGERSIZEOK)?;
            let wic: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let source = wic.CreateBitmapFromHBITMAP(
                bitmap,
                HPALETTE::default(),
                WICBitmapUsePremultipliedAlpha,
            );
            let _ = DeleteObject(bitmap.into());
            let mut artwork = Self::from_source(&wic, &source?.cast()?)?;
            // Photo thumbnails come without opacity.
            if artwork.pixels.chunks(4).all(|pixel| pixel[3] == 0) {
                for pixel in artwork.pixels.chunks_mut(4) {
                    pixel[3] = 255;
                }
            }
            Ok(artwork)
        }
    }

    /// Crops the middle square and scales it to [`ARTWORK_SIZE`].
    fn from_source(wic: &IWICImagingFactory, source: &IWICBitmapSource) -> Result<Self> {
        // SAFETY: standard WIC pipeline over valid interfaces; the output
        // buffer has exactly the size passed to CopyPixels.
        unsafe {
            let converted = wic.CreateFormatConverter()?;
            converted.Initialize(
                source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            let (mut width, mut height) = (0, 0);
            converted.GetSize(&mut width, &mut height)?;
            let (x, y, side) = center_square(width, height);
            let cropped = wic.CreateBitmapClipper()?;
            cropped.Initialize(
                &converted,
                &WICRect {
                    X: x as i32,
                    Y: y as i32,
                    Width: side as i32,
                    Height: side as i32,
                },
            )?;
            let scaled = wic.CreateBitmapScaler()?;
            scaled.Initialize(
                &cropped,
                ARTWORK_SIZE,
                ARTWORK_SIZE,
                WICBitmapInterpolationModeFant,
            )?;
            let mut pixels = vec![0; (ARTWORK_SIZE * ARTWORK_SIZE * 4) as usize];
            scaled.CopyPixels(std::ptr::null(), ARTWORK_SIZE * 4, &mut pixels)?;
            Ok(Self { pixels })
        }
    }
}

/// The largest centered square (x, y, side): video thumbnails are wide.
fn center_square(width: u32, height: u32) -> (u32, u32, u32) {
    let side = width.min(height);
    ((width - side) / 2, (height - side) / 2, side)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::Win32::UI::Shell::SHCreateMemStream;

    #[test]
    fn crops_to_the_center() {
        assert_eq!(center_square(300, 300), (0, 0, 300));
        assert_eq!(center_square(1280, 720), (280, 0, 720));
        assert_eq!(center_square(100, 250), (0, 75, 100));
    }

    /// A 24-bit BMP, `width` x `height`, with `color(x)` as (b, g, r).
    fn bmp(width: u32, height: u32, color: impl Fn(u32) -> [u8; 3]) -> Vec<u8> {
        let row = (width * 3).next_multiple_of(4);
        let mut data = b"BM".to_vec();
        for value in [54 + row * height, 0, 54, 40, width, height] {
            data.extend(value.to_le_bytes());
        }
        data.extend([1, 0, 24, 0]);
        data.extend([0; 24]);
        for _ in 0..height {
            let mut line: Vec<u8> = (0..width).flat_map(&color).collect();
            line.resize(row as usize, 0);
            data.extend(line);
        }
        data
    }

    #[test]
    fn decodes_a_wide_image_without_its_sides() {
        // Blue in the middle square, red on both sides.
        let data = bmp(400, 200, |x| {
            if (100..300).contains(&x) {
                [255, 0, 0]
            } else {
                [0, 0, 255]
            }
        });
        // SAFETY: COM for this test thread, and a stream that copies `data`.
        let stream = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            SHCreateMemStream(Some(&data)).unwrap()
        };
        let artwork = Artwork::decode(&stream).unwrap();
        assert_eq!(artwork.pixels.len(), 128 * 128 * 4);
        assert!(artwork.pixels.chunks(4).all(|p| p == [255, 0, 0, 255]));
    }

    #[test]
    fn broken_images_are_errors() {
        // SAFETY: as above.
        let stream = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            SHCreateMemStream(Some(b"not an image")).unwrap()
        };
        assert!(Artwork::decode(&stream).is_err());
    }
}
