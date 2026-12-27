//! 底部缩略图栏：基于 ImageIO 缩略图，点击跳转到指定索引。
//!
//! 缩略图解码不在本模块同步进行：命中缓存直接复用，未命中由运行时按可见区域
//! 登记后台任务生成后回填，避免切换界面时出现彩色转圈光标。缩略图栏放在横向
//! `NSScrollView` 中，数量超过窗口宽度时可以左右滚动。
//!
//! 大集合（尤其是「穿透子文件夹」）下只为可见区加预取边距创建按钮：文档视图宽度
//! 仍按总数计算以保证滚动条范围正确，但 NSButton 的数量与图片总数无关。

use std::collections::HashSet;
use std::ops::Range;
use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadOnly};
use objc2_app_kit::{
    NSButton, NSCellImagePosition, NSColor, NSImage, NSScrollView, NSScrollerStyle, NSView,
};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use crate::domain::collection::ImageEntry;
use crate::platform::imageio;
use crate::ui::scroll::{make_strip_scroll_view, scroll_to};

/// 缩略图点击 tag 基线。
///
/// 必须高于设置项(20_000)、侧栏(30_000)、标签按钮(40_000)等区间：穿透子文件夹后
/// 集合轻松过万，旧基线 10_000 会让第 10_001 张起的按钮 tag 落进设置项区间而失效。
pub const THUMB_TAG_BASE: isize = 1_000_000;

/// 缩略图缓存键：路径 + 生成时的像素边长。
pub type ThumbKey = (PathBuf, usize);
pub type ThumbCache = std::collections::HashMap<ThumbKey, CFRetained<CGImage>>;

/// 只登记当前索引附近这一段的缩略图任务，避免一次生成整库缩略图。
pub const THUMB_WINDOW: usize = 24;

/// 可见区两侧额外保留的按钮数：滚动时提前备好，避免露出空白格。
const THUMB_WINDOW_MARGIN: i64 = 8;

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

/// 单个缩略图按钮的正方形边长（含内边距）。
pub fn bar_button_side(thumb_size: f64) -> f64 {
    thumb_size + CELL_PAD
}

/// 第 `index` 个按钮的左边界（文档坐标）。
pub fn bar_item_x(index: usize, thumb_size: f64) -> f64 {
    BAR_MARGIN + index as f64 * bar_step(thumb_size)
}

/// 依据裁剪区域的横向位置与宽度，算出应当存在的按钮索引范围（含两侧预取边距）。
///
/// 纯计算，控件数量与 `count` 无关；`count` 只用来裁剪上界。
pub fn visible_index_range(
    origin_x: f64,
    width: f64,
    thumb_size: f64,
    count: usize,
) -> Range<usize> {
    let step = bar_step(thumb_size);
    if count == 0 || width <= 0.0 || step <= 0.0 {
        return 0..0;
    }
    let first = ((origin_x - BAR_MARGIN) / step).floor() as i64 - THUMB_WINDOW_MARGIN;
    // +1 把右边界所覆盖的那一格也纳入。
    let last = ((origin_x + width - BAR_MARGIN) / step).ceil() as i64 + THUMB_WINDOW_MARGIN + 1;
    let upper = count as i64;
    let start = first.clamp(0, upper) as usize;
    let end = last.clamp(0, upper) as usize;
    start..end.max(start)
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

#[allow(clippy::too_many_arguments)]
fn make_button(
    mtm: MainThreadMarker,
    index: usize,
    path: &Path,
    current: usize,
    thumb_size: f64,
    target: &AnyObject,
    cache: &ThumbCache,
) -> Retained<NSButton> {
    let height = bar_height(thumb_size);
    let button_side = bar_button_side(thumb_size);
    let btn = NSButton::initWithFrame(
        NSButton::alloc(mtm),
        NSRect::new(
            NSPoint::new(bar_item_x(index, thumb_size), (height - button_side) / 2.0),
            NSSize::new(button_side, button_side),
        ),
    );
    btn.setTitle(&NSString::from_str(""));
    btn.setTag(THUMB_TAG_BASE + index as isize);
    btn.setRefusesFirstResponder(true);
    btn.setToolTip(Some(&NSString::from_str(
        &path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
    )));
    let size = thumbnail_size_px(thumb_size);
    if let Some(cg) = cache.get(&(path.to_path_buf(), size)) {
        apply_thumbnail(&btn, cg, thumb_size);
    }
    style_selection(&btn, index == current);
    unsafe {
        btn.setTarget(Some(target));
        btn.setAction(Some(objc2::sel!(menuAction:)));
    }
    btn
}

/// 让文档视图只保留 `range` 内的按钮：已有按钮原地复用，缺的补上、越界的移除。
/// 复杂度只与窗口大小有关，与集合总量无关。
#[allow(clippy::too_many_arguments)]
pub fn sync_bar_buttons(
    doc: &NSView,
    entries: &[ImageEntry],
    range: Range<usize>,
    current: usize,
    thumb_size: f64,
    target: &AnyObject,
    cache: &ThumbCache,
) {
    let mtm = MainThreadMarker::new().expect("缩略图栏必须在主线程更新");
    let mut present = HashSet::new();
    let mut stale = Vec::new();
    for sub in doc.subviews().iter() {
        let Ok(btn) = sub.clone().downcast::<NSButton>() else {
            continue;
        };
        let tag = btn.tag();
        if tag < THUMB_TAG_BASE {
            continue;
        }
        let idx = (tag - THUMB_TAG_BASE) as usize;
        if range.contains(&idx) {
            present.insert(idx);
            // 选中态可能已随翻页变化，但按钮存在时由 `update_selection` 统一刷新。
        } else {
            stale.push(btn);
        }
    }
    for btn in stale {
        unsafe { btn.removeFromSuperview() };
    }
    for idx in range {
        if present.contains(&idx) {
            continue;
        }
        let Some(entry) = entries.get(idx) else {
            continue;
        };
        let btn = make_button(mtm, idx, &entry.path, current, thumb_size, target, cache);
        doc.addSubview(&btn);
    }
}

/// 构建横向可滚动缩略图栏（高度 `bar_height(thumb_size)`）。
///
/// 文档视图宽度按 `entries.len()` 计算以保留正确滚动范围，但只创建当前滚动位置
/// 附近的按钮；后续滚动由 `sync_bar_buttons` 增量维护。
#[allow(clippy::too_many_arguments)]
pub fn build_bar(
    entries: &[ImageEntry],
    current: usize,
    thumb_size: f64,
    target: &AnyObject,
    cache: &ThumbCache,
    width: f64,
) -> Retained<NSScrollView> {
    let mtm = MainThreadMarker::new().expect("缩略图栏必须在主线程创建");
    let height = bar_height(thumb_size);
    let doc_w = (BAR_MARGIN * 2.0 + entries.len() as f64 * bar_step(thumb_size)).max(width);
    let doc = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(doc_w, height)),
    );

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

    let center = bar_item_x(current, thumb_size) + bar_button_side(thumb_size) / 2.0;
    let max_x = (doc_w - width).max(0.0);
    let origin_x = (center - width / 2.0).clamp(0.0, max_x);
    let range = visible_index_range(origin_x, width, thumb_size, entries.len());
    sync_bar_buttons(&doc, entries, range, current, thumb_size, target, cache);
    scroll_to(&scroll, origin_x, 0.0);
    scroll
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_range_is_bounded_by_count() {
        assert_eq!(visible_index_range(0.0, 600.0, 48.0, 0), 0..0);
        let r = visible_index_range(0.0, 600.0, 48.0, 10_000);
        assert!(r.start == 0);
        assert!(r.end >= 10);
        assert!(r.end <= 10_000);
        // 无论集合多大，窗口内按钮数只由视口宽度和边距决定。
        assert!(r.end - r.start < 40);
    }

    #[test]
    fn visible_range_follows_scroll_offset() {
        let step = bar_step(48.0);
        let a = visible_index_range(0.0, 600.0, 48.0, 10_000);
        let b = visible_index_range(500.0 * step, 600.0, 48.0, 10_000);
        assert!(b.start > a.start);
        assert!(b.end > a.end);
        assert!(b.contains(&500));
    }

    #[test]
    fn item_position_matches_step() {
        let step = bar_step(48.0);
        assert_eq!(bar_item_x(0, 48.0), BAR_MARGIN);
        assert!((bar_item_x(3, 48.0) - (BAR_MARGIN + 3.0 * step)).abs() < f64::EPSILON);
    }
}
