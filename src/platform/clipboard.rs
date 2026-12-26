//! 剪贴板：图片/文本/文件路径读写，支持贴图粘贴与拖动复制。

use std::path::PathBuf;

use objc2_core_foundation::{CFData, CFRetained};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSArray, NSData, NSString, NSURL};
use objc2_image_io::CGImageSource;

use crate::error::{PicasaError, Result};
use crate::platform::imageio;

#[derive(Debug)]
pub enum PasteboardContent {
    Image(CFRetained<CGImage>),
    Text(String),
    Files(Vec<PathBuf>),
    Empty,
}

pub fn copy_image(image: &CGImage) -> Result<()> {
    let data = imageio::encode_png_data(image)?;
    let pb = objc2_app_kit::NSPasteboard::generalPasteboard();
    pb.clearContents();
    let png_type = NSString::from_str("public.png");
    if !pb.setData_forType(Some(&data), &png_type) {
        return Err(PicasaError::Clipboard("无法写入图片到剪贴板".into()));
    }
    // 同时提供 TIFF（含透明通道），兼容只读取 TIFF 的粘贴目标。
    if let Ok(tiff) = imageio::encode_tiff_data(image) {
        let tiff_type = NSString::from_str("public.tiff");
        pb.setData_forType(Some(&tiff), &tiff_type);
    }
    Ok(())
}

pub fn copy_text(text: &str) -> Result<()> {
    let pb = objc2_app_kit::NSPasteboard::generalPasteboard();
    pb.clearContents();
    pb.setString_forType(&NSString::from_str(text), unsafe {
        &objc2_app_kit::NSPasteboardTypeString
    });
    Ok(())
}

pub fn read_pasteboard() -> PasteboardContent {
    let pb = objc2_app_kit::NSPasteboard::generalPasteboard();
    let png_type = NSString::from_str("public.png");
    if let Some(data) = pb.dataForType(&png_type) {
        let cf = CFData::from_bytes(&data.to_vec());
        if let Some(img) = unsafe { CGImageSource::with_data(&cf, None) }
            && let Some(cg) = unsafe { img.image_at_index(0, None) }
        {
            return PasteboardContent::Image(cg);
        }
    }
    let tiff_type = NSString::from_str("public.tiff");
    if let Some(data) = pb.dataForType(&tiff_type) {
        let cf = CFData::from_bytes(&data.to_vec());
        if let Some(img) = unsafe { CGImageSource::with_data(&cf, None) }
            && let Some(cg) = unsafe { img.image_at_index(0, None) }
        {
            return PasteboardContent::Image(cg);
        }
    }
    if let Some(text) = pb.stringForType(unsafe { &objc2_app_kit::NSPasteboardTypeString }) {
        return PasteboardContent::Text(text.to_string());
    }
    let url_type = NSString::from_str("public.file-url");
    if let Some(data) = pb.dataForType(&url_type) {
        let bytes = data.to_vec();
        if let Ok(s) = String::from_utf8(bytes) {
            let trimmed = s.trim_end_matches('\0');
            if let Some(url) = NSURL::URLWithString(&NSString::from_str(trimmed))
                && let Some(path) = url.path()
            {
                return PasteboardContent::Files(vec![PathBuf::from(path.to_string())]);
            }
        }
    }
    let _ = NSArray::<NSData>::new();
    PasteboardContent::Empty
}
