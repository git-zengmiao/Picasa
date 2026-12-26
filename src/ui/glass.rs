//! Liquid Glass 浮层背景：macOS 26+ 使用系统 `NSGlassEffectView`，旧系统回退到
//! `NSVisualEffectView` 毛玻璃 + 圆角裁切，保证顶部工具栏与操作提示在任意图片上都清晰可读。

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSGlassEffectView,
    NSGlassEffectViewStyle, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial,
    NSVisualEffectState, NSVisualEffectView,
};
use objc2_foundation::{MainThreadMarker, NSRect};

/// 操作提示卡片的圆角半径：卡片较高，用胶囊半径会切掉两侧文字，固定用小圆角。
pub const PANEL_RADIUS: f64 = 14.0;

/// 创建指定圆角的玻璃容器，并把 `content`（尺寸与 `frame` 相同）嵌入玻璃内部。
///
/// 外观固定为深色，使文字与图标在浅色/深色图片上都有稳定对比度（对应 macOS 26
/// Liquid Glass 深色胶囊工具栏的观感）。
pub fn glass_panel(frame: NSRect, content: &NSView, radius: f64) -> Retained<NSView> {
    let mtm = MainThreadMarker::new().expect("玻璃浮层只能在主线程创建");
    let radius = radius.max(0.0);
    let dark_name = unsafe { NSAppearanceNameDarkAqua };
    let dark = NSAppearance::appearanceNamed(dark_name);
    if AnyClass::get(c"NSGlassEffectView").is_some() {
        let glass = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), frame);
        glass.setStyle(NSGlassEffectViewStyle::Regular);
        glass.setCornerRadius(radius);
        if let Some(dark) = dark.as_ref() {
            glass.setAppearance(Some(dark));
        }
        glass.setContentView(Some(content));
        glass.into_super()
    } else {
        let fx = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), frame);
        fx.setMaterial(NSVisualEffectMaterial::HUDWindow);
        fx.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
        fx.setState(NSVisualEffectState::Active);
        if let Some(dark) = dark.as_ref() {
            fx.setAppearance(Some(dark));
        }
        fx.setWantsLayer(true);
        if let Some(layer) = fx.layer() {
            layer.setCornerRadius(radius);
            layer.setMasksToBounds(true);
        }
        unsafe { fx.addSubview(content) };
        fx.into_super()
    }
}

/// 胶囊玻璃容器（工具栏分组）：圆角等于高度的一半。
pub fn glass_pill(frame: NSRect, content: &NSView) -> Retained<NSView> {
    glass_panel(frame, content, frame.size.height / 2.0)
}
