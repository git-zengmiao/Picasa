//! 偏好设置窗口：通用 / 看图 / 鼠标与翻页 / 贴图与 AI / 快捷键。

use std::cell::{Cell, RefCell};
use std::ptr::{NonNull, null_mut};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackgroundColorAttributeName, NSBackingStoreType, NSBezelStyle, NSButton, NSButtonType,
    NSColor, NSControl, NSControlStateValueOff, NSControlStateValueOn, NSEvent, NSEventMask,
    NSEventModifierFlags, NSEventType, NSFont, NSFontAttributeName, NSFontWeightMedium,
    NSForegroundColorAttributeName, NSImage, NSImageScaling, NSPopUpButton, NSSlider, NSTabView,
    NSTabViewItem, NSTextField, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSAttributedStringKey, NSDictionary, NSMutableAttributedString,
    NSObjectProtocol, NSPoint, NSRange, NSRect, NSSize, NSString,
};

use crate::config::{Language, Preferences};
use crate::domain::shortcuts::{KeyCombo, key_name};
use crate::domain::zoom::ZoomMode;
use crate::platform::hotkey;
use crate::platform::menu::Command;

pub const SETTING_TAG_BASE: isize = 20_000;

/// 6 种缩放模式的繁体与英文标签（简体由 `ZoomMode::label_zh` 提供）。
const ZOOM_LABELS_TW: [&str; 6] = [
    "等比適應視窗（完整顯示）",
    "拉伸鋪滿視窗（不保持比例）",
    "按視窗寬度適配（長圖/直圖，可上下平移）",
    "按視窗高度適配（寬圖，可左右平移）",
    "實際大小（100%，1 像素 = 1 螢幕像素）",
    "自由縮放（目前比例，可平移）",
];
const ZOOM_LABELS_EN: [&str; 6] = [
    "Fit Window (show all)",
    "Stretch to Fill (no aspect lock)",
    "Fit Width (pan vertically)",
    "Fit Height (pan horizontally)",
    "Actual Size (100%)",
    "Free Zoom (current scale)",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingControl {
    Language,
    Theme,
    OpenMode,
    ZoomMode,
    WheelBase,
    DragAction,
    DoubleClick,
    HdrMode,
    ZoomQuality,
    DisplayUnit,
    Background,
    SortKey,
    SlideshowInterval,
    PinOpacity,
    ThumbSize,
    ZoomSensitivity,
    AutoHideChrome,
    FixedTitlebar,
    ShowBottomThumbnails,
    ShowHints,
    LoopBrowsing,
    RandomPage,
    RecursiveSubfolders,
    ScrollEnhance,
    ScrollSmoothing,
    LongPressZoom,
    LogitechSideNav,
    PinShadow,
    OcrEnabled,
    ShowOcrButton,
    SubjectLift,
    HideDockIcon,
    QuitOnLastClose,
    ClearHistoryOnExit,
    ClearThumbCacheOnExit,
    ShowLaunchGuide,
    GenerateThumbnails,
    CursorAutoHide,
    // 高级 / 原先无 UI 入口的字段
    SortAscending,
    FormatFilter,
    ExcludedExtensions,
    ColorTagFilter,
    SlideshowRandom,
    SlideshowLoop,
    ShowToolbar,
    DoubleClickZoomFactor,
    FileChangePolicy,
    GlobalPinShortcut,
    PinTextFont,
    PinTextFontSize,
    PinTextMargin,
    PinTextMaxWidth,
}

impl SettingControl {
    pub fn tag(self) -> isize {
        SETTING_TAG_BASE + self as isize
    }

    /// 全部控件，顺序即 tag 顺序；新增变体必须同步追加。
    pub const ALL: [Self; 52] = [
        Self::Language,
        Self::Theme,
        Self::OpenMode,
        Self::ZoomMode,
        Self::WheelBase,
        Self::DragAction,
        Self::DoubleClick,
        Self::HdrMode,
        Self::ZoomQuality,
        Self::DisplayUnit,
        Self::Background,
        Self::SortKey,
        Self::SlideshowInterval,
        Self::PinOpacity,
        Self::ThumbSize,
        Self::ZoomSensitivity,
        Self::AutoHideChrome,
        Self::FixedTitlebar,
        Self::ShowBottomThumbnails,
        Self::ShowHints,
        Self::LoopBrowsing,
        Self::RandomPage,
        Self::RecursiveSubfolders,
        Self::ScrollEnhance,
        Self::ScrollSmoothing,
        Self::LongPressZoom,
        Self::LogitechSideNav,
        Self::PinShadow,
        Self::OcrEnabled,
        Self::ShowOcrButton,
        Self::SubjectLift,
        Self::HideDockIcon,
        Self::QuitOnLastClose,
        Self::ClearHistoryOnExit,
        Self::ClearThumbCacheOnExit,
        Self::ShowLaunchGuide,
        Self::GenerateThumbnails,
        Self::CursorAutoHide,
        Self::SortAscending,
        Self::FormatFilter,
        Self::ExcludedExtensions,
        Self::ColorTagFilter,
        Self::SlideshowRandom,
        Self::SlideshowLoop,
        Self::ShowToolbar,
        Self::DoubleClickZoomFactor,
        Self::FileChangePolicy,
        Self::GlobalPinShortcut,
        Self::PinTextFont,
        Self::PinTextFontSize,
        Self::PinTextMargin,
        Self::PinTextMaxWidth,
    ];

    pub fn from_tag(tag: isize) -> Option<Self> {
        let i: usize = (tag - SETTING_TAG_BASE).try_into().ok()?;
        Self::ALL.get(i).copied()
    }
}

/// 按偏好语言选择设置窗口文案。
fn tr(lang: Language, zh: &'static str, tw: &'static str, en: &'static str) -> &'static str {
    match lang {
        Language::SimplifiedChinese => zh,
        Language::TraditionalChinese => tw,
        Language::English => en,
    }
}

fn bind(view: &NSView, target: &AnyObject, control: SettingControl) {
    if let Some(control_view) = view.downcast_ref::<NSControl>() {
        unsafe {
            control_view.setTarget(Some(target));
            control_view.setAction(Some(objc2::sel!(settingChanged:)));
            control_view.setTag(control.tag());
        }
    }
}

/// 全局热键录制控件：点击后由用户按键生成组合键，而不是手工键入文本。
///
/// 录制期间通过本地事件监视器在菜单加速键派发之前截获按键，仅接受 Carbon
/// 全局热键支持的「修饰键 + 主键」组合；Esc 取消，点击其他位置自动退出录制。
pub struct HotkeyRecorderIvars {
    recording: Cell<bool>,
    combo: RefCell<String>,
    monitor: RefCell<Option<Retained<AnyObject>>>,
    recording_hint: RefCell<String>,
    empty_hint: RefCell<String>,
}

impl Drop for HotkeyRecorderIvars {
    fn drop(&mut self) {
        if let Some(monitor) = self.monitor.take() {
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
    }
}

define_class!(
    #[unsafe(super = NSButton)]
    #[thread_kind = MainThreadOnly]
    #[name = "PicasaHotkeyRecorder"]
    #[ivars = HotkeyRecorderIvars]
    pub struct HotkeyRecorder;

    unsafe impl NSObjectProtocol for HotkeyRecorder {}

    impl HotkeyRecorder {
        // 不调用 super：NSButton 的常规 click 不触发 action，
        // 只有录制成功或一键清除时才由本类主动发送 settingChanged:。
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            self.begin_recording();
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {}

        #[unsafe(method(clearHotkey:))]
        fn clear_hotkey(&self, _sender: Option<&AnyObject>) {
            self.commit(String::new());
        }
    }
);

impl HotkeyRecorder {
    pub fn new(
        frame: NSRect,
        combo: &str,
        recording_hint: &str,
        empty_hint: &str,
        target: &AnyObject,
    ) -> Retained<Self> {
        let mtm = MainThreadMarker::new().unwrap();
        let this = Self::alloc(mtm).set_ivars(HotkeyRecorderIvars {
            recording: Cell::new(false),
            combo: RefCell::new(combo.to_owned()),
            monitor: RefCell::new(None),
            recording_hint: RefCell::new(recording_hint.to_owned()),
            empty_hint: RefCell::new(empty_hint.to_owned()),
        });
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.setButtonType(NSButtonType::MomentaryChange);
        this.setBezelStyle(NSBezelStyle::Push);
        bind(&this, target, SettingControl::GlobalPinShortcut);
        this.update_title();
        this
    }

    /// 当前已录制的组合键描述（空字符串表示未设置）。
    pub fn combo(&self) -> String {
        self.ivars().combo.borrow().clone()
    }

    /// 仅更新显示，用于系统热键注册失败时回滚到已保存值。
    pub fn set_combo(&self, combo: &str) {
        *self.ivars().combo.borrow_mut() = combo.to_owned();
        self.update_title();
    }

    fn begin_recording(&self) {
        self.stop_recording();
        self.ivars().recording.set(true);
        self.setBezelColor(Some(&NSColor::controlAccentColor()));
        self.update_title();
        let ptr = NonNull::from(self);
        let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            let raw = event.as_ptr();
            let consumed = unsafe { ptr.as_ref().handle_event(event.as_ref()) };
            if consumed { null_mut() } else { raw }
        });
        let mask = NSEventMask::KeyDown | NSEventMask::LeftMouseDown;
        let monitor =
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &block) };
        *self.ivars().monitor.borrow_mut() = monitor;
    }

    fn stop_recording(&self) {
        self.ivars().recording.set(false);
        if let Some(monitor) = self.ivars().monitor.borrow_mut().take() {
            unsafe { NSEvent::removeMonitor(&monitor) };
        }
        self.setBezelColor(None);
        self.update_title();
    }

    /// 返回 true 表示事件已被录制器消费，不再继续派发。
    fn handle_event(&self, event: &NSEvent) -> bool {
        if !self.ivars().recording.get() {
            return false;
        }
        match event.r#type() {
            NSEventType::KeyDown => {
                if event.keyCode() == 53 {
                    self.stop_recording(); // Esc 取消录制
                    return true;
                }
                if let Some(chars) = event.charactersIgnoringModifiers() {
                    let flags = event.modifierFlags();
                    let combo = KeyCombo {
                        key: key_name(&chars.to_string(), event.keyCode()),
                        cmd: flags.contains(NSEventModifierFlags::Command),
                        alt: flags.contains(NSEventModifierFlags::Option),
                        ctrl: flags.contains(NSEventModifierFlags::Control),
                        shift: flags.contains(NSEventModifierFlags::Shift),
                    };
                    if hotkey::validate_combo(&combo) {
                        self.commit(combo.canonical());
                    }
                }
                // 录制期间吞掉所有按键，避免触发菜单命令或误切图。
                true
            }
            NSEventType::LeftMouseDown => {
                let mtm = MainThreadMarker::new().unwrap();
                let inside = event.window(mtm).is_some_and(|_| {
                    let p = self.convertPoint_fromView(event.locationInWindow(), None);
                    let b = self.bounds();
                    p.x >= b.origin.x
                        && p.x <= b.origin.x + b.size.width
                        && p.y >= b.origin.y
                        && p.y <= b.origin.y + b.size.height
                });
                if !inside {
                    self.stop_recording();
                }
                false
            }
            _ => false,
        }
    }

    fn commit(&self, combo: String) {
        self.stop_recording();
        *self.ivars().combo.borrow_mut() = combo;
        self.update_title();
        // 显式传入已绑定的 target/action（action 为 NULL 时 AppKit 不会发送消息）。
        let action = self.action();
        let target = self.target();
        unsafe { self.sendAction_to(action, target.as_deref()) };
    }

    fn update_title(&self) {
        let text = if self.ivars().recording.get() {
            return self.set_attributed_title(&self.ivars().recording_hint.borrow(), false);
        } else {
            let combo = self.ivars().combo.borrow();
            if combo.is_empty() {
                return self.set_attributed_title(&self.ivars().empty_hint.borrow(), false);
            }
            combo.clone()
        };
        self.set_attributed_title(&text, true);
    }

    fn set_attributed_title(&self, text: &str, keycaps: bool) {
        let title = build_keycap_title(text, keycaps, &self.ivars().empty_hint.borrow());
        self.setAttributedTitle(&title);
    }
}

/// 把组合键描述渲染为带浅灰底色的键帽序列；提示文案使用次要标签色。
fn build_keycap_title(
    text: &str,
    keycaps: bool,
    empty_hint: &str,
) -> Retained<NSMutableAttributedString> {
    let font = NSFont::systemFontOfSize_weight(12.0, unsafe { NSFontWeightMedium });
    let font_key: &'static NSAttributedStringKey = unsafe { NSFontAttributeName };
    let bg_key: &'static NSAttributedStringKey = unsafe { NSBackgroundColorAttributeName };
    let fg_key: &'static NSAttributedStringKey = unsafe { NSForegroundColorAttributeName };
    let plain_attrs = NSDictionary::from_slices(
        &[font_key, fg_key],
        &[
            &*font as &AnyObject,
            &*NSColor::secondaryLabelColor() as &AnyObject,
        ],
    );
    let cap_attrs = NSDictionary::from_slices(
        &[font_key, bg_key, fg_key],
        &[
            &*font as &AnyObject,
            &*NSColor::quaternaryLabelColor() as &AnyObject,
            &*NSColor::labelColor() as &AnyObject,
        ],
    );
    let title = NSMutableAttributedString::new();
    if keycaps {
        let caps = KeyCombo::parse(text).keycaps();
        for (i, cap) in caps.iter().enumerate() {
            if i > 0 {
                append_styled_run(&title, " ", &plain_attrs);
            }
            append_styled_run(&title, &format!(" {cap} "), &cap_attrs);
        }
    } else {
        let hint = if text.is_empty() { empty_hint } else { text };
        append_styled_run(&title, hint, &plain_attrs);
    }
    title
}

fn append_styled_run(
    target: &NSMutableAttributedString,
    text: &str,
    attrs: &NSDictionary<NSAttributedStringKey, AnyObject>,
) {
    let ns = NSString::from_str(text);
    let run = NSMutableAttributedString::initWithString(NSMutableAttributedString::alloc(), &ns);
    unsafe { run.addAttributes_range(attrs, NSRange::new(0, ns.length())) };
    target.appendAttributedString(&run);
}

/// 一键清除按钮：SF Symbol 圆形 ×，点击后清空录制器并同步注销全局热键。
fn clear_hotkey_button(
    recorder: &HotkeyRecorder,
    description: &str,
    x: f64,
    y: f64,
) -> Retained<NSButton> {
    let mtm = MainThreadMarker::new().unwrap();
    let btn = NSButton::initWithFrame(
        NSButton::alloc(mtm),
        NSRect::new(NSPoint::new(x, y), NSSize::new(24.0, 28.0)),
    );
    btn.setButtonType(NSButtonType::MomentaryChange);
    btn.setBordered(false);
    if let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str("xmark.circle.fill"),
        Some(&NSString::from_str(description)),
    ) {
        btn.setImage(Some(&image));
        btn.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        btn.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
    } else {
        btn.setTitle(&NSString::from_str("×"));
        btn.setFont(Some(&NSFont::systemFontOfSize(15.0)));
    }
    unsafe {
        btn.setTarget(Some(recorder.as_ref()));
        btn.setAction(Some(objc2::sel!(clearHotkey:)));
    }
    btn
}

fn label(text: &str, x: f64, y: f64, w: f64) -> Retained<NSTextField> {
    let mtm = MainThreadMarker::new().unwrap();
    let field = unsafe { NSTextField::labelWithString(&NSString::from_str(text), mtm) };
    field.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, 20.0)));
    field.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize(12.0)));
    field
}

fn popup(
    items: &[&str],
    selected: usize,
    x: f64,
    y: f64,
    w: f64,
    target: &AnyObject,
    control: SettingControl,
) -> Retained<NSPopUpButton> {
    let mtm = MainThreadMarker::new().unwrap();
    let pop = NSPopUpButton::initWithFrame_pullsDown(
        NSPopUpButton::alloc(mtm),
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, 24.0)),
        false,
    );
    let titles: Vec<objc2::rc::Retained<NSString>> =
        items.iter().map(|s| NSString::from_str(s)).collect();
    let refs: Vec<&NSString> = titles.iter().map(|s| s.as_ref()).collect();
    let titles = NSArray::from_slice(&refs);
    pop.addItemsWithTitles(&titles);
    pop.selectItemAtIndex(selected as isize);
    bind(&pop, target, control);
    pop
}

fn checkbox(
    title: &str,
    checked: bool,
    x: f64,
    y: f64,
    w: f64,
    target: &AnyObject,
    control: SettingControl,
) -> Retained<NSButton> {
    let mtm = MainThreadMarker::new().unwrap();
    let btn = NSButton::initWithFrame(
        NSButton::alloc(mtm),
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, 22.0)),
    );
    btn.setButtonType(NSButtonType::Switch);
    btn.setTitle(&NSString::from_str(title));
    btn.setState(if checked {
        NSControlStateValueOn
    } else {
        NSControlStateValueOff
    });
    bind(&btn, target, control);
    btn
}

fn slider(
    min: f64,
    max: f64,
    value: f64,
    x: f64,
    y: f64,
    w: f64,
    target: &AnyObject,
    control: SettingControl,
) -> Retained<NSSlider> {
    let mtm = MainThreadMarker::new().unwrap();
    let s = NSSlider::initWithFrame(
        NSSlider::alloc(mtm),
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, 22.0)),
    );
    s.setMinValue(min);
    s.setMaxValue(max);
    s.setDoubleValue(value);
    bind(&s, target, control);
    s
}

/// 可编辑的单行文本域；按回车或失焦时发送 `settingChanged:`。
fn text_field(
    value: &str,
    x: f64,
    y: f64,
    w: f64,
    target: &AnyObject,
    control: SettingControl,
) -> Retained<NSTextField> {
    let mtm = MainThreadMarker::new().unwrap();
    let field = NSTextField::initWithFrame(
        NSTextField::alloc(mtm),
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, 24.0)),
    );
    field.setStringValue(&NSString::from_str(value));
    field.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize(12.0)));
    bind(&field, target, control);
    field
}

fn action_button(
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
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, 26.0)),
    );
    btn.setTitle(&NSString::from_str(title));
    btn.setTag(cmd.tag());
    unsafe {
        btn.setTarget(Some(target));
        btn.setAction(Some(objc2::sel!(menuAction:)));
    }
    btn
}

fn page(mtm: MainThreadMarker) -> Retained<NSView> {
    NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(640.0, 440.0)),
    )
}

/// 构建偏好设置窗口。
///
/// 分页按用户心智模型归类：通用 / 看图 / 浏览与排序 / 鼠标与翻页 / 幻灯片 / 贴图与 AI。
pub fn build_settings_window(prefs: &Preferences, target: &AnyObject) -> Retained<NSWindow> {
    let mtm = MainThreadMarker::new().unwrap();
    let lang = prefs.language;
    let loc = |zh: &'static str, tw: &'static str, en: &'static str| tr(lang, zh, tw, en);
    let screen = objc2_app_kit::NSScreen::mainScreen(mtm)
        .map(|s| s.visibleFrame())
        .unwrap_or(NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(1440.0, 900.0),
        ));
    let win = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(
                NSPoint::new(
                    screen.origin.x + (screen.size.width - 660.0) / 2.0,
                    screen.origin.y + (screen.size.height - 490.0) / 2.0,
                ),
                NSSize::new(660.0, 490.0),
            ),
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Resizable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { win.setReleasedWhenClosed(false) };
    // 偏好窗口不参与 macOS 窗口恢复：否则崩溃/退出后重启会直接弹出偏好设置，
    // 看起来像「设置没生效」且掩盖了真正的看图主窗口。
    win.setRestorable(false);
    win.setTitle(&NSString::from_str(loc(
        "Picasa 偏好设置",
        "Picasa 偏好設定",
        "Picasa Preferences",
    )));

    let tabs = NSTabView::initWithFrame(
        NSTabView::alloc(mtm),
        NSRect::new(NSPoint::new(8.0, 8.0), NSSize::new(644.0, 474.0)),
    );

    // ---- 通用：语言/主题/启动与退出行为/权限与维护 ----
    let p = page(mtm);
    p.addSubview(&label(loc("语言", "語言", "Language"), 20.0, 400.0, 100.0));
    p.addSubview(&popup(
        &["简体中文", "繁體中文", "English"],
        prefs.language as usize,
        140.0,
        396.0,
        180.0,
        target,
        SettingControl::Language,
    ));
    p.addSubview(&label(loc("主题", "主題", "Theme"), 20.0, 366.0, 100.0));
    p.addSubview(&popup(
        &[
            loc("浅色", "淺色", "Light"),
            loc("深色", "深色", "Dark"),
            loc("玻璃", "玻璃", "Glass"),
        ],
        prefs.theme as usize,
        140.0,
        362.0,
        180.0,
        target,
        SettingControl::Theme,
    ));
    p.addSubview(&label(
        loc("打开方式", "開啟方式", "Open With"),
        20.0,
        332.0,
        100.0,
    ));
    p.addSubview(&popup(
        &[
            loc("看图窗口", "看圖視窗", "Viewer Window"),
            loc("钉在桌面", "釘在桌面", "Pin to Desktop"),
        ],
        prefs.open_mode as usize,
        140.0,
        328.0,
        180.0,
        target,
        SettingControl::OpenMode,
    ));
    p.addSubview(&checkbox(
        loc("显示启动引导界面", "顯示啟動引導介面", "Show Launch Guide"),
        prefs.show_launch_guide,
        20.0,
        288.0,
        260.0,
        target,
        SettingControl::ShowLaunchGuide,
    ));
    p.addSubview(&checkbox(
        loc("隐藏程序坞图标", "隱藏 Dock 圖示", "Hide Dock Icon"),
        prefs.hide_dock_icon,
        300.0,
        288.0,
        240.0,
        target,
        SettingControl::HideDockIcon,
    ));
    p.addSubview(&checkbox(
        loc(
            "关闭所有窗口退出应用",
            "關閉所有視窗結束程式",
            "Quit When Last Window Closes",
        ),
        prefs.quit_on_last_window_close,
        20.0,
        258.0,
        280.0,
        target,
        SettingControl::QuitOnLastClose,
    ));
    p.addSubview(&checkbox(
        loc(
            "退出时清空历史记录",
            "結束時清空歷史記錄",
            "Clear History on Quit",
        ),
        prefs.clear_history_on_exit,
        20.0,
        228.0,
        280.0,
        target,
        SettingControl::ClearHistoryOnExit,
    ));
    p.addSubview(&checkbox(
        loc(
            "退出时清除缩略图缓存",
            "結束時清除縮圖快取",
            "Clear Thumbnail Cache on Quit",
        ),
        prefs.clear_thumb_cache_on_exit,
        20.0,
        198.0,
        280.0,
        target,
        SettingControl::ClearThumbCacheOnExit,
    ));
    p.addSubview(&action_button(
        loc(
            "授予完全磁盘访问",
            "授予完整磁碟存取",
            "Grant Full Disk Access",
        ),
        Command::GrantFullDisk,
        20.0,
        140.0,
        180.0,
        target,
    ));
    p.addSubview(&action_button(
        loc("添加授权文件夹", "新增授權資料夾", "Add Authorized Folder"),
        Command::AddAuthorizedFolder,
        212.0,
        140.0,
        160.0,
        target,
    ));
    p.addSubview(&action_button(
        loc(
            "设为默认看图程序",
            "設為預設看圖程式",
            "Set as Default Viewer",
        ),
        Command::SetDefaultApp,
        384.0,
        140.0,
        160.0,
        target,
    ));
    p.addSubview(&action_button(
        loc("重置默认配置", "重置預設設定", "Reset Preferences"),
        Command::ResetConfig,
        20.0,
        92.0,
        140.0,
        target,
    ));
    p.addSubview(&action_button(
        loc("快捷键列表", "快捷鍵列表", "Shortcut List"),
        Command::ShowShortcuts,
        172.0,
        92.0,
        120.0,
        target,
    ));
    let t = tab_item(loc("通用", "一般", "General"), &p);
    tabs.addTabViewItem(&t);

    // ---- 看图：缩放、HDR、显示与界面元素 ----
    let p = page(mtm);
    let zoom_labels: Vec<&str> = match lang {
        Language::SimplifiedChinese => ZoomMode::ALL.iter().map(|m| m.label_zh()).collect(),
        Language::TraditionalChinese => ZOOM_LABELS_TW.to_vec(),
        Language::English => ZOOM_LABELS_EN.to_vec(),
    };
    p.addSubview(&label(
        loc(
            "图片缩放模式（6 种）",
            "圖片縮放模式（6 種）",
            "Zoom Mode (6 options)",
        ),
        20.0,
        400.0,
        220.0,
    ));
    p.addSubview(&popup(
        &zoom_labels,
        prefs.zoom_mode.index(),
        250.0,
        396.0,
        340.0,
        target,
        SettingControl::ZoomMode,
    ));
    p.addSubview(&label(
        loc("处理 HDR 图片", "處理 HDR 圖片", "HDR Handling"),
        20.0,
        366.0,
        180.0,
    ));
    p.addSubview(&popup(
        &[
            loc("自动", "自動", "Auto"),
            loc("始终启用 HDR", "始終啟用 HDR", "Always Enable HDR"),
            loc("始终禁用 HDR", "始終停用 HDR", "Always Disable HDR"),
        ],
        prefs.hdr_mode as usize,
        250.0,
        362.0,
        180.0,
        target,
        SettingControl::HdrMode,
    ));
    p.addSubview(&label(
        loc("缩放质量", "縮放品質", "Zoom Quality"),
        20.0,
        332.0,
        180.0,
    ));
    p.addSubview(&popup(
        &[
            loc("线性", "線性", "Linear"),
            loc("栅格（邻近）", "柵格（鄰近）", "Nearest Neighbor"),
        ],
        prefs.zoom_quality as usize,
        250.0,
        328.0,
        180.0,
        target,
        SettingControl::ZoomQuality,
    ));
    p.addSubview(&label(
        loc("显示单位", "顯示單位", "Display Unit"),
        20.0,
        298.0,
        180.0,
    ));
    p.addSubview(&popup(
        &[
            loc("屏幕点", "螢幕點", "Points"),
            loc("像素", "像素", "Pixels"),
        ],
        prefs.display_unit as usize,
        250.0,
        294.0,
        180.0,
        target,
        SettingControl::DisplayUnit,
    ));
    p.addSubview(&label(
        loc("透明背景", "透明背景", "Image Background"),
        20.0,
        264.0,
        180.0,
    ));
    p.addSubview(&popup(
        &[
            loc("棋盘格", "棋盤格", "Checkerboard"),
            loc("深色", "深色", "Dark"),
            loc("白色", "白色", "White"),
        ],
        prefs.background as usize,
        250.0,
        260.0,
        180.0,
        target,
        SettingControl::Background,
    ));
    p.addSubview(&checkbox(
        loc(
            "自动隐藏标题栏与工具条",
            "自動隱藏標題列與工具列",
            "Auto-hide Titlebar & Toolbar",
        ),
        prefs.auto_hide_chrome,
        20.0,
        216.0,
        260.0,
        target,
        SettingControl::AutoHideChrome,
    ));
    p.addSubview(&checkbox(
        loc("固定标题栏", "固定標題列", "Fixed Titlebar"),
        prefs.fixed_titlebar,
        300.0,
        216.0,
        200.0,
        target,
        SettingControl::FixedTitlebar,
    ));
    p.addSubview(&checkbox(
        loc("显示工具栏", "顯示工具列", "Show Toolbar"),
        prefs.show_toolbar,
        20.0,
        188.0,
        260.0,
        target,
        SettingControl::ShowToolbar,
    ));
    p.addSubview(&checkbox(
        loc("底部缩略图栏", "底部縮圖列", "Bottom Thumbnail Bar"),
        prefs.show_bottom_thumbnails,
        300.0,
        188.0,
        240.0,
        target,
        SettingControl::ShowBottomThumbnails,
    ));
    p.addSubview(&checkbox(
        loc("生成缩略图", "產生縮圖", "Generate Thumbnails"),
        prefs.generate_thumbnails,
        20.0,
        160.0,
        240.0,
        target,
        SettingControl::GenerateThumbnails,
    ));
    p.addSubview(&checkbox(
        loc("显示操作提示", "顯示操作提示", "Show Hints"),
        prefs.show_hints,
        300.0,
        160.0,
        240.0,
        target,
        SettingControl::ShowHints,
    ));
    p.addSubview(&checkbox(
        loc(
            "全屏自动隐藏光标",
            "全螢幕自動隱藏游標",
            "Hide Cursor in Fullscreen",
        ),
        prefs.cursor_auto_hide_fullscreen,
        20.0,
        132.0,
        240.0,
        target,
        SettingControl::CursorAutoHide,
    ));
    p.addSubview(&label(
        loc("缩略图尺寸", "縮圖尺寸", "Thumbnail Size"),
        20.0,
        90.0,
        140.0,
    ));
    p.addSubview(&slider(
        32.0,
        160.0,
        prefs.thumbnail_size,
        170.0,
        88.0,
        300.0,
        target,
        SettingControl::ThumbSize,
    ));
    let t = tab_item(loc("看图", "看圖", "Viewing"), &p);
    tabs.addTabViewItem(&t);

    // ---- 浏览与排序：排序、筛选、翻页范围与文件变动 ----
    let p = page(mtm);
    p.addSubview(&label(
        loc("排序方式", "排序方式", "Sort By"),
        20.0,
        400.0,
        150.0,
    ));
    p.addSubview(&popup(
        &[
            loc("名称", "名稱", "Name"),
            loc("扩展名", "副檔名", "Extension"),
            loc("创建时间", "建立時間", "Created"),
            loc("修改时间", "修改時間", "Modified"),
            loc("拍摄时间", "拍攝時間", "Date Taken"),
            loc("文件大小", "檔案大小", "File Size"),
            loc("随机", "隨機", "Random"),
            loc("Finder 顺序", "Finder 順序", "Finder Order"),
            loc("标签", "標籤", "Tag"),
        ],
        prefs.sort_key as usize,
        190.0,
        396.0,
        220.0,
        target,
        SettingControl::SortKey,
    ));
    p.addSubview(&label(
        loc("排序方向", "排序方向", "Sort Order"),
        20.0,
        362.0,
        150.0,
    ));
    p.addSubview(&popup(
        &[
            loc("升序", "升序", "Ascending"),
            loc("降序", "降序", "Descending"),
        ],
        usize::from(!prefs.sort_ascending),
        190.0,
        358.0,
        200.0,
        target,
        SettingControl::SortAscending,
    ));
    p.addSubview(&label(
        loc("颜色标签过滤", "顏色標籤篩選", "Color Tag Filter"),
        20.0,
        324.0,
        150.0,
    ));
    p.addSubview(&popup(
        &[
            loc("全部", "全部", "All"),
            loc("红色", "紅色", "Red"),
            loc("橙色", "橙色", "Orange"),
            loc("黄色", "黃色", "Yellow"),
            loc("绿色", "綠色", "Green"),
            loc("蓝色", "藍色", "Blue"),
            loc("紫色", "紫色", "Purple"),
            loc("灰色", "灰色", "Gray"),
        ],
        prefs.color_tag_filter.unwrap_or(0) as usize,
        190.0,
        320.0,
        200.0,
        target,
        SettingControl::ColorTagFilter,
    ));
    p.addSubview(&label(
        loc("仅显示格式", "僅顯示格式", "Formats to Include"),
        20.0,
        286.0,
        150.0,
    ));
    p.addSubview(&text_field(
        &prefs.format_filter.join(", "),
        190.0,
        284.0,
        400.0,
        target,
        SettingControl::FormatFilter,
    ));
    p.addSubview(&label(
        loc("排除格式", "排除格式", "Formats to Exclude"),
        20.0,
        252.0,
        150.0,
    ));
    p.addSubview(&text_field(
        &prefs.excluded_extensions.join(", "),
        190.0,
        250.0,
        400.0,
        target,
        SettingControl::ExcludedExtensions,
    ));
    p.addSubview(&label(
        loc("文件变动处理", "檔案變動處理", "On Folder Change"),
        20.0,
        216.0,
        160.0,
    ));
    p.addSubview(&popup(
        &[
            loc("自动重新载入", "自動重新載入", "Auto Reload"),
            loc("询问后载入", "詢問後載入", "Ask Before Reload"),
            loc("忽略变动", "忽略變動", "Ignore Changes"),
        ],
        prefs.file_change_policy as usize,
        190.0,
        212.0,
        200.0,
        target,
        SettingControl::FileChangePolicy,
    ));
    p.addSubview(&checkbox(
        loc("循环浏览", "循環瀏覽", "Loop Browsing"),
        prefs.loop_browsing,
        20.0,
        166.0,
        240.0,
        target,
        SettingControl::LoopBrowsing,
    ));
    p.addSubview(&checkbox(
        loc("随机翻页", "隨機翻頁", "Random Page"),
        prefs.random_page,
        300.0,
        166.0,
        220.0,
        target,
        SettingControl::RandomPage,
    ));
    p.addSubview(&checkbox(
        loc("穿透子文件夹", "包含子資料夾", "Include Subfolders"),
        prefs.recursive_subfolders,
        20.0,
        138.0,
        260.0,
        target,
        SettingControl::RecursiveSubfolders,
    ));
    p.addSubview(&label(
        loc(
            "格式用逗号分隔填写扩展名，留空表示不限；文本域按回车生效。",
            "格式以逗號分隔填寫副檔名，留空表示不限；文字欄位按 Return 生效。",
            "Comma-separated extensions; empty means all. Press Return to apply.",
        ),
        20.0,
        80.0,
        600.0,
    ));
    let t = tab_item(loc("浏览与排序", "瀏覽與排序", "Browse & Sort"), &p);
    tabs.addTabViewItem(&t);

    // ---- 鼠标与翻页：滚轮、拖拽、双击、滚动增强与长按 ----
    let p = page(mtm);
    p.addSubview(&label(
        loc("鼠标滚轮", "滑鼠滾輪", "Mouse Wheel"),
        20.0,
        400.0,
        140.0,
    ));
    p.addSubview(&popup(
        &[
            loc("缩放图片（默认）", "縮放圖片（預設）", "Zoom (default)"),
            loc("左右翻页", "左右翻頁", "Page Turn"),
            loc("在图片内移动", "在圖片內移動", "Pan Image"),
        ],
        prefs.wheel_base as usize,
        170.0,
        396.0,
        220.0,
        target,
        SettingControl::WheelBase,
    ));
    p.addSubview(&label(
        loc("拖拽图片", "拖曳圖片", "Drag Image"),
        20.0,
        366.0,
        140.0,
    ));
    p.addSubview(&popup(
        &[
            loc("拖动窗口", "拖動視窗", "Move Window"),
            loc("拖动复制", "拖曳複製", "Drag to Copy"),
        ],
        prefs.drag_action as usize,
        170.0,
        362.0,
        220.0,
        target,
        SettingControl::DragAction,
    ));
    p.addSubview(&label(
        loc("双击", "雙擊", "Double Click"),
        20.0,
        332.0,
        140.0,
    ));
    p.addSubview(&popup(
        &[
            loc("放大或恢复", "放大或還原", "Zoom / Restore"),
            loc("全屏窗口", "全螢幕視窗", "Fullscreen"),
            loc("关闭操作", "關閉操作", "Close"),
            loc("没有操作", "沒有操作", "None"),
        ],
        prefs.double_click_action as usize,
        170.0,
        328.0,
        220.0,
        target,
        SettingControl::DoubleClick,
    ));
    p.addSubview(&label(
        loc("双击放大倍率", "雙擊放大倍率", "Double-click Zoom Factor"),
        20.0,
        298.0,
        180.0,
    ));
    p.addSubview(&slider(
        1.0,
        6.0,
        prefs.double_click_zoom_factor,
        200.0,
        296.0,
        300.0,
        target,
        SettingControl::DoubleClickZoomFactor,
    ));
    p.addSubview(&checkbox(
        loc(
            "滑动增强（罗技鼠标）",
            "滑動增強（羅技滑鼠）",
            "Logitech Scroll Enhance",
        ),
        prefs.scroll_enhance,
        20.0,
        254.0,
        260.0,
        target,
        SettingControl::ScrollEnhance,
    ));
    p.addSubview(&checkbox(
        loc("平滑滚动", "平滑捲動", "Smooth Scrolling"),
        prefs.scroll_smoothing,
        300.0,
        254.0,
        220.0,
        target,
        SettingControl::ScrollSmoothing,
    ));
    p.addSubview(&checkbox(
        loc(
            "左键长按放大到原图",
            "左鍵長按放大至原圖",
            "Hold Left Click for 1:1",
        ),
        prefs.long_press_zoom,
        20.0,
        226.0,
        260.0,
        target,
        SettingControl::LongPressZoom,
    ));
    p.addSubview(&checkbox(
        loc("罗技侧键翻页", "羅技側鍵翻頁", "Logitech Side Buttons"),
        prefs.logitech_side_nav,
        300.0,
        226.0,
        240.0,
        target,
        SettingControl::LogitechSideNav,
    ));
    p.addSubview(&label(
        loc("缩放灵敏度", "縮放靈敏度", "Zoom Sensitivity"),
        20.0,
        184.0,
        140.0,
    ));
    p.addSubview(&slider(
        0.2,
        4.0,
        prefs.zoom_sensitivity,
        170.0,
        182.0,
        300.0,
        target,
        SettingControl::ZoomSensitivity,
    ));
    let t = tab_item(loc("鼠标与翻页", "滑鼠與翻頁", "Mouse & Pages"), &p);
    tabs.addTabViewItem(&t);

    // ---- 幻灯片：间隔与播放方式 ----
    let p = page(mtm);
    p.addSubview(&label(
        loc(
            "幻灯片间隔（秒）",
            "幻燈片間隔（秒）",
            "Slideshow Interval (s)",
        ),
        20.0,
        400.0,
        180.0,
    ));
    p.addSubview(&slider(
        0.5,
        20.0,
        prefs.slideshow_interval,
        210.0,
        398.0,
        300.0,
        target,
        SettingControl::SlideshowInterval,
    ));
    p.addSubview(&checkbox(
        loc("幻灯片随机播放", "幻燈片隨機播放", "Random Slideshow"),
        prefs.slideshow_random,
        20.0,
        352.0,
        260.0,
        target,
        SettingControl::SlideshowRandom,
    ));
    p.addSubview(&checkbox(
        loc("幻灯片循环播放", "幻燈片循環播放", "Loop Slideshow"),
        prefs.slideshow_loop,
        20.0,
        322.0,
        260.0,
        target,
        SettingControl::SlideshowLoop,
    ));
    let t = tab_item(loc("幻灯片", "投影片", "Slideshow"), &p);
    tabs.addTabViewItem(&t);

    // ---- 贴图与 AI：贴图外观、OCR、主体抠取与文本转贴图 ----
    let p = page(mtm);
    p.addSubview(&label(
        loc("贴图透明度", "貼圖透明度", "Pin Opacity"),
        20.0,
        400.0,
        140.0,
    ));
    p.addSubview(&slider(
        0.1,
        1.0,
        prefs.pin_opacity,
        170.0,
        398.0,
        300.0,
        target,
        SettingControl::PinOpacity,
    ));
    p.addSubview(&checkbox(
        loc("贴图窗口阴影", "貼圖視窗陰影", "Pin Window Shadow"),
        prefs.pin_shadow,
        20.0,
        362.0,
        240.0,
        target,
        SettingControl::PinShadow,
    ));
    p.addSubview(&checkbox(
        loc(
            "启用 Live Text 文字识别",
            "啟用 Live Text 文字辨識",
            "Enable Live Text OCR",
        ),
        prefs.ocr_enabled,
        20.0,
        330.0,
        280.0,
        target,
        SettingControl::OcrEnabled,
    ));
    p.addSubview(&checkbox(
        loc("显示 OCR 按钮", "顯示 OCR 按鈕", "Show OCR Button"),
        prefs.show_ocr_button,
        320.0,
        330.0,
        240.0,
        target,
        SettingControl::ShowOcrButton,
    ));
    p.addSubview(&checkbox(
        loc(
            "启用主体对象抠取",
            "啟用主體物件去背",
            "Enable Subject Lift",
        ),
        prefs.subject_lift_enabled,
        20.0,
        298.0,
        280.0,
        target,
        SettingControl::SubjectLift,
    ));
    p.addSubview(&label(
        loc("全局贴图快捷键", "全域貼圖快捷鍵", "Global Pin Shortcut"),
        20.0,
        262.0,
        150.0,
    ));
    let recorder = HotkeyRecorder::new(
        NSRect::new(NSPoint::new(190.0, 256.0), NSSize::new(206.0, 30.0)),
        &prefs.global_pin_shortcut,
        loc(
            "请按「修饰键+按键」…",
            "請按「修飾鍵+按鍵」…",
            "Press modifier + key…",
        ),
        loc("点击录制", "點擊錄製", "Click to record"),
        target,
    );
    p.addSubview(&recorder);
    p.addSubview(&clear_hotkey_button(
        &recorder,
        loc(
            "清除全局贴图快捷键",
            "清除全域貼圖快捷鍵",
            "Clear global pin shortcut",
        ),
        398.0,
        257.0,
    ));
    p.addSubview(&label(
        loc("文本转贴图设置", "文字轉貼圖設定", "Text to Pin"),
        20.0,
        220.0,
        200.0,
    ));
    p.addSubview(&label(loc("字体", "字體", "Font"), 20.0, 190.0, 80.0));
    p.addSubview(&text_field(
        &prefs.pin_text_font,
        110.0,
        188.0,
        220.0,
        target,
        SettingControl::PinTextFont,
    ));
    p.addSubview(&label(loc("字号", "字級", "Font Size"), 20.0, 156.0, 80.0));
    p.addSubview(&slider(
        8.0,
        48.0,
        prefs.pin_text_font_size,
        110.0,
        154.0,
        300.0,
        target,
        SettingControl::PinTextFontSize,
    ));
    p.addSubview(&label(loc("页边距", "邊界", "Margin"), 20.0, 122.0, 80.0));
    p.addSubview(&slider(
        0.0,
        48.0,
        prefs.pin_text_margin,
        110.0,
        120.0,
        300.0,
        target,
        SettingControl::PinTextMargin,
    ));
    p.addSubview(&label(
        loc("最大宽度", "最大寬度", "Max Width"),
        20.0,
        88.0,
        80.0,
    ));
    p.addSubview(&slider(
        120.0,
        1600.0,
        prefs.pin_text_max_width,
        110.0,
        86.0,
        300.0,
        target,
        SettingControl::PinTextMaxWidth,
    ));
    let t = tab_item(loc("贴图与 AI", "貼圖與 AI", "Pin & AI"), &p);
    tabs.addTabViewItem(&t);

    if let Some(content) = win.contentView() {
        content.addSubview(&tabs);
    }
    win.makeKeyAndOrderFront(None);
    win
}

fn tab_item(title: &str, view: &NSView) -> Retained<NSTabViewItem> {
    let item = NSTabViewItem::init(NSTabViewItem::alloc());
    item.setLabel(&NSString::from_str(title));
    item.setView(Some(view));
    item
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_controls_roundtrip_through_tags() {
        for c in SettingControl::ALL {
            assert_eq!(SettingControl::from_tag(c.tag()), Some(c));
        }
        assert_eq!(SettingControl::from_tag(SETTING_TAG_BASE - 1), None);
        assert_eq!(SettingControl::from_tag(SETTING_TAG_BASE + 52), None);
    }
}
