//! 启动引导窗口与快捷键列表窗口。

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadOnly};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSBackingStoreType,
    NSButton, NSColor, NSFont, NSFontWeightMedium, NSFontWeightSemibold, NSImage, NSImageScaling,
    NSImageView, NSTextField, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSData, NSPoint, NSRect, NSSize, NSString};

use crate::config::{Language, Preferences};
use crate::domain::shortcuts::default_shortcuts;
use crate::platform::menu::Command;

fn make_button(
    title: &str,
    cmd: Command,
    x: f64,
    y: f64,
    w: f64,
    target: &AnyObject,
) -> Retained<NSButton> {
    let mtm = MainThreadMarker::new().unwrap();
    let btn = NSButton::initWithFrame(
        NSButton::alloc(mtm),
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, 28.0)),
    );
    btn.setTitle(&NSString::from_str(title));
    btn.setTag(cmd.tag());
    unsafe {
        btn.setTarget(Some(target));
        btn.setAction(Some(objc2::sel!(menuAction:)));
    }
    btn
}

fn centered_window(mtm: MainThreadMarker, title: &str, w: f64, h: f64) -> Retained<NSWindow> {
    let screen = objc2_app_kit::NSScreen::mainScreen(mtm)
        .map(|s| s.visibleFrame())
        .unwrap_or(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(1440.0, 900.0),
        ));
    let rect = NSRect::new(
        NSPoint::new(
            screen.origin.x + (screen.size.width - w) / 2.0,
            screen.origin.y + (screen.size.height - h) / 2.0,
        ),
        NSSize::new(w, h),
    );
    let win = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            rect,
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { win.setReleasedWhenClosed(false) };
    win.setTitle(&NSString::from_str(title));
    win
}

/// 启动引导窗口。
pub fn build_launch_guide(prefs: &Preferences, target: &AnyObject) -> Retained<NSWindow> {
    let mtm = MainThreadMarker::new().unwrap();
    let s = prefs.language.strings();
    let win = centered_window(mtm, s.launch_guide_title, 560.0, 320.0);
    let content = win.contentView().unwrap();

    let title =
        unsafe { NSTextField::labelWithString(&NSString::from_str(s.launch_guide_title), mtm) };
    title.setFrame(NSRect::new(
        NSPoint::new(24.0, 260.0),
        NSSize::new(500.0, 32.0),
    ));
    title.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize(20.0)));
    unsafe { content.addSubview(&title) };

    let body =
        unsafe { NSTextField::labelWithString(&NSString::from_str(s.launch_guide_body), mtm) };
    body.setFrame(NSRect::new(
        NSPoint::new(24.0, 180.0),
        NSSize::new(510.0, 70.0),
    ));
    unsafe { content.addSubview(&body) };

    content.addSubview(&make_button(
        s.grant_full_disk,
        Command::GrantFullDisk,
        24.0,
        120.0,
        160.0,
        target,
    ));
    content.addSubview(&make_button(
        s.add_authorized_folder,
        Command::AddAuthorizedFolder,
        196.0,
        120.0,
        160.0,
        target,
    ));
    content.addSubview(&make_button(
        s.set_default_app,
        Command::SetDefaultApp,
        368.0,
        120.0,
        160.0,
        target,
    ));
    content.addSubview(&make_button(
        s.permissions_ok,
        Command::PermissionsOk,
        24.0,
        60.0,
        140.0,
        target,
    ));

    win.makeKeyAndOrderFront(None);
    win
}

/// 快捷键列表窗口（按 K 打开，可自定义）。
pub fn build_shortcuts_window(prefs: &Preferences, target: &AnyObject) -> Retained<NSWindow> {
    let mtm = MainThreadMarker::new().unwrap();
    let lang = prefs.language;
    let loc = |zh: &'static str, tw: &'static str, en: &'static str| match lang {
        Language::SimplifiedChinese => zh,
        Language::TraditionalChinese => tw,
        Language::English => en,
    };
    let rows = default_shortcuts();
    // 底部预留 60pt 给“关闭”按钮，避免最后几行与按钮重叠。
    let h = rows.len() as f64 * 18.0 + 116.0;
    let win = centered_window(mtm, loc("快捷键", "快捷鍵", "Keyboard Shortcuts"), 420.0, h);
    let content = win.contentView().unwrap();
    let header = unsafe {
        NSTextField::labelWithString(
            &NSString::from_str(loc(
                "快捷键（可在偏好设置中自定义）",
                "快捷鍵（可在偏好設定中自訂）",
                "Keyboard shortcuts (customizable in Preferences)",
            )),
            mtm,
        )
    };
    header.setFrame(NSRect::new(
        NSPoint::new(16.0, h - 36.0),
        NSSize::new(388.0, 24.0),
    ));
    unsafe { content.addSubview(&header) };
    for (i, (action, combo)) in rows.iter().enumerate() {
        // 两列固定布局：CJK 标签与拉丁字符宽度不同，用格式补空格无法对齐。
        let y = h - 60.0 - i as f64 * 18.0;
        let label =
            unsafe { NSTextField::labelWithString(&NSString::from_str(action.label(lang)), mtm) };
        label.setFrame(NSRect::new(NSPoint::new(20.0, y), NSSize::new(170.0, 18.0)));
        label.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize(11.5)));
        unsafe { content.addSubview(&label) };
        let keys = unsafe {
            NSTextField::labelWithString(
                &NSString::from_str(prefs.shortcut(*action).unwrap_or(combo)),
                mtm,
            )
        };
        keys.setFrame(NSRect::new(
            NSPoint::new(200.0, y),
            NSSize::new(204.0, 18.0),
        ));
        keys.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize(11.5)));
        unsafe { content.addSubview(&keys) };
    }
    content.addSubview(&make_button(
        loc("关闭", "關閉", "Close"),
        Command::CloseWindow,
        16.0,
        16.0,
        80.0,
        target,
    ));
    win.makeKeyAndOrderFront(None);
    win
}

/// 关于窗口内嵌的应用图标（与 Dock / 应用包图标一致）。
const ABOUT_ICON_PNG: &[u8] = include_bytes!("../../assets/AppIcon_256.png");

fn about_label(
    text: &str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    size: f64,
    bold: bool,
    color: &NSColor,
) -> Retained<NSTextField> {
    let mtm = MainThreadMarker::new().unwrap();
    let field = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    field.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
    let font = if bold {
        NSFont::systemFontOfSize_weight(size, unsafe { NSFontWeightSemibold })
    } else {
        NSFont::systemFontOfSize_weight(size, unsafe { NSFontWeightMedium })
    };
    field.setFont(Some(&font));
    field.setTextColor(Some(color));
    field.setDrawsBackground(false);
    field
}

/// 关于窗口：应用图标、名称、版本、简介与技术栈（按语言本地化）。
pub fn build_about_window(prefs: &Preferences, target: &AnyObject) -> Retained<NSWindow> {
    let mtm = MainThreadMarker::new().unwrap();
    let version_text = format!("v{}", env!("CARGO_PKG_VERSION"));
    let (win_title, tagline, features, tech, copyright, ok_label) = match prefs.language {
        Language::SimplifiedChinese => (
            "关于 Picasa",
            "专为 macOS 打造的原生图片浏览器",
            "缩放平移 · 裁剪旋转 · 专业 EXIF · 标签 · OCR · 桌面钉图",
            "纯 Rust · AppKit / ImageIO / Vision",
            "© 2026 Picasa. 保留所有权利。",
            "好",
        ),
        Language::TraditionalChinese => (
            "關於 Picasa",
            "專為 macOS 打造的原生圖片瀏覽器",
            "縮放平移 · 裁剪旋轉 · 專業 EXIF · 標籤 · OCR · 桌面釘圖",
            "純 Rust · AppKit / ImageIO / Vision",
            "© 2026 Picasa. 保留所有權利。",
            "好",
        ),
        Language::English => (
            "About Picasa",
            "A native image viewer built for macOS",
            "Zoom & Pan · Crop & Rotate · EXIF · Tags · OCR · Desktop Pins",
            "Pure Rust · AppKit / ImageIO / Vision",
            "© 2026 Picasa. All rights reserved.",
            "OK",
        ),
    };
    let win = centered_window(mtm, win_title, 440.0, 276.0);
    if let Some(appearance) = NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }) {
        win.setAppearance(Some(&appearance));
    }
    let content = win.contentView().unwrap();
    content.setWantsLayer(true);
    let background = NSColor::colorWithRed_green_blue_alpha(0.075, 0.085, 0.105, 1.0);
    if let Some(layer) = content.layer() {
        layer.setBackgroundColor(Some(&background.CGColor()));
    }

    // 应用图标
    let icon_data = unsafe {
        NSData::initWithBytes_length(
            NSData::alloc(),
            ABOUT_ICON_PNG.as_ptr().cast(),
            ABOUT_ICON_PNG.len(),
        )
    };
    if let Some(icon) = NSImage::initWithData(NSImage::alloc(), &icon_data) {
        let icon_view = NSImageView::initWithFrame(
            NSImageView::alloc(mtm),
            NSRect::new(NSPoint::new(28.0, 148.0), NSSize::new(92.0, 92.0)),
        );
        icon_view.setImage(Some(&icon));
        icon_view.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        content.addSubview(&icon_view);
    }

    let white = NSColor::colorWithRed_green_blue_alpha(1.0, 1.0, 1.0, 0.96);
    let soft = NSColor::colorWithRed_green_blue_alpha(0.84, 0.87, 0.92, 0.90);
    let dim = NSColor::colorWithRed_green_blue_alpha(0.62, 0.67, 0.74, 0.92);

    content.addSubview(&about_label(
        "Picasa", 140.0, 190.0, 260.0, 36.0, 26.0, true, &white,
    ));
    content.addSubview(&about_label(
        &version_text,
        142.0,
        168.0,
        240.0,
        18.0,
        12.0,
        false,
        &dim,
    ));
    content.addSubview(&about_label(
        tagline, 142.0, 144.0, 270.0, 20.0, 12.5, false, &soft,
    ));

    content.addSubview(&about_label(
        features, 28.0, 102.0, 384.0, 20.0, 11.5, false, &soft,
    ));
    content.addSubview(&about_label(
        tech, 28.0, 80.0, 384.0, 18.0, 11.5, false, &dim,
    ));
    content.addSubview(&about_label(
        copyright, 28.0, 48.0, 300.0, 18.0, 10.5, false, &dim,
    ));

    let ok = make_button(ok_label, Command::CloseWindow, 350.0, 16.0, 64.0, target);
    ok.setKeyEquivalent(&NSString::from_str("\r"));
    content.addSubview(&ok);

    win.makeKeyAndOrderFront(None);
    win
}
