//! 底部缩略图栏：基于 ImageIO 缩略图，点击跳转到指定索引。
//!
//! 缩略图解码不在本模块同步进行：命中缓存直接复用，未命中由运行时按可见区域
//! 登记后台任务生成后回填，避免切换界面时出现彩色转圈光标。缩略图栏放在横向
//! `NSScrollView` 中，数量超过窗口宽度时可以左右滚动。

use std::collections::HashMap;
use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadOnly};
use objc2_app_kit::{
    NSButton, NSCellImagePosition, NSColor, NSImage, NSScrollView, NSScrollerStyle, NSView,
};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use crate::platform::imageio;
use crate::ui::scroll::{make_strip_scroll_view, scroll_to};

/// 缩略图点击 tag 基线（与 Command tag 区间不冲突）。
pub const THUMB_TAG_BASE: isize = 10_000;

/// 缩略图缓存键：路径 + 生成时的像素边长。
pub type ThumbKey = (PathBuf, usize);
pub type ThumbCache = HashMap<ThumbKey, CFRetained<CGImage>>;

/// 只登记当前索引附近这一段的缩略图任务，避免一次生成整库缩略图。
pub const THUMB_WINDOW: usize = 24;

/// 缩略图条水平留白与按钮间距。
pub const BAR_MARGIN: f64 = 6.0;
pub const BAR_SPACING: f64 = 6.0;
/// 缩略图按钮相对图像边长的额外内边距（选中描边与圆角留白）。
const CELL_PAD: f64 = 8.0;
/// 缩略图栏内部上/下留白总和。
const BAR_VPAD: f64 = 12.0;

pub fn thumbnail_size_px(points: f64) -> usize {
    (points * 2.0).round().max(32.0) as usize
}

/// 底部缩略图栏高度（与 `Runtime::apply_layout` 共用）。
pub fn bar_height(thumb_size: f64) -> f64 {
    thumb_size + BAR_VPAD
}

/// 每个缩略图按钮的水平步长（按钮宽度 + 间距）。
pub fn bar_step(thumb_size: f64) -> f64 {
    thumb_size + CELL_PAD + BAR_SPACING
}

fn rgba(r: f64, g: f64, b: f64, a: f64) -> Retained<NSColor> {
    NSColor::colorWithRed_green_blue_alpha(r, g, b, a)
}

/// 把一个已解码的 CGImage 装到按钮上：按原始宽高比缩放到 `points` 边长以内并居中，
/// 避免非正方形缩略图被拉伸变形。
pub fn apply_thumbnail(btn: &NSButton, cg: &CGImage, points: f64) {
    let (pw, ph) = imageio::image_size(cg);
    let (pw, ph) = (pw.max(1) as f64, ph.max(1) as f64);
    let scale = points / pw.max(ph);
    let size = NSSize::new((pw * scale).max(1.0), (ph * scale).max(1.0));
    let img = NSImage::initWithCGImage_size(NSImage::alloc(), cg, size);
    btn.setImage(Some(&img));
    btn.setImagePosition(NSCellImagePosition::ImageOnly);
    btn.setImageScaling(objc2_app_kit::NSImageScaling::ScaleNone);
}

/// 设置缩略图按钮的选中指示：强调色描边 + 轻微底色，去掉系统厚边框。
pub fn style_selection(btn: &NSButton, selected: bool) {
    btn.setBordered(false);
    btn.setWantsLayer(true);
    if let Some(layer) = btn.layer() {
        layer.setCornerRadius(7.0);
        if selected {
            let accent = NSColor::controlAccentColor();
            layer.setBorderWidth(2.5);
            layer.setBorderColor(Some(&accent.CGColor()));
            let fill = rgba(0.23, 0.47, 0.95, 0.18);
            layer.setBackgroundColor(Some(&fill.CGColor()));
        } else {
            layer.setBorderWidth(0.0);
            let fill = rgba(1.0, 1.0, 1.0, 0.05);
            layer.setBackgroundColor(Some(&fill.CGColor()));
        }
    }
}

/// 构建横向可滚动缩略图栏（高度 `bar_height(thumb_size)`）。
pub fn build_bar(
    paths: &[PathBuf],
    current: usize,
    thumb_size: f64,
    target: &AnyObject,
    cache: &ThumbCache,
    width: f64,
) -> Retained<NSScrollView> {
    let mtm = MainThreadMarker::new().unwrap();
    let height = bar_height(thumb_size);
    let step = bar_step(thumb_size);
    let button_side = thumb_size + CELL_PAD;
    let doc_w = (BAR_MARGIN * 2.0 + paths.len() as f64 * step).max(width);
    let doc = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(doc_w, height)),
    );
    let size = thumbnail_size_px(thumb_size);
    for (i, path) in paths.iter().enumerate() {
        let by = (height - button_side) / 2.0;
        let btn = NSButton::initWithFrame(
            NSButton::alloc(mtm),
            NSRect::new(
                NSPoint::new(BAR_MARGIN + i as f64 * step, by),
                NSSize::new(button_side, button_side),
            ),
        );
        btn.setTitle(&NSString::from_str(""));
        btn.setTag(THUMB_TAG_BASE + i as isize);
        btn.setRefusesFirstResponder(true);
        btn.setToolTip(Some(&NSString::from_str(
            &path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        )));
        if let Some(cg) = cache.get(&(path.clone(), size)) {
            apply_thumbnail(&btn, cg, thumb_size);
        }
        style_selection(&btn, i == current);
        unsafe {
            btn.setTarget(Some(target));
            btn.setAction(Some(objc2::sel!(menuAction:)));
        }
        doc.addSubview(&btn);
    }

    let scroll = make_strip_scroll_view(
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
        mtm,
    );
    scroll.setHasHorizontalScroller(true);
    scroll.setHasVerticalScroller(false);
    scroll.setAutohidesScrollers(true);
    scroll.setScrollerStyle(NSScrollerStyle::Overlay);
    scroll.setDrawsBackground(false);
    // 半透明深色底：缩略图条从画布底部浮起，在任意图片上都能看清边界。
    scroll.setWantsLayer(true);
    if let Some(layer) = scroll.layer() {
        let bg = rgba(0.075, 0.080, 0.095, 0.92);
        layer.setBackgroundColor(Some(&bg.CGColor()));
    }
    scroll.setDocumentView(Some(&doc));

    let center = BAR_MARGIN + current as f64 * step + button_side / 2.0;
    let max_x = (doc_w - width).max(0.0);
    scroll_to(&scroll, (center - width / 2.0).clamp(0.0, max_x), 0.0);
    scroll
}
