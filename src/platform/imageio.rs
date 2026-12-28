//! ImageIO / CoreGraphics 原生图像管线：30+ 格式解码、EXIF/IPTC、HDR、缩略图、导出与标签。

use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use crate::config::HdrMode;
use crate::domain::edit::{ExportFormat, ExportOptions};
use crate::domain::image_info::{ColorTag, ImageInfo};
use crate::error::{PicasaError, Result};
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFMutableData, CFMutableDictionary, CFNumber, CFRetained,
    CFString, CFType, CFURL, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGBitmapInfo, CGColorSpace, CGContext,
    CGDataConsumer, CGImage, CGImageAlphaInfo, CGImageComponentInfo, CGInterpolationQuality,
    kCGColorSpaceExtendedSRGB,
};
use objc2_foundation::{
    NSArray, NSData, NSNumber, NSString, NSURL, NSURLLabelNumberKey, NSURLTagNamesKey,
};
use objc2_image_io::{
    CGImageDestination, CGImageSource, kCGImageAuxiliaryDataTypeHDRGainMap,
    kCGImageAuxiliaryDataTypeISOGainMap, kCGImageDestinationLossyCompressionQuality,
    kCGImagePropertyDepth, kCGImagePropertyExifApertureValue, kCGImagePropertyExifColorSpace,
    kCGImagePropertyExifDateTimeOriginal, kCGImagePropertyExifExposureBiasValue,
    kCGImagePropertyExifExposureProgram, kCGImagePropertyExifExposureTime,
    kCGImagePropertyExifFNumber, kCGImagePropertyExifFlash, kCGImagePropertyExifFocalLenIn35mmFilm,
    kCGImagePropertyExifFocalLength, kCGImagePropertyExifISOSpeedRatings,
    kCGImagePropertyExifLensMake, kCGImagePropertyExifLensModel, kCGImagePropertyExifMeteringMode,
    kCGImagePropertyExifUserComment, kCGImagePropertyExifWhiteBalance, kCGImagePropertyFileSize,
    kCGImagePropertyGPSAltitude, kCGImagePropertyGPSAltitudeRef, kCGImagePropertyGPSLatitude,
    kCGImagePropertyGPSLatitudeRef, kCGImagePropertyGPSLongitude, kCGImagePropertyGPSLongitudeRef,
    kCGImagePropertyHasAlpha, kCGImagePropertyIPTCByline, kCGImagePropertyIPTCKeywords,
    kCGImagePropertyIPTCObjectName, kCGImagePropertyOrientation, kCGImagePropertyPixelHeight,
    kCGImagePropertyPixelWidth, kCGImagePropertyTIFFArtist, kCGImagePropertyTIFFDateTime,
    kCGImagePropertyTIFFDictionary, kCGImagePropertyTIFFMake, kCGImagePropertyTIFFModel,
    kCGImagePropertyTIFFOrientation, kCGImagePropertyTIFFResolutionUnit,
    kCGImagePropertyTIFFSoftware, kCGImagePropertyTIFFXResolution, kCGImagePropertyTIFFYResolution,
    kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailFromImageIfAbsent,
    kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceDecodeToHDR,
    kCGImageSourceShouldAllowFloat, kCGImageSourceThumbnailMaxPixelSize,
};

unsafe extern "C-unwind" {
    fn CGImageSourceCopyAuxiliaryDataInfoAtIndex(
        isrc: &CGImageSource,
        index: usize,
        auxiliary_image_data_type: &CFString,
    ) -> Option<NonNull<CFType>>;
}

/// 支持的 30+ 图片格式（含摄影 RAW、矢量、动图、PSD、AI、PDF、HDR）。
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "jpe", "jfif", "png", "webp", "bmp", "gif", "ico", "icns", "tif", "tiff",
    "heic", "heif", "avif", "jxl", "jp2", "svg", "svgz", "ai", "pdf", "psd", "psb", "sketch",
    "hdr", "exr", "tga", "dds", "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2",
    "raf", "orf", "rw2", "pef", "raw", "3fr", "mef", "mos", "mrw", "x3f", "erf", "kdc", "dcr",
    "pcx", "pgm", "pbm", "ppm", "xbm", "xpm", "wbmp", "emf", "wmf", "qtif",
];

pub fn is_supported_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| SUPPORTED_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// 文件夹浏览（集合/缩略图条/文件夹树）排除的格式：文档类或无法稳定生成缩略图的
/// 大型设计文件。单独打开这些文件仍可用 ImageIO 尝试解码。
const NON_BROWSABLE_EXTENSIONS: &[&str] = &["pdf", "ai", "psd", "psb", "sketch", "emf", "wmf"];

/// 可进入文件夹缩略图流与文件夹树的图片文件。
pub fn is_browsable_image(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    is_supported_image(path) && !NON_BROWSABLE_EXTENSIONS.contains(&ext.as_str())
}

/// 超过该像素总量的图片会额外生成降采样「显示代理」：
/// `CGContext` 每次重绘都会对整张原图做重采样，上亿像素的图单帧可达数秒，
/// 缩放、拖动时会把主线程卡死。
pub const DISPLAY_PROXY_THRESHOLD_PIXELS: u64 = 32_000_000;
/// 显示层：适配 Retina 全屏，同时保证整图绘制能在 20ms 内完成（约 25MB）。
const DISPLAY_TIER_MAX_SIDE: f64 = 5120.0;
const DISPLAY_TIER_MAX_PIXELS: f64 = 16_000_000.0;
/// 细节层：放大超过显示层分辨率后按需在后台生成（约 100MB）。
const DETAIL_TIER_MAX_SIDE: f64 = 10240.0;
const DETAIL_TIER_MAX_PIXELS: f64 = 32_000_000.0;

fn tier_max_pixel(width: usize, height: usize, max_side: f64, max_pixels: f64) -> usize {
    let pixels = (width.max(1) * height.max(1)) as f64;
    let long_side = width.max(height).max(1) as f64;
    let scale = (max_side / long_side)
        .min((max_pixels / pixels).sqrt())
        .min(1.0);
    ((long_side * scale).round() as usize).max(1)
}

/// 显示代理最大边长；图片低于阈值时返回 `None`，直接绘制原图即可。
pub fn display_proxy_max_pixel(width: usize, height: usize) -> Option<usize> {
    if width as u64 * height as u64 <= DISPLAY_PROXY_THRESHOLD_PIXELS {
        return None;
    }
    Some(tier_max_pixel(
        width,
        height,
        DISPLAY_TIER_MAX_SIDE,
        DISPLAY_TIER_MAX_PIXELS,
    ))
}

/// 细节代理最大边长；低于阈值或与显示层分辨率接近时返回 `None`。
pub fn detail_proxy_max_pixel(width: usize, height: usize) -> Option<usize> {
    if width as u64 * height as u64 <= DISPLAY_PROXY_THRESHOLD_PIXELS {
        return None;
    }
    let display = tier_max_pixel(
        width,
        height,
        DISPLAY_TIER_MAX_SIDE,
        DISPLAY_TIER_MAX_PIXELS,
    );
    let detail = tier_max_pixel(width, height, DETAIL_TIER_MAX_SIDE, DETAIL_TIER_MAX_PIXELS);
    (detail * 5 >= display * 6).then_some(detail)
}

#[derive(Debug)]
pub struct DecodedImage {
    /// 完整分辨率图像（导出、编辑、OCR、抠取主体等使用）。
    pub image: CFRetained<CGImage>,
    /// 屏幕显示用图像；超大图为其降采样代理，普通图与 `image` 是同一对象。
    pub display: CFRetained<CGImage>,
    /// 放大后使用的细节代理；按需在后台生成，生成前为 `None`。
    pub detail: Option<CFRetained<CGImage>>,
    /// 需要生成细节代理时的最大边长；`None` 表示原图分辨率足够。
    pub detail_px: Option<usize>,
    pub info: ImageInfo,
    pub frame_count: usize,
    pub animated: bool,
}

type CfMap = CFDictionary<CFType, CFType>;

fn cf_url(path: &Path) -> Result<CFRetained<CFURL>> {
    CFURL::from_file_path(path)
        .ok_or_else(|| PicasaError::ImageDecode(format!("无效路径：{}", path.display())))
}

fn as_array(raw: &CFArray) -> &CFArray<CFType> {
    unsafe { &*(raw as *const CFArray as *const CFArray<CFType>) }
}

fn options(pairs: &[(&CFString, &CFType)]) -> CFRetained<CFDictionary> {
    let keys: Vec<&CFType> = pairs.iter().map(|(k, _)| *k as &CFType).collect();
    let values: Vec<&CFType> = pairs.iter().map(|(_, v)| *v).collect();
    let dict = CFDictionary::<CFType, CFType>::from_slices(&keys, &values);
    unsafe { CFRetained::cast_unchecked(dict) }
}

/// 当前 HDR 处理模式（主线程写入，解码后台线程读取）。
static HDR_MODE: AtomicU8 = AtomicU8::new(HdrMode::Auto as u8);

pub fn set_hdr_mode(mode: HdrMode) {
    HDR_MODE.store(mode as u8, Ordering::Relaxed);
}

pub fn hdr_mode() -> HdrMode {
    match HDR_MODE.load(Ordering::Relaxed) {
        0 => HdrMode::Auto,
        1 => HdrMode::Always,
        _ => HdrMode::Never,
    }
}

/// ImageIO 的 HDR 解码选项：允许浮点像素，并让 ImageIO 合成 gain map 到 HDR。
/// Never 时返回 None，保持原有 SDR 解码路径。
fn hdr_decode_options() -> Option<CFRetained<CFDictionary>> {
    match hdr_mode() {
        HdrMode::Never => None,
        HdrMode::Auto | HdrMode::Always => {
            let yes = CFBoolean::new(true);
            Some(options(&[
                (unsafe { &kCGImageSourceShouldAllowFloat }, yes.as_ref()),
                (unsafe { &kCGImageSourceDecodeToHDR }, yes.as_ref()),
            ]))
        }
    }
}

/// 图像是否处于扩展动态范围（扩展色彩空间或浮点像素分量）。
pub fn is_extended_range(image: &CFRetained<CGImage>) -> bool {
    CGImage::color_space(Some(image)).is_some_and(|s| s.uses_extended_range())
        || CGImage::bitmap_info(Some(image)).contains(CGBitmapInfo(CGImageComponentInfo::Float.0))
}

/// 创建与动态范围匹配的位图上下文：HDR 走 32-bit 浮点 + 扩展范围 sRGB，
/// 保留 >1.0 的高光；SDR 沿用 8-bit DeviceRGB 上下文。
fn bitmap_context(width: usize, height: usize, hdr: bool) -> Option<CFRetained<CGContext>> {
    let (space, bpc, bpr, info) = if hdr {
        // CGColorSpaceCreateExtended 对 DeviceRGB 在部分 macOS 版本返回空，
        // 按名称创建扩展范围 sRGB 更可靠。
        let space = CGColorSpace::with_name(Some(unsafe { &kCGColorSpaceExtendedSRGB }))
            .or_else(|| CGColorSpace::new_device_rgb()?.extended())?;
        let info = CGImageAlphaInfo::PremultipliedLast.0 | CGImageComponentInfo::Float.0;
        (space, 32, width.max(1) * 16, info)
    } else {
        (
            CGColorSpace::new_device_rgb()?,
            8,
            width.max(1) * 4,
            CGImageAlphaInfo::PremultipliedLast.0,
        )
    };
    unsafe {
        CGBitmapContextCreate(
            std::ptr::null_mut(),
            width.max(1),
            height.max(1),
            bpc,
            bpr,
            Some(&space),
            info,
        )
    }
}

fn get_str(dict: &CfMap, key: &CFString) -> Option<String> {
    dict.get(key)
        .and_then(|v| v.downcast::<CFString>().ok())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
}

fn get_f64(dict: &CfMap, key: &CFString) -> Option<f64> {
    dict.get(key)
        .and_then(|v| v.downcast::<CFNumber>().ok())
        .and_then(|n| n.as_cgfloat())
}

fn get_bool(dict: &CfMap, key: &CFString) -> Option<bool> {
    dict.get(key)
        .and_then(|v| v.downcast::<CFBoolean>().ok())
        .map(|b| b.as_bool())
}

fn get_vec_f64(dict: &CfMap, key: &CFString) -> Option<Vec<f64>> {
    let array = dict.get(key)?.downcast::<CFArray>().ok()?;
    let array = as_array(&array);
    let mut out = Vec::new();
    for i in 0..array.len() {
        if let Some(v) = array.get(i)
            && let Ok(num) = v.downcast::<CFNumber>()
            && let Some(f) = num.as_cgfloat()
        {
            out.push(f);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn get_vec_str(dict: &CfMap, key: &CFString) -> Vec<String> {
    let Some(array) = dict.get(key).and_then(|v| v.downcast::<CFArray>().ok()) else {
        return Vec::new();
    };
    let array = as_array(&array);
    (0..array.len())
        .filter_map(|i| {
            array
                .get(i)
                .and_then(|v| v.downcast::<CFString>().ok())
                .map(|s| s.to_string())
        })
        .collect()
}

fn get_map(dict: &CfMap, key: &str) -> Option<CFRetained<CfMap>> {
    let value = dict.get(&CFString::from_str(key))?;
    let raw = value.downcast::<CFDictionary>().ok()?;
    Some(unsafe { CFRetained::cast_unchecked(raw) })
}

/// 读取图片方向（1..=8，EXIF 约定）；优先顶层 Orientation，回退 TIFF。
fn orientation_from_props(props: &CfMap) -> u8 {
    get_f64(props, unsafe { &kCGImagePropertyOrientation })
        .or_else(|| get_f64(props, unsafe { &kCGImagePropertyTIFFOrientation }))
        .map(|v| v.round() as i32)
        .filter(|v| (1..=8).contains(v))
        .map(|v| v as u8)
        .unwrap_or(1)
}

/// 从 ImageIO 解码器读取指定索引的方向（不触发像素解码）。
fn source_orientation(source: &CGImageSource, index: usize) -> u8 {
    let Some(props) = (unsafe { source.properties_at_index(index, None) }) else {
        return 1;
    };
    let props: CFRetained<CfMap> = unsafe { CFRetained::cast_unchecked(props) };
    orientation_from_props(&props)
}

fn parse_exif_date(s: &str) -> Option<f64> {
    let bytes = s.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let year: i32 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    let hour: u32 = s.get(11..13)?.parse().ok()?;
    let min: u32 = s.get(14..16)?.parse().ok()?;
    let sec: u32 = s.get(17..19)?.parse().ok()?;
    let days = days_from_civil(year, month, day);
    Some((days as f64) * 86400.0 + (hour as f64) * 3600.0 + (min as f64) * 60.0 + sec as f64)
}

fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = m as i64 + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// 读取图像元信息（EXIF / IPTC / TIFF / GPS / HDR / 标签）。
pub fn read_metadata(path: &Path) -> Result<ImageInfo> {
    let url = cf_url(path)?;
    let source = unsafe { CGImageSource::with_url(&url, None) }
        .ok_or_else(|| PicasaError::ImageDecode(format!("无法读取：{}", path.display())))?;
    let count = unsafe { source.count() };
    let props = unsafe { source.properties_at_index(0, None) }
        .ok_or_else(|| PicasaError::ImageDecode("无法读取图像属性".into()))?;
    let props: CFRetained<CfMap> = unsafe { CFRetained::cast_unchecked(props) };

    let mut info = ImageInfo {
        path: path.to_path_buf(),
        format: path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_uppercase())
            .unwrap_or_default(),
        pixel_width: get_f64(&props, unsafe { &kCGImagePropertyPixelWidth }).unwrap_or(0.0) as u32,
        pixel_height: get_f64(&props, unsafe { &kCGImagePropertyPixelHeight }).unwrap_or(0.0)
            as u32,
        file_size: get_f64(&props, unsafe { &kCGImagePropertyFileSize }).unwrap_or(0.0) as u64,
        has_alpha: get_bool(&props, unsafe { &kCGImagePropertyHasAlpha }).unwrap_or(false),
        animated: count > 1,
        color_tag: read_color_tag(path),
        finder_tags: read_custom_tags(path),
        orientation: orientation_from_props(&props),
        depth: get_f64(&props, unsafe { &kCGImagePropertyDepth }).map(|v| v as u32),
        ..Default::default()
    };

    if let Ok(meta) = std::fs::metadata(path) {
        if let Some(created) = meta
            .created()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        {
            info.created = Some(created.as_secs_f64());
        }
        if let Some(modified) = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        {
            info.modified = Some(modified.as_secs_f64());
        }
        if info.file_size == 0 {
            info.file_size = meta.len();
        }
    }

    let mut x_res = 300.0;
    let mut y_res = 300.0;
    let res_unit = get_f64(&props, unsafe { &kCGImagePropertyTIFFResolutionUnit }).unwrap_or(2.0);
    if let (Some(x), Some(y)) = (
        get_f64(&props, unsafe { &kCGImagePropertyTIFFXResolution }),
        get_f64(&props, unsafe { &kCGImagePropertyTIFFYResolution }),
    ) && x > 0.0
        && y > 0.0
    {
        x_res = x;
        y_res = y;
        if res_unit == 2.0 {
            x_res *= 2.54;
            y_res *= 2.54;
        }
    }
    info.dpi = Some((x_res, y_res));
    info.camera_make = get_str(&props, unsafe { &kCGImagePropertyTIFFMake });
    info.camera_model = get_str(&props, unsafe { &kCGImagePropertyTIFFModel });

    let exif = get_map(&props, "Exif");
    let tiff = get_map(&props, "TIFF");
    let iptc = get_map(&props, "IPTC");
    let gps = get_map(&props, "GPS");

    if let Some(tiff) = tiff.as_ref() {
        info.camera_make = info
            .camera_make
            .or_else(|| get_str(tiff, unsafe { &kCGImagePropertyTIFFMake }));
        info.camera_model = info
            .camera_model
            .or_else(|| get_str(tiff, unsafe { &kCGImagePropertyTIFFModel }));
        if info.taken.is_none() {
            info.taken = get_str(tiff, unsafe { &kCGImagePropertyTIFFDateTime })
                .and_then(|s| parse_exif_date(&s));
        }
        info.software = get_str(tiff, unsafe { &kCGImagePropertyTIFFSoftware });
        if info.author.is_none() {
            info.author = get_str(tiff, unsafe { &kCGImagePropertyTIFFArtist });
        }
    }

    if let Some(exif) = exif.as_ref() {
        info.camera_make = info
            .camera_make
            .or_else(|| get_str(exif, &CFString::from_static_str("BodyMake")));
        info.camera_model = info
            .camera_model
            .or_else(|| get_str(exif, &CFString::from_static_str("BodyModel")));
        info.lens_make = get_str(exif, unsafe { &kCGImagePropertyExifLensMake });
        info.lens_model = get_str(exif, unsafe { &kCGImagePropertyExifLensModel });
        info.iso = get_vec_f64(exif, unsafe { &kCGImagePropertyExifISOSpeedRatings })
            .and_then(|v| v.first().copied())
            .map(|v| v as u32);
        info.aperture = get_f64(exif, unsafe { &kCGImagePropertyExifFNumber })
            .or_else(|| get_f64(exif, unsafe { &kCGImagePropertyExifApertureValue }));
        info.exposure_time = get_f64(exif, unsafe { &kCGImagePropertyExifExposureTime });
        info.focal_length = get_f64(exif, unsafe { &kCGImagePropertyExifFocalLength });
        info.focal_length_35mm = get_f64(exif, unsafe { &kCGImagePropertyExifFocalLenIn35mmFilm });
        info.exposure_bias = get_f64(exif, unsafe { &kCGImagePropertyExifExposureBiasValue });
        info.exposure_program =
            get_f64(exif, unsafe { &kCGImagePropertyExifExposureProgram }).map(|v| v as u32);
        info.metering_mode =
            get_f64(exif, unsafe { &kCGImagePropertyExifMeteringMode }).map(|v| v as u32);
        info.flash = get_f64(exif, unsafe { &kCGImagePropertyExifFlash }).map(|v| v as u32);
        info.white_balance =
            get_f64(exif, unsafe { &kCGImagePropertyExifWhiteBalance }).map(|v| v as u32);
        info.color_space =
            get_f64(exif, unsafe { &kCGImagePropertyExifColorSpace }).map(|v| {
                match v.round() as i32 {
                    1 => "sRGB".into(),
                    2 => "Adobe RGB".into(),
                    65535 => "未校准".into(),
                    other => format!("EXIF 色彩空间 {other}"),
                }
            });
        info.description = get_str(exif, unsafe { &kCGImagePropertyExifUserComment });
        if info.taken.is_none() {
            info.taken = get_str(exif, unsafe { &kCGImagePropertyExifDateTimeOriginal })
                .and_then(|s| parse_exif_date(&s));
        }
    }

    if let Some(iptc) = iptc.as_ref() {
        info.title = get_str(iptc, unsafe { &kCGImagePropertyIPTCObjectName });
        info.author = get_str(iptc, unsafe { &kCGImagePropertyIPTCByline });
        info.copyright = get_str(iptc, &CFString::from_static_str("Copyright"));
        info.keywords = get_vec_str(iptc, unsafe { &kCGImagePropertyIPTCKeywords });
    }

    if let Some(gps) = gps.as_ref() {
        let lat = get_f64(gps, unsafe { &kCGImagePropertyGPSLatitude });
        let lon = get_f64(gps, unsafe { &kCGImagePropertyGPSLongitude });
        let lat_ref = get_str(gps, unsafe { &kCGImagePropertyGPSLatitudeRef });
        let lon_ref = get_str(gps, unsafe { &kCGImagePropertyGPSLongitudeRef });
        let alt = get_f64(gps, unsafe { &kCGImagePropertyGPSAltitude }).map(|a| {
            if get_f64(gps, unsafe { &kCGImagePropertyGPSAltitudeRef })
                .map(|v| v.round() as i32)
                .unwrap_or(0)
                == 1
            {
                -a
            } else {
                a
            }
        });
        if let (Some(mut la), Some(mut lo)) = (lat, lon) {
            if lat_ref.as_deref() == Some("S") {
                la = -la;
            }
            if lon_ref.as_deref() == Some("W") {
                lo = -lo;
            }
            info.gps = Some((la, lo, alt));
        }
    }

    // 方向 5..=8 表示需旋转 90°：显示尺寸与原始像素尺寸的宽高互换；
    // HEIC/iPhone 照片的 Orientation 常只出现在顶层属性里（TIFF 字典里没有）。
    if (5..=8).contains(&info.orientation) {
        std::mem::swap(&mut info.pixel_width, &mut info.pixel_height);
    }

    info.hdr = unsafe {
        CGImageSourceCopyAuxiliaryDataInfoAtIndex(&source, 0, unsafe {
            &kCGImageAuxiliaryDataTypeHDRGainMap
        })
        .is_some()
            || CGImageSourceCopyAuxiliaryDataInfoAtIndex(&source, 0, unsafe {
                &kCGImageAuxiliaryDataTypeISOGainMap
            })
            .is_some()
    };

    Ok(info)
}

/// 解码完整图像（ImageIO 原生支持 RAW / HEIC / PSD / SVG / PDF 等）。
pub fn load_image(path: &Path) -> Result<DecodedImage> {
    let url = cf_url(path)?;
    let source = unsafe { CGImageSource::with_url(&url, None) }
        .ok_or_else(|| PicasaError::ImageDecode(format!("无法打开：{}", path.display())))?;
    let count = unsafe { source.count() };
    if count == 0 {
        return Err(PicasaError::ImageDecode(format!(
            "无可用图像帧：{}",
            path.display()
        )));
    }
    let hdr_requested = hdr_mode() != HdrMode::Never;
    let decode_oriented = |hdr: bool| -> Option<CFRetained<CGImage>> {
        let opts = if hdr { hdr_decode_options() } else { None };
        let raw = unsafe { source.image_at_index(0, opts.as_deref()) }?;
        // CGImageSource 返回的是传感器原始像素，不会应用 EXIF/HEIC 方向；
        // 方向非 1 时走全尺寸缩略图路径一次性转正，避免显示被旋转 90° 或宽高错位。
        if source_orientation(&source, 0) != 1 {
            let (rw, rh) = image_size(&raw);
            thumbnail_from_source_opts(&source, rw.max(rh), false, hdr).or(Some(raw))
        } else {
            Some(raw)
        }
    };
    let image = decode_oriented(hdr_requested)
        .ok_or_else(|| PicasaError::ImageDecode(format!("解码失败：{}", path.display())))?;
    let info = read_metadata(path)?;
    // Auto 模式：仅当图像确实含 HDR 数据（gain map 或扩展色彩空间/浮点像素）时保留 HDR 解码；
    // 普通 SDR 图回退到 8-bit 路径，避免无谓的浮点开销与色彩偏移。
    let is_hdr = is_extended_range(&image) || info.hdr;
    let use_hdr = hdr_requested && (hdr_mode() == HdrMode::Always || is_hdr);
    let image = if !use_hdr && hdr_requested {
        decode_oriented(false).unwrap_or(image)
    } else {
        image
    };
    let (width, height) = image_size(&image);
    let (display, detail_px) = match display_proxy_max_pixel(width, height) {
        Some(max_px) => match thumbnail_from_source_opts(&source, max_px, false, use_hdr) {
            Some(proxy) => (proxy, detail_proxy_max_pixel(width, height)),
            None => (image.clone(), None),
        },
        None => (image.clone(), None),
    };
    Ok(DecodedImage {
        image,
        display,
        detail: None,
        detail_px,
        info,
        frame_count: count,
        animated: count > 1,
    })
}

fn thumbnail_from_source_opts(
    source: &CGImageSource,
    max_pixel: usize,
    prefer_embedded: bool,
    hdr: bool,
) -> Option<CFRetained<CGImage>> {
    let max_num = CFNumber::new_isize(max_pixel as isize);
    let yes = CFBoolean::new(true);
    let mut pairs: Vec<(&CFString, &CFType)> = vec![
        (
            unsafe { &kCGImageSourceCreateThumbnailFromImageIfAbsent },
            yes.as_ref(),
        ),
        (
            unsafe { &kCGImageSourceThumbnailMaxPixelSize },
            max_num.as_ref(),
        ),
        // 缩略图应用 EXIF/HEIC 方向，栅格与缩略图栏不再出现横竖颠倒
        (
            unsafe { &kCGImageSourceCreateThumbnailWithTransform },
            yes.as_ref(),
        ),
    ];
    // 缩略图栏优先使用图片内嵌的 EXIF/HEIF 缩略图（通常 10ms 级）；
    // 细节代理/显示代理必须从原图完整解码，否则会拿到内嵌的小缩略图导致放大模糊。
    if !prefer_embedded {
        pairs.push((
            unsafe { &kCGImageSourceCreateThumbnailFromImageAlways },
            yes.as_ref(),
        ));
        if hdr {
            pairs.push((unsafe { &kCGImageSourceShouldAllowFloat }, yes.as_ref()));
            pairs.push((unsafe { &kCGImageSourceDecodeToHDR }, yes.as_ref()));
        }
    }
    let opts = options(&pairs);
    unsafe { source.thumbnail_at_index(0, Some(&opts)) }
}

fn thumbnail_from_source(source: &CGImageSource, max_pixel: usize) -> Option<CFRetained<CGImage>> {
    thumbnail_from_source_opts(source, max_pixel, false, hdr_mode() != HdrMode::Never)
}

/// 快速缩略图路径：优先读取图片内嵌缩略图，没有内嵌时才从原图生成。
fn fast_thumbnail_from_source(
    source: &CGImageSource,
    max_pixel: usize,
) -> Option<CFRetained<CGImage>> {
    thumbnail_from_source_opts(source, max_pixel, true, false)
}

/// 将任意 CGImage 降采样到指定最大边长（可后台线程执行）；失败时返回原图引用。
pub fn downsample_image(image: &CFRetained<CGImage>, max_px: usize) -> CFRetained<CGImage> {
    let (width, height) = image_size(image);
    let long_side = width.max(height).max(1) as f64;
    let scale = (max_px as f64 / long_side).min(1.0);
    if scale >= 0.999 {
        return image.clone();
    }
    let out_w = ((width as f64 * scale).round() as usize).max(1);
    let out_h = ((height as f64 * scale).round() as usize).max(1);
    let hdr = is_extended_range(image) || hdr_mode() == HdrMode::Always;
    let Some(ctx) = bitmap_context(out_w, out_h, hdr) else {
        return image.clone();
    };
    unsafe {
        CGContext::set_interpolation_quality(Some(&ctx), CGInterpolationQuality::High);
        CGContext::draw_image(
            Some(&ctx),
            CGRect::new(
                CGPoint::new(0.0, 0.0),
                CGSize::new(out_w as f64, out_h as f64),
            ),
            Some(image),
        );
        CGBitmapContextCreateImage(Some(&ctx)).unwrap_or_else(|| image.clone())
    }
}

/// 为已解码图像重建显示代理（编辑后调用）；未超过阈值直接共享引用。
pub fn display_for_image(image: &CFRetained<CGImage>) -> CFRetained<CGImage> {
    let (width, height) = image_size(image);
    match display_proxy_max_pixel(width, height) {
        Some(max_px) => downsample_image(image, max_px),
        None => image.clone(),
    }
}

/// 生成缩略图栏使用的缩略图：优先利用图片内嵌缩略图，加载速度最快。
pub fn load_thumbnail(path: &Path, max_pixel: usize) -> Result<CFRetained<CGImage>> {
    let url = cf_url(path)?;
    let source = unsafe { CGImageSource::with_url(&url, None) }
        .ok_or_else(|| PicasaError::ImageDecode(format!("无法打开：{}", path.display())))?;
    fast_thumbnail_from_source(&source, max_pixel)
        .or_else(|| thumbnail_from_source(&source, max_pixel))
        .ok_or_else(|| PicasaError::ImageDecode("缩略图生成失败".into()))
}

/// 为放大后的细节层按指定分辨率重新从原图解码（不能使用内嵌小缩略图）。
pub fn load_detail_proxy(path: &Path, max_pixel: usize) -> Result<CFRetained<CGImage>> {
    let url = cf_url(path)?;
    let source = unsafe { CGImageSource::with_url(&url, None) }
        .ok_or_else(|| PicasaError::ImageDecode(format!("无法打开：{}", path.display())))?;
    thumbnail_from_source(&source, max_pixel)
        .ok_or_else(|| PicasaError::ImageDecode("细节代理生成失败".into()))
}

/// 后台生成全分辨率位图（超大图放大到原像素级别时使用）。
///
/// ImageIO 的懒解码 `CGImage` 每次裁剪区域都会重新解码整图（2.75 亿像素实测约 1.6s）；
/// 通过全尺寸缩略图路径解码一次后，区域裁剪与渲染降到几十毫秒，可支撑平移时的高清补丁更新。
/// 耗时（实测约 7.5s）与内存（数百 MB）都在后台线程完成，只在需要更高清晰度时按需触发。
pub fn load_full_resolution_bitmap(path: &Path, long_side: usize) -> Result<CFRetained<CGImage>> {
    let url = cf_url(path)?;
    let source = unsafe { CGImageSource::with_url(&url, None) }
        .ok_or_else(|| PicasaError::ImageDecode(format!("无法打开：{}", path.display())))?;
    thumbnail_from_source(&source, long_side.max(1))
        .ok_or_else(|| PicasaError::ImageDecode("全尺寸位图生成失败".into()))
}

/// 从全分辨率位图裁出原图区域 `source`（左上原点像素坐标），并渲染为 `out_w x out_h`
/// 的独立位图（后台线程执行）。用于放大后按屏幕像素 1:1 绘制视口区域。
pub fn render_viewport_patch(
    full: &CFRetained<CGImage>,
    source: (f64, f64, f64, f64),
    out_w: usize,
    out_h: usize,
) -> Option<CFRetained<CGImage>> {
    let (fw, fh) = image_size(full);
    let (fw, fh) = (fw as f64, fh as f64);
    let x = source.0.clamp(0.0, fw);
    let y = source.1.clamp(0.0, fh);
    let w = source.2.min(fw - x);
    let h = source.3.min(fh - y);
    if w < 0.5 || h < 0.5 {
        return None;
    }
    let out_w = out_w.max(1);
    let out_h = out_h.max(1);
    let hdr = is_extended_range(full) || hdr_mode() == HdrMode::Always;
    let ctx = bitmap_context(out_w, out_h, hdr)?;
    // 不用 CGImageCreateWithImageInRect：浮点/扩展范围子图的绘制在 CoreGraphics 上可能失败，
    // 直接通过目标矩形变换把原图的指定区域绘制到输出上下文，SDR 与 HDR 都稳定。
    let scale_x = out_w as f64 / w;
    let scale_y = out_h as f64 / h;
    // source 是左上原点像素坐标，CoreGraphics 的绘制矩形使用左下原点。
    let cg_y = fh - y - h;
    let draw_rect = CGRect::new(
        CGPoint::new(-x * scale_x, -cg_y * scale_y),
        CGSize::new(fw * scale_x, fh * scale_y),
    );
    unsafe {
        CGContext::set_interpolation_quality(Some(&ctx), CGInterpolationQuality::High);
        CGContext::draw_image(Some(&ctx), draw_rect, Some(full));
        CGBitmapContextCreateImage(Some(&ctx))
    }
}

/// 从源文件复制元数据属性字典用于导出，返回可写副本；同时把方向校正为 1
/// （导出的像素来自已转正/已编辑的 `CGImage`）并清理过期的尺寸/文件大小字段。
fn export_metadata_properties(
    source_path: Option<&Path>,
) -> Option<CFRetained<CFMutableDictionary<CFType, CFType>>> {
    let src = source_path?;
    let src_url = cf_url(src).ok()?;
    let src_source = unsafe { CGImageSource::with_url(&src_url, None) }?;
    let raw = unsafe { src_source.properties_at_index(0, None) }?;
    let raw: CFRetained<CfMap> = unsafe { CFRetained::cast_unchecked(raw) };
    let copy = unsafe { CFMutableDictionary::new_copy(None, 0, Some(raw.as_ref())) }?;
    let props: CFRetained<CFMutableDictionary<CFType, CFType>> =
        unsafe { CFRetained::cast_unchecked(copy) };
    let one = CFNumber::new_i32(1);
    let orientation_key: &CFString = unsafe { &kCGImagePropertyOrientation };
    props.set(orientation_key.as_ref(), one.as_ref());
    // TIFF 子字典里通常也带 Orientation，单独复制并改为 1。
    if let Some(tiff) = get_map(&raw, "{TIFF}")
        && let Some(tiff_copy) =
            unsafe { CFMutableDictionary::new_copy(None, 0, Some(tiff.as_ref())) }
    {
        let tiff_mut: CFRetained<CFMutableDictionary<CFType, CFType>> =
            unsafe { CFRetained::cast_unchecked(tiff_copy) };
        let tiff_orientation_key: &CFString = unsafe { &kCGImagePropertyTIFFOrientation };
        tiff_mut.set(tiff_orientation_key.as_ref(), one.as_ref());
        let tiff_key: &CFString = unsafe { &kCGImagePropertyTIFFDictionary };
        props.set(tiff_key.as_ref(), tiff_mut.as_ref());
    }
    for key in [
        unsafe { &kCGImagePropertyPixelWidth },
        unsafe { &kCGImagePropertyPixelHeight },
        unsafe { &kCGImagePropertyDepth },
        unsafe { &kCGImagePropertyFileSize },
        unsafe { &kCGImagePropertyHasAlpha },
    ] {
        props.remove(key.as_ref());
    }
    Some(props)
}

/// 导出为 JPG / PNG，可选去除 EXIF 等元信息。
/// 始终编码传入的 `image`（即当前显示/编辑后的结果），源文件只用于复制元数据。
pub fn export_image(
    image: &CGImage,
    dest: &Path,
    opts: &ExportOptions,
    source_path: Option<&Path>,
) -> Result<()> {
    let url = cf_url(dest)?;
    let type_id = match opts.format {
        ExportFormat::Jpg => "public.jpeg",
        ExportFormat::Png => "public.png",
        ExportFormat::Original => source_path
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .and_then(ut_type_for_extension)
            .unwrap_or("public.png"),
    };
    let dest_type = CFString::from_static_str(type_id);
    let quality = CFNumber::new_f64(opts.quality);
    let quality_key: &CFString = unsafe { &kCGImageDestinationLossyCompressionQuality };
    // 先读取元数据再创建目标：覆盖保存（dest == source）时不会先截断源文件。
    let preserved = if opts.strip_metadata {
        None
    } else {
        export_metadata_properties(source_path)
    };
    let dest_obj = unsafe { CGImageDestination::with_url(&url, &dest_type, 1, None) }
        .ok_or_else(|| PicasaError::Edit(format!("无法创建导出目标：{}", dest.display())))?;
    match preserved {
        Some(props) => {
            props.set(quality_key.as_ref(), quality.as_ref());
            unsafe { dest_obj.add_image(image, Some(props.as_opaque())) };
        }
        None => {
            let props = options(&[(
                unsafe { &kCGImageDestinationLossyCompressionQuality },
                quality.as_ref(),
            )]);
            unsafe { dest_obj.add_image(image, Some(&props)) };
        }
    }
    if !unsafe { dest_obj.finalize() } {
        return Err(PicasaError::Edit("图像导出失败".into()));
    }
    Ok(())
}

/// 将图像（通常是懒解码的裁剪子图）一次性渲染为独立的 RGBA 位图，
/// 供后台线程预先生成编辑结果，后续导出与高清补丁无需再次解码源文件。
pub fn materialize_image(image: &CFRetained<CGImage>) -> CFRetained<CGImage> {
    let (width, height) = image_size(image);
    let (w, h) = (width.max(1), height.max(1));
    let hdr = is_extended_range(image) || hdr_mode() == HdrMode::Always;
    let Some(ctx) = bitmap_context(w, h, hdr) else {
        return image.clone();
    };
    unsafe {
        CGContext::set_interpolation_quality(Some(&ctx), CGInterpolationQuality::None);
        CGContext::draw_image(
            Some(&ctx),
            CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64)),
            Some(image),
        );
        CGBitmapContextCreateImage(Some(&ctx)).unwrap_or_else(|| image.clone())
    }
}

/// 按图片像素坐标（左上原点）裁剪出子图；直接复用原 `CGImage`，不立即解码像素。
pub fn crop_subimage(
    image: &CFRetained<CGImage>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Option<CFRetained<CGImage>> {
    let (iw, ih) = image_size(image);
    let x = x.round().clamp(0.0, (iw.saturating_sub(1)) as f64);
    let y = y.round().clamp(0.0, (ih.saturating_sub(1)) as f64);
    let w = w.round().clamp(1.0, (iw as f64 - x).max(1.0));
    let h = h.round().clamp(1.0, (ih as f64 - y).max(1.0));
    let rect = CGRect::new(CGPoint::new(x, y), CGSize::new(w, h));
    unsafe { CGImage::with_image_in_rect(Some(image), rect) }
}

fn ut_type_for_extension(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "jpe" => Some("public.jpeg"),
        "png" => Some("public.png"),
        _ => None,
    }
}

/// 将文本渲染为位图（贴图/钉图的「文本转图片」，支持字体、字号、页边距与最大宽度）。
pub fn render_text_to_image(
    text: &str,
    font_name: &str,
    font_size: f64,
    margin: f64,
    max_width: f64,
) -> Result<CFRetained<CGImage>> {
    use objc2_app_kit::{
        NSFont, NSFontAttributeName, NSGraphicsContext, NSImage, NSStringDrawing,
        NSStringDrawingOptions, NSStringNSExtendedStringDrawing,
    };
    use objc2_foundation::{NSDictionary, NSRect};

    let font = NSFont::fontWithName_size(&NSString::from_str(font_name), font_size)
        .unwrap_or_else(|| NSFont::systemFontOfSize(font_size));
    let key: &'static objc2_foundation::NSAttributedStringKey = unsafe { NSFontAttributeName };
    let attrs = NSDictionary::from_slices(&[key], &[&*font as &objc2::runtime::AnyObject]);
    let line_height = (font_size * 1.45).max(12.0);
    let max_content_width = (max_width - margin * 2.0).max(32.0);
    let lines: Vec<&str> = text.lines().collect();
    let mut width = 0.0f64;
    for line in &lines {
        let line_ns = NSString::from_str(line);
        let b = unsafe {
            line_ns.boundingRectWithSize_options_attributes_context(
                objc2_foundation::NSSize::new(max_content_width, line_height * 2.0),
                NSStringDrawingOptions::UsesLineFragmentOrigin,
                Some(&attrs),
                None,
            )
        };
        width = width.max(b.size.width);
    }
    let canvas_w = (width + margin * 2.0).min(max_width).max(48.0);
    let canvas_h = (lines.len().max(1) as f64 * line_height + margin * 2.0).max(48.0);

    let image = NSImage::initWithSize(
        NSImage::alloc(),
        objc2_foundation::NSSize::new(canvas_w, canvas_h),
    );
    #[allow(deprecated)]
    image.lockFocusFlipped(true);
    unsafe {
        let ctx = NSGraphicsContext::currentContext()
            .ok_or_else(|| PicasaError::Edit("无法获取图形上下文".into()))?;
        let cg = ctx.CGContext();
        CGContext::set_fill_color(Some(&cg), [1.0, 1.0, 1.0, 1.0].as_ptr());
        CGContext::fill_rect(
            Some(&cg),
            CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(canvas_w, canvas_h)),
        );
        for (i, line) in lines.iter().enumerate() {
            let line_ns = NSString::from_str(line);
            line_ns.drawInRect_withAttributes(
                NSRect::new(
                    objc2_foundation::NSPoint::new(margin, margin + i as f64 * line_height),
                    objc2_foundation::NSSize::new(max_content_width, line_height),
                ),
                Some(&attrs),
            );
        }
    }
    #[allow(deprecated)]
    image.unlockFocus();
    let cg_image =
        unsafe { image.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None) }
            .ok_or_else(|| PicasaError::Edit("文本渲染失败".into()))?;
    let ptr = NonNull::new(Retained::into_raw(cg_image))
        .ok_or_else(|| PicasaError::Edit("文本渲染返回空图像".into()))?;
    Ok(unsafe { CFRetained::from_raw(ptr) })
}

fn ns_url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath_relativeToURL(&NSString::from_str(&path.to_string_lossy()), None)
}

/// 系统标签编号（`NSURLLabelNumberKey`）到应用内 ColorTag 的映射。
///
/// macOS 的原生标签编号固定为：1 灰、2 绿、3 紫、4 蓝、5 黄、6 红、7 橙。
/// 注意这与 `ColorTag::code()` 的 UI 顺序不同，内部统一通过这两个函数转换。
pub fn color_tag_from_label_number(n: usize) -> ColorTag {
    match n {
        1 => ColorTag::Gray,
        2 => ColorTag::Green,
        3 => ColorTag::Purple,
        4 => ColorTag::Blue,
        5 => ColorTag::Yellow,
        6 => ColorTag::Red,
        7 => ColorTag::Orange,
        _ => ColorTag::None,
    }
}

/// ColorTag 到 Finder 原生标签编号的映射。
pub fn label_number_for_color_tag(tag: ColorTag) -> usize {
    match tag {
        ColorTag::None => 0,
        ColorTag::Gray => 1,
        ColorTag::Green => 2,
        ColorTag::Purple => 3,
        ColorTag::Blue => 4,
        ColorTag::Yellow => 5,
        ColorTag::Red => 6,
        ColorTag::Orange => 7,
    }
}

fn standard_color_tag_name(name: &str) -> Option<ColorTag> {
    match name.trim().to_ascii_lowercase().as_str() {
        "red" | "红色" | "紅色" => Some(ColorTag::Red),
        "orange" | "橙色" => Some(ColorTag::Orange),
        "yellow" | "黄色" | "黃色" => Some(ColorTag::Yellow),
        "green" | "绿色" | "綠色" => Some(ColorTag::Green),
        "blue" | "蓝色" | "藍色" => Some(ColorTag::Blue),
        "purple" | "紫色" => Some(ColorTag::Purple),
        "gray" | "grey" | "灰色" => Some(ColorTag::Gray),
        _ => None,
    }
}

/// 读取系统标签：直接取 `NSURLLabelNumberKey`，
/// 与系统标签颜色完全一致（`NSURLTagNamesKey` 只用于读取自定义标签名）。
pub fn read_color_tag(path: &Path) -> ColorTag {
    let url = ns_url(path);
    let keys: Retained<NSArray<objc2_foundation::NSURLResourceKey>> =
        NSArray::from_slice(&[unsafe { &NSURLLabelNumberKey }]);
    let Ok(values) = url.resourceValuesForKeys_error(&keys) else {
        return ColorTag::None;
    };
    let Some(num) = values.objectForKey(unsafe { &NSURLLabelNumberKey }) else {
        return ColorTag::None;
    };
    let n = num
        .downcast_ref::<NSNumber>()
        .map(|v| v.integerValue())
        .unwrap_or(0);
    if n < 0 {
        ColorTag::None
    } else {
        color_tag_from_label_number(n as usize)
    }
}

/// 读取文件中由用户添加的自定义标签名（排除标准标签名）。
pub fn read_custom_tags(path: &Path) -> Vec<String> {
    let url = ns_url(path);
    let keys: Retained<NSArray<objc2_foundation::NSURLResourceKey>> =
        NSArray::from_slice(&[unsafe { &NSURLTagNamesKey }]);
    let Ok(values) = url.resourceValuesForKeys_error(&keys) else {
        return Vec::new();
    };
    let Some(any_tags) = values.objectForKey(unsafe { &NSURLTagNamesKey }) else {
        return Vec::new();
    };
    let Some(tags) = any_tags.downcast_ref::<NSArray>() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for tag in tags.iter() {
        let Some(tag) = tag.downcast_ref::<NSString>() else {
            continue;
        };
        let name = tag.to_string();
        if name.trim().is_empty() || standard_color_tag_name(&name).is_some() {
            continue;
        }
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// 设置系统标签；`ColorTag::None` 清除标签颜色（保留标签文本）。
///
/// 通过 `NSURLLabelNumberKey` 写入，系统中显示的标签与 Picasa 完全同步；
/// 不能用 `NSURLTagNamesKey` 写入 "Red" 之类名称，否则在中文系统会变成无色自定义标签。
pub fn set_color_tag(path: &Path, tag: ColorTag) -> Result<()> {
    let url = ns_url(path);
    let value = NSNumber::numberWithInt(label_number_for_color_tag(tag) as i32);
    unsafe {
        url.setResourceValue_forKey_error(Some(&value as &objc2::runtime::AnyObject), unsafe {
            &NSURLLabelNumberKey
        })
    }
    .map_err(|_| PicasaError::Io(std::io::Error::other("设置标签失败")))
}

fn color_tag_native_name(tag: ColorTag) -> Option<&'static str> {
    match tag {
        ColorTag::None => None,
        ColorTag::Red => Some("Red"),
        ColorTag::Orange => Some("Orange"),
        ColorTag::Yellow => Some("Yellow"),
        ColorTag::Green => Some("Green"),
        ColorTag::Blue => Some("Blue"),
        ColorTag::Purple => Some("Purple"),
        ColorTag::Gray => Some("Gray"),
    }
}

/// 写入自定义标签名（保留已有标签颜色）。
///
/// `NSURLTagNamesKey` 写入会整体覆盖 `_kMDItemUserTags`，因此需把已有标签颜色以
/// `"Red\n6"` 形式一并写回，否则颜色会被重置为无标签。
pub fn set_custom_tags(path: &Path, tags: &[String]) -> Result<()> {
    let url = ns_url(path);
    let color = read_color_tag(path);
    let mut entries: Vec<String> = Vec::new();
    if let Some(name) = color_tag_native_name(color) {
        entries.push(format!("{name}\n{}", label_number_for_color_tag(color)));
    }
    for tag in tags {
        let name = tag.trim();
        if name.is_empty()
            || name.contains('\n')
            || standard_color_tag_name(name).is_some()
            || entries.iter().any(|e| e == name)
        {
            continue;
        }
        entries.push(name.to_string());
    }
    let ns_entries: Vec<Retained<NSString>> =
        entries.iter().map(|s| NSString::from_str(s)).collect();
    let refs: Vec<&NSString> = ns_entries.iter().map(|s| &**s).collect();
    let array = NSArray::from_slice(&refs);
    unsafe {
        url.setResourceValue_forKey_error(Some(&array as &objc2::runtime::AnyObject), unsafe {
            &NSURLTagNamesKey
        })
    }
    .map_err(|_| PicasaError::Io(std::io::Error::other("设置自定义标签失败")))
}

/// 一键清除目录中全部标签颜色（v1.5.0 特性）。
pub fn clear_all_color_tags(paths: &[PathBuf]) -> Result<usize> {
    let mut count = 0;
    for p in paths {
        if read_color_tag(p) != ColorTag::None {
            set_color_tag(p, ColorTag::None)?;
            count += 1;
        }
    }
    Ok(count)
}

/// 按顺时针/逆时针 90° 旋转后，合成新的 EXIF Orientation（1..=8）。
///
/// `ccw_quarters` 为逆时针 90° 的倍数（可为负，负值表示顺时针）。
/// 例如 1（正常）顺时针转 90° → 6；6 再顺时针转 90° → 3。
pub fn rotate_orientation(orientation: u8, ccw_quarters: i32) -> u8 {
    // 对当前方向再“显示空间逆时针旋转 90°”的查表（1..=8）。
    const CCW: [u8; 9] = [1, 8, 5, 6, 7, 4, 1, 2, 3];
    let mut o = if (1..=8).contains(&orientation) {
        orientation
    } else {
        1
    };
    for _ in 0..ccw_quarters.rem_euclid(4) {
        o = CCW[o as usize];
    }
    o
}

fn be_u32(data: &[u8], off: usize) -> Option<u32> {
    let b = data.get(off..off + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn be_u64(data: &[u8], off: usize) -> Option<u64> {
    let b = data.get(off..off + 8)?;
    Some(u64::from_be_bytes([
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
    ]))
}

fn tiff_u16(data: &[u8], off: usize, le: bool) -> Option<u16> {
    let b = data.get(off..off + 2)?;
    let arr = [b[0], b[1]];
    Some(if le {
        u16::from_le_bytes(arr)
    } else {
        u16::from_be_bytes(arr)
    })
}

fn tiff_u32(data: &[u8], off: usize, le: bool) -> Option<u32> {
    let b = data.get(off..off + 4)?;
    let arr = [b[0], b[1], b[2], b[3]];
    Some(if le {
        u32::from_le_bytes(arr)
    } else {
        u32::from_be_bytes(arr)
    })
}

fn write_tiff_u16(data: &mut [u8], off: usize, v: u16, le: bool) {
    if let Some(slot) = data.get_mut(off..off + 2) {
        slot.copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
    }
}

fn write_tiff_u32(data: &mut [u8], off: usize, v: u32, le: bool) {
    if let Some(slot) = data.get_mut(off..off + 4) {
        slot.copy_from_slice(&if le { v.to_le_bytes() } else { v.to_be_bytes() });
    }
}

/// 解析 TIFF/EXIF 头，返回（小端标志，IFD0 偏移，条目数）。
fn parse_tiff_ifd0(tiff: &[u8]) -> Result<(bool, usize, usize)> {
    let le = match tiff.get(0..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return Err(PicasaError::Edit("EXIF 字节序标记无效".into())),
    };
    if tiff_u16(tiff, 2, le) != Some(42) {
        return Err(PicasaError::Edit("EXIF TIFF 头无效".into()));
    }
    let ifd_off = tiff_u32(tiff, 4, le)
        .ok_or_else(|| PicasaError::Edit("EXIF IFD 偏移无效".into()))? as usize;
    let count = tiff_u16(tiff, ifd_off, le)
        .ok_or_else(|| PicasaError::Edit("EXIF IFD0 缺失".into()))? as usize;
    if ifd_off
        .checked_add(2)
        .and_then(|v| v.checked_add(count.checked_mul(12)?))
        .and_then(|v| v.checked_add(4))
        .is_none_or(|end| end > tiff.len())
    {
        return Err(PicasaError::Edit("EXIF IFD0 数据不完整".into()));
    }
    Ok((le, ifd_off, count))
}

/// 就地修改已存在的 Orientation 标签；不存在或不支持时返回 false（不改变长度）。
fn patch_existing_tiff_orientation(tiff: &mut [u8], orientation: u16) -> bool {
    let Ok((le, ifd_off, count)) = parse_tiff_ifd0(tiff) else {
        return false;
    };
    for i in 0..count {
        let entry = ifd_off + 2 + i * 12;
        if tiff_u16(tiff, entry, le) != Some(0x0112) {
            continue;
        }
        let typ = tiff_u16(tiff, entry + 2, le).unwrap_or(0);
        let n = tiff_u32(tiff, entry + 4, le).unwrap_or(0);
        if typ == 3 && n >= 1 {
            write_tiff_u16(tiff, entry + 8, orientation, le);
            return true;
        }
        if typ == 4 && n >= 1 {
            write_tiff_u32(tiff, entry + 8, orientation as u32, le);
            return true;
        }
        return false;
    }
    false
}

/// 构建只含 Orientation 标签的最小 TIFF/EXIF 块。
fn minimal_tiff_with_orientation(orientation: u16) -> Vec<u8> {
    let mut v = Vec::with_capacity(26);
    v.extend_from_slice(b"II");
    v.extend_from_slice(&42u16.to_le_bytes());
    v.extend_from_slice(&8u32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&0x0112u16.to_le_bytes());
    v.extend_from_slice(&3u16.to_le_bytes());
    v.extend_from_slice(&1u32.to_le_bytes());
    v.extend_from_slice(&orientation.to_le_bytes());
    v.extend_from_slice(&0u16.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v
}

/// 修改或补充 TIFF/EXIF 块中的 Orientation。
///
/// 缺少 Orientation 标签时不移动任何已有数据：在块末尾追加一份包含新标签的
/// 新 IFD0，并改写 TIFF 头的 IFD0 偏移，所有已有指针保持原值不变。
fn set_tiff_orientation(tiff: &mut Vec<u8>, orientation: u16) -> Result<()> {
    if patch_existing_tiff_orientation(tiff, orientation) {
        return Ok(());
    }
    let (le, ifd_off, count) = parse_tiff_ifd0(tiff)?;
    let next_off = tiff_u32(tiff, ifd_off + 2 + count * 12, le).unwrap_or(0);
    let mut entries: Vec<[u8; 12]> = (0..count)
        .map(|i| {
            let start = ifd_off + 2 + i * 12;
            let mut e = [0u8; 12];
            e.copy_from_slice(&tiff[start..start + 12]);
            e
        })
        .collect();
    let mut new_entry = [0u8; 12];
    let tag_bytes = if le {
        0x0112u16.to_le_bytes()
    } else {
        0x0112u16.to_be_bytes()
    };
    new_entry[0..2].copy_from_slice(&tag_bytes);
    let typ_bytes = if le {
        3u16.to_le_bytes()
    } else {
        3u16.to_be_bytes()
    };
    new_entry[2..4].copy_from_slice(&typ_bytes);
    new_entry[4..8].copy_from_slice(&if le {
        1u32.to_le_bytes()
    } else {
        1u32.to_be_bytes()
    });
    let val_bytes = if le {
        orientation.to_le_bytes()
    } else {
        orientation.to_be_bytes()
    };
    new_entry[8..10].copy_from_slice(&val_bytes);
    entries.push(new_entry);
    entries.sort_by_key(|e| {
        if le {
            u16::from_le_bytes([e[0], e[1]])
        } else {
            u16::from_be_bytes([e[0], e[1]])
        }
    });
    if tiff.len() % 2 == 1 {
        tiff.push(0);
    }
    let new_ifd_off = tiff.len();
    if new_ifd_off > u32::MAX as usize {
        return Err(PicasaError::Edit("EXIF 数据过大".into()));
    }
    let new_count = ((count + 1) as u16).to_le_bytes();
    let new_count = if le {
        new_count
    } else {
        ((count + 1) as u16).to_be_bytes()
    };
    tiff.extend_from_slice(&new_count);
    for e in entries {
        tiff.extend_from_slice(&e);
    }
    tiff.extend_from_slice(&if le {
        next_off.to_le_bytes()
    } else {
        next_off.to_be_bytes()
    });
    write_tiff_u32(tiff, 4, new_ifd_off as u32, le);
    Ok(())
}

/// 更新 JPEG 的 EXIF Orientation（无损，不重新编码像素）。
fn update_jpeg_orientation(data: &[u8], orientation: u8) -> Result<Vec<u8>> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return Err(PicasaError::Edit("不是有效的 JPEG 文件".into()));
    }
    let mut pos = 2usize;
    while pos + 2 <= data.len() {
        if data[pos] != 0xFF {
            break;
        }
        let mut mpos = pos;
        while mpos < data.len() && data[mpos] == 0xFF {
            mpos += 1;
        }
        if mpos >= data.len() {
            break;
        }
        let marker = data[mpos];
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
            pos = mpos + 1;
            continue;
        }
        let len_pos = mpos + 1;
        if len_pos + 2 > data.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([data[len_pos], data[len_pos + 1]]) as usize;
        if seg_len < 2 || len_pos + seg_len > data.len() {
            return Err(PicasaError::Edit("JPEG 段长度无效".into()));
        }
        let payload_start = len_pos + 2;
        let seg_end = len_pos + seg_len;
        let payload = &data[payload_start..seg_end];
        if marker == 0xE1 && payload.len() >= 6 && &payload[..6] == b"Exif\0\0" {
            let mut tiff = payload[6..].to_vec();
            set_tiff_orientation(&mut tiff, orientation as u16)?;
            let total = 2 + 6 + tiff.len();
            if total > 0xFFFF {
                return Err(PicasaError::Edit("EXIF 数据过大，无法写入".into()));
            }
            let mut out = Vec::with_capacity(data.len() + tiff.len());
            out.extend_from_slice(&data[..pos]);
            out.push(0xFF);
            out.push(0xE1);
            out.extend_from_slice(&(total as u16).to_be_bytes());
            out.extend_from_slice(b"Exif\0\0");
            out.extend_from_slice(&tiff);
            out.extend_from_slice(&data[seg_end..]);
            return Ok(out);
        }
        pos = seg_end;
    }
    // 原文件没有 EXIF：在 SOI 之后插入一段只含 Orientation 的 APP1。
    let tiff = minimal_tiff_with_orientation(orientation as u16);
    let total = 2 + 6 + tiff.len();
    let mut out = Vec::with_capacity(data.len() + total + 2);
    out.extend_from_slice(&data[..2]);
    out.push(0xFF);
    out.push(0xE1);
    out.extend_from_slice(&(total as u16).to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(&tiff);
    out.extend_from_slice(&data[2..]);
    Ok(out)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = if crc & 1 != 0 { 0xEDB8_8320 } else { 0 };
            crc = (crc >> 1) ^ mask;
        }
    }
    !crc
}

fn png_chunk(typ: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(payload.len() + 12);
    v.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    v.extend_from_slice(typ);
    v.extend_from_slice(payload);
    let mut crc_input = Vec::with_capacity(payload.len() + 4);
    crc_input.extend_from_slice(typ);
    crc_input.extend_from_slice(payload);
    v.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    v
}

/// 更新 PNG 的 eXIf Orientation（无损，不重新编码像素）。
fn update_png_orientation(data: &[u8], orientation: u8) -> Result<Vec<u8>> {
    const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if data.len() < 8 || data[..8] != SIG {
        return Err(PicasaError::Edit("不是有效的 PNG 文件".into()));
    }
    let mut out = Vec::with_capacity(data.len() + 64);
    out.extend_from_slice(&data[..8]);
    let mut off = 8usize;
    let mut found = false;
    while off + 12 <= data.len() {
        let len = be_u32(data, off).unwrap_or(0) as usize;
        let chunk_end = off + 12 + len;
        if chunk_end > data.len() {
            return Err(PicasaError::Edit("PNG 数据块不完整".into()));
        }
        let typ = &data[off + 4..off + 8];
        let payload = &data[off + 8..off + 8 + len];
        if typ == b"eXIf" {
            let prefix = if payload.starts_with(b"Exif\0\0") {
                6
            } else {
                0
            };
            let mut tiff = payload[prefix..].to_vec();
            set_tiff_orientation(&mut tiff, orientation as u16)?;
            let mut new_payload = Vec::with_capacity(prefix + tiff.len());
            new_payload.extend_from_slice(&payload[..prefix]);
            new_payload.extend_from_slice(&tiff);
            out.extend_from_slice(&png_chunk(b"eXIf", &new_payload));
            found = true;
        } else if (typ == b"IDAT" || typ == b"IEND") && !found {
            let tiff = minimal_tiff_with_orientation(orientation as u16);
            out.extend_from_slice(&png_chunk(b"eXIf", &tiff));
            found = true;
            out.extend_from_slice(&data[off..chunk_end]);
        } else {
            out.extend_from_slice(&data[off..chunk_end]);
        }
        off = chunk_end;
    }
    Ok(out)
}

fn is_heif_brand(brand: &[u8]) -> bool {
    matches!(
        brand,
        b"heic"
            | b"heix"
            | b"hevc"
            | b"hevx"
            | b"heim"
            | b"heis"
            | b"hevm"
            | b"hevs"
            | b"mif1"
            | b"msf1"
            | b"avif"
            | b"avis"
    )
}

fn is_heif_container(data: &[u8]) -> bool {
    if data.len() < 12 || &data[4..8] != b"ftyp" {
        return false;
    }
    if is_heif_brand(&data[8..12]) {
        return true;
    }
    let size = be_u32(data, 0).unwrap_or(0) as usize;
    let end = size.min(data.len());
    let mut off = 16usize;
    while off + 4 <= end {
        if is_heif_brand(&data[off..off + 4]) {
            return true;
        }
        off += 4;
    }
    false
}

/// 收集 HEIF `meta/iprp/ipco/irot` 属性值字节的偏移。
fn collect_heif_irot(data: &[u8], start: usize, end: usize, out: &mut Vec<usize>) {
    let end = end.min(data.len());
    let mut off = start;
    while off + 8 <= end {
        let Some(size32) = be_u32(data, off) else {
            break;
        };
        let typ = &data[off + 4..off + 8];
        let (hdr, size) = if size32 == 1 {
            let Some(s64) = be_u64(data, off + 8) else {
                break;
            };
            (16u64, s64)
        } else if size32 == 0 {
            (8u64, (end - off) as u64)
        } else {
            (8u64, size32 as u64)
        };
        if size < hdr || off as u64 + size > end as u64 {
            break;
        }
        let box_end = (off as u64 + size) as usize;
        let body = off + hdr as usize;
        match typ {
            b"meta" if body + 4 <= box_end => collect_heif_irot(data, body + 4, box_end, out),
            b"iprp" | b"ipco" => collect_heif_irot(data, body, box_end, out),
            b"irot" if body < box_end => out.push(body),
            _ => {}
        }
        off = box_end;
    }
}

/// 更新 HEIF/HEIC/AVIF 的 `irot` 旋转属性，并同步内嵌 EXIF Orientation。
/// 仅支持纯旋转方向（1/3/6/8）；镜像方向需要 `imir`，暂不支持。
fn update_heif_orientation(data: &[u8], orientation: u8) -> Result<Vec<u8>> {
    let angle = match orientation {
        1 => 0u8,
        8 => 1, // 逆时针 90°
        3 => 2, // 180°
        6 => 3, // 逆时针 270° = 顺时针 90°
        _ => {
            return Err(PicasaError::UnsupportedFormat(
                "当前 HEIC/HEIF 方向包含镜像，暂不支持写入".into(),
            ));
        }
    };
    let mut irot_offsets = Vec::new();
    let mut off = 0usize;
    while off + 8 <= data.len() {
        let Some(size32) = be_u32(data, off) else {
            break;
        };
        let typ = &data[off + 4..off + 8];
        let (hdr, size) = if size32 == 1 {
            let Some(s64) = be_u64(data, off + 8) else {
                break;
            };
            (16u64, s64)
        } else if size32 == 0 {
            (8u64, (data.len() - off) as u64)
        } else {
            (8u64, size32 as u64)
        };
        if size < hdr || off as u64 + size > data.len() as u64 {
            break;
        }
        let box_end = (off as u64 + size) as usize;
        if typ == b"meta" {
            let body = off + hdr as usize;
            if body + 4 <= box_end {
                collect_heif_irot(data, body + 4, box_end, &mut irot_offsets);
            }
        }
        off = box_end;
    }
    if irot_offsets.is_empty() {
        return Err(PicasaError::UnsupportedFormat(
            "未找到 HEIF 旋转属性，暂不支持写入".into(),
        ));
    }
    let mut out = data.to_vec();
    for pos in irot_offsets {
        out[pos] = angle;
    }
    // 同步内嵌 EXIF，方便只读取 EXIF 的其他软件获得一致方向（就地改写，不改变文件结构）。
    let mut i = 0usize;
    while i + 14 <= out.len() {
        if &out[i..i + 6] == b"Exif\0\0" {
            let t = i + 6;
            let looks_tiff = (&out[t..t + 2] == b"II" || &out[t..t + 2] == b"MM")
                && tiff_u16(&out, t + 2, &out[t..t + 2] == b"II") == Some(42);
            if looks_tiff {
                patch_existing_tiff_orientation(&mut out[t..], orientation as u16);
            }
        }
        i += 1;
    }
    Ok(out)
}

/// 无损写入图片的旋转方向到文件原生元数据（EXIF Orientation / HEIF irot）。
///
/// 支持 JPEG、PNG、HEIC/HEIF/AVIF；不重新编码像素，保留原有 EXIF 与画质。
/// 其他格式返回 `UnsupportedFormat`，由调用方决定是否仅做内存旋转。
pub fn write_orientation(path: &Path, orientation: u8) -> Result<()> {
    let orientation = orientation.clamp(1, 8);
    let data = std::fs::read(path)?;
    let out = if data.starts_with(&[0xFF, 0xD8]) {
        update_jpeg_orientation(&data, orientation)?
    } else if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        update_png_orientation(&data, orientation)?
    } else if is_heif_container(&data) {
        update_heif_orientation(&data, orientation)?
    } else {
        return Err(PicasaError::UnsupportedFormat(
            "当前图片格式暂不支持写入旋转信息".into(),
        ));
    };
    if out != data {
        write_bytes_atomic(path, &out)?;
    }
    Ok(())
}

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(0);

/// 原子替换文件内容：先写同目录临时文件再 `rename` 覆盖目标。
///
/// 直接 `fs::write` 会先截断文件，正在绘制/解码的 CGImage（可能映射自该文件）
/// 会读到半截数据而闪出一帧空白/黑屏，其他并发读取者也可能读到损坏文件。
/// 同目录同卷 rename 是原子的，旧 inode 对已打开句柄保持有效。
fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".to_owned());
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{name}.picasa-tmp-{}-{seq}", std::process::id()));
    let res = (|| -> std::io::Result<()> {
        std::fs::write(&tmp, bytes)?;
        if let Ok(meta) = std::fs::metadata(path) {
            let _ = std::fs::set_permissions(&tmp, meta.permissions());
        }
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// 将 CGImage 编码为指定 UTI 的内存数据（剪贴板 / 贴图使用）。
fn encode_image_data(image: &CGImage, uti: &'static str) -> Result<Retained<NSData>> {
    let data = CFMutableData::new(None, 0)
        .ok_or_else(|| PicasaError::ImageDecode("无法创建内存数据缓冲".into()))?;
    let consumer = CGDataConsumer::with_cf_data(Some(&data))
        .ok_or_else(|| PicasaError::ImageDecode("无法创建数据消费者".into()))?;
    let dest_type = CFString::from_static_str(uti);
    let dest = unsafe { CGImageDestination::with_data_consumer(&consumer, &dest_type, 1, None) }
        .ok_or_else(|| PicasaError::ImageDecode("无法创建图像编码器".into()))?;
    unsafe { dest.add_image(image, None) };
    if !unsafe { dest.finalize() } {
        return Err(PicasaError::ImageDecode("图像编码失败".into()));
    }
    let bytes = data.to_vec();
    Ok(
        unsafe {
            NSData::initWithBytes_length(NSData::alloc(), bytes.as_ptr().cast(), bytes.len())
        },
    )
}

/// 将 CGImage 编码为 PNG 数据（剪贴板 / 贴图使用）。
pub fn encode_png_data(image: &CGImage) -> Result<Retained<NSData>> {
    encode_image_data(image, "public.png")
}

/// 将 CGImage 编码为 TIFF 数据；部分应用只识别 TIFF 剪贴板格式。
pub fn encode_tiff_data(image: &CGImage) -> Result<Retained<NSData>> {
    encode_image_data(image, "public.tiff")
}

/// 应用旋转、翻转与裁剪，返回可显示/导出的新图像。
pub fn apply_edit(
    image: &CGImage,
    edit: &crate::domain::edit::EditState,
) -> Result<CFRetained<CGImage>> {
    use objc2_core_foundation::{CGAffineTransform, CGPoint, CGRect, CGSize};
    use objc2_core_graphics::{
        CGAffineTransformConcat, CGAffineTransformMakeRotation, CGAffineTransformMakeScale,
        CGAffineTransformMakeTranslation,
    };
    use objc2_core_image::{CIContext, CIImage};

    let identity = CGAffineTransform {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };
    let mut t = identity;
    let quarters = edit.rotation_quarters.rem_euclid(4);
    if quarters != 0 {
        t = CGAffineTransformConcat(
            t,
            CGAffineTransformMakeRotation(std::f64::consts::FRAC_PI_2 * quarters as f64),
        );
    }
    if edit.flip_horizontal {
        t = CGAffineTransformConcat(t, CGAffineTransformMakeScale(-1.0, 1.0));
    }
    if edit.flip_vertical {
        t = CGAffineTransformConcat(t, CGAffineTransformMakeScale(1.0, -1.0));
    }

    let mut ci = unsafe { CIImage::imageWithCGImage(image) };
    if t != identity {
        ci = unsafe { ci.imageByApplyingTransform(t) };
        let ext = unsafe { ci.extent() };
        if ext.origin.x < 0.0 || ext.origin.y < 0.0 {
            ci = unsafe {
                ci.imageByApplyingTransform(CGAffineTransformMakeTranslation(
                    -ext.origin.x,
                    -ext.origin.y,
                ))
            };
        }
    }
    if let Some(crop) = edit.crop {
        // 编辑状态中的裁剪矩形以图片左上角为原点（与界面选区一致），
        // 而 Core Image 坐标系原点在左下角，因此需要翻转 y 并按整像素对齐。
        let ext = unsafe { ci.extent() };
        let full_w = ext.size.width.max(1.0);
        let full_h = ext.size.height.max(1.0);
        let left = crop.x.round().clamp(0.0, full_w - 1.0);
        let top = crop.y.round().clamp(0.0, full_h - 1.0);
        let right = (crop.x + crop.width).round().clamp(left + 1.0, full_w);
        let bottom = (crop.y + crop.height).round().clamp(top + 1.0, full_h);
        let rect = CGRect::new(
            CGPoint::new(ext.origin.x + left, ext.origin.y + (full_h - bottom)),
            CGSize::new(right - left, bottom - top),
        );
        ci = unsafe { ci.imageByCroppingToRect(rect) };
    }
    let extent = unsafe { ci.extent() };
    let ctx = unsafe { CIContext::context() };
    let raw = unsafe { ctx.createCGImage_fromRect(&ci, extent) }
        .ok_or_else(|| PicasaError::Edit("图像变换失败".into()))?;
    let ptr = std::ptr::NonNull::new(Retained::into_raw(raw))
        .ok_or_else(|| PicasaError::Edit("图像变换返回空图像".into()))?;
    Ok(unsafe { CFRetained::from_raw(ptr) })
}

/// 获取 CGImage 的像素尺寸。
pub fn image_size(image: &CGImage) -> (usize, usize) {
    (CGImage::width(Some(image)), CGImage::height(Some(image)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hdr_bitmap_context_preserves_extended_range() {
        let ctx = bitmap_context(4, 4, true).expect("HDR 位图上下文应可用");
        let image = CGBitmapContextCreateImage(Some(&ctx)).expect("位图应可生成");
        assert_eq!(CGImage::bits_per_component(Some(&image)), 32);
        assert_eq!(CGImage::width(Some(&image)), 4);
        assert!(is_extended_range(&image));
    }

    #[test]
    fn browsable_images_exclude_document_formats() {
        use std::path::Path;
        assert!(is_browsable_image(Path::new("/tmp/a.jpg")));
        assert!(is_browsable_image(Path::new("/tmp/a.HEIC")));
        assert!(!is_browsable_image(Path::new("/tmp/a.pdf")));
        assert!(!is_browsable_image(Path::new("/tmp/a.PDF")));
        assert!(!is_browsable_image(Path::new("/tmp/a.psd")));
        assert!(!is_browsable_image(Path::new("/tmp/a.txt")));
    }

    #[test]
    fn native_color_tag_roundtrip_on_disk() {
        let path =
            std::env::temp_dir().join(format!("picasa_native_tag_test_{}.jpg", std::process::id()));
        std::fs::write(&path, [0xffu8, 0xd8, 0xff, 0xd9]).expect("write temp jpg");
        set_color_tag(&path, ColorTag::Red).expect("set red");
        assert_eq!(read_color_tag(&path), ColorTag::Red);
        set_color_tag(&path, ColorTag::Blue).expect("set blue");
        assert_eq!(read_color_tag(&path), ColorTag::Blue);
        set_color_tag(&path, ColorTag::None).expect("clear tag");
        assert_eq!(read_color_tag(&path), ColorTag::None);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn native_custom_tags_preserve_color_tag() {
        let path =
            std::env::temp_dir().join(format!("picasa_custom_tag_test_{}.jpg", std::process::id()));
        std::fs::write(&path, [0xffu8, 0xd8, 0xff, 0xd9]).expect("write temp jpg");
        set_color_tag(&path, ColorTag::Red).expect("set red");
        set_custom_tags(&path, &["工作".into(), "个人".into()]).expect("set custom tags");
        assert_eq!(read_color_tag(&path), ColorTag::Red);
        assert_eq!(
            read_custom_tags(&path),
            vec!["工作".to_string(), "个人".to_string()]
        );
        set_custom_tags(&path, &["工作".into()]).expect("remove one custom tag");
        assert_eq!(read_color_tag(&path), ColorTag::Red);
        assert_eq!(read_custom_tags(&path), vec!["工作".to_string()]);
        set_custom_tags(&path, &[]).expect("clear custom tags");
        assert_eq!(read_color_tag(&path), ColorTag::Red);
        assert!(read_custom_tags(&path).is_empty());
        set_color_tag(&path, ColorTag::None).expect("clear color");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn finder_label_numbers_map_to_color_tags() {
        assert_eq!(color_tag_from_label_number(0), ColorTag::None);
        assert_eq!(color_tag_from_label_number(1), ColorTag::Gray);
        assert_eq!(color_tag_from_label_number(2), ColorTag::Green);
        assert_eq!(color_tag_from_label_number(3), ColorTag::Purple);
        assert_eq!(color_tag_from_label_number(4), ColorTag::Blue);
        assert_eq!(color_tag_from_label_number(5), ColorTag::Yellow);
        assert_eq!(color_tag_from_label_number(6), ColorTag::Red);
        assert_eq!(color_tag_from_label_number(7), ColorTag::Orange);
        for tag in [
            ColorTag::None,
            ColorTag::Red,
            ColorTag::Orange,
            ColorTag::Yellow,
            ColorTag::Green,
            ColorTag::Blue,
            ColorTag::Purple,
            ColorTag::Gray,
        ] {
            assert_eq!(
                color_tag_from_label_number(label_number_for_color_tag(tag)),
                tag
            );
        }
    }

    #[test]
    fn normal_photo_uses_original_without_proxy() {
        // 24MP 普通照片：直接绘制即可，帧耗时在毫秒级
        assert_eq!(display_proxy_max_pixel(6000, 4000), None);
        assert_eq!(display_proxy_max_pixel(4032, 3024), None);
    }

    #[test]
    fn huge_panorama_gets_display_and_detail_tiers() {
        // 33072x8334（2.75 亿像素）：显示层 5120，放大后再按需生成 10240 细节层
        assert_eq!(display_proxy_max_pixel(33072, 8334), Some(5120));
        assert_eq!(detail_proxy_max_pixel(33072, 8334), Some(10240));
    }

    #[test]
    fn viewport_patch_crops_top_left_region_and_resizes() {
        let space = CGColorSpace::new_device_rgb().expect("rgb");
        let (w, h) = (40usize, 20usize);
        let ctx = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                w,
                h,
                8,
                w * 4,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("context");
        unsafe {
            // 位图上下文原点在左下：y=10..20 为图像顶部（红），y=0..10 为底部（蓝）
            CGContext::set_rgb_fill_color(Some(&ctx), 1.0, 0.0, 0.0, 1.0);
            CGContext::fill_rect(
                Some(&ctx),
                CGRect::new(CGPoint::new(0.0, 10.0), CGSize::new(40.0, 10.0)),
            );
            CGContext::set_rgb_fill_color(Some(&ctx), 0.0, 0.0, 1.0, 1.0);
            CGContext::fill_rect(
                Some(&ctx),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(40.0, 10.0)),
            );
        }
        let full = unsafe { CGBitmapContextCreateImage(Some(&ctx)) }.expect("full");
        // 裁剪上半部分（原图左上原点 y=0 起 10 行），并放大到 80x20
        let patch = render_viewport_patch(&full, (0.0, 0.0, 40.0, 10.0), 80, 20).expect("patch");
        assert_eq!(image_size(&patch), (80, 20));

        let out = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                80,
                20,
                8,
                80 * 4,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("out");
        unsafe {
            CGContext::draw_image(
                Some(&out),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(80.0, 20.0)),
                Some(&patch),
            );
        }
        let data = unsafe { objc2_core_graphics::CGBitmapContextGetData(Some(&out)) } as *const u8;
        assert!(!data.is_null());
        let px = unsafe { std::slice::from_raw_parts(data, 4) };
        // 补丁首行应为红色（裁剪到顶部区域，没有上下翻转）
        assert!(px[0] > 200 && px[1] < 40 && px[2] < 40);
    }

    #[test]
    fn orientation_rotation_table_matches_exif() {
        // 逆时针 90°：1→8→3→6→1；顺时针 90°：1→6→3→8→1。
        assert_eq!(rotate_orientation(1, 1), 8);
        assert_eq!(rotate_orientation(8, 1), 3);
        assert_eq!(rotate_orientation(3, 1), 6);
        assert_eq!(rotate_orientation(6, 1), 1);
        assert_eq!(rotate_orientation(1, -1), 6);
        assert_eq!(rotate_orientation(6, -1), 3);
        assert_eq!(rotate_orientation(3, -1), 8);
        assert_eq!(rotate_orientation(8, -1), 1);
        // 镜像方向参与旋转：2→7→4→5→2（顺时针）
        assert_eq!(rotate_orientation(2, -1), 7);
        assert_eq!(rotate_orientation(7, -1), 4);
        assert_eq!(rotate_orientation(4, -1), 5);
        assert_eq!(rotate_orientation(5, -1), 2);
    }

    fn make_test_image(w: usize, h: usize) -> CFRetained<CGImage> {
        let space = CGColorSpace::new_device_rgb().expect("rgb");
        let ctx = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                w,
                h,
                8,
                w * 4,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("ctx");
        unsafe {
            CGContext::set_rgb_fill_color(Some(&ctx), 1.0, 0.0, 0.0, 1.0);
            CGContext::fill_rect(
                Some(&ctx),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64)),
            );
        }
        unsafe { CGBitmapContextCreateImage(Some(&ctx)) }.expect("image")
    }

    #[test]
    fn rotate_left_edit_is_counter_clockwise() {
        use crate::domain::edit::EditState;
        let space = CGColorSpace::new_device_rgb().expect("rgb");
        // 2×1：左红右蓝（y 轴向上，x=0..1 红，x=1..2 蓝）。
        let ctx = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                2,
                1,
                8,
                8,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("ctx");
        unsafe {
            CGContext::set_rgb_fill_color(Some(&ctx), 1.0, 0.0, 0.0, 1.0);
            CGContext::fill_rect(
                Some(&ctx),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(1.0, 1.0)),
            );
            CGContext::set_rgb_fill_color(Some(&ctx), 0.0, 0.0, 1.0, 1.0);
            CGContext::fill_rect(
                Some(&ctx),
                CGRect::new(CGPoint::new(1.0, 0.0), CGSize::new(1.0, 1.0)),
            );
        }
        let img = unsafe { CGBitmapContextCreateImage(Some(&ctx)) }.expect("img");
        let mut edit = EditState::default();
        edit.rotate_left();
        let out = apply_edit(&img, &edit).expect("rotate");
        assert_eq!(image_size(&out), (1, 2));
        let check = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                1,
                2,
                8,
                4,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("check");
        unsafe {
            CGContext::draw_image(
                Some(&check),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(1.0, 2.0)),
                Some(&out),
            );
        }
        let data =
            unsafe { objc2_core_graphics::CGBitmapContextGetData(Some(&check)) } as *const u8;
        assert!(!data.is_null());
        let px = unsafe { std::slice::from_raw_parts(data, 8) };
        // 逆时针旋转后：蓝色在上（首行），红色在下。
        assert!(px[0] < 40 && px[2] > 200, "top should be blue: {px:?}");
        assert!(px[4] > 200 && px[6] < 40, "bottom should be red: {px:?}");
    }

    fn temp_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "picasa_orient_{}_{}_{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ))
    }

    #[test]
    fn write_orientation_persists_native_metadata() {
        let img = make_test_image(2, 3);

        // JPEG
        let jpg = temp_file("a.jpg");
        export_image(
            &img,
            &jpg,
            &ExportOptions {
                format: ExportFormat::Jpg,
                ..Default::default()
            },
            None,
        )
        .expect("jpg export");
        write_orientation(&jpg, 6).expect("jpeg write");
        assert_eq!(read_metadata(&jpg).expect("meta").orientation, 6);
        let loaded = load_image(&jpg).expect("load jpg");
        assert_eq!(
            (loaded.info.pixel_width, loaded.info.pixel_height),
            (3, 2),
            "JPEG orientation 6 should swap dimensions"
        );
        write_orientation(&jpg, 1).expect("jpeg reset");
        assert_eq!(read_metadata(&jpg).expect("meta").orientation, 1);
        let _ = std::fs::remove_file(&jpg);

        // PNG
        let png = temp_file("a.png");
        export_image(
            &img,
            &png,
            &ExportOptions {
                format: ExportFormat::Png,
                ..Default::default()
            },
            None,
        )
        .expect("png export");
        write_orientation(&png, 8).expect("png write");
        assert_eq!(read_metadata(&png).expect("meta").orientation, 8);
        let loaded = load_image(&png).expect("load png");
        assert_eq!(
            (loaded.info.pixel_width, loaded.info.pixel_height),
            (3, 2),
            "PNG orientation 8 should swap dimensions"
        );
        let _ = std::fs::remove_file(&png);

        // HEIC
        let heic = temp_file("a.heic");
        {
            let url = cf_url(&heic).expect("url");
            let type_id = CFString::from_static_str("public.heic");
            let dest = unsafe { CGImageDestination::with_url(&url, &type_id, 1, None) }
                .expect("heic dest");
            unsafe { dest.add_image(&img, None) };
            assert!(unsafe { dest.finalize() }, "heic finalize");
        }
        write_orientation(&heic, 6).expect("heic write");
        assert_eq!(read_metadata(&heic).expect("meta").orientation, 6);
        let loaded = load_image(&heic).expect("load heic");
        assert_eq!(
            (loaded.info.pixel_width, loaded.info.pixel_height),
            (3, 2),
            "HEIC irot should swap dimensions"
        );
        let _ = std::fs::remove_file(&heic);
    }

    #[test]
    fn huge_square_is_limited_by_total_pixels() {
        // 20000x20000：两个层级都受总像素上限约束
        let display = display_proxy_max_pixel(20000, 20000).expect("需要显示代理");
        let detail = detail_proxy_max_pixel(20000, 20000).expect("需要细节代理");
        let dp = (display as f64).powi(2);
        assert!(dp <= DISPLAY_TIER_MAX_PIXELS + 40_000.0);
        assert!((detail as f64).powi(2) <= DETAIL_TIER_MAX_PIXELS + 40_000.0);
        assert!(detail > display);
    }

    #[test]
    fn crop_uses_top_left_image_coordinates() {
        use crate::domain::edit::{CropRect, EditState};
        let space = CGColorSpace::new_device_rgb().expect("rgb");
        // 2×2：左上红、右上绿、左下蓝、右下白。
        let ctx = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                2,
                2,
                8,
                8,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("ctx");
        unsafe {
            let paint = |x: f64, y: f64, r: f64, g: f64, b: f64| {
                CGContext::set_rgb_fill_color(Some(&ctx), r, g, b, 1.0);
                CGContext::fill_rect(
                    Some(&ctx),
                    CGRect::new(CGPoint::new(x, y), CGSize::new(1.0, 1.0)),
                );
            };
            paint(0.0, 1.0, 1.0, 0.0, 0.0);
            paint(1.0, 1.0, 0.0, 1.0, 0.0);
            paint(0.0, 0.0, 0.0, 0.0, 1.0);
            paint(1.0, 0.0, 1.0, 1.0, 1.0);
        }
        let img = unsafe { CGBitmapContextCreateImage(Some(&ctx)) }.expect("img");
        let edit = EditState {
            crop: Some(CropRect {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            }),
            ..Default::default()
        };
        let out = apply_edit(&img, &edit).expect("crop");
        assert_eq!(image_size(&out), (1, 1));
        let check = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                1,
                1,
                8,
                4,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("check");
        unsafe {
            CGContext::draw_image(
                Some(&check),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(1.0, 1.0)),
                Some(&out),
            );
        }
        let data =
            unsafe { objc2_core_graphics::CGBitmapContextGetData(Some(&check)) } as *const u8;
        let px = unsafe { std::slice::from_raw_parts(data, 4) };
        assert!(
            px[0] > 200 && px[1] < 40 && px[2] < 40,
            "top-left crop should be red: {px:?}"
        );

        // 旋转后再裁剪：2×1 左红右蓝，向左旋转后蓝在上、红在下，裁上半应得到蓝色。
        let ctx = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                2,
                1,
                8,
                8,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("ctx");
        unsafe {
            CGContext::set_rgb_fill_color(Some(&ctx), 1.0, 0.0, 0.0, 1.0);
            CGContext::fill_rect(
                Some(&ctx),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(1.0, 1.0)),
            );
            CGContext::set_rgb_fill_color(Some(&ctx), 0.0, 0.0, 1.0, 1.0);
            CGContext::fill_rect(
                Some(&ctx),
                CGRect::new(CGPoint::new(1.0, 0.0), CGSize::new(1.0, 1.0)),
            );
        }
        let img = unsafe { CGBitmapContextCreateImage(Some(&ctx)) }.expect("img");
        let mut edit = EditState {
            crop: Some(CropRect {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            }),
            ..Default::default()
        };
        edit.rotate_left();
        let out = apply_edit(&img, &edit).expect("rotate+crop");
        assert_eq!(image_size(&out), (1, 1));
        let check = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                1,
                1,
                8,
                4,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("check");
        unsafe {
            CGContext::draw_image(
                Some(&check),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(1.0, 1.0)),
                Some(&out),
            );
        }
        let data =
            unsafe { objc2_core_graphics::CGBitmapContextGetData(Some(&check)) } as *const u8;
        let px = unsafe { std::slice::from_raw_parts(data, 4) };
        assert!(
            px[0] < 40 && px[1] < 40 && px[2] > 200,
            "top crop after rotate-left should be blue: {px:?}"
        );
    }

    #[test]
    fn export_uses_edited_image_and_resets_orientation() {
        use crate::domain::edit::{ExportFormat, ExportOptions};
        let space = CGColorSpace::new_device_rgb().expect("rgb");
        let solid = |w: usize, h: usize, r: f64, g: f64, b: f64| -> CFRetained<CGImage> {
            let ctx = unsafe {
                CGBitmapContextCreate(
                    std::ptr::null_mut(),
                    w,
                    h,
                    8,
                    w * 4,
                    Some(&space),
                    CGImageAlphaInfo::PremultipliedLast.0,
                )
            }
            .expect("ctx");
            unsafe {
                CGContext::set_rgb_fill_color(Some(&ctx), r, g, b, 1.0);
                CGContext::fill_rect(
                    Some(&ctx),
                    CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64)),
                );
                CGBitmapContextCreateImage(Some(&ctx))
            }
            .expect("img")
        };
        let src = temp_file("export_src.jpg");
        let blue = solid(4, 4, 0.0, 0.0, 1.0);
        export_image(
            &blue,
            &src,
            &ExportOptions {
                format: ExportFormat::Jpg,
                ..Default::default()
            },
            None,
        )
        .expect("write src");
        write_orientation(&src, 6).expect("orientation");
        let red = solid(2, 2, 1.0, 0.0, 0.0);
        let dest = temp_file("export_dest.jpg");
        export_image(
            &red,
            &dest,
            &ExportOptions {
                format: ExportFormat::Jpg,
                ..Default::default()
            },
            Some(&src),
        )
        .expect("export");
        let loaded = load_image(&dest).expect("load exported");
        assert_eq!(
            (loaded.info.pixel_width, loaded.info.pixel_height),
            (2, 2),
            "exported image must be the edited image, not the source"
        );
        assert_eq!(
            loaded.info.orientation, 1,
            "exported orientation must be upright"
        );
        let check = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                2,
                2,
                8,
                8,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("check");
        unsafe {
            CGContext::draw_image(
                Some(&check),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(2.0, 2.0)),
                Some(&loaded.image),
            );
        }
        let data =
            unsafe { objc2_core_graphics::CGBitmapContextGetData(Some(&check)) } as *const u8;
        let px = unsafe { std::slice::from_raw_parts(data, 16) };
        assert!(
            px[0] > 180 && px[1] < 80 && px[2] < 80,
            "pixel should be red: {px:?}"
        );
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&dest);
    }

    #[test]
    fn materialized_crop_display_uses_full_resolution_pixels() {
        use objc2_core_graphics::{
            CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext,
            CGImageAlphaInfo, CGInterpolationQuality,
        };
        let space = CGColorSpace::new_device_rgb().expect("rgb");
        let ctx = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                4,
                4,
                8,
                16,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("ctx");
        unsafe {
            // 左半绿色、右半蓝色。
            CGContext::set_rgb_fill_color(Some(&ctx), 0.0, 1.0, 0.0, 1.0);
            CGContext::fill_rect(
                Some(&ctx),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(2.0, 4.0)),
            );
            CGContext::set_rgb_fill_color(Some(&ctx), 0.0, 0.0, 1.0, 1.0);
            CGContext::fill_rect(
                Some(&ctx),
                CGRect::new(CGPoint::new(2.0, 0.0), CGSize::new(2.0, 4.0)),
            );
        }
        let img = unsafe { CGBitmapContextCreateImage(Some(&ctx)) }.expect("img");
        let cropped = crop_subimage(&img, 2.0, 1.0, 2.0, 2.0).expect("crop");
        assert_eq!(image_size(&cropped), (2, 2));
        // 物化与显示代理都必须来自裁剪出的 1:1 原图像素，而不是旧的降采样代理。
        let materialized = materialize_image(&cropped);
        assert_eq!(image_size(&materialized), (2, 2));
        let display = display_for_image(&materialized);
        assert_eq!(image_size(&display), (2, 2));
        let check = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                2,
                2,
                8,
                8,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("check");
        unsafe {
            CGContext::set_interpolation_quality(Some(&check), CGInterpolationQuality::None);
            CGContext::draw_image(
                Some(&check),
                CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(2.0, 2.0)),
                Some(&display),
            );
        }
        let data =
            unsafe { objc2_core_graphics::CGBitmapContextGetData(Some(&check)) } as *const u8;
        let px = unsafe { std::slice::from_raw_parts(data, 16) };
        assert!(
            px[0] < 40 && px[2] > 200,
            "display must be built from the cropped blue pixels: {px:?}"
        );
    }
}
