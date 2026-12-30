//! Offline screenshot input for the Windows and GTK apps. Only a checked setup
//! link can reach the editor. A nearby-device request can only be shown again.
use super::{attachments, otpsetup};
use image::{DynamicImage, GrayImage, ImageDecoder, ImageReader, codecs::bmp::BmpDecoder, imageops};
use qrcode::{Color, QrCode};
use std::io::Cursor;
use std::path::Path;
use zeroize::{Zeroize, Zeroizing};

pub const MAX_BYTES: usize = 96 << 20;
const MAX_FILE: u64 = 32 << 20;
const IMAGE: &str = "Could not read the image. Choose a PNG, JPEG or BMP screenshot.";
pub const LARGE: &str = "The image is too large. Crop it to the QR code and try again.";
pub const CLIPBOARD: &str = "Copy a screenshot to the clipboard first, or choose an image file.";
const MISSING: &str = "No readable QR code found. Include the whole code and its white border.";
const MANY: &str = "More than one QR code found. Crop the screenshot to just one code.";
const OTHER: &str = "Choose a passkey QR code or an authenticator setup QR code.";
pub const DIRECT: &str = "To use a saved passkey, pair KeePassXC-Browser in Browser Integration. In the extension’s General settings, select “Enable passkeys”. Close the phone prompt and start sign-in again on the website.";
pub const PHONE: &str = "This code connects your browser to a nearby phone. It contains no passkey to import. Only scan a request you started on this computer. Never scan a code someone sent you.";
pub const SCAN: &str = "Keep the browser prompt open and Bluetooth on. Scan with KeePassZero on your nearby phone. If the prompt closed, request a fresh code in your browser.";

pub enum Code {
    Setup(otpsetup::Setup),
    Phone(PhoneCode),
}

/// Only the black and white modules, with no surrounding screenshot or raw link.
pub struct PhoneCode {
    side: usize,
    dark: Zeroizing<Vec<u8>>,
}

impl PhoneCode {
    pub fn side(&self) -> usize {
        self.side
    }

    pub fn rows(&self) -> impl Iterator<Item = &[u8]> {
        self.dark.chunks_exact(self.side)
    }
}

fn classify(text: &str) -> Result<Code, &'static str> {
    let text = text.trim();
    if let Some((scheme, digits)) = text.split_once(":/")
        && scheme.eq_ignore_ascii_case("fido")
        && (20..=2000).contains(&digits.len())
        && digits.bytes().all(|b| b.is_ascii_digit())
    {
        let qr = QrCode::new(text).map_err(|_| OTHER)?;
        return Ok(Code::Phone(PhoneCode {
            side: qr.width(),
            dark: Zeroizing::new(
                qr.into_colors()
                    .into_iter()
                    .map(|c| u8::from(c == Color::Dark))
                    .collect(),
            ),
        }));
    }
    let scheme = text.split_once("://").map(|(s, _)| s).ok_or(OTHER)?;
    if scheme.eq_ignore_ascii_case("otpauth-migration") {
        return Err(otpsetup::EXPORT);
    }
    if !scheme.eq_ignore_ascii_case("otpauth") || text.chars().any(char::is_control) {
        return Err(OTHER);
    }
    otpsetup::read(text).map(Code::Setup)
}

pub fn file(path: &Path) -> Result<Code, &'static str> {
    let bytes = attachments::read_bounded(path, MAX_FILE).map_err(|reason| match reason {
        attachments::TOO_BIG => LARGE,
        _ => IMAGE,
    })?;
    image(&bytes, false)
}

/// Windows CF_DIB is a bitmap without the file header.
pub fn image(bytes: &[u8], dib: bool) -> Result<Code, &'static str> {
    if bytes.len() > MAX_BYTES {
        return Err(LARGE);
    }
    let cursor = Cursor::new(bytes);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(192 << 20);
    let gray = if dib {
        let mut decoder = BmpDecoder::new_without_file_header(cursor).map_err(|_| IMAGE)?;
        decoder.set_limits(limits).map_err(|_| LARGE)?;
        decode(decoder)?
    } else {
        let mut reader = ImageReader::new(cursor)
            .with_guessed_format()
            .map_err(|_| IMAGE)?;
        reader.limits(limits);
        decode(reader.into_decoder().map_err(|err| match err {
            image::ImageError::Limits(_) => LARGE,
            _ => IMAGE,
        })?)?
    };
    let result = scan(&gray);
    gray.into_raw().zeroize();
    result
}

fn decode(decoder: impl ImageDecoder) -> Result<GrayImage, &'static str> {
    let (width, height) = decoder.dimensions();
    if width.saturating_mul(height) > 24_000_000 || decoder.total_bytes() > 192 << 20 {
        return Err(LARGE);
    }
    if width.min(height) < 21 {
        return Err(MISSING);
    }
    let image = DynamicImage::from_decoder(decoder).map_err(|_| IMAGE)?;
    Ok(image.into_luma8())
}

fn scan(gray: &GrayImage) -> Result<Code, &'static str> {
    // Browser codes can use spaced dots and a logo. A light blur followed
    // by a higher threshold joins the dots without losing the white gaps.
    for (radius, threshold) in [(0., 128), (2., 210), (1., 200), (3., 190)] {
        let blurred = (radius > 0.).then(|| imageops::blur(gray, radius));
        let result = read_grid(blurred.as_ref().unwrap_or(gray), threshold);
        if let Some(copy) = blurred {
            copy.into_raw().zeroize();
        }
        if let Some(code) = result? {
            return Ok(code);
        }
    }
    Err(MISSING)
}

fn read_grid(pixels: &GrayImage, threshold: u8) -> Result<Option<Code>, &'static str> {
    let (width, height) = pixels.dimensions();
    // Also handle white codes on dark backgrounds without copying the image.
    let mut found = None;
    for inverted in [false, true] {
        let mut prepared =
            rqrr::PreparedImage::prepare_from_bitmap(width as usize, height as usize, |x, y| {
                let value = pixels.get_pixel(x as u32, y as u32).0[0];
                (if inverted { 255 - value } else { value }) < threshold
            });
        let grids = prepared.detect_grids();
        if grids.len() > 1 || (found.is_some() && !grids.is_empty()) {
            return Err(MANY);
        }
        let mut bytes = Zeroizing::new(Vec::new());
        if let Some(grid) = grids.first()
            && grid.decode_to(&mut *bytes).is_ok()
        {
            found = Some(classify(std::str::from_utf8(&bytes).map_err(|_| OTHER)?)?);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, Luma};

    const SETUP: &str = "otpauth://totp/Example:demo?secret=JBSWY3DPEHPK3PXP&issuer=Example&digits=8";

    fn picture(text: &str, dots: bool) -> Result<GrayImage, &'static str> {
        let qr = QrCode::new(text).map_err(|_| OTHER)?;
        let side = qr.width();
        let size = (side as u32 + 8) * 10;
        Ok(GrayImage::from_fn(size, size, |x, y| {
            let at = (x as usize / 10, y as usize / 10);
            if !(4..side + 4).contains(&at.0) || !(4..side + 4).contains(&at.1) {
                return Luma([255]);
            }
            let (col, row) = (at.0 - 4, at.1 - 4);
            let finder = (col < 7 && (row < 7 || row >= side - 7)) || (col >= side - 7 && row < 7);
            let dot = (x as i32 % 10 * 2 - 9).pow(2) + (y as i32 % 10 * 2 - 9).pow(2) <= 64;
            let black = qr[(col, row)] == Color::Dark && (!dots || finder || dot);
            Luma([if black { 0 } else { 255 }])
        }))
    }

    #[test]
    fn setup_from_full_screenshot_and_clipboard() -> Result<(), &'static str> {
        let mut screen = GrayImage::from_pixel(1200, 800, Luma([40]));
        let patch = picture(SETUP, false)?;
        imageops::replace(&mut screen, &patch, 500, 140);
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::Bmp] {
            let mut cursor = Cursor::new(Vec::new());
            screen.write_to(&mut cursor, format).map_err(|_| IMAGE)?;
            let bytes = cursor.into_inner();
            let found = if format == ImageFormat::Bmp {
                image(bytes.get(14..).ok_or(IMAGE)?, true)?
            } else {
                image(&bytes, false)?
            };
            let Code::Setup(setup) = found else {
                return Err(OTHER);
            };
            assert!(setup.uri.as_str() == SETUP);
            assert_eq!(setup.name.as_deref(), Some("Example"));
        }
        imageops::replace(&mut screen, &patch, 10, 140);
        assert_eq!(scan(&screen).err(), Some(MANY));
        Ok(())
    }

    #[test]
    fn nearby_request_is_for_display_only() -> Result<(), &'static str> {
        let text = format!("FIDO:/{}", "0123456789".repeat(16));
        for dots in [false, true] {
            let Code::Phone(code) = scan(&picture(&text, dots)?)? else {
                return Err(OTHER);
            };
            let original = QrCode::new(&text).map_err(|_| OTHER)?;
            assert_eq!(code.side(), original.width());
            assert!(
                code.rows()
                    .flatten()
                    .map(|&v| v != 0)
                    .eq(original.into_colors().into_iter().map(|v| v == Color::Dark))
            );
        }
        Ok(())
    }

    #[test]
    fn rotated_light_code_on_dark_background() -> Result<(), &'static str> {
        let text = format!("FIDO:/{}", "0123456789".repeat(16));
        let mut screen = imageops::rotate90(&picture(&text, true)?);
        imageops::invert(&mut screen);
        assert!(matches!(scan(&screen)?, Code::Phone(_)));
        Ok(())
    }

    #[test]
    fn rejects_large_images_before_scanning() -> Result<(), &'static str> {
        let mut bytes = Cursor::new(Vec::new());
        GrayImage::new(8193, 32)
            .write_to(&mut bytes, ImageFormat::Png)
            .map_err(|_| IMAGE)?;
        assert_eq!(image(bytes.get_ref(), false).err(), Some(LARGE));
        Ok(())
    }

    #[test]
    fn rejects_other_content_without_echoing_it() -> Result<(), &'static str> {
        for text in [
            "https://example.org",
            "FIDO:/12",
            "fido://123456789012345678901",
            "FIDO:/123456789012345678901?x",
            "JBSWY3DPEHPK3PXP",
        ] {
            assert_eq!(classify(text).err(), Some(OTHER));
        }
        assert_eq!(scan(&picture("https://example.org", false)?).err(), Some(OTHER));
        assert_eq!(
            classify("otpauth://totp/no-key").err(),
            Some(otpsetup::UNREADABLE)
        );
        assert_eq!(
            classify("otpauth-migration://offline?data=test").err(),
            Some(otpsetup::EXPORT)
        );
        assert_eq!(image(b"not an image", false).err(), Some(IMAGE));
        assert_eq!(image(&[0; 8], true).err(), Some(IMAGE));
        assert_eq!(scan(&GrayImage::new(100, 100)).err(), Some(MISSING));
        Ok(())
    }
}
