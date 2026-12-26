//! macOS Vision：Live Text OCR（文字选择/复制/翻译）与主体对象抠取。
//!
//! 这两个调用都是同步且可能耗时数秒的，只在后台任务线程中执行。

use std::ptr::NonNull;

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_foundation::{CFRetained, CGRect};
use objc2_core_graphics::CGImage;
use objc2_core_image::{CIContext, CIImage};
use objc2_foundation::{NSArray, NSDictionary, NSString};
use objc2_vision::{
    VNGenerateForegroundInstanceMaskRequest, VNImageOption, VNImageRequestHandler,
    VNRecognizeTextRequest, VNRequest, VNRequestTextRecognitionLevel,
};

use crate::error::{PicasaError, Result};

#[derive(Debug, Clone)]
pub struct RecognizedLine {
    pub text: String,
    /// 归一化坐标（左下原点，0..1）
    pub bounding_box: CGRect,
    pub confidence: f32,
}

fn empty_options() -> Retained<NSDictionary<VNImageOption, AnyObject>> {
    NSDictionary::<VNImageOption, AnyObject>::from_slices::<NSString>(&[], &[])
}

/// 只挑选当前 revision 真正支持的语言；传入不支持的语言会让整个请求直接失败。
fn configure_languages(request: &VNRecognizeTextRequest) {
    let supported = match unsafe { request.supportedRecognitionLanguagesAndReturnError() } {
        Ok(list) => list,
        Err(_) => return, // 查询失败时保持系统默认语言，不让 OCR 整体失效
    };
    let codes: Vec<String> = supported.iter().map(|s| s.to_string()).collect();
    let wanted = ["zh-Hans", "zh-Hant", "en-US"];
    let mut langs: Vec<Retained<NSString>> = Vec::new();
    for want in wanted {
        let exact = codes.iter().find(|c| c.eq_ignore_ascii_case(want));
        let fallback = codes
            .iter()
            .find(|c| c.get(..2).is_some_and(|p| p == &want[..2]));
        if let Some(code) = exact.or(fallback) {
            langs.push(NSString::from_str(code));
        }
    }
    if langs.is_empty() {
        return;
    }
    let refs: Vec<&NSString> = langs.iter().map(|s| s.as_ref()).collect();
    request.setRecognitionLanguages(&NSArray::from_slice(&refs));
}

/// Live Text：识别图片上的文字及其位置。
pub fn recognize_text(image: &CGImage) -> Result<Vec<RecognizedLine>> {
    let request = VNRecognizeTextRequest::new();
    request.setRecognitionLevel(VNRequestTextRecognitionLevel::Accurate);
    request.setUsesLanguageCorrection(true);
    configure_languages(&request);

    let options = empty_options();
    let handler = unsafe {
        VNImageRequestHandler::initWithCGImage_options(
            VNImageRequestHandler::alloc(),
            image,
            &options,
        )
    };
    let requests = NSArray::from_slice(&[&*request as &VNRequest]);
    handler
        .performRequests_error(&requests)
        .map_err(|e| PicasaError::Vision(format!("文字识别失败：{e}")))?;

    let mut lines = Vec::new();
    if let Some(results) = request.results() {
        for obs in results.iter() {
            let candidates = obs.topCandidates(1);
            if let Some(top) = candidates.iter().next() {
                lines.push(RecognizedLine {
                    text: top.string().to_string(),
                    bounding_box: unsafe { obs.boundingBox() },
                    confidence: top.confidence(),
                });
            }
        }
    }
    Ok(lines)
}

/// 将所有识别文字合并为可复制文本。
pub fn recognized_text_plain(image: &CGImage) -> Result<String> {
    let lines = recognize_text(image)?;
    Ok(lines
        .into_iter()
        .map(|l| l.text)
        .collect::<Vec<_>>()
        .join("\n"))
}

/// 主体对象探测与抠取（macOS 14+）：返回带透明背景的 CGImage。
pub fn lift_subject(image: &CGImage) -> Result<CFRetained<CGImage>> {
    let request = unsafe { VNGenerateForegroundInstanceMaskRequest::new() };
    let options = empty_options();
    let handler = unsafe {
        VNImageRequestHandler::initWithCGImage_options(
            VNImageRequestHandler::alloc(),
            image,
            &options,
        )
    };
    let requests = NSArray::from_slice(&[&*request as &VNRequest]);
    handler
        .performRequests_error(&requests)
        .map_err(|e| PicasaError::Vision(format!("主体识别失败：{e}")))?;

    let results = unsafe { request.results() };
    let Some(results) = results else {
        return Err(PicasaError::Vision("未检测到主体对象".into()));
    };
    let Some(obs) = results.iter().next() else {
        return Err(PicasaError::Vision("未检测到主体对象".into()));
    };
    // allInstances 即「全部主体实例」（0 为背景），直接传给 Vision。
    // 裁剪到主体范围，与系统 Quick Look「拷贝对象」一致。
    let instances = unsafe { obs.allInstances() };
    let pixel_buffer = unsafe {
        obs.generateMaskedImageOfInstances_fromRequestHandler_croppedToInstancesExtent_error(
            &instances, &handler, true,
        )
    }
    .map_err(|e| PicasaError::Vision(format!("主体抠取失败：{e}")))?;

    let ci_image = unsafe { CIImage::imageWithCVPixelBuffer(&pixel_buffer) };
    let ci_ctx = unsafe { CIContext::context() };
    let extent = unsafe { ci_image.extent() };
    let cg = unsafe { ci_ctx.createCGImage_fromRect(&ci_image, extent) }
        .ok_or_else(|| PicasaError::Vision("主体图像转换失败".into()))?;
    let ptr = NonNull::new(Retained::into_raw(cg))
        .ok_or_else(|| PicasaError::Vision("主体图像转换失败".into()))?;
    Ok(unsafe { CFRetained::from_raw(ptr) })
}
