//! 偏好设置窗口：通用 / 看图 / 鼠标与翻页 / 贴图与 AI / 快捷键。

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSButton, NSButtonType, NSControl, NSControlStateValueOff,
    NSControlStateValueOn, NSPopUpButton, NSSlider, NSTabView, NSTabViewItem, NSTextField, NSView,
    NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSArray, NSPoint, NSRect, NSSize, NSString};

use crate::config::Preferences;
use crate::domain::zoom::ZoomMode;
use crate::platform::menu::Command;

pub const SETTING_TAG_BASE: isize = 20_000;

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
}

impl SettingControl {
    pub fn tag(self) -> isize {
        SETTING_TAG_BASE + self as isize
    }

    pub fn from_tag(tag: isize) -> Option<Self> {
        let all = [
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
        ];
        (tag - SETTING_TAG_BASE)
            .try_into()
            .ok()
            .and_then(|i: usize| all.get(i).copied())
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
pub fn build_settings_window(prefs: &Preferences, target: &AnyObject) -> Retained<NSWindow> {
    let mtm = MainThreadMarker::new().unwrap();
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
    win.setTitle(&NSString::from_str("Picasa 偏好设置"));

    let tabs = NSTabView::initWithFrame(
        NSTabView::alloc(mtm),
        NSRect::new(NSPoint::new(8.0, 8.0), NSSize::new(644.0, 474.0)),
    );

    // 通用
    let p = page(mtm);
    p.addSubview(&label("语言", 20.0, 400.0, 100.0));
    p.addSubview(&popup(
        &["简体中文", "繁體中文", "English"],
        prefs.language as usize,
        140.0,
        396.0,
        180.0,
        target,
        SettingControl::Language,
    ));
    p.addSubview(&label("主题", 20.0, 366.0, 100.0));
    p.addSubview(&popup(
        &["浅色", "深色", "玻璃"],
        prefs.theme as usize,
        140.0,
        362.0,
        180.0,
        target,
        SettingControl::Theme,
    ));
    p.addSubview(&label("打开方式", 20.0, 332.0, 100.0));
    p.addSubview(&popup(
        &["看图窗口", "钉在桌面"],
        prefs.open_mode as usize,
        140.0,
        328.0,
        180.0,
        target,
        SettingControl::OpenMode,
    ));
    p.addSubview(&checkbox(
        "显示启动引导界面",
        prefs.show_launch_guide,
        20.0,
        292.0,
        240.0,
        target,
        SettingControl::ShowLaunchGuide,
    ));
    p.addSubview(&checkbox(
        "隐藏程序坞图标",
        prefs.hide_dock_icon,
        20.0,
        264.0,
        240.0,
        target,
        SettingControl::HideDockIcon,
    ));
    p.addSubview(&checkbox(
        "关闭所有窗口退出应用",
        prefs.quit_on_last_window_close,
        20.0,
        236.0,
        260.0,
        target,
        SettingControl::QuitOnLastClose,
    ));
    p.addSubview(&checkbox(
        "退出时清空历史记录",
        prefs.clear_history_on_exit,
        20.0,
        208.0,
        260.0,
        target,
        SettingControl::ClearHistoryOnExit,
    ));
    p.addSubview(&checkbox(
        "退出时清除缩略图缓存",
        prefs.clear_thumb_cache_on_exit,
        20.0,
        180.0,
        260.0,
        target,
        SettingControl::ClearThumbCacheOnExit,
    ));
    p.addSubview(&action_button(
        "授予完全磁盘访问",
        Command::GrantFullDisk,
        20.0,
        128.0,
        180.0,
        target,
    ));
    p.addSubview(&action_button(
        "添加授权文件夹",
        Command::AddAuthorizedFolder,
        212.0,
        128.0,
        160.0,
        target,
    ));
    p.addSubview(&action_button(
        "设为默认看图程序",
        Command::SetDefaultApp,
        384.0,
        128.0,
        160.0,
        target,
    ));
    p.addSubview(&action_button(
        "重置默认配置",
        Command::ResetConfig,
        20.0,
        78.0,
        140.0,
        target,
    ));
    p.addSubview(&action_button(
        "快捷键列表",
        Command::ShowShortcuts,
        172.0,
        78.0,
        120.0,
        target,
    ));
    let t = tab_item("通用", &p);
    tabs.addTabViewItem(&t);

    // 看图
    let p = page(mtm);
    let zoom_labels: Vec<&str> = ZoomMode::ALL.iter().map(|m| m.label_zh()).collect();
    p.addSubview(&label("图片缩放模式（6 种）", 20.0, 400.0, 220.0));
    p.addSubview(&popup(
        &zoom_labels,
        prefs.zoom_mode.index(),
        250.0,
        396.0,
        340.0,
        target,
        SettingControl::ZoomMode,
    ));
    p.addSubview(&label("处理 HDR 图片", 20.0, 366.0, 180.0));
    p.addSubview(&popup(
        &["自动", "始终启用 HDR", "始终禁用 HDR"],
        prefs.hdr_mode as usize,
        250.0,
        362.0,
        180.0,
        target,
        SettingControl::HdrMode,
    ));
    p.addSubview(&label("缩放质量", 20.0, 332.0, 180.0));
    p.addSubview(&popup(
        &["线性", "栅格（邻近）"],
        prefs.zoom_quality as usize,
        250.0,
        328.0,
        180.0,
        target,
        SettingControl::ZoomQuality,
    ));
    p.addSubview(&label("显示单位", 20.0, 298.0, 180.0));
    p.addSubview(&popup(
        &["屏幕点", "像素"],
        prefs.display_unit as usize,
        250.0,
        294.0,
        180.0,
        target,
        SettingControl::DisplayUnit,
    ));
    p.addSubview(&label("透明背景", 20.0, 264.0, 180.0));
    p.addSubview(&popup(
        &["棋盘格", "深色", "白色"],
        prefs.background as usize,
        250.0,
        260.0,
        180.0,
        target,
        SettingControl::Background,
    ));
    p.addSubview(&checkbox(
        "自动隐藏标题栏与工具条",
        prefs.auto_hide_chrome,
        20.0,
        220.0,
        260.0,
        target,
        SettingControl::AutoHideChrome,
    ));
    p.addSubview(&checkbox(
        "固定标题栏",
        prefs.fixed_titlebar,
        300.0,
        220.0,
        200.0,
        target,
        SettingControl::FixedTitlebar,
    ));
    p.addSubview(&checkbox(
        "底部缩略图栏",
        prefs.show_bottom_thumbnails,
        20.0,
        192.0,
        240.0,
        target,
        SettingControl::ShowBottomThumbnails,
    ));
    p.addSubview(&checkbox(
        "生成缩略图",
        prefs.generate_thumbnails,
        300.0,
        192.0,
        200.0,
        target,
        SettingControl::GenerateThumbnails,
    ));
    p.addSubview(&checkbox(
        "显示操作提示",
        prefs.show_hints,
        20.0,
        164.0,
        240.0,
        target,
        SettingControl::ShowHints,
    ));
    p.addSubview(&checkbox(
        "全屏自动隐藏光标",
        prefs.cursor_auto_hide_fullscreen,
        300.0,
        164.0,
        220.0,
        target,
        SettingControl::CursorAutoHide,
    ));
    p.addSubview(&label("缩略图尺寸", 20.0, 124.0, 140.0));
    p.addSubview(&slider(
        32.0,
        160.0,
        prefs.thumbnail_size,
        170.0,
        122.0,
        300.0,
        target,
        SettingControl::ThumbSize,
    ));
    let t = tab_item("看图", &p);
    tabs.addTabViewItem(&t);

    // 鼠标 / 翻页
    let p = page(mtm);
    p.addSubview(&label("鼠标滚轮", 20.0, 400.0, 140.0));
    p.addSubview(&popup(
        &["缩放图片（默认）", "左右翻页", "在图片内移动"],
        prefs.wheel_base as usize,
        170.0,
        396.0,
        220.0,
        target,
        SettingControl::WheelBase,
    ));
    p.addSubview(&label("拖拽图片", 20.0, 366.0, 140.0));
    p.addSubview(&popup(
        &["拖动窗口", "拖动复制"],
        prefs.drag_action as usize,
        170.0,
        362.0,
        220.0,
        target,
        SettingControl::DragAction,
    ));
    p.addSubview(&label("双击", 20.0, 332.0, 140.0));
    p.addSubview(&popup(
        &["放大或恢复", "全屏窗口", "关闭操作", "没有操作"],
        prefs.double_click_action as usize,
        170.0,
        328.0,
        220.0,
        target,
        SettingControl::DoubleClick,
    ));
    p.addSubview(&label("排序方式", 20.0, 298.0, 140.0));
    p.addSubview(&popup(
        &[
            "名称",
            "扩展名",
            "创建时间",
            "修改时间",
            "拍摄时间",
            "文件大小",
            "随机",
            "Finder 顺序",
            "标签",
        ],
        prefs.sort_key as usize,
        170.0,
        294.0,
        220.0,
        target,
        SettingControl::SortKey,
    ));
    p.addSubview(&checkbox(
        "滑动增强（罗技鼠标）",
        prefs.scroll_enhance,
        20.0,
        252.0,
        260.0,
        target,
        SettingControl::ScrollEnhance,
    ));
    p.addSubview(&checkbox(
        "平滑滚动",
        prefs.scroll_smoothing,
        300.0,
        252.0,
        220.0,
        target,
        SettingControl::ScrollSmoothing,
    ));
    p.addSubview(&checkbox(
        "循环浏览",
        prefs.loop_browsing,
        20.0,
        224.0,
        240.0,
        target,
        SettingControl::LoopBrowsing,
    ));
    p.addSubview(&checkbox(
        "随机翻页",
        prefs.random_page,
        300.0,
        224.0,
        200.0,
        target,
        SettingControl::RandomPage,
    ));
    p.addSubview(&checkbox(
        "穿透子文件夹",
        prefs.recursive_subfolders,
        20.0,
        196.0,
        240.0,
        target,
        SettingControl::RecursiveSubfolders,
    ));
    p.addSubview(&checkbox(
        "左键长按放大到原图",
        prefs.long_press_zoom,
        300.0,
        196.0,
        220.0,
        target,
        SettingControl::LongPressZoom,
    ));
    p.addSubview(&checkbox(
        "罗技侧键翻页",
        prefs.logitech_side_nav,
        20.0,
        168.0,
        240.0,
        target,
        SettingControl::LogitechSideNav,
    ));
    p.addSubview(&label("缩放灵敏度", 20.0, 126.0, 140.0));
    p.addSubview(&slider(
        0.2,
        4.0,
        prefs.zoom_sensitivity,
        170.0,
        124.0,
        300.0,
        target,
        SettingControl::ZoomSensitivity,
    ));
    p.addSubview(&label("幻灯片间隔（秒）", 20.0, 86.0, 140.0));
    p.addSubview(&slider(
        0.5,
        20.0,
        prefs.slideshow_interval,
        170.0,
        84.0,
        300.0,
        target,
        SettingControl::SlideshowInterval,
    ));
    let t = tab_item("鼠标与翻页", &p);
    tabs.addTabViewItem(&t);

    // 贴图 / AI
    let p = page(mtm);
    p.addSubview(&label("贴图透明度", 20.0, 400.0, 140.0));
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
        "贴图窗口阴影",
        prefs.pin_shadow,
        20.0,
        356.0,
        240.0,
        target,
        SettingControl::PinShadow,
    ));
    p.addSubview(&checkbox(
        "启用 Live Text 文字识别",
        prefs.ocr_enabled,
        20.0,
        320.0,
        280.0,
        target,
        SettingControl::OcrEnabled,
    ));
    p.addSubview(&checkbox(
        "隐藏 OCR 按钮",
        prefs.show_ocr_button,
        320.0,
        320.0,
        240.0,
        target,
        SettingControl::ShowOcrButton,
    ));
    p.addSubview(&checkbox(
        "启用主体对象抠取",
        prefs.subject_lift_enabled,
        20.0,
        284.0,
        280.0,
        target,
        SettingControl::SubjectLift,
    ));
    p.addSubview(&label("文本转贴图设置", 20.0, 236.0, 200.0));
    p.addSubview(&label(
        &format!(
            "字体：{}  字号：{:.0}pt  页边距：{:.0}pt  最大宽度：{:.0}pt",
            prefs.pin_text_font,
            prefs.pin_text_font_size,
            prefs.pin_text_margin,
            prefs.pin_text_max_width
        ),
        20.0,
        206.0,
        600.0,
    ));
    let t = tab_item("贴图与 AI", &p);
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
