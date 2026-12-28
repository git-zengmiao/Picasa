//! 操作提示卡片（画布悬浮玻璃 / 右侧边栏底部固定）与图片信息面板。

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadOnly};
use objc2_app_kit::{
    NSBackgroundColorAttributeName, NSColor, NSFont, NSFontAttributeName, NSFontWeightMedium,
    NSFontWeightSemibold, NSForegroundColorAttributeName, NSImageScaling, NSImageView,
    NSLineBreakMode, NSTextField, NSView,
};
use objc2_foundation::{
    MainThreadMarker, NSAttributedStringKey, NSDictionary, NSMutableAttributedString, NSPoint,
    NSRange, NSRect, NSSize, NSString,
};

use crate::config::{DoubleClickAction, DragAction, Preferences, WheelBase};
use crate::domain::image_info::ImageInfo;
use crate::domain::shortcuts::{Action, KeyCombo, default_shortcuts};
use crate::i18n::Language;
use crate::ui::glass::{PANEL_RADIUS, glass_panel};
use crate::ui::info_panel::{INFO_PANEL_WIDTH, colored_symbol, format_dimensions};

const HINT_PAD_X: f64 = 14.0;
const HINT_TITLE_H: f64 = 22.0;
const HINT_ROW_H: f64 = 19.0;
const HINT_SEP_H: f64 = 8.0;
const HINT_CAPS_W: f64 = 106.0;

fn rgba(r: f64, g: f64, b: f64, a: f64) -> Retained<NSColor> {
    NSColor::colorWithRed_green_blue_alpha(r, g, b, a)
}

fn tr<'a>(lang: Language, zh: &'a str, tw: &'a str, en: &'a str) -> &'a str {
    match lang {
        Language::SimplifiedChinese => zh,
        Language::TraditionalChinese => tw,
        Language::English => en,
    }
}

fn label(text: &str, x: f64, y: f64, w: f64, h: f64, size: f64) -> Retained<NSTextField> {
    let mtm = MainThreadMarker::new().unwrap();
    let field = unsafe { NSTextField::labelWithString(&NSString::from_str(text), mtm) };
    field.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
    field.setFont(Some(&NSFont::systemFontOfSize(size)));
    field.setDrawsBackground(false);
    field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    field
}

struct HintRow {
    caps: Vec<String>,
    desc: String,
    /// 贴图行使用蓝色强调，突出当前生效的全局快捷键。
    accent: bool,
}

fn shortcut_caps(prefs: &Preferences, action: Action) -> Vec<String> {
    let text = prefs.shortcut(action).unwrap_or_else(|| {
        default_shortcuts()
            .into_iter()
            .find(|(a, _)| *a == action)
            .map(|(_, s)| s)
            .unwrap_or("")
    });
    KeyCombo::parse(text).keycaps()
}

/// 提示内容按当前生效的偏好设置生成，避免静态文案与实际按键/鼠标行为不符。
fn hint_groups(prefs: &Preferences) -> Vec<Vec<HintRow>> {
    let lang = prefs.language;
    let mut gestures = Vec::new();

    // 滚轮：基础动作跟随「鼠标滚轮」设置，⌘ / ⌥ 的强制覆盖仅在有别于基础动作时列出。
    let base_desc = match prefs.wheel_base {
        WheelBase::Zoom => tr(lang, "缩放", "縮放", "Zoom"),
        WheelBase::Page => tr(lang, "翻页", "翻頁", "Page"),
        WheelBase::Pan => tr(lang, "移动", "移動", "Pan"),
    };
    let mut wheel_desc = base_desc.to_owned();
    if prefs.wheel_base != WheelBase::Page {
        wheel_desc.push_str(&format!(
            " · {} {}",
            tr(lang, "⌘", "⌘", "⌘"),
            tr(lang, "翻页", "翻頁", "Page")
        ));
    }
    if prefs.wheel_base != WheelBase::Pan {
        wheel_desc.push_str(&format!(
            " · {} {}",
            tr(lang, "⌥", "⌥", "⌥"),
            tr(lang, "移动", "移動", "Pan")
        ));
    }
    gestures.push(HintRow {
        caps: vec![tr(lang, "滚轮", "滾輪", "Wheel").into()],
        desc: wheel_desc,
        accent: false,
    });

    // 拖拽：默认 MoveWindow 时是拖动窗口，而非旧文案里的「平移图片」。
    let drag_desc = match prefs.drag_action {
        DragAction::MoveWindow => tr(lang, "移动窗口", "移動視窗", "Move Window"),
        DragAction::CopyImage => tr(lang, "拖动复制", "拖曳複製", "Drag to Copy"),
    };
    gestures.push(HintRow {
        caps: vec![tr(lang, "拖拽", "拖曳", "Drag").into()],
        desc: drag_desc.into(),
        accent: false,
    });

    // 双击：实际为单一可配置动作。
    let double_desc = match prefs.double_click_action {
        DoubleClickAction::ZoomToggle => {
            Some(tr(lang, "放大 / 恢复", "放大 / 還原", "Zoom / Restore"))
        }
        DoubleClickAction::Fullscreen => Some(tr(lang, "全屏窗口", "全螢幕視窗", "Fullscreen")),
        DoubleClickAction::Close => Some(tr(lang, "关闭窗口", "關閉視窗", "Close Window")),
        DoubleClickAction::None => None,
    };
    if let Some(desc) = double_desc {
        gestures.push(HintRow {
            caps: vec![tr(lang, "双击", "雙擊", "Double-click").into()],
            desc: desc.into(),
            accent: false,
        });
    }

    // 键盘：全部读取生效快捷键，改键后提示同步更新；↑ ↓ 不缩放，缩放为 = / -。
    let mut keyboard = Vec::new();
    let mut page_caps = shortcut_caps(prefs, Action::Previous);
    page_caps.extend(shortcut_caps(prefs, Action::Next));
    keyboard.push(HintRow {
        caps: page_caps,
        desc: tr(lang, "翻页", "翻頁", "Page").into(),
        accent: false,
    });
    let mut zoom_caps = shortcut_caps(prefs, Action::ZoomIn);
    zoom_caps.extend(shortcut_caps(prefs, Action::ZoomOut));
    keyboard.push(HintRow {
        caps: zoom_caps,
        desc: tr(lang, "缩放", "縮放", "Zoom").into(),
        accent: false,
    });
    keyboard.push(HintRow {
        caps: shortcut_caps(prefs, Action::CloseWindow),
        desc: tr(lang, "关闭窗口", "關閉視窗", "Close Window").into(),
        accent: false,
    });

    // 全局贴图：实时反映录制到的快捷键；未设置时明确提示可在偏好设置中录制。
    let pin_caps = if prefs.global_pin_shortcut.trim().is_empty() {
        Vec::new()
    } else {
        KeyCombo::parse(&prefs.global_pin_shortcut).keycaps()
    };
    let pin_desc = if pin_caps.is_empty() {
        tr(
            lang,
            "全局贴图：未设置",
            "全域貼圖：未設定",
            "Global Pin: not set",
        )
        .into()
    } else {
        tr(lang, "全局贴图", "全域貼圖", "Global Pin").into()
    };
    let pin = vec![HintRow {
        caps: pin_caps,
        desc: pin_desc,
        accent: true,
    }];

    vec![gestures, keyboard, pin]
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

fn keycap_attrs(
    size: f64,
    accent: bool,
) -> Retained<NSDictionary<NSAttributedStringKey, AnyObject>> {
    let font = NSFont::systemFontOfSize_weight(size, unsafe { NSFontWeightMedium });
    let bg = if accent {
        rgba(0.40, 0.68, 1.0, 0.24)
    } else {
        NSColor::quaternaryLabelColor()
    };
    let fg = if accent {
        rgba(0.82, 0.91, 1.0, 1.0)
    } else {
        NSColor::labelColor()
    };
    NSDictionary::from_slices(
        &[
            unsafe { NSFontAttributeName },
            unsafe { NSBackgroundColorAttributeName },
            unsafe { NSForegroundColorAttributeName },
        ],
        &[&*font as &AnyObject, &*bg as &AnyObject, &*fg as &AnyObject],
    )
}

fn plain_attrs(
    size: f64,
    color: &NSColor,
) -> Retained<NSDictionary<NSAttributedStringKey, AnyObject>> {
    let font = NSFont::systemFontOfSize(size);
    NSDictionary::from_slices(
        &[unsafe { NSFontAttributeName }, unsafe {
            NSForegroundColorAttributeName
        }],
        &[&*font as &AnyObject, color as &AnyObject],
    )
}

fn row_keycaps(caps: &[String], accent: bool) -> Retained<NSMutableAttributedString> {
    let title = NSMutableAttributedString::new();
    let cap_attrs = keycap_attrs(11.0, accent);
    let sep_attrs = plain_attrs(11.0, &NSColor::clearColor());
    for (i, cap) in caps.iter().enumerate() {
        if i > 0 {
            append_styled_run(&title, " ", &sep_attrs);
        }
        append_styled_run(&title, &format!(" {cap} "), &cap_attrs);
    }
    title
}

/// 当前提示内容的固定高度（纯计算，供右侧边栏预留底部空间）。
pub fn hints_height(prefs: &Preferences) -> f64 {
    let groups = hint_groups(prefs);
    let row_count: usize = groups.iter().map(Vec::len).sum();
    8.0 + HINT_TITLE_H + groups.len() as f64 * HINT_SEP_H + row_count as f64 * HINT_ROW_H + 9.0
}

/// 构建操作提示卡片，并返回卡片高度供右侧边栏预留滚动区。
/// `docked = true` 时返回与右侧边栏融为一体的深色固定区块；否则返回悬浮 Liquid Glass 卡片。
pub fn build_hints(prefs: &Preferences, docked: bool) -> (Retained<NSView>, f64) {
    let mtm = MainThreadMarker::new().unwrap();
    let lang = prefs.language;
    let width = if docked { INFO_PANEL_WIDTH } else { 318.0 };
    let pad_top = 8.0;
    let groups = hint_groups(prefs);
    let height = hints_height(prefs);

    let content = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
    );

    // 标题行：蓝色键盘图标 + 加粗标题 + 右侧「可自定义」说明
    let accent = rgba(0.40, 0.68, 1.0, 1.0);
    let title_y = height - pad_top - HINT_TITLE_H;
    if let Some(image) = colored_symbol("keyboard", &accent, 14.0) {
        let icon = NSImageView::initWithFrame(
            NSImageView::alloc(mtm),
            NSRect::new(
                NSPoint::new(HINT_PAD_X, title_y + 2.0),
                NSSize::new(17.0, 17.0),
            ),
        );
        icon.setImage(Some(&image));
        icon.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        unsafe { content.addSubview(&icon) };
    }
    let title = label(
        prefs.language.strings().hints_title,
        HINT_PAD_X + 22.0,
        title_y + 2.0,
        110.0,
        17.0,
        12.0,
    );
    title.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe {
        NSFontWeightSemibold
    })));
    title.setTextColor(Some(&NSColor::labelColor()));
    unsafe { content.addSubview(&title) };

    let note = label(
        tr(lang, "可自定义", "可自訂", "Customizable"),
        width - HINT_PAD_X - 84.0,
        title_y + 3.0,
        84.0,
        15.0,
        9.5,
    );
    note.setAlignment(objc2_app_kit::NSTextAlignment::Right);
    note.setTextColor(Some(&NSColor::tertiaryLabelColor()));
    unsafe { content.addSubview(&note) };

    let mut y = title_y - HINT_SEP_H;
    for group in &groups {
        let sep = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(
                NSPoint::new(HINT_PAD_X, y + 3.0),
                NSSize::new(width - HINT_PAD_X * 2.0, 1.0),
            ),
        );
        sep.setWantsLayer(true);
        if let Some(layer) = sep.layer() {
            let c = rgba(1.0, 1.0, 1.0, 0.11);
            layer.setBackgroundColor(Some(&c.CGColor()));
        }
        unsafe { content.addSubview(&sep) };
        y -= HINT_SEP_H;
        for row in group {
            let cap_field = label("", HINT_PAD_X, y, HINT_CAPS_W, HINT_ROW_H, 11.0);
            cap_field.setAttributedStringValue(&row_keycaps(&row.caps, row.accent));
            unsafe { content.addSubview(&cap_field) };

            let desc_x = HINT_PAD_X + HINT_CAPS_W + 6.0;
            let desc_field = label(
                &row.desc,
                desc_x,
                y,
                width - desc_x - HINT_PAD_X,
                HINT_ROW_H,
                11.5,
            );
            let desc_color = if row.accent {
                NSColor::labelColor()
            } else {
                NSColor::secondaryLabelColor()
            };
            desc_field.setTextColor(Some(&desc_color));
            unsafe { content.addSubview(&desc_field) };
            y -= HINT_ROW_H;
        }
    }

    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height));
    if docked {
        let root = NSView::initWithFrame(NSView::alloc(mtm), frame);
        root.setWantsLayer(true);
        let bg = rgba(0.085, 0.090, 0.105, 0.985);
        let border = rgba(1.0, 1.0, 1.0, 0.14);
        if let Some(layer) = root.layer() {
            layer.setBackgroundColor(Some(&bg.CGColor()));
        }
        let top_line = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, height - 1.0), NSSize::new(width, 1.0)),
        );
        top_line.setWantsLayer(true);
        if let Some(layer) = top_line.layer() {
            layer.setBackgroundColor(Some(&border.CGColor()));
        }
        root.addSubview(&top_line);
        root.addSubview(&content);
        (root, height)
    } else {
        (glass_panel(frame, &content, PANEL_RADIUS), height)
    }
}

/// 图片信息面板（EXIF / IPTC / 尺寸 / 焦距 / HDR / 标签）。
pub fn build_info_view(info: &ImageInfo, prefs: &Preferences) -> Retained<NSView> {
    let mtm = MainThreadMarker::new().unwrap();
    let lines = info_lines(info, prefs);
    let height = (lines.len() as f64 * 20.0 + 24.0).max(80.0);
    let view = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(380.0, height)),
    );
    for (i, line) in lines.iter().enumerate() {
        let field = label(
            line,
            10.0,
            height - 24.0 - i as f64 * 20.0,
            360.0,
            18.0,
            11.5,
        );
        unsafe { view.addSubview(&field) };
    }
    view
}

fn info_lines(info: &ImageInfo, prefs: &Preferences) -> Vec<String> {
    let zh = matches!(
        prefs.language,
        Language::SimplifiedChinese | Language::TraditionalChinese
    );
    let mut out = Vec::new();
    out.push(format!(
        "{}: {} ({} MP)",
        if zh { "尺寸" } else { "Dimensions" },
        format_dimensions(info, prefs.display_unit),
        info.megapixels()
    ));
    out.push(format!(
        "{}: {} · {:.1} KB",
        if zh {
            "格式 / 大小"
        } else {
            "Format / Size"
        },
        info.format,
        info.file_size as f64 / 1024.0
    ));
    out.push(format!(
        "{}: {}",
        if zh { "宽高比" } else { "Aspect" },
        info.aspect_ratio_label(prefs.language)
    ));
    if let Some((w, h)) = info.print_size_cm() {
        out.push(format!("Print: {:.2} × {:.2} cm", w, h));
    }
    if info.hdr {
        out.push("HDR: GainMap ✓".into());
    }
    out.push(format!(
        "{}: {}",
        if zh { "标签" } else { "Tag" },
        info.color_tag.label_zh()
    ));
    if let Some(make) = &info.camera_make {
        out.push(format!("{}: {}", if zh { "相机" } else { "Camera" }, make));
    }
    if let Some(model) = &info.camera_model {
        out.push(format!("{}: {}", if zh { "型号" } else { "Model" }, model));
    }
    if let Some(lens) = &info.lens_model {
        out.push(format!("{}: {}", if zh { "镜头" } else { "Lens" }, lens));
    }
    if let Some(iso) = info.iso {
        out.push(format!("ISO: {iso}"));
    }
    if let Some(f) = info.aperture {
        out.push(format!("f/{f:.1}"));
    }
    if let Some(exp) = info.exposure_time {
        out.push(format!("Exposure: {:.4}s", exp));
    }
    if let Some(eq) = info.equivalent_35mm() {
        out.push(format!("35mm eq: {eq:.0}mm"));
    }
    if let Some(gps) = info.gps {
        out.push(format!("GPS: {:.5}, {:.5}", gps.0, gps.1));
    }
    if let Some(title) = &info.title {
        out.push(format!("Title: {title}"));
    }
    if let Some(author) = &info.author {
        out.push(format!("Author: {author}"));
    }
    if !info.keywords.is_empty() {
        out.push(format!("Keywords: {}", info.keywords.join(", ")));
    }
    out
}
