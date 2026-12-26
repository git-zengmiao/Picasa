//! 裁剪编辑模式的界面：在画布上绘制四角 L 形调节柄、暗化选区外区域与构图网格，
//! 以及底部浮动的「取消 / 完成」玻璃胶囊按钮；并提供四角/四边调节柄对应的鼠标光标。

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSButton, NSColor, NSCursor, NSCursorFrameResizeDirections, NSCursorFrameResizePosition,
    NSFont, NSFontWeightMedium, NSFontWeightSemibold, NSView,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColor, CGContext, CGLineCap, CGLineJoin};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use crate::config::Language;
use crate::domain::edit::{CropGrip, CropRect};
use crate::ui::glass::glass_pill;

/// 四角调节柄的臂长与线宽（视图点）。
const GRIP_ARM: f64 = 20.0;
const GRIP_WIDTH: f64 = 4.5;
/// 浮动按钮胶囊的高度与按钮高度。
const BAR_HEIGHT: f64 = 42.0;
const BAR_BUTTON_HEIGHT: f64 = 32.0;

fn top_left_rect(x: f64, y: f64, w: f64, h: f64, view_h: f64) -> CGRect {
    // 视图坐标左上原点 -> CoreGraphics 左下原点。
    CGRect::new(
        CGPoint::new(x, view_h - y - h),
        CGSize::new(w.max(0.0), h.max(0.0)),
    )
}

fn fill_region(cg: &CGContext, x: f64, y: f64, w: f64, h: f64, view_h: f64, color: &CGColor) {
    if w <= 0.5 || h <= 0.5 {
        return;
    }
    CGContext::set_fill_color_with_color(Some(cg), Some(color));
    unsafe { CGContext::fill_rect(Some(cg), top_left_rect(x, y, w, h, view_h)) };
}

fn stroke_bracket(cg: &CGContext, points: [(f64, f64); 3], view_h: f64) {
    unsafe {
        CGContext::begin_path(Some(cg));
        CGContext::move_to_point(Some(cg), points[0].0, view_h - points[0].1);
        CGContext::add_line_to_point(Some(cg), points[1].0, view_h - points[1].1);
        CGContext::add_line_to_point(Some(cg), points[2].0, view_h - points[2].1);
        CGContext::stroke_path(Some(cg));
    }
}

/// 绘制裁剪叠加层：`selection` 为视图坐标（左上原点）中的选区矩形。
/// `show_grid` 为 true 时（拖拽期间）显示三分构图线。
pub fn draw_crop_overlay(
    cg: &CGContext,
    view_w: f64,
    view_h: f64,
    selection: CropRect,
    show_grid: bool,
) {
    let (w, h) = (view_w.max(1.0), view_h.max(1.0));
    unsafe { CGContext::save_g_state(Some(cg)) };

    // 选区之外整体压暗（与系统裁剪界面一致），选区内部保持原亮度。
    let dim = CGColor::new_generic_gray(0.0, 0.62);
    let sx0 = selection.x.clamp(0.0, w);
    let sx1 = (selection.x + selection.width).clamp(0.0, w);
    let sy0 = selection.y.clamp(0.0, h);
    let sy1 = (selection.y + selection.height).clamp(0.0, h);
    fill_region(cg, 0.0, 0.0, w, sy0, h, &dim);
    fill_region(cg, 0.0, sy1, w, h - sy1, h, &dim);
    if sy1 > sy0 {
        fill_region(cg, 0.0, sy0, sx0, sy1 - sy0, h, &dim);
        fill_region(cg, sx1, sy0, w - sx1, sy1 - sy0, h, &dim);
    }

    // 选区细边框。
    let border = CGColor::new_generic_gray(1.0, 0.55);
    CGContext::set_stroke_color_with_color(Some(cg), Some(&border));
    CGContext::set_line_width(Some(cg), 1.0);
    unsafe {
        CGContext::stroke_rect(
            Some(cg),
            top_left_rect(
                selection.x,
                selection.y,
                selection.width,
                selection.height,
                h,
            ),
        );
    }

    if show_grid && selection.width > 12.0 && selection.height > 12.0 {
        let grid = CGColor::new_generic_gray(1.0, 0.30);
        CGContext::set_stroke_color_with_color(Some(cg), Some(&grid));
        CGContext::set_line_width(Some(cg), 1.0);
        let x = selection.x;
        let y = selection.y;
        let sw = selection.width;
        let sh = selection.height;
        for i in 1..=2 {
            let f = i as f64 / 3.0;
            unsafe {
                CGContext::begin_path(Some(cg));
                CGContext::move_to_point(Some(cg), x + sw * f, h - y);
                CGContext::add_line_to_point(Some(cg), x + sw * f, h - (y + sh));
                CGContext::stroke_path(Some(cg));
                CGContext::begin_path(Some(cg));
                CGContext::move_to_point(Some(cg), x, h - (y + sh * f));
                CGContext::add_line_to_point(Some(cg), x + sw, h - (y + sh * f));
                CGContext::stroke_path(Some(cg));
            }
        }
    }

    // 四角 L 形调节柄：圆角外拐角、圆头线帽，白色高亮并带暗色描边提升对比度。
    let x0 = selection.x;
    let y0 = selection.y;
    let x1 = selection.x + selection.width;
    let y1 = selection.y + selection.height;
    let arm = GRIP_ARM;
    let brackets: [[(f64, f64); 3]; 4] = [
        [(x0 + arm, y0), (x0, y0), (x0, y0 + arm)],
        [(x1 - arm, y0), (x1, y0), (x1, y0 + arm)],
        [(x0, y1 - arm), (x0, y1), (x0 + arm, y1)],
        [(x1, y1 - arm), (x1, y1), (x1 - arm, y1)],
    ];
    CGContext::set_line_cap(Some(cg), CGLineCap::Round);
    CGContext::set_line_join(Some(cg), CGLineJoin::Round);
    let halo = CGColor::new_generic_gray(0.0, 0.42);
    CGContext::set_stroke_color_with_color(Some(cg), Some(&halo));
    CGContext::set_line_width(Some(cg), GRIP_WIDTH + 2.6);
    for pts in brackets {
        stroke_bracket(cg, pts, h);
    }
    let white = CGColor::new_generic_gray(1.0, 0.98);
    CGContext::set_stroke_color_with_color(Some(cg), Some(&white));
    CGContext::set_line_width(Some(cg), GRIP_WIDTH);
    for pts in brackets {
        stroke_bracket(cg, pts, h);
    }

    unsafe { CGContext::restore_g_state(Some(cg)) };
}

fn rgba(r: f64, g: f64, b: f64, a: f64) -> Retained<NSColor> {
    NSColor::colorWithRed_green_blue_alpha(r, g, b, a)
}

fn pill_button(
    title: &str,
    tip: &str,
    sel: objc2::runtime::Sel,
    target: &AnyObject,
    frame: NSRect,
    background: Option<&NSColor>,
    font_weight: objc2_app_kit::NSFontWeight,
) -> Retained<NSButton> {
    let mtm = MainThreadMarker::new().unwrap();
    let btn = NSButton::initWithFrame(NSButton::alloc(mtm), frame);
    btn.setBordered(false);
    btn.setRefusesFirstResponder(true);
    btn.setTitle(&NSString::from_str(title));
    btn.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, font_weight)));
    btn.setContentTintColor(Some(&rgba(1.0, 1.0, 1.0, 0.96)));
    btn.setToolTip(Some(&NSString::from_str(tip)));
    btn.setWantsLayer(true);
    if let Some(layer) = btn.layer() {
        if let Some(bg) = background {
            layer.setBackgroundColor(Some(&bg.CGColor()));
        } else {
            layer.setBackgroundColor(Some(&NSColor::clearColor().CGColor()));
        }
        layer.setCornerRadius(frame.size.height / 2.0);
        layer.setMasksToBounds(true);
    }
    unsafe {
        btn.setTarget(Some(target));
        btn.setAction(Some(sel));
    }
    btn
}

/// 构建裁剪模式下居中的浮动按钮条：左侧「取消」，右侧高亮「完成」。
/// 返回 (胶囊视图, 宽, 高)。按钮动作由 `target` 的 `cropCancel:` / `cropDone:` 处理。
pub fn build_crop_bar(lang: Language, target: &AnyObject) -> (Retained<NSView>, f64, f64) {
    let mtm = MainThreadMarker::new().unwrap();
    let (cancel_title, cancel_tip, done_title, done_tip) = match lang {
        Language::SimplifiedChinese => ("取消", "取消裁剪（Esc）", "完成", "应用裁剪（Return）"),
        Language::TraditionalChinese => ("取消", "取消裁剪（Esc）", "完成", "套用裁剪（Return）"),
        Language::English => ("Cancel", "Cancel crop (Esc)", "Done", "Apply crop (Return)"),
    };
    let pad = 5.0;
    let gap = 6.0;
    let cancel_w = 72.0;
    let done_w = 72.0;
    let total_w = pad + cancel_w + gap + done_w + pad;
    let holder = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(total_w, BAR_HEIGHT)),
    );
    let by = (BAR_HEIGHT - BAR_BUTTON_HEIGHT) / 2.0;
    let cancel_bg = rgba(1.0, 1.0, 1.0, 0.16);
    let cancel = pill_button(
        cancel_title,
        cancel_tip,
        objc2::sel!(cropCancel:),
        target,
        NSRect::new(
            NSPoint::new(pad, by),
            NSSize::new(cancel_w, BAR_BUTTON_HEIGHT),
        ),
        Some(&cancel_bg),
        unsafe { NSFontWeightMedium },
    );
    let accent = NSColor::controlAccentColor();
    let done = pill_button(
        done_title,
        done_tip,
        objc2::sel!(cropDone:),
        target,
        NSRect::new(
            NSPoint::new(pad + cancel_w + gap, by),
            NSSize::new(done_w, BAR_BUTTON_HEIGHT),
        ),
        Some(&accent),
        unsafe { NSFontWeightSemibold },
    );
    unsafe {
        holder.addSubview(&cancel);
        holder.addSubview(&done);
    }
    let pill = glass_pill(
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(total_w, BAR_HEIGHT)),
        &holder,
    );
    (pill, total_w, BAR_HEIGHT)
}

/// 旧系统上可用的双向对角缩放光标（系统私有但长期稳定），不可用时退回水平缩放。
fn legacy_diagonal_cursor(north_west_south_east: bool) -> Retained<NSCursor> {
    let cls = objc2::class!(NSCursor);
    let sel = if north_west_south_east {
        objc2::sel!(_windowResizeNorthWestSouthEastCursor)
    } else {
        objc2::sel!(_windowResizeNorthEastSouthWestCursor)
    };
    unsafe {
        let responds: bool = objc2::msg_send![cls, respondsToSelector: sel];
        if responds {
            let obj: *mut AnyObject = objc2::msg_send![cls, performSelector: sel];
            if !obj.is_null()
                && let Some(cursor) = Retained::retain(obj.cast::<NSCursor>())
            {
                return cursor;
            }
        }
    }
    #[allow(deprecated)]
    NSCursor::resizeLeftRightCursor()
}

/// 矩形边框缩放手势光标（macOS 15+ 公开 API；旧系统按方向回退到传统缩放光标）。
fn frame_resize_cursor(position: NSCursorFrameResizePosition) -> Retained<NSCursor> {
    let cls = objc2::class!(NSCursor);
    let sel = objc2::sel!(frameResizeCursorFromPosition:inDirections:);
    let responds: bool = unsafe { objc2::msg_send![cls, respondsToSelector: sel] };
    if responds {
        return NSCursor::frameResizeCursorFromPosition_inDirections(
            position,
            NSCursorFrameResizeDirections::All,
        );
    }
    match position {
        NSCursorFrameResizePosition::TopLeft | NSCursorFrameResizePosition::BottomRight => {
            legacy_diagonal_cursor(true)
        }
        NSCursorFrameResizePosition::TopRight | NSCursorFrameResizePosition::BottomLeft => {
            legacy_diagonal_cursor(false)
        }
        NSCursorFrameResizePosition::Top | NSCursorFrameResizePosition::Bottom =>
        {
            #[allow(deprecated)]
            NSCursor::resizeUpDownCursor()
        }
        _ =>
        {
            #[allow(deprecated)]
            NSCursor::resizeLeftRightCursor()
        }
    }
}

/// 裁剪选区调节柄对应的鼠标光标：角柄为对角双箭头，上下边为上下箭头，左右边为左右箭头。
pub fn cursor_for_grip(grip: CropGrip) -> Retained<NSCursor> {
    let position = match grip {
        CropGrip::TopLeft => NSCursorFrameResizePosition::TopLeft,
        CropGrip::TopRight => NSCursorFrameResizePosition::TopRight,
        CropGrip::BottomLeft => NSCursorFrameResizePosition::BottomLeft,
        CropGrip::BottomRight => NSCursorFrameResizePosition::BottomRight,
        CropGrip::Top => NSCursorFrameResizePosition::Top,
        CropGrip::Bottom => NSCursorFrameResizePosition::Bottom,
        CropGrip::Left => NSCursorFrameResizePosition::Left,
        CropGrip::Right => NSCursorFrameResizePosition::Right,
    };
    frame_resize_cursor(position)
}
