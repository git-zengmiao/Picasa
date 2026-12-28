//! 顶部工具栏：Liquid Glass 胶囊分组，按 VS Code 风格划分为左 / 中 / 右三个区域。
//!
//! - 左侧：侧栏与打开操作
//! - 中间：查看与编辑（缩放、旋转翻转、裁剪、导出）
//! - 右侧：工具面板（OCR、贴图、幻灯片、标签、缩略图、信息、设置）
//!
//! 工具栏横跨整个窗口宽度并浮在内容上方，左右两组贴边、中间组居中；窗口过窄时
//! 自动退化为顺序排列，避免胶囊重叠。

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSButton, NSCellImagePosition, NSColor, NSFont, NSFontWeightMedium, NSImage, NSImageScaling,
    NSImageSymbolConfiguration, NSView,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use crate::config::Language;
use crate::platform::menu::Command;
use crate::ui::glass::glass_pill;
use crate::ui::sidebar::SIDEBAR_WIDTH;

fn tr(lang: Language, zh: &'static str, tw: &'static str, en: &'static str) -> &'static str {
    match lang {
        Language::SimplifiedChinese => zh,
        Language::TraditionalChinese => tw,
        Language::English => en,
    }
}

/// 工具栏胶囊高度（点）。
pub const TOOLBAR_HEIGHT: f64 = 36.0;
/// 顶部一体条带高度（点）：透明标题栏下交通灯与工具栏胶囊同排，不另占系统标题栏。
pub const TOP_BAR_HEIGHT: f64 = 40.0;
/// 左上角交通灯预留宽度（点）：左侧胶囊从该位置起排，避免与红黄绿按钮重叠。
pub const TRAFFIC_LIGHT_INSET: f64 = 92.0;
/// 工具栏距窗口边缘的留白（点）。
pub const TOOLBAR_MARGIN: f64 = 10.0;

const PILL_PAD_X: f64 = 6.0;
const GROUP_GAP: f64 = 8.0;
const BUTTON_HEIGHT: f64 = 28.0;

/// 工具栏上与开关状态相关的按钮激活态。
#[derive(Debug, Clone, Copy, Default)]
pub struct ToolbarState {
    pub sidebar: bool,
    pub info: bool,
    pub tags: bool,
    pub thumbnails: bool,
    pub ocr_button: bool,
    pub playing: bool,
    pub cropping: bool,
}

fn rgba(r: f64, g: f64, b: f64, a: f64) -> Retained<NSColor> {
    NSColor::colorWithRed_green_blue_alpha(r, g, b, a)
}

fn symbol_image(name: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)
}

struct Item {
    title: &'static str,
    /// SF Symbol 名称；为空时使用文字按钮。
    symbol: Option<&'static str>,
    cmd: Command,
    /// 图标按钮 / 文字按钮的宽度。
    width: f64,
    active: bool,
}

fn icon(title: &'static str, symbol: &'static str, cmd: Command) -> Item {
    Item {
        title,
        symbol: Some(symbol),
        cmd,
        width: 30.0,
        active: false,
    }
}

fn icon_toggle(title: &'static str, symbol: &'static str, cmd: Command, active: bool) -> Item {
    Item {
        title,
        symbol: Some(symbol),
        cmd,
        width: 30.0,
        active,
    }
}

fn text(title: &'static str, cmd: Command, width: f64) -> Item {
    Item {
        title,
        symbol: None,
        cmd,
        width,
        active: false,
    }
}

fn button(item: &Item, target: &AnyObject) -> Retained<NSButton> {
    let mtm = MainThreadMarker::new().unwrap();
    let mut width = item.width;
    let btn = NSButton::initWithFrame(
        NSButton::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, BUTTON_HEIGHT)),
    );
    btn.setBordered(false);
    btn.setRefusesFirstResponder(true);
    let medium = unsafe { NSFontWeightMedium };
    btn.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, medium)));
    btn.setTag(item.cmd.tag());
    btn.setToolTip(Some(&NSString::from_str(item.title)));
    if let Some(name) = item.symbol
        && let Some(image) = symbol_image(name)
    {
        btn.setImage(Some(&image));
        btn.setImagePosition(NSCellImagePosition::ImageOnly);
        btn.setImageScaling(NSImageScaling::ScaleNone);
        let cfg = NSImageSymbolConfiguration::configurationWithPointSize_weight(14.0, medium);
        btn.setSymbolConfiguration(Some(&cfg));
        btn.setTitle(&NSString::from_str(""));
    } else {
        btn.setTitle(&NSString::from_str(item.title));
        if item.symbol.is_some() {
            width = 34.0;
            btn.setFrameSize(NSSize::new(width, BUTTON_HEIGHT));
        }
    }
    let color = if item.active {
        NSColor::controlAccentColor()
    } else {
        rgba(1.0, 1.0, 1.0, 0.94)
    };
    btn.setContentTintColor(Some(&color));
    unsafe {
        btn.setTarget(Some(target));
        btn.setAction(Some(objc2::sel!(menuAction:)));
    }
    btn
}

/// 一组按钮封装成一个玻璃胶囊，返回胶囊视图与其宽度。
fn pill(items: &[Item], target: &AnyObject) -> (Retained<NSView>, f64) {
    let mtm = MainThreadMarker::new().unwrap();
    let buttons: Vec<Retained<NSButton>> = items.iter().map(|it| button(it, target)).collect();
    let inner_w: f64 = buttons.iter().map(|b| b.frame().size.width).sum();
    let pill_w = inner_w + PILL_PAD_X * 2.0;
    let content = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(pill_w, TOOLBAR_HEIGHT)),
    );
    let mut bx = PILL_PAD_X;
    for btn in &buttons {
        let w = btn.frame().size.width;
        let by = (TOOLBAR_HEIGHT - BUTTON_HEIGHT) / 2.0;
        btn.setFrame(NSRect::new(
            NSPoint::new(bx, by),
            NSSize::new(w, BUTTON_HEIGHT),
        ));
        unsafe { content.addSubview(btn) };
        bx += w;
    }
    let view = glass_pill(
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(pill_w, TOOLBAR_HEIGHT)),
        &content,
    );
    (view, pill_w)
}

fn cluster(groups: &[&[Item]], target: &AnyObject) -> Vec<(Retained<NSView>, f64)> {
    groups.iter().map(|items| pill(items, target)).collect()
}

fn cluster_width(cluster: &[(Retained<NSView>, f64)]) -> f64 {
    let pills: f64 = cluster.iter().map(|(_, w)| *w).sum();
    pills + GROUP_GAP * cluster.len().saturating_sub(1) as f64
}

/// 构建工具栏（宽度与窗口同宽；左中右分布，窄窗口自动顺序排布）。
/// 按钮动作由 AppDelegate.menuAction: 分发。
pub fn build_toolbar(
    target: &AnyObject,
    width: f64,
    state: ToolbarState,
    lang: Language,
) -> Retained<NSView> {
    let mtm = MainThreadMarker::new().unwrap();
    let width = width.max(120.0);
    let root = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, TOP_BAR_HEIGHT)),
    );

    let sidebar = [icon_toggle(
        tr(lang, "侧边栏", "側邊欄", "Sidebar"),
        "sidebar.left",
        Command::ToggleSidebar,
        state.sidebar,
    )];
    let open = [
        icon(
            tr(lang, "打开图片", "開啟圖片", "Open Image"),
            "photo",
            Command::OpenFile,
        ),
        icon(
            tr(lang, "打开文件夹", "開啟資料夾", "Open Folder"),
            "folder",
            Command::OpenFolder,
        ),
    ];
    let zoom = [
        text("1:1", Command::ActualSize, 34.0),
        icon(
            tr(lang, "适应窗口", "適應視窗", "Fit to Window"),
            "arrow.up.left.and.arrow.down.right",
            Command::FitWindow,
        ),
    ];
    let transform = [
        icon(
            tr(lang, "向左旋转", "向左旋轉", "Rotate Left"),
            "rotate.left",
            Command::RotateLeft,
        ),
        icon(
            tr(lang, "向右旋转", "向右旋轉", "Rotate Right"),
            "rotate.right",
            Command::RotateRight,
        ),
        icon(
            tr(lang, "水平翻转", "水平翻轉", "Flip Horizontal"),
            "arrow.left.and.right.righttriangle.left.righttriangle.right",
            Command::FlipHorizontal,
        ),
        icon(
            tr(lang, "垂直翻转", "垂直翻轉", "Flip Vertical"),
            "arrow.up.and.down.righttriangle.up.righttriangle.down",
            Command::FlipVertical,
        ),
    ];
    let edit = [
        icon_toggle(
            tr(lang, "裁剪", "裁剪", "Crop"),
            "crop",
            Command::Crop,
            state.cropping,
        ),
        icon(
            tr(lang, "导出", "匯出", "Export"),
            "square.and.arrow.up",
            Command::Export,
        ),
    ];
    let mut tools = vec![
        icon_toggle(
            if state.playing {
                tr(
                    lang,
                    "幻灯片播放中（Esc 结束）",
                    "投影片播放中（Esc 結束）",
                    "Slideshow (Esc to stop)",
                )
            } else {
                tr(lang, "幻灯片播放", "投影片播放", "Slideshow")
            },
            if state.playing {
                "play.rectangle.fill"
            } else {
                "play.rectangle"
            },
            Command::Slideshow,
            state.playing,
        ),
        icon(
            tr(lang, "钉在桌面", "釘在桌面", "Pin to Desktop"),
            "pin",
            Command::OpenPin,
        ),
    ];
    if state.ocr_button {
        tools.push(icon(
            tr(lang, "识别文字", "辨識文字", "Recognize Text"),
            "text.viewfinder",
            Command::LiveTextCopy,
        ));
    }
    let panels = [
        icon_toggle(
            tr(lang, "缩略图栏", "縮圖列", "Thumbnails"),
            "rectangle.grid.1x2",
            Command::ToggleThumbnails,
            state.thumbnails,
        ),
        icon_toggle(
            tr(lang, "标签", "標籤", "Tags"),
            "tag",
            Command::ToggleTagsView,
            state.tags,
        ),
        icon_toggle(
            tr(lang, "图片信息", "圖片資訊", "Image Info"),
            "info.circle",
            Command::ShowInfo,
            state.info,
        ),
        icon(
            tr(lang, "设置", "設定", "Settings"),
            "gearshape",
            Command::Settings,
        ),
    ];

    let left = cluster(&[&sidebar[..], &open[..]], target);
    let center = cluster(&[&zoom[..], &transform[..], &edit[..]], target);
    let right = cluster(&[&tools[..], &panels[..]], target);

    let lw = cluster_width(&left);
    let cw = cluster_width(&center);
    let rw = cluster_width(&right);

    let place = |cl: &[(Retained<NSView>, f64)], mut x: f64, root: &NSView, limit: f64| -> f64 {
        for (view, w) in cl {
            if x + *w > limit + 0.5 {
                break;
            }
            view.setFrameOrigin(NSPoint::new(x, 0.0));
            root.addSubview(view);
            x += *w + GROUP_GAP;
        }
        x
    };

    // 侧栏可见时左侧胶囊与侧栏内容右缘对齐（留 PAD_X=8 与侧栏行一致），
    // 类似系统侧栏标题右侧的折叠控件；侧栏隐藏时退回交通灯右侧起点。
    let left_x = if state.sidebar {
        (SIDEBAR_WIDTH - 8.0 - lw).max(TRAFFIC_LIGHT_INSET)
    } else {
        TRAFFIC_LIGHT_INSET
    };

    if left_x + lw + cw + rw + GROUP_GAP * 5.0 <= width {
        place(&left, left_x, &root, width);
        let right_x = (width - rw).max(0.0);
        place(&right, right_x, &root, width);
        let min_center = left_x + lw + GROUP_GAP;
        let max_center = (right_x - GROUP_GAP - cw).max(min_center);
        let center_x = ((width - cw) / 2.0).clamp(min_center, max_center);
        place(&center, center_x, &root, width);
    } else {
        // 窄窗口：保留交通灯区域，按 左→中→右 顺序排布，放不下的胶囊隐藏，避免相互覆盖。
        let end = place(&left, left_x, &root, width);
        let end = place(&center, end, &root, width);
        place(&right, end, &root, width);
    }
    root
}
