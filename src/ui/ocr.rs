//! Live Text OCR 结果窗口与提示气泡：靠近鼠标光标弹出，尺寸按内容自适应。

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSEvent, NSFloatingWindowLevel, NSFont,
    NSFontWeightMedium, NSPanel, NSScreen, NSScrollView, NSTextField, NSTextView, NSView, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use crate::config::Language;
use crate::ui::glass::glass_panel;

fn approx_width(text: &str, ascii_w: f64, wide_w: f64) -> f64 {
    text.chars()
        .map(|c| if c.is_ascii() { ascii_w } else { wide_w })
        .sum()
}

fn tr(lang: Language, zh: &'static str, tw: &'static str, en: &'static str) -> &'static str {
    match lang {
        Language::SimplifiedChinese => zh,
        Language::TraditionalChinese => tw,
        Language::English => en,
    }
}

/// 光标所在的屏幕，返回其可见区域（避开菜单栏 Dock）。
fn cursor_visible_frame() -> NSRect {
    let mouse = NSEvent::mouseLocation();
    if let Some(mtm) = MainThreadMarker::new() {
        for screen in NSScreen::screens(mtm).iter() {
            let f = screen.frame();
            if mouse.x >= f.origin.x
                && mouse.x <= f.origin.x + f.size.width
                && mouse.y >= f.origin.y
                && mouse.y <= f.origin.y + f.size.height
            {
                return screen.visibleFrame();
            }
        }
        if let Some(screen) = NSScreen::mainScreen(mtm) {
            return screen.visibleFrame();
        }
    }
    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1440.0, 900.0))
}

/// 把窗口 frame 放到鼠标光标附近：优先出现在光标右下方，空间不足时翻转到左/上方并夹在屏幕内。
fn place_near_cursor(frame_w: f64, frame_h: f64) -> NSPoint {
    let mouse = NSEvent::mouseLocation();
    let visible = cursor_visible_frame();
    let min_x = visible.origin.x + 8.0;
    let max_x = (visible.origin.x + visible.size.width - frame_w - 8.0).max(min_x);
    let min_y = visible.origin.y + 8.0;
    let max_y = (visible.origin.y + visible.size.height - frame_h - 8.0).max(min_y);
    let mut x = mouse.x + 12.0;
    if x + frame_w > visible.origin.x + visible.size.width - 8.0 {
        x = mouse.x - 12.0 - frame_w;
    }
    let mut y = mouse.y - 12.0 - frame_h;
    if y < min_y {
        y = mouse.y + 12.0;
    }
    NSPoint::new(x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

/// 构建并展示 OCR 结果窗口：按文本行数/长度自适应尺寸，出现在鼠标光标附近。
pub fn build_ocr_window(text: &str, lang: Language) -> Retained<NSWindow> {
    let mtm = MainThreadMarker::new().unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let max_line_w = lines
        .iter()
        .map(|l| approx_width(l, 7.2, 13.2))
        .fold(0.0f64, f64::max);
    // 窗口尺寸贴合文本内容：短文本是小窗口，长文本也不会占满屏幕。
    let content_w = (max_line_w + 36.0).clamp(340.0, 620.0);
    let content_h = ((lines.len().max(1) as f64) * 21.0 + 64.0).clamp(190.0, 460.0);
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    let frame = NSWindow::frameRectForContentRect_styleMask(
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(content_w, content_h)),
        style,
        mtm,
    );
    let origin = place_near_cursor(frame.size.width, frame.size.height);
    let win = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(content_w, content_h)),
            style,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { win.setReleasedWhenClosed(false) };
    win.setTitle(&NSString::from_str(tr(
        lang,
        "Picasa — 文字识别结果",
        "Picasa — 文字辨識結果",
        "Picasa — Live Text",
    )));
    win.setFrame_display(
        NSRect::new(origin, NSSize::new(frame.size.width, frame.size.height)),
        false,
    );
    win.setContentMinSize(NSSize::new(280.0, 140.0));

    let content = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(content_w, content_h));
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), content);
    scroll.setHasVerticalScroller(true);
    scroll.setHasHorizontalScroller(false);
    scroll.setAutohidesScrollers(true);
    scroll.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    scroll.setDrawsBackground(true);

    let text_view = NSTextView::initWithFrame(NSTextView::alloc(mtm), content);
    text_view.setString(&NSString::from_str(text));
    text_view.setEditable(true);
    text_view.setSelectable(true);
    if let Some(font) = NSFont::userFontOfSize(13.0) {
        text_view.setFont(Some(&font));
    }
    text_view.setMinSize(NSSize::new(0.0, 0.0));
    text_view.setMaxSize(NSSize::new(f64::MAX, f64::MAX));
    text_view.setVerticallyResizable(true);
    text_view.setHorizontallyResizable(false);
    text_view.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    if let Some(container) = unsafe { text_view.textContainer() } {
        container.setContainerSize(NSSize::new(content_w, f64::MAX));
        container.setWidthTracksTextView(true);
    }
    scroll.setDocumentView(Some(&text_view));
    win.setContentView(Some(&scroll));
    win.makeKeyAndOrderFront(None);
    win.makeFirstResponder(Some(&text_view));
    win
}

/// 构建 OCR 轻量提示气泡（未识别到文字/错误等），显示在鼠标光标附近。
pub fn build_ocr_toast(text: &str, _lang: Language) -> Retained<NSPanel> {
    let mtm = MainThreadMarker::new().unwrap();
    let tw = approx_width(text, 7.4, 13.2);
    let width = (tw + 34.0).clamp(132.0, 460.0);
    let height = 34.0;
    let label = unsafe { NSTextField::labelWithString(&NSString::from_str(text), mtm) };
    label.setFrame(NSRect::new(
        NSPoint::new(16.0, 8.0),
        NSSize::new(width - 32.0, 18.0),
    ));
    let medium = unsafe { NSFontWeightMedium };
    label.setFont(Some(&NSFont::systemFontOfSize_weight(12.5, medium)));
    label.setTextColor(Some(&NSColor::colorWithRed_green_blue_alpha(
        1.0, 1.0, 1.0, 0.95,
    )));
    label.setDrawsBackground(false);
    label.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
    label.setToolTip(Some(&NSString::from_str(text)));

    let holder = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
    );
    unsafe { holder.addSubview(&label) };
    let glass = glass_panel(
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
        &holder,
        height / 2.0,
    );
    let origin = place_near_cursor(width, height);
    let panel = unsafe {
        NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            NSRect::new(origin, NSSize::new(width, height)),
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    panel.setFloatingPanel(true);
    panel.setHidesOnDeactivate(false);
    panel.setLevel(NSFloatingWindowLevel);
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    panel.setIgnoresMouseEvents(true);
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setContentView(Some(&glass));
    panel.orderFront(None);
    panel
}
