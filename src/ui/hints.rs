//! 左下角操作提示视图与图片信息面板。

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{NSColor, NSFont, NSFontWeightSemibold, NSTextField, NSView};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use crate::config::Preferences;
use crate::domain::image_info::ImageInfo;
use crate::i18n::Language;
use crate::ui::glass::{PANEL_RADIUS, glass_panel};
use crate::ui::info_panel::format_dimensions;

fn label(text: &str, x: f64, y: f64, w: f64, h: f64, size: f64) -> Retained<NSTextField> {
    let mtm = MainThreadMarker::new().unwrap();
    let field = unsafe { NSTextField::labelWithString(&NSString::from_str(text), mtm) };
    field.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
    field.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize(size)));
    field
}

/// 鼠标/键盘操作提示视图：Liquid Glass 卡片，默认透明，由运行时在画布交互后淡入淡出。
pub fn build_hints(prefs: &Preferences) -> Retained<NSView> {
    let mtm = MainThreadMarker::new().unwrap();
    let s = prefs.language.strings();
    let width = 318.0;
    let pad_top = 12.0;
    let pad_bottom = 10.0;
    let title_h = 18.0;
    let line_h = 17.0;
    let lines = [s.hints_wheel, s.hints_drag, s.hints_double, s.hints_keys];
    let height = pad_top + title_h + 2.0 + lines.len() as f64 * line_h + pad_bottom;
    let content = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
    );

    let title = label(
        s.hints_title,
        14.0,
        height - pad_top - title_h,
        width - 28.0,
        title_h,
        12.5,
    );
    let semibold = unsafe { NSFontWeightSemibold };
    title.setFont(Some(&NSFont::systemFontOfSize_weight(12.5, semibold)));
    title.setTextColor(Some(&NSColor::labelColor()));
    unsafe { content.addSubview(&title) };

    for (i, text) in lines.iter().enumerate() {
        let y = height - pad_top - title_h - 2.0 - (i as f64 + 1.0) * line_h;
        let field = label(text, 14.0, y, width - 28.0, line_h, 11.5);
        field.setTextColor(Some(&NSColor::secondaryLabelColor()));
        unsafe { content.addSubview(&field) };
    }

    glass_panel(
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
        &content,
        PANEL_RADIUS,
    )
}

/// 图片信息面板（EXIF / IPTC / 尺寸 / 焦距 / HDR / 标签）。
pub fn build_info_view(info: &ImageInfo, prefs: &Preferences) -> Retained<NSView> {
    let mtm = MainThreadMarker::new().unwrap();
    let lines = info_lines(info, prefs);
    let height = (lines.len() as f64 * 20.0 + 24.0).max(80.0);
    let view = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(380.0, height)),
    );
    for (i, line) in lines.iter().enumerate() {
        let field = label(
            line,
            10.0,
            height - 24.0 - i as f64 * 20.0,
            360.0,
            18.0,
            11.5,
        );
        unsafe { view.addSubview(&field) };
    }
    view
}

fn info_lines(info: &ImageInfo, prefs: &Preferences) -> Vec<String> {
    let zh = matches!(
        prefs.language,
        Language::SimplifiedChinese | Language::TraditionalChinese
    );
    let mut out = Vec::new();
    out.push(format!(
        "{}: {} ({} MP)",
        if zh { "尺寸" } else { "Dimensions" },
        format_dimensions(info, prefs.display_unit),
        info.megapixels()
    ));
    out.push(format!(
        "{}: {} · {:.1} KB",
        if zh {
            "格式 / 大小"
        } else {
            "Format / Size"
        },
        info.format,
        info.file_size as f64 / 1024.0
    ));
    out.push(format!(
        "{}: {}",
        if zh { "宽高比" } else { "Aspect" },
        info.aspect_ratio_label(prefs.language)
    ));
    if let Some((w, h)) = info.print_size_cm() {
        out.push(format!("Print: {:.2} × {:.2} cm", w, h));
    }
    if info.hdr {
        out.push("HDR: GainMap ✓".into());
    }
    out.push(format!(
        "{}: {}",
        if zh { "标签" } else { "Tag" },
        info.color_tag.label_zh()
    ));
    if let Some(make) = &info.camera_make {
        out.push(format!("{}: {}", if zh { "相机" } else { "Camera" }, make));
    }
    if let Some(model) = &info.camera_model {
        out.push(format!("{}: {}", if zh { "型号" } else { "Model" }, model));
    }
    if let Some(lens) = &info.lens_model {
        out.push(format!("{}: {}", if zh { "镜头" } else { "Lens" }, lens));
    }
    if let Some(iso) = info.iso {
        out.push(format!("ISO: {iso}"));
    }
    if let Some(f) = info.aperture {
        out.push(format!("f/{f:.1}"));
    }
    if let Some(exp) = info.exposure_time {
        out.push(format!("Exposure: {:.4}s", exp));
    }
    if let Some(eq) = info.equivalent_35mm() {
        out.push(format!("35mm eq: {eq:.0}mm"));
    }
    if let Some(gps) = info.gps {
        out.push(format!("GPS: {:.5}, {:.5}", gps.0, gps.1));
    }
    if let Some(title) = &info.title {
        out.push(format!("Title: {title}"));
    }
    if let Some(author) = &info.author {
        out.push(format!("Author: {author}"));
    }
    if !info.keywords.is_empty() {
        out.push(format!("Keywords: {}", info.keywords.join(", ")));
    }
    out
}
