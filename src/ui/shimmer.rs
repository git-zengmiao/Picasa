//! 「拷贝对象」时的光影扫描动画：在图片显示区域上自左向右掠过一道柔和高光。
//!
//! macOS 没有公开 Quick Look「拷贝对象」所用的光影动画接口，这里用 AppKit 绘制 +
//! 主线程定时器自行实现：视图覆盖图片显示矩形，按进度绘制一条余弦衰减的光带，
//! 动画结束后由运行时移除视图。

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSGraphicsContext, NSView};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGColor, CGContext};
use objc2_foundation::{MainThreadMarker, NSObjectProtocol, NSRect};

pub struct ShimmerIvars {
    /// 0..=1 表示光带从图片左侧扫到右侧；负数表示尚未开始（不绘制）。
    progress: Cell<f64>,
}

define_class!(
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[name = "PicasaShimmerView"]
    #[ivars = ShimmerIvars]
    pub struct ShimmerView;

    unsafe impl NSObjectProtocol for ShimmerView {}

    impl ShimmerView {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let progress = self.ivars().progress.get();
            if !(0.0..=1.0).contains(&progress) {
                return;
            }
            let bounds = self.bounds();
            let (w, h) = (bounds.size.width, bounds.size.height);
            if w <= 2.0 || h <= 2.0 {
                return;
            }
            let Some(ctx) = NSGraphicsContext::currentContext() else {
                return;
            };
            let cg = ctx.CGContext();
            // 光带宽度约为图片宽度的 28%，限制在 90..320pt。
            let band = (w * 0.28).clamp(90.0, 320.0);
            let half = band * 0.5;
            let center = -half + progress * (w + band);
            let left = (center - half).max(0.0);
            let right = (center + half).min(w);
            if right <= left {
                return;
            }
            let step = 2.0;
            let mut x = left;
            unsafe { CGContext::save_g_state(Some(&cg)) };
            // 整体轻压暗，提升光带在浅色图片上的可见度（形成「扫描」对比）。
            let veil = CGColor::new_generic_gray(0.0, 0.16);
            CGContext::set_fill_color_with_color(Some(&cg), Some(&veil));
            unsafe {
                CGContext::fill_rect(
                    Some(&cg),
                    CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w, h)),
                );
            }
            while x < right {
                let d = ((x + step * 0.5) - center).abs() / half;
                if d < 1.0 {
                    let fade = 1.0 - d * d;
                    let alpha = 0.68 * fade * fade;
                    let col_w = step.min(right - x);
                    let color = CGColor::new_generic_gray(1.0, alpha);
                    CGContext::set_fill_color_with_color(Some(&cg), Some(&color));
                    unsafe {
                        CGContext::fill_rect(
                            Some(&cg),
                            CGRect::new(CGPoint::new(x, 0.0), CGSize::new(col_w, h)),
                        );
                    }
                }
                x += step;
            }
            // 在光带正上方叠一条极窄的高亮芯，让光影更有层次。
            let core = (w * 0.045).clamp(14.0, 40.0);
            let core_left = (center - core * 0.5).max(0.0);
            let core_right = (center + core * 0.5).min(w);
            if core_right > core_left {
                let core_color = CGColor::new_generic_gray(1.0, 0.18);
                CGContext::set_fill_color_with_color(Some(&cg), Some(&core_color));
                unsafe {
                    CGContext::fill_rect(
                        Some(&cg),
                        CGRect::new(
                            CGPoint::new(core_left, 0.0),
                            CGSize::new(core_right - core_left, h),
                        ),
                    );
                    CGContext::restore_g_state(Some(&cg));
                }
            } else {
                unsafe { CGContext::restore_g_state(Some(&cg)) };
            }
        }
    }
);

impl ShimmerView {
    pub fn new(frame: NSRect, mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ShimmerIvars {
            progress: Cell::new(-1.0),
        });
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    /// 更新扫描进度（0..=1），触发重绘。
    pub fn set_progress(&self, progress: f64) {
        self.ivars().progress.set(progress);
        self.setNeedsDisplay(true);
    }
}

/// 创建覆盖图片显示区域的光影视图。
pub fn build_shimmer(frame: NSRect, mtm: MainThreadMarker) -> Retained<ShimmerView> {
    ShimmerView::new(frame, mtm)
}
