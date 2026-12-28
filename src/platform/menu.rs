//! 主菜单、图片右键菜单与标签子菜单。

use std::collections::HashSet;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{MainThreadOnly, msg_send};
use objc2_app_kit::{
    NSApplication, NSEventModifierFlags, NSFontWeightMedium, NSImage, NSImageSymbolConfiguration,
    NSMenu, NSMenuItem,
};
use objc2_foundation::{MainThreadMarker, NSString};

use crate::config::{Language, Preferences};
use crate::domain::shortcuts::{Action, KeyCombo, default_shortcuts};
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

fn tr(lang: Language, zh: &'static str, tw: &'static str, en: &'static str) -> &'static str {
    match lang {
        Language::SimplifiedChinese => zh,
        Language::TraditionalChinese => tw,
        Language::English => en,
    }
}

/// 菜单项的快捷键来源。
#[derive(Clone, Copy)]
enum KeySpec {
    /// 跟随用户在偏好设置中自定义的快捷键；若该快捷键不带 ⌘/⌃（例如单字母），
    /// 则退回到静态菜单加速键（避免单键菜单项吞掉文本框输入）。
    Action(Action, Option<&'static str>),
    /// 固定的系统菜单加速键（不带 ⌘/⌃ 的不会被采用）。
    Combo(&'static str),
    None,
}

fn combo_has_accelerator(combo: &str) -> bool {
    let c = KeyCombo::parse(combo);
    c.cmd || c.ctrl
}

/// 组合键的规范化签名，用于检测冲突。
fn combo_signature(combo: &str) -> String {
    let c = KeyCombo::parse(combo);
    format!("{}|{}|{}|{}|{}", c.key, c.cmd, c.alt, c.ctrl, c.shift)
}

fn configured_combo(prefs: &Preferences, action: Action) -> String {
    prefs
        .shortcut(action)
        .map(str::to_owned)
        .or_else(|| {
            default_shortcuts()
                .into_iter()
                .find(|(a, _)| *a == action)
                .map(|(_, c)| c.to_owned())
        })
        .unwrap_or_default()
}

fn apply_combo(item: &NSMenuItem, combo: &str) {
    let c = KeyCombo::parse(combo);
    if !(c.cmd || c.ctrl) {
        return;
    }
    let key = match c.key.as_str() {
        "Return" => "\r".to_owned(),
        "Esc" => "\u{1b}".to_owned(),
        "Backspace" => "\u{7f}".to_owned(),
        "Tab" => "\t".to_owned(),
        "Space" => " ".to_owned(),
        other => other.to_owned(),
    };
    item.setKeyEquivalent(&NSString::from_str(&key));
    let mut mask = NSEventModifierFlags::empty();
    if c.cmd {
        mask |= NSEventModifierFlags::Command;
    }
    if c.ctrl {
        mask |= NSEventModifierFlags::Control;
    }
    if c.alt {
        mask |= NSEventModifierFlags::Option;
    }
    if c.shift {
        mask |= NSEventModifierFlags::Shift;
    }
    item.setKeyEquivalentModifierMask(mask);
}

struct MenuKit<'a> {
    target: &'a AnyObject,
    prefs: &'a Preferences,
    lang: Language,
    /// 已占用的快捷键签名。
    used: HashSet<String>,
    /// 由可自定义动作产生的快捷键签名：静态加速键不得抢占这些组合。
    reserved: HashSet<String>,
}

impl<'a> MenuKit<'a> {
    fn new(target: &'a AnyObject, prefs: &'a Preferences) -> Self {
        let mut reserved = HashSet::new();
        for action in Action::ALL {
            let combo = configured_combo(prefs, action);
            if combo_has_accelerator(&combo) {
                reserved.insert(combo_signature(&combo));
            }
        }
        Self {
            target,
            prefs,
            lang: prefs.language,
            // `used` 记录实际已落到菜单项上的快捷键，必须从空开始：
            // 若预填 reserved，可自定义动作自身也会被判定为重复而全部丢失加速键。
            used: HashSet::new(),
            reserved,
        }
    }

    fn key_for(&mut self, spec: KeySpec) -> Option<String> {
        match spec {
            KeySpec::Action(action, fallback) => {
                let combo = configured_combo(self.prefs, action);
                if combo_has_accelerator(&combo) {
                    let sig = combo_signature(&combo);
                    if self.used.insert(sig) {
                        return Some(combo);
                    }
                    return None;
                }
                let fallback = fallback?;
                let sig = combo_signature(fallback);
                // 回退加速键不得抢占任何可自定义动作的当前组合（如裁剪的回退 Cmd+C
                // 必须让位于「拷贝图像」的 Cmd+C），否则用户的自定义键位会失效。
                if self.reserved.contains(&sig) || !self.used.insert(sig) {
                    None
                } else {
                    Some(fallback.to_owned())
                }
            }
            KeySpec::Combo(combo) => {
                if !combo_has_accelerator(combo) {
                    return None;
                }
                let sig = combo_signature(combo);
                if self.reserved.contains(&sig) {
                    return None;
                }
                if self.used.insert(sig) {
                    Some(combo.to_owned())
                } else {
                    None
                }
            }
            KeySpec::None => None,
        }
    }

    fn item(&mut self, title: &str, cmd: Command, key: KeySpec) -> Retained<NSMenuItem> {
        let mtm = MainThreadMarker::new().unwrap();
        let key = self.key_for(key);
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(objc2::sel!(menuAction:)),
                &NSString::from_str(""),
            )
        };
        item.setTag(cmd.tag());
        unsafe { item.setTarget(Some(self.target)) };
        if let Some(combo) = key {
            apply_combo(&item, &combo);
        }
        item
    }

    /// 带图标（或纯文本）的菜单项。
    fn item_with_image(
        &mut self,
        title: &str,
        cmd: Command,
        key: KeySpec,
        image: Option<Retained<NSImage>>,
    ) -> Retained<NSMenuItem> {
        let it = self.item(title, cmd, key);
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

    fn tag_item(
        &mut self,
        title: &str,
        cmd: Command,
        key: KeySpec,
        code: u8,
    ) -> Retained<NSMenuItem> {
        let image = colored_symbol("circle.fill", &tag_color(code), 12.5);
        self.item_with_image(title, cmd, key, image)
    }

    fn separator(&self, mtm: MainThreadMarker) -> Retained<NSMenuItem> {
        NSMenuItem::separatorItem(mtm)
    }

    fn parent_item(&self, title: &str, sub: &NSMenu) -> Retained<NSMenuItem> {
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

    fn submenu(&self, title: &str, items: &[Retained<NSMenuItem>]) -> Retained<NSMenuItem> {
        let mtm = MainThreadMarker::new().unwrap();
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        for it in items {
            menu.addItem(it);
        }
        self.parent_item(title, &menu)
    }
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

/// 安装完整主菜单（文案与快捷键跟随偏好设置）。
pub fn setup_main_menu(target: &AnyObject, prefs: &Preferences) {
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    unsafe { app.setMainMenu(Some(&build_main_menu(target, prefs))) };
}

/// 状态栏图标的下拉菜单：完整主菜单 + 顶部常用项。
///
/// macOS 不允许「没有 Dock 图标却拥有系统菜单栏」（Apple 开发者论坛
/// thread/10413、NSApplicationActivationPolicyAccessory 文档），因此隐藏 Dock
/// 图标后主菜单虽仍存在却不会显示。这里把同一份菜单挂到状态项上作为替代入口。
pub fn status_bar_menu(target: &AnyObject, prefs: &Preferences) -> Retained<NSMenu> {
    let mtm = MainThreadMarker::new().unwrap();
    let lang = prefs.language;
    let menu = build_main_menu(target, prefs);
    // 顶层快捷项跟随偏好语言；分组子菜单与主菜单共用同一套文案。
    let (quick, quit_title) = match lang {
        Language::SimplifiedChinese => (["打开图片…", "打开文件夹…", "偏好设置…"], "退出"),
        Language::TraditionalChinese => (["開啟圖片…", "開啟資料夾…", "偏好設定…"], "結束"),
        Language::English => (["Open Image…", "Open Folder…", "Preferences…"], "Quit"),
    };
    let mut kit = MenuKit {
        target,
        prefs,
        lang,
        used: HashSet::new(),
        reserved: HashSet::new(),
    };
    let cmds = [Command::OpenFile, Command::OpenFolder, Command::Settings];
    for (i, (title, cmd)) in quick.iter().zip(cmds).enumerate() {
        menu.insertItem_atIndex(&kit.item(title, cmd, KeySpec::None), i as isize);
    }
    menu.insertItem_atIndex(&kit.separator(mtm), quick.len() as isize);
    menu.addItem(&kit.separator(mtm));
    menu.addItem(&kit.item(quit_title, Command::Quit, KeySpec::None));
    menu
}

/// 构建完整主菜单（不安装到应用）。
fn build_main_menu(target: &AnyObject, prefs: &Preferences) -> Retained<NSMenu> {
    let mtm = MainThreadMarker::new().unwrap();
    let mut kit = MenuKit::new(target, prefs);
    let lang = kit.lang;
    let main = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Picasa"));

    // 应用菜单
    let app_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Picasa"));
    app_menu.addItem(&kit.item(
        tr(lang, "关于 Picasa", "關於 Picasa", "About Picasa"),
        Command::About,
        KeySpec::None,
    ));
    app_menu.addItem(&kit.separator(mtm));
    app_menu.addItem(&kit.item(
        tr(lang, "偏好设置…", "偏好設定…", "Settings…"),
        Command::Settings,
        KeySpec::Action(Action::OpenSettings, Some("Cmd+,")),
    ));
    app_menu.addItem(&kit.separator(mtm));
    app_menu.addItem(&kit.item(
        tr(lang, "隐藏 Picasa", "隱藏 Picasa", "Hide Picasa"),
        Command::HideApp,
        KeySpec::Combo("Cmd+H"),
    ));
    app_menu.addItem(&kit.separator(mtm));
    app_menu.addItem(&kit.item(
        tr(lang, "退出 Picasa", "結束 Picasa", "Quit Picasa"),
        Command::Quit,
        KeySpec::Combo("Cmd+Q"),
    ));
    main.addItem(&kit.parent_item("Picasa", &app_menu));

    // 文件
    let file_title = tr(lang, "文件", "檔案", "File");
    let file = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(file_title));
    file.addItem(&kit.item(
        tr(lang, "打开图片…", "開啟圖片…", "Open Image…"),
        Command::OpenFile,
        KeySpec::Combo("Cmd+O"),
    ));
    file.addItem(&kit.item(
        tr(lang, "打开文件夹…", "開啟資料夾…", "Open Folder…"),
        Command::OpenFolder,
        KeySpec::Combo("Cmd+Shift+O"),
    ));
    file.addItem(&kit.item(
        tr(
            lang,
            "将当前图片钉在桌面",
            "將目前圖片釘在桌面",
            "Pin Current Image to Desktop",
        ),
        Command::OpenPin,
        KeySpec::Action(Action::PinToDesktop, None),
    ));
    file.addItem(&kit.item(
        tr(lang, "粘贴为新贴图", "貼上為新貼圖", "Paste as New Pin"),
        Command::PasteAsPin,
        KeySpec::Action(Action::Paste, Some("Cmd+N")),
    ));
    file.addItem(&kit.separator(mtm));
    file.addItem(&kit.item(
        tr(lang, "导出…", "匯出…", "Export…"),
        Command::Export,
        KeySpec::Combo("Cmd+S"),
    ));
    file.addItem(&kit.item(
        tr(
            lang,
            "导出时去除 EXIF",
            "匯出時移除 EXIF",
            "Strip EXIF on Export",
        ),
        Command::ExportStripExif,
        KeySpec::None,
    ));
    file.addItem(&kit.item(
        tr(lang, "移到废纸篓", "移到垃圾桶", "Move to Trash"),
        Command::Delete,
        KeySpec::Action(Action::DeleteAsk, None),
    ));
    file.addItem(&kit.item(
        tr(lang, "静默删除", "靜默刪除", "Delete Silently"),
        Command::DeleteSilent,
        KeySpec::Action(Action::DeleteSilent, None),
    ));
    file.addItem(&kit.separator(mtm));
    file.addItem(&kit.item(
        tr(
            lang,
            "在 Finder 中显示",
            "在 Finder 中顯示",
            "Reveal in Finder",
        ),
        Command::RevealInFinder,
        KeySpec::None,
    ));
    file.addItem(&kit.item(
        tr(lang, "用其他应用打开", "用其他應用程式開啟", "Open With…"),
        Command::OpenWithExternal,
        KeySpec::None,
    ));
    file.addItem(&kit.separator(mtm));
    file.addItem(&kit.item(
        tr(lang, "清除最近打开记录", "清除最近開啟記錄", "Clear Recent"),
        Command::ClearRecent,
        KeySpec::None,
    ));
    file.addItem(&kit.separator(mtm));
    file.addItem(&kit.item(
        tr(lang, "关闭窗口", "關閉視窗", "Close Window"),
        Command::CloseWindow,
        KeySpec::Action(Action::CloseWindow, Some("Cmd+W")),
    ));
    file.addItem(&kit.item(
        tr(lang, "关闭所有窗口", "關閉所有視窗", "Close All Windows"),
        Command::CloseAllWindows,
        KeySpec::Combo("Cmd+Shift+W"),
    ));
    main.addItem(&kit.parent_item(file_title, &file));

    // 显示
    let view_title = tr(lang, "显示", "顯示", "View");
    let view = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(view_title));
    view.addItem(&kit.item(
        tr(lang, "放大", "放大", "Zoom In"),
        Command::ZoomIn,
        KeySpec::Action(Action::ZoomIn, Some("Cmd+=")),
    ));
    view.addItem(&kit.item(
        tr(lang, "缩小", "縮小", "Zoom Out"),
        Command::ZoomOut,
        KeySpec::Action(Action::ZoomOut, Some("Cmd+-")),
    ));
    view.addItem(&kit.item(
        tr(
            lang,
            "实际尺寸 (1:1)",
            "實際尺寸 (1:1)",
            "Actual Size (1:1)",
        ),
        Command::ActualSize,
        // 默认键位 "1" 是单键（由 keyDown 处理）；不占用 Cmd+1，留给颜色标签。
        KeySpec::Action(Action::ZoomActual, None),
    ));
    view.addItem(&kit.item(
        tr(lang, "适应窗口", "適應視窗", "Fit to Window"),
        Command::FitWindow,
        KeySpec::Action(Action::ZoomFit, Some("Cmd+0")),
    ));
    view.addItem(&kit.separator(mtm));
    view.addItem(&kit.item(
        tr(lang, "全屏浏览", "全螢幕瀏覽", "Full Screen"),
        Command::Fullscreen,
        KeySpec::Action(Action::ToggleFullscreen, Some("Cmd+F")),
    ));
    view.addItem(&kit.item(
        tr(lang, "隐藏/显示界面", "隱藏/顯示介面", "Hide / Show UI"),
        Command::HideUi,
        KeySpec::Action(Action::ToggleChrome, Some("Cmd+Z")),
    ));
    view.addItem(&kit.item(
        tr(lang, "缩略图栏", "縮圖欄", "Thumbnail Bar"),
        Command::ToggleThumbnails,
        KeySpec::Action(Action::ToggleThumbnails, Some("Cmd+G")),
    ));
    view.addItem(&kit.item(
        tr(lang, "侧边栏", "側邊欄", "Sidebar"),
        Command::ToggleSidebar,
        KeySpec::Action(Action::ToggleSidebar, Some("Cmd+Shift+G")),
    ));
    view.addItem(&kit.item(
        tr(lang, "操作提示", "操作提示", "Hints"),
        Command::ToggleHints,
        KeySpec::Action(Action::ToggleHints, Some("Cmd+H")),
    ));
    view.addItem(&kit.item(
        tr(lang, "图片信息", "圖片資訊", "Image Info"),
        Command::ShowInfo,
        KeySpec::Action(Action::ShowInfo, Some("Cmd+I")),
    ));
    main.addItem(&kit.parent_item(view_title, &view));

    // 图片
    let img_title = tr(lang, "图片", "圖片", "Image");
    let img = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(img_title));
    img.addItem(&kit.item(
        tr(lang, "上一张", "上一張", "Previous"),
        Command::Previous,
        KeySpec::Action(Action::Previous, None),
    ));
    img.addItem(&kit.item(
        tr(lang, "下一张", "下一張", "Next"),
        Command::Next,
        KeySpec::Action(Action::Next, None),
    ));
    img.addItem(&kit.item(
        tr(lang, "随机翻页", "隨機翻頁", "Random Page"),
        Command::RandomPage,
        KeySpec::Action(Action::RandomPage, None),
    ));
    img.addItem(&kit.separator(mtm));
    img.addItem(&kit.item(
        tr(lang, "向左旋转", "向左旋轉", "Rotate Left"),
        Command::RotateLeft,
        KeySpec::Action(Action::RotateLeft, None),
    ));
    img.addItem(&kit.item(
        tr(lang, "向右旋转", "向右旋轉", "Rotate Right"),
        Command::RotateRight,
        KeySpec::Action(Action::RotateRight, None),
    ));
    img.addItem(&kit.item(
        tr(lang, "水平翻转", "水平翻轉", "Flip Horizontal"),
        Command::FlipHorizontal,
        KeySpec::Action(Action::FlipHorizontal, None),
    ));
    img.addItem(&kit.item(
        tr(lang, "垂直翻转", "垂直翻轉", "Flip Vertical"),
        Command::FlipVertical,
        KeySpec::Action(Action::FlipVertical, None),
    ));
    img.addItem(&kit.item(
        tr(lang, "裁剪", "裁剪", "Crop"),
        Command::Crop,
        KeySpec::Action(Action::Crop, Some("Cmd+C")),
    ));
    img.addItem(&kit.item(
        tr(lang, "裁剪并覆盖保存", "裁剪並覆蓋儲存", "Crop & Overwrite"),
        Command::CropOverwrite,
        KeySpec::Combo("Cmd+Shift+C"),
    ));
    img.addItem(&kit.separator(mtm));
    img.addItem(&kit.item_with_image(
        tr(lang, "拷贝图像", "拷貝圖像", "Copy Image"),
        Command::CopyImage,
        KeySpec::Action(Action::CopyImage, None),
        menu_symbol("photo"),
    ));
    img.addItem(&kit.item(
        tr(lang, "拷贝对象", "拷貝物件", "Copy Subject"),
        Command::CopySubject,
        KeySpec::None,
    ));
    img.addItem(&kit.item(
        tr(lang, "文字识别并复制", "文字辨識並複製", "Copy Text (OCR)"),
        Command::LiveTextCopy,
        KeySpec::None,
    ));
    img.addItem(&kit.separator(mtm));
    img.addItem(&kit.item(
        tr(lang, "幻灯片播放", "投影片播放", "Slideshow"),
        Command::Slideshow,
        KeySpec::Action(Action::Slideshow, None),
    ));
    let sort_items = vec![
        kit.item(
            tr(lang, "按名称", "依名稱", "By Name"),
            Command::SortByName,
            KeySpec::None,
        ),
        kit.item(
            tr(
                lang,
                "按拍摄/创建时间",
                "依拍攝/建立時間",
                "By Date Taken / Created",
            ),
            Command::SortByDate,
            KeySpec::None,
        ),
        kit.item(
            tr(lang, "按文件大小", "依檔案大小", "By File Size"),
            Command::SortBySize,
            KeySpec::None,
        ),
    ];
    let sort_title = tr(lang, "排序方式", "排序方式", "Sort By");
    img.addItem(&kit.submenu(sort_title, &sort_items));
    let tags_title = tr(lang, "标签", "標籤", "Tags");
    let tag_items = vec![
        kit.tag_item(
            tr(lang, "红色", "紅色", "Red"),
            Command::TagRed,
            KeySpec::Combo("Cmd+1"),
            1,
        ),
        kit.tag_item(
            tr(lang, "橙色", "橙色", "Orange"),
            Command::TagOrange,
            KeySpec::Combo("Cmd+2"),
            2,
        ),
        kit.tag_item(
            tr(lang, "黄色", "黃色", "Yellow"),
            Command::TagYellow,
            KeySpec::Combo("Cmd+3"),
            3,
        ),
        kit.tag_item(
            tr(lang, "绿色", "綠色", "Green"),
            Command::TagGreen,
            KeySpec::Combo("Cmd+4"),
            4,
        ),
        kit.tag_item(
            tr(lang, "蓝色", "藍色", "Blue"),
            Command::TagBlue,
            KeySpec::Combo("Cmd+5"),
            5,
        ),
        kit.tag_item(
            tr(lang, "紫色", "紫色", "Purple"),
            Command::TagPurple,
            KeySpec::Combo("Cmd+6"),
            6,
        ),
        kit.tag_item(
            tr(lang, "灰色", "灰色", "Gray"),
            Command::TagGray,
            KeySpec::Combo("Cmd+7"),
            7,
        ),
        kit.separator(mtm),
        kit.item(
            tr(lang, "未打标签筛选", "未標籤篩選", "Filter Untagged"),
            Command::FilterUntagged,
            KeySpec::None,
        ),
        kit.item(
            tr(lang, "一键清除标签", "一鍵清除標籤", "Clear All Tags"),
            Command::ClearTags,
            KeySpec::None,
        ),
    ];
    img.addItem(&kit.submenu(tags_title, &tag_items));
    main.addItem(&kit.parent_item(img_title, &img));

    // 帮助
    let help_title = tr(lang, "帮助", "說明", "Help");
    let help = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(help_title));
    help.addItem(&kit.item(
        tr(lang, "快捷键列表", "快捷鍵列表", "Keyboard Shortcuts"),
        Command::ShowShortcuts,
        KeySpec::Action(Action::ShowShortcuts, Some("Cmd+K")),
    ));
    main.addItem(&kit.parent_item(help_title, &help));

    main
}

/// 图片右键菜单。
pub fn context_menu(target: &AnyObject, prefs: &Preferences) -> Retained<NSMenu> {
    let mtm = MainThreadMarker::new().unwrap();
    let mut kit = MenuKit {
        target,
        prefs,
        lang: prefs.language,
        used: HashSet::new(),
        reserved: HashSet::new(),
    };
    let lang = kit.lang;
    let menu = NSMenu::initWithTitle(
        NSMenu::alloc(mtm),
        &NSString::from_str(tr(lang, "图片操作", "圖片操作", "Image Actions")),
    );
    menu.addItem(&kit.item_with_image(
        tr(lang, "拷贝图像", "拷貝圖像", "Copy Image"),
        Command::CopyImage,
        KeySpec::None,
        menu_symbol("photo"),
    ));
    let copy_subject = kit.item(
        tr(lang, "拷贝对象", "拷貝物件", "Copy Subject"),
        Command::CopySubject,
        KeySpec::None,
    );
    copy_subject.setEnabled(prefs.subject_lift_enabled);
    menu.addItem(&copy_subject);
    let live_text = kit.item(
        tr(
            lang,
            "识别并复制文字",
            "辨識並複製文字",
            "Recognize & Copy Text",
        ),
        Command::LiveTextCopy,
        KeySpec::None,
    );
    live_text.setEnabled(prefs.ocr_enabled);
    menu.addItem(&live_text);
    menu.addItem(&kit.item(
        tr(lang, "钉在桌面", "釘在桌面", "Pin to Desktop"),
        Command::OpenPin,
        KeySpec::None,
    ));
    let tags_title = tr(lang, "标签", "標籤", "Tags");
    let tag_items = vec![
        kit.tag_item(
            tr(lang, "红色", "紅色", "Red"),
            Command::TagRed,
            KeySpec::None,
            1,
        ),
        kit.tag_item(
            tr(lang, "橙色", "橙色", "Orange"),
            Command::TagOrange,
            KeySpec::None,
            2,
        ),
        kit.tag_item(
            tr(lang, "黄色", "黃色", "Yellow"),
            Command::TagYellow,
            KeySpec::None,
            3,
        ),
        kit.tag_item(
            tr(lang, "绿色", "綠色", "Green"),
            Command::TagGreen,
            KeySpec::None,
            4,
        ),
        kit.tag_item(
            tr(lang, "蓝色", "藍色", "Blue"),
            Command::TagBlue,
            KeySpec::None,
            5,
        ),
        kit.tag_item(
            tr(lang, "紫色", "紫色", "Purple"),
            Command::TagPurple,
            KeySpec::None,
            6,
        ),
        kit.tag_item(
            tr(lang, "灰色", "灰色", "Gray"),
            Command::TagGray,
            KeySpec::None,
            7,
        ),
    ];
    menu.addItem(&kit.submenu(tags_title, &tag_items));
    menu.addItem(&kit.separator(mtm));
    menu.addItem(&kit.item(
        tr(lang, "向左旋转", "向左旋轉", "Rotate Left"),
        Command::RotateLeft,
        KeySpec::None,
    ));
    menu.addItem(&kit.item(
        tr(lang, "向右旋转", "向右旋轉", "Rotate Right"),
        Command::RotateRight,
        KeySpec::None,
    ));
    menu.addItem(&kit.item(
        tr(lang, "裁剪", "裁剪", "Crop"),
        Command::Crop,
        KeySpec::None,
    ));
    menu.addItem(&kit.item(
        tr(lang, "导出…", "匯出…", "Export…"),
        Command::Export,
        KeySpec::None,
    ));
    menu.addItem(&kit.separator(mtm));
    menu.addItem(&kit.item(
        tr(
            lang,
            "在 Finder 中显示",
            "在 Finder 中顯示",
            "Reveal in Finder",
        ),
        Command::RevealInFinder,
        KeySpec::None,
    ));
    menu.addItem(&kit.item(
        tr(lang, "移到废纸篓", "移到垃圾桶", "Move to Trash"),
        Command::Delete,
        KeySpec::None,
    ));
    menu
}
