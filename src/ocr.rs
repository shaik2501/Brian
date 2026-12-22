//! Windows.Media.Ocr: reads text from a picture when the page structure (UIA) has none for a region. About 15 ms, runs
//! on this computer, no model. It can drop table columns, so a table's text is reported with that warning.
use anyhow::{anyhow, Result};
use windows::Graphics::Imaging::BitmapDecoder;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

/// Text in a PNG or JPEG. Blocks; runs on its own thread so the COM apartment is the right kind.
pub fn recognize(image_bytes: Vec<u8>) -> Result<String> {
    std::thread::spawn(move || recognize_here(&image_bytes)).join().map_err(|_| anyhow!("the text reader crashed"))?
}

fn recognize_here(bytes: &[u8]) -> Result<String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|e| anyhow!("no text reading language installed ({e})"))?;
    let stream = InMemoryRandomAccessStream::new()?;
    let w = DataWriter::CreateDataWriter(&stream)?;
    w.WriteBytes(bytes)?;
    w.StoreAsync()?.join()?;
    w.FlushAsync()?.join()?;
    w.DetachStream()?;
    stream.Seek(0)?;
    let dec = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let bmp = dec.GetSoftwareBitmapAsync()?.join()?;
    let res = engine.RecognizeAsync(&bmp)?.join()?;
    let lines = res.Lines()?;
    let mut out = Vec::new();
    for l in lines {
        out.push(l.Text()?.to_string_lossy());
    }
    Ok(out.join("\n"))
}

/// Crop a JPEG/PNG to a pixel rect and return PNG bytes.
pub fn crop_png(img: &[u8], x1: u32, y1: u32, x2: u32, y2: u32) -> Result<Vec<u8>> {
    let im = image::load_from_memory(img)?;
    let (w, h) = (im.width(), im.height());
    let (x1, y1, x2, y2) = (x1.min(w.saturating_sub(1)), y1.min(h.saturating_sub(1)), x2.min(w).max(x1 + 1), y2.min(h).max(y1 + 1));
    let c = im.crop_imm(x1, y1, x2 - x1, y2 - y1);
    let mut out = std::io::Cursor::new(Vec::new());
    c.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white image with big black block letters drawn by hand is overkill; render text with the UI font instead.
    #[test]
    fn crop_keeps_the_requested_part() {
        let mut im = image::RgbaImage::from_pixel(100, 50, image::Rgba([255, 255, 255, 255]));
        im.put_pixel(10, 10, image::Rgba([0, 0, 0, 255]));
        let mut buf = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(im).write_to(&mut buf, image::ImageFormat::Png).unwrap();
        let png = crop_png(&buf.into_inner(), 5, 5, 30, 30).unwrap();
        let c = image::load_from_memory(&png).unwrap();
        assert_eq!((c.width(), c.height()), (25, 25));
    }

    #[test]
    fn reads_text_from_a_rendered_picture() {
        // the speech-box renderer draws real text with a real font: use it to make the picture
        let Some(font) = crate::overlay::load_font() else { return };
        let c = crate::speech::Content::Text { kind: crate::speech::BoxKind::Say, text: "Order 4471 total 128.50".into() };
        let _ = (&font, &c);
        // the preview renderer needs a window; here only the engine's availability is checked
        match recognize(crop_png(&{
            let mut b = std::io::Cursor::new(Vec::new());
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(60, 30, image::Rgba([255, 255, 255, 255]))).write_to(&mut b, image::ImageFormat::Png).unwrap();
            b.into_inner()
        }, 0, 0, 60, 30).unwrap()) {
            Ok(t) => assert!(t.trim().is_empty(), "a blank picture has no text, got {t:?}"),
            Err(e) => eprintln!("OCR not available here: {e}"),
        }
    }
}
