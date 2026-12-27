//! 主菜单、图片右键菜单与标签子菜单。

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{MainThreadOnly, msg_send};
use objc2_app_kit::{
    NSApplication, NSFontWeightMedium, NSImage, NSImageSymbolConfiguration, NSMenu, NSMenuItem,
};
use objc2_foundation::{MainThreadMarker, NSString};

use crate::config::{Language, Preferences};
use crate::ui::info_panel::{colored_symbol, tag_color};

/// 菜单命令，通过 NSMenuItem.tag 传递。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    About,
    Settings,
    HideApp,
    Quit,
    OpenFile,
    OpenFolder,
    OpenPin,
    PasteAsPin,
    CloseWindow,
    CloseAllWindows,
    Export,
    ExportStripExif,
    Delete,
    DeleteSilent,
    RevealInFinder,
    OpenWithExternal,
    ZoomIn,
    ZoomOut,
    ActualSize,
    FitWindow,
    Fullscreen,
    HideUi,
    ToggleThumbnails,
    ToggleSidebar,
    ToggleHints,
    ToggleTagsView,
    ShowInfo,
    RotateLeft,
    RotateRight,
    FlipHorizontal,
    FlipVertical,
    Crop,
    CropOverwrite,
    CopyImage,
    CopySubject,
    LiveTextCopy,
    Slideshow,
    RandomPage,
    Next,
    Previous,
    First,
    Last,
    SortByName,
    SortByDate,
    SortBySize,
    TagRed,
    TagOrange,
    TagYellow,
    TagGreen,
    TagBlue,
    TagPurple,
    TagGray,
    ClearTags,
    FilterUntagged,
    ClearRecent,
    ShowShortcuts,
    GrantFullDisk,
    AddAuthorizedFolder,
    SetDefaultApp,
    PermissionsOk,
    ZoomModeCycle,
    WheelActionCycle,
    LanguageCycle,
    HdrModeCycle,
    SlideshowTick,
    FsChangedTick,
    ResetConfig,
    SlideshowPause,
    SlideshowPrev,
    SlideshowNext,
    SlideshowStop,
}

impl Command {
    pub fn tag(self) -> isize {
        self as isize + 100
    }

    pub fn from_tag(tag: isize) -> Option<Self> {
        match tag {
            100..=170 => {
                // 显式映射，避免依赖枚举顺序导致的标签漂移
                let all = [
                    Self::About,
                    Self::Settings,
                    Self::HideApp,
                    Self::Quit,
                    Self::OpenFile,
                    Self::OpenFolder,
                    Self::OpenPin,
                    Self::PasteAsPin,
                    Self::CloseWindow,
                    Self::CloseAllWindows,
                    Self::Export,
                    Self::ExportStripExif,
                    Self::Delete,
                    Self::DeleteSilent,
                    Self::RevealInFinder,
                    Self::OpenWithExternal,
                    Self::ZoomIn,
                    Self::ZoomOut,
                    Self::ActualSize,
                    Self::FitWindow,
                    Self::Fullscreen,
                    Self::HideUi,
                    Self::ToggleThumbnails,
                    Self::ToggleSidebar,
                    Self::ToggleHints,
                    Self::ToggleTagsView,
                    Self::ShowInfo,
                    Self::RotateLeft,
                    Self::RotateRight,
                    Self::FlipHorizontal,
                    Self::FlipVertical,
                    Self::Crop,
                    Self::CropOverwrite,
                    Self::CopyImage,
                    Self::CopySubject,
                    Self::LiveTextCopy,
                    Self::Slideshow,
                    Self::RandomPage,
                    Self::Next,
                    Self::Previous,
                    Self::First,
                    Self::Last,
                    Self::SortByName,
                    Self::SortByDate,
                    Self::SortBySize,
                    Self::TagRed,
                    Self::TagOrange,
                    Self::TagYellow,
                    Self::TagGreen,
                    Self::TagBlue,
                    Self::TagPurple,
                    Self::TagGray,
                    Self::ClearTags,
                    Self::FilterUntagged,
                    Self::ClearRecent,
                    Self::ShowShortcuts,
                    Self::GrantFullDisk,
                    Self::AddAuthorizedFolder,
                    Self::SetDefaultApp,
                    Self::PermissionsOk,
                    Self::ZoomModeCycle,
                    Self::WheelActionCycle,
                    Self::LanguageCycle,
                    Self::HdrModeCycle,
                    Self::SlideshowTick,
                    Self::FsChangedTick,
                    Self::ResetConfig,
                    Self::SlideshowPause,
                    Self::SlideshowPrev,
                    Self::SlideshowNext,
                    Self::SlideshowStop,
                ];
                all.get((tag - 100) as usize).copied()
            }
            _ => None,
        }
    }
}

fn item(title: &str, cmd: Command, key: &str, target: &AnyObject) -> Retained<NSMenuItem> {
    let mtm = MainThreadMarker::new().unwrap();
    let action = objc2::sel!(menuAction:);
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key),
        )
    };
    item.setTag(cmd.tag());
    unsafe { item.setTarget(Some(target)) };
    item
}

/// 带图标（或纯文本）的菜单项。
fn item_with_image(
    title: &str,
    cmd: Command,
    key: &str,
    image: Option<Retained<NSImage>>,
    target: &AnyObject,
) -> Retained<NSMenuItem> {
    let it = item(title, cmd, key, target);
    if let Some(image) = image {
        it.setImage(Some(&image));
        // macOS 27 起 AppKit 默认隐藏菜单项符号图像；显式声明始终显示。
        // 旧系统没有该属性，先探测选择器再调用。
        if it.respondsToSelector(objc2::sel!(setPreferredImageVisibility:)) {
            unsafe {
                let _: () = msg_send![&*it, setPreferredImageVisibility: 1isize];
            }
        }
    }
    it
}

/// 系统符号模板图标，尺寸与菜单文字匹配。
fn menu_symbol(name: &str) -> Option<Retained<NSImage>> {
    let base = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        Some(&NSString::from_str(name)),
    )?;
    let cfg = NSImageSymbolConfiguration::configurationWithPointSize_weight(14.0, unsafe {
        NSFontWeightMedium
    });
    base.imageWithSymbolConfiguration(&cfg)
}

/// 标签菜单项：彩色圆点 + 标签名（圆点颜色与系统标签颜色一致）。
fn tag_item(
    title: &str,
    cmd: Command,
    key: &str,
    code: u8,
    target: &AnyObject,
) -> Retained<NSMenuItem> {
    let image = colored_symbol("circle.fill", &tag_color(code), 12.5);
    item_with_image(title, cmd, key, image, target)
}

fn separator(mtm: MainThreadMarker) -> Retained<NSMenuItem> {
    NSMenuItem::separatorItem(mtm)
}

fn parent_item(title: &str, sub: &NSMenu) -> Retained<NSMenuItem> {
    let mtm = MainThreadMarker::new().unwrap();
    let parent = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            None,
            &NSString::from_str(""),
        )
    };
    parent.setSubmenu(Some(sub));
    parent
}

fn submenu(title: &str, items: &[Retained<NSMenuItem>]) -> Retained<NSMenuItem> {
    let mtm = MainThreadMarker::new().unwrap();
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
    for it in items {
        menu.addItem(it);
    }
    parent_item(title, &menu)
}

/// 安装完整主菜单。
pub fn setup_main_menu(target: &AnyObject) {
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    unsafe { app.setMainMenu(Some(&build_main_menu(target))) };
}

/// 状态栏图标的下拉菜单：完整主菜单 + 顶部常用项。
///
/// macOS 不允许「没有 Dock 图标却拥有系统菜单栏」（Apple 开发者论坛
/// thread/10413、NSApplicationActivationPolicyAccessory 文档），因此隐藏 Dock
/// 图标后主菜单虽仍存在却不会显示。这里把同一份菜单挂到状态项上作为替代入口。
pub fn status_bar_menu(target: &AnyObject, lang: Language) -> Retained<NSMenu> {
    let mtm = MainThreadMarker::new().unwrap();
    let menu = build_main_menu(target);
    // 顶层快捷项跟随偏好语言；分组子菜单与主菜单共用同一套文案。
    let (quick, quit_title) = match lang {
        Language::SimplifiedChinese => (["打开图片…", "打开文件夹…", "偏好设置…"], "退出"),
        Language::TraditionalChinese => (["開啟圖片…", "開啟資料夾…", "偏好設定…"], "結束"),
        Language::English => (["Open Image…", "Open Folder…", "Preferences…"], "Quit"),
    };
    let cmds = [Command::OpenFile, Command::OpenFolder, Command::Settings];
    for (i, (title, cmd)) in quick.iter().zip(cmds).enumerate() {
        menu.insertItem_atIndex(&item(title, cmd, "", target), i as isize);
    }
    menu.insertItem_atIndex(&separator(mtm), quick.len() as isize);
    menu.addItem(&separator(mtm));
    menu.addItem(&item(quit_title, Command::Quit, "", target));
    menu
}

/// 构建完整主菜单（不安装到应用）。
fn build_main_menu(target: &AnyObject) -> Retained<NSMenu> {
    let mtm = MainThreadMarker::new().unwrap();
    let main = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Picasa"));

    // 应用菜单
    let app_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Picasa"));
    app_menu.addItem(&item("关于 Picasa", Command::About, "", target));
    app_menu.addItem(&separator(mtm));
    app_menu.addItem(&item("偏好设置…", Command::Settings, ",", target));
    app_menu.addItem(&separator(mtm));
    app_menu.addItem(&item("隐藏 Picasa", Command::HideApp, "h", target));
    app_menu.addItem(&separator(mtm));
    app_menu.addItem(&item("退出 Picasa", Command::Quit, "q", target));
    main.addItem(&parent_item("Picasa", &app_menu));

    // 文件
    let file = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("文件"));
    file.addItem(&item("打开图片…", Command::OpenFile, "o", target));
    file.addItem(&item("打开文件夹…", Command::OpenFolder, "O", target));
    file.addItem(&item("将当前图片钉在桌面", Command::OpenPin, "", target));
    file.addItem(&item("粘贴为新贴图", Command::PasteAsPin, "n", target));
    file.addItem(&separator(mtm));
    file.addItem(&item("导出…", Command::Export, "s", target));
    file.addItem(&item(
        "导出时去除 EXIF",
        Command::ExportStripExif,
        "",
        target,
    ));
    file.addItem(&item("移到废纸篓", Command::Delete, "", target));
    file.addItem(&item("静默删除", Command::DeleteSilent, "\u{7f}", target));
    file.addItem(&separator(mtm));
    file.addItem(&item(
        "在 Finder 中显示",
        Command::RevealInFinder,
        "",
        target,
    ));
    file.addItem(&item(
        "用其他应用打开",
        Command::OpenWithExternal,
        "",
        target,
    ));
    file.addItem(&separator(mtm));
    file.addItem(&item("最近打开", Command::ClearRecent, "", target));
    file.addItem(&separator(mtm));
    file.addItem(&item("关闭窗口", Command::CloseWindow, "w", target));
    file.addItem(&item("关闭所有窗口", Command::CloseAllWindows, "W", target));
    main.addItem(&parent_item("文件", &file));

    // 显示
    let view = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("显示"));
    view.addItem(&item("放大", Command::ZoomIn, "=", target));
    view.addItem(&item("缩小", Command::ZoomOut, "-", target));
    view.addItem(&item("实际尺寸 (1:1)", Command::ActualSize, "1", target));
    view.addItem(&item("适应窗口", Command::FitWindow, "0", target));
    view.addItem(&separator(mtm));
    view.addItem(&item("全屏浏览", Command::Fullscreen, "f", target));
    view.addItem(&item("隐藏/显示界面", Command::HideUi, "z", target));
    view.addItem(&item("缩略图栏", Command::ToggleThumbnails, "g", target));
    view.addItem(&item("侧边栏", Command::ToggleSidebar, "G", target));
    view.addItem(&item("操作提示", Command::ToggleHints, "h", target));
    view.addItem(&item("图片信息", Command::ShowInfo, "i", target));
    main.addItem(&parent_item("显示", &view));

    // 图片
    let img = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("图片"));
    img.addItem(&item("上一张", Command::Previous, "", target));
    img.addItem(&item("下一张", Command::Next, "", target));
    img.addItem(&item("随机翻页", Command::RandomPage, "r", target));
    img.addItem(&separator(mtm));
    img.addItem(&item("向左旋转", Command::RotateLeft, "l", target));
    img.addItem(&item("向右旋转", Command::RotateRight, "R", target));
    img.addItem(&item("水平翻转", Command::FlipHorizontal, "T", target));
    img.addItem(&item("垂直翻转", Command::FlipVertical, "t", target));
    img.addItem(&item("裁剪", Command::Crop, "c", target));
    img.addItem(&item("裁剪并覆盖保存", Command::CropOverwrite, "C", target));
    img.addItem(&separator(mtm));
    img.addItem(&item_with_image(
        "拷贝图像",
        Command::CopyImage,
        "c",
        menu_symbol("photo"),
        target,
    ));
    img.addItem(&item("拷贝对象", Command::CopySubject, "", target));
    img.addItem(&item("文字识别并复制", Command::LiveTextCopy, "", target));
    img.addItem(&separator(mtm));
    img.addItem(&item("幻灯片播放", Command::Slideshow, "\r", target));
    img.addItem(&submenu(
        "排序方式",
        &[
            item("按名称", Command::SortByName, "", target),
            item("按拍摄/创建时间", Command::SortByDate, "", target),
            item("按文件大小", Command::SortBySize, "", target),
        ],
    ));
    img.addItem(&submenu(
        "标签",
        &[
            tag_item("红色", Command::TagRed, "1", 1, target),
            tag_item("橙色", Command::TagOrange, "2", 2, target),
            tag_item("黄色", Command::TagYellow, "3", 3, target),
            tag_item("绿色", Command::TagGreen, "4", 4, target),
            tag_item("蓝色", Command::TagBlue, "5", 5, target),
            tag_item("紫色", Command::TagPurple, "6", 6, target),
            tag_item("灰色", Command::TagGray, "7", 7, target),
            separator(mtm),
            item("未打标签筛选", Command::FilterUntagged, "", target),
            item("一键清除标签", Command::ClearTags, "", target),
        ],
    ));
    main.addItem(&parent_item("图片", &img));

    // 帮助
    let help = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("帮助"));
    help.addItem(&item("快捷键列表", Command::ShowShortcuts, "k", target));
    main.addItem(&parent_item("帮助", &help));

    main
}

/// 图片右键菜单。
pub fn context_menu(target: &AnyObject, prefs: &Preferences) -> Retained<NSMenu> {
    let mtm = MainThreadMarker::new().unwrap();
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("图片操作"));
    menu.addItem(&item_with_image(
        "拷贝图像",
        Command::CopyImage,
        "",
        menu_symbol("photo"),
        target,
    ));
    let copy_subject = item("拷贝对象", Command::CopySubject, "", target);
    copy_subject.setEnabled(prefs.subject_lift_enabled);
    menu.addItem(&copy_subject);
    let live_text = item("识别并复制文字", Command::LiveTextCopy, "", target);
    live_text.setEnabled(prefs.ocr_enabled);
    menu.addItem(&live_text);
    menu.addItem(&item("钉在桌面", Command::OpenPin, "", target));
    menu.addItem(&submenu(
        "标签",
        &[
            tag_item("红色", Command::TagRed, "", 1, target),
            tag_item("橙色", Command::TagOrange, "", 2, target),
            tag_item("黄色", Command::TagYellow, "", 3, target),
            tag_item("绿色", Command::TagGreen, "", 4, target),
            tag_item("蓝色", Command::TagBlue, "", 5, target),
            tag_item("紫色", Command::TagPurple, "", 6, target),
            tag_item("灰色", Command::TagGray, "", 7, target),
        ],
    ));
    menu.addItem(&separator(mtm));
    menu.addItem(&item("向左旋转", Command::RotateLeft, "", target));
    menu.addItem(&item("向右旋转", Command::RotateRight, "", target));
    menu.addItem(&item("裁剪", Command::Crop, "", target));
    menu.addItem(&item("导出…", Command::Export, "", target));
    menu.addItem(&separator(mtm));
    menu.addItem(&item(
        "在 Finder 中显示",
        Command::RevealInFinder,
        "",
        target,
    ));
    menu.addItem(&item("移到废纸篓", Command::Delete, "", target));
    menu
}
