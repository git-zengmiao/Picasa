//! 右侧专业 EXIF / 图片信息面板：深色固定侧栏，高对比度键值布局。

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadOnly};
use objc2_app_kit::{
    NSButton, NSCellImagePosition, NSColor, NSFont, NSFontWeightMedium, NSFontWeightSemibold,
    NSImage, NSImageSymbolConfiguration, NSLineBreakMode, NSScreen, NSScrollView, NSScrollerStyle,
    NSTextField, NSView,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSDate, NSDateFormatter, NSPoint, NSRect, NSSize, NSString,
};

use crate::config::{DisplayUnit, Language, Preferences};
use crate::domain::image_info::{
    ColorTag, ImageInfo, format_aperture, format_coord, format_ev, format_exposure_time,
    format_file_size, format_focal_length, trim_number,
};
use crate::ui::scroll::make_flipped_view;

/// 右侧信息面板宽度（点）。画布会相应缩窄，图片不会藏在面板下方。
pub const INFO_PANEL_WIDTH: f64 = 328.0;

/// 右侧面板标签按钮的 tag 基线（1..=7 = ColorTag::code()，点击已选中的标签可取消）。
pub const TAG_BUTTON_BASE: isize = 40_000;
/// 自定义标签条目 tag 基线（按索引点击移除）。
pub const TAG_CUSTOM_BASE: isize = 41_000;
/// 「所有标签…」按钮 tag（编辑本图的自定义标签）。
pub const TAG_ALL_BUTTON: isize = 42_000;

struct Section {
    title: String,
    rows: Vec<(String, String)>,
}

fn rgba(r: f64, g: f64, b: f64, a: f64) -> Retained<NSColor> {
    NSColor::colorWithRed_green_blue_alpha(r, g, b, a)
}

fn make_label(
    text: &str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    size: f64,
    weight: Option<f64>,
    color: &NSColor,
) -> Retained<NSTextField> {
    let mtm = MainThreadMarker::new().unwrap();
    let field = unsafe { NSTextField::labelWithString(&NSString::from_str(text), mtm) };
    field.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
    let font = match weight {
        Some(weight) => NSFont::systemFontOfSize_weight(size, weight),
        None => NSFont::systemFontOfSize(size),
    };
    field.setFont(Some(&font));
    field.setTextColor(Some(color));
    field.setDrawsBackground(false);
    field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    field.setSelectable(true);
    field.setToolTip(Some(&NSString::from_str(text)));
    field
}

fn format_date(ts: f64) -> String {
    let df = NSDateFormatter::init(NSDateFormatter::alloc());
    df.setDateFormat(Some(&NSString::from_str("yyyy-MM-dd HH:mm:ss")));
    let date = NSDate::dateWithTimeIntervalSince1970(ts);
    df.stringFromDate(&date).to_string()
}

fn tr<'a>(lang: Language, s: &'a str, t: &'a str, e: &'a str) -> &'a str {
    match lang {
        Language::SimplifiedChinese => s,
        Language::TraditionalChinese => t,
        Language::English => e,
    }
}

fn color_tag_label(tag: ColorTag, lang: Language) -> &'static str {
    match (tag, lang) {
        (ColorTag::None, Language::English) => "None",
        (ColorTag::None, _) => {
            if matches!(lang, Language::TraditionalChinese) {
                "無標籤"
            } else {
                "无标签"
            }
        }
        (ColorTag::Red, Language::English) => "Red",
        (ColorTag::Red, Language::TraditionalChinese) => "紅色",
        (ColorTag::Red, _) => "红色",
        (ColorTag::Orange, Language::English) => "Orange",
        (ColorTag::Orange, Language::TraditionalChinese) => "橙色",
        (ColorTag::Orange, _) => "橙色",
        (ColorTag::Yellow, Language::English) => "Yellow",
        (ColorTag::Yellow, Language::TraditionalChinese) => "黃色",
        (ColorTag::Yellow, _) => "黄色",
        (ColorTag::Green, Language::English) => "Green",
        (ColorTag::Green, Language::TraditionalChinese) => "綠色",
        (ColorTag::Green, _) => "绿色",
        (ColorTag::Blue, Language::English) => "Blue",
        (ColorTag::Blue, Language::TraditionalChinese) => "藍色",
        (ColorTag::Blue, _) => "蓝色",
        (ColorTag::Purple, Language::English) => "Purple",
        (ColorTag::Purple, Language::TraditionalChinese) => "紫色",
        (ColorTag::Purple, _) => "紫色",
        (ColorTag::Gray, Language::English) => "Gray",
        (ColorTag::Gray, Language::TraditionalChinese) => "灰色",
        (ColorTag::Gray, _) => "灰色",
    }
}

/// 标准标签色（红/橙/黄/绿/蓝/紫/灰，与系统标签一致）。
pub(crate) fn tag_color(code: u8) -> Retained<NSColor> {
    match ColorTag::from_code(code) {
        ColorTag::Red => rgba(1.0, 0.27, 0.23, 1.0),
        ColorTag::Orange => rgba(1.0, 0.58, 0.0, 1.0),
        ColorTag::Yellow => rgba(1.0, 0.80, 0.0, 1.0),
        ColorTag::Green => rgba(0.20, 0.78, 0.35, 1.0),
        ColorTag::Blue => rgba(0.0, 0.48, 1.0, 1.0),
        ColorTag::Purple => rgba(0.69, 0.32, 0.87, 1.0),
        ColorTag::Gray => rgba(0.56, 0.56, 0.58, 1.0),
        ColorTag::None => rgba(0.75, 0.77, 0.82, 1.0),
    }
}

/// 生成带固定调色板的 SF Symbol 图片（颜色不随按钮文字 tint 改变）。
pub(crate) fn colored_symbol(
    name: &str,
    color: &NSColor,
    point_size: f64,
) -> Option<Retained<NSImage>> {
    let base = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        None,
    )?;
    let palette_refs = [color];
    let colors = NSArray::from_slice(&palette_refs);
    let palette = NSImageSymbolConfiguration::configurationWithPaletteColors(&colors);
    let size_cfg =
        NSImageSymbolConfiguration::configurationWithPointSize_weight(point_size, unsafe {
            NSFontWeightMedium
        });
    let cfg = size_cfg.configurationByApplyingConfiguration(&palette);
    base.imageWithSymbolConfiguration(&cfg)
}

/// 标签列表行：左侧彩色圆点/圆环 + 标签文本，选中行带圆角高亮底。
fn make_tag_row(
    title: &str,
    symbol: Option<(&str, &NSColor, f64)>,
    selected: bool,
    dim: bool,
    tag: isize,
    tooltip: &str,
    target: &AnyObject,
    width: f64,
) -> Retained<NSButton> {
    let mtm = MainThreadMarker::new().unwrap();
    const ROW_H: f64 = 28.0;
    let btn = NSButton::initWithFrame(
        NSButton::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, ROW_H)),
    );
    btn.setBordered(false);
    btn.setRefusesFirstResponder(true);
    btn.setAlignment(objc2_app_kit::NSTextAlignment::Left);
    btn.setTitle(&NSString::from_str(&format!("\u{2002}{title}")));
    let font = if selected {
        NSFont::systemFontOfSize_weight(12.5, unsafe { NSFontWeightSemibold })
    } else {
        NSFont::systemFontOfSize(12.5)
    };
    btn.setFont(Some(&font));
    if let Some((name, color, size)) = symbol
        && let Some(image) = colored_symbol(name, color, size)
    {
        btn.setImage(Some(&image));
        btn.setImagePosition(NSCellImagePosition::ImageLeft);
        btn.setImageHugsTitle(true);
    }
    let text_color = if selected {
        rgba(1.0, 1.0, 1.0, 0.98)
    } else if dim {
        rgba(0.70, 0.73, 0.78, 0.95)
    } else {
        rgba(0.93, 0.94, 0.97, 0.95)
    };
    btn.setContentTintColor(Some(&text_color));
    btn.setTag(tag);
    btn.setToolTip(Some(&NSString::from_str(tooltip)));
    btn.setWantsLayer(true);
    if let Some(layer) = btn.layer() {
        layer.setCornerRadius(7.0);
        let bg = if selected {
            rgba(1.0, 1.0, 1.0, 0.15)
        } else {
            NSColor::clearColor()
        };
        layer.setBackgroundColor(Some(&bg.CGColor()));
    }
    unsafe {
        btn.setTarget(Some(target));
        btn.setAction(Some(objc2::sel!(menuAction:)));
    }
    btn
}

fn exposure_program_label(v: u32, lang: Language) -> &'static str {
    match v {
        0 => tr(lang, "未定义", "未定義", "Not defined"),
        1 => tr(lang, "手动", "手動", "Manual"),
        2 => tr(lang, "程序自动", "程式自動", "Program AE"),
        3 => tr(lang, "光圈优先", "光圈先決", "Aperture priority"),
        4 => tr(lang, "快门优先", "快門先決", "Shutter priority"),
        5 => tr(lang, "创意程序", "創意程式", "Creative"),
        6 => tr(lang, "动作程序", "動作程式", "Action"),
        7 => tr(lang, "人像模式", "人像模式", "Portrait"),
        8 => tr(lang, "风景模式", "風景模式", "Landscape"),
        _ => tr(lang, "其他", "其他", "Other"),
    }
}

fn metering_label(v: u32, lang: Language) -> &'static str {
    match v {
        0 => tr(lang, "未知", "未知", "Unknown"),
        1 => tr(lang, "平均测光", "平均測光", "Average"),
        2 => tr(lang, "中央重点测光", "中央重點測光", "Center-weighted"),
        3 => tr(lang, "点测光", "點測光", "Spot"),
        4 => tr(lang, "多点测光", "多點測光", "Multi-spot"),
        5 => tr(lang, "评价测光", "評價測光", "Pattern / Evaluative"),
        6 => tr(lang, "局部测光", "局部測光", "Partial"),
        _ => tr(lang, "其他", "其他", "Other"),
    }
}

/// 按显示单位格式化图片尺寸：Pixel 为原始像素，Point 按主屏缩放因子折算为屏幕点。
pub fn format_dimensions(info: &ImageInfo, unit: DisplayUnit) -> String {
    let scale = NSScreen::mainScreen(MainThreadMarker::new().unwrap())
        .map(|s| s.backingScaleFactor())
        .unwrap_or(1.0)
        .max(1.0);
    match unit {
        DisplayUnit::Pixel => format!("{} × {} px", info.pixel_width, info.pixel_height),
        DisplayUnit::Point => format!(
            "{:.0} × {:.0} pt",
            info.pixel_width as f64 / scale,
            info.pixel_height as f64 / scale
        ),
    }
}

fn build_sections(info: &ImageInfo, prefs: &Preferences) -> Vec<Section> {
    let lang = prefs.language;
    let mut sections = Vec::new();

    // 文件
    let mut file_rows: Vec<(String, String)> = Vec::new();
    if let Some(name) = info.path.file_name() {
        file_rows.push((
            tr(lang, "文件名", "檔名", "File name").into(),
            name.to_string_lossy().into_owned(),
        ));
    }
    if let Some(parent) = info.path.parent() {
        file_rows.push((
            tr(lang, "所在位置", "所在位置", "Location").into(),
            parent.to_string_lossy().into_owned(),
        ));
    }
    let mut format_val = info.format.clone();
    if info.animated {
        format_val.push_str(&format!(
            " · {}",
            tr(lang, "多帧/动画", "多幀/動畫", "animated")
        ));
    }
    file_rows.push((tr(lang, "格式", "格式", "Format").into(), format_val));
    file_rows.push((
        tr(lang, "文件大小", "檔案大小", "File size").into(),
        format_file_size(info.file_size),
    ));
    let dimensions_label = match prefs.display_unit {
        DisplayUnit::Pixel => tr(lang, "像素尺寸", "像素尺寸", "Dimensions"),
        DisplayUnit::Point => tr(lang, "1:1 显示尺寸", "1:1 顯示尺寸", "1:1 Size"),
    };
    file_rows.push((
        dimensions_label.into(),
        format_dimensions(info, prefs.display_unit),
    ));
    file_rows.push((
        tr(lang, "总像素", "總像素", "Megapixels").into(),
        format!("{:.2} MP", info.megapixels()),
    ));
    file_rows.push((
        tr(lang, "宽高比", "寬高比", "Aspect ratio").into(),
        match info.aspect_ratio_value() {
            Some(v) => format!("{} ({:.3}:1)", info.aspect_ratio_label(lang), v),
            None => "-".into(),
        },
    ));
    let orientation_label = if info.orientation == 1 || info.orientation == 0 {
        tr(lang, "正常", "正常", "Normal").to_string()
    } else {
        format!(
            "{} (EXIF {})",
            tr(lang, "已按方向转正", "已按方向轉正", "Auto-rotated"),
            info.orientation
        )
    };
    file_rows.push((
        tr(lang, "方向", "方向", "Orientation").into(),
        orientation_label,
    ));
    let mut depth_val = String::new();
    if let Some(depth) = info.depth {
        depth_val.push_str(&format!("{depth} bit/{}", tr(lang, "通道", "通道", "ch")));
    }
    if info.has_alpha {
        if !depth_val.is_empty() {
            depth_val.push_str(" · ");
        }
        depth_val.push_str(tr(lang, "含透明通道", "含透明通道", "Has alpha"));
    }
    if !depth_val.is_empty() {
        file_rows.push((tr(lang, "位深", "位深", "Bit depth").into(), depth_val));
    }
    if let Some(cs) = &info.color_space {
        let cs_text = match cs.as_str() {
            "未校准" => tr(lang, "未校准", "未校準", "Uncalibrated").to_string(),
            other => other.to_string(),
        };
        file_rows.push((
            tr(lang, "色彩空间", "色彩空間", "Color space").into(),
            cs_text,
        ));
    }
    file_rows.push((
        "HDR".into(),
        if info.hdr {
            tr(lang, "支持 (Gain Map)", "支援 (Gain Map)", "Yes (Gain Map)").into()
        } else {
            tr(lang, "不支持", "不支援", "No").into()
        },
    ));
    if let Some((dx, dy)) = info.dpi {
        file_rows.push((
            tr(lang, "分辨率", "解析度", "DPI").into(),
            format!("{:.0} × {:.0} dpi", dx, dy),
        ));
        if let Some((w, h)) = info.print_size_cm() {
            file_rows.push((
                tr(lang, "打印尺寸", "列印尺寸", "Print size").into(),
                format!("{:.2} × {:.2} cm", w, h),
            ));
        }
    }
    if let Some(modified) = info.modified {
        file_rows.push((
            tr(lang, "修改时间", "修改時間", "Modified").into(),
            format_date(modified),
        ));
    }
    if let Some(created) = info.created {
        file_rows.push((
            tr(lang, "创建时间", "建立時間", "Created").into(),
            format_date(created),
        ));
    }
    sections.push(Section {
        title: tr(lang, "文件", "檔案", "File").into(),
        rows: file_rows,
    });

    // 拍摄
    let mut cam_rows: Vec<(String, String)> = Vec::new();
    if let Some(v) = &info.camera_make {
        cam_rows.push((
            tr(lang, "相机厂商", "相機廠商", "Camera make").into(),
            v.clone(),
        ));
    }
    if let Some(v) = &info.camera_model {
        cam_rows.push((
            tr(lang, "相机型号", "相機型號", "Camera model").into(),
            v.clone(),
        ));
    }
    let lens = match (&info.lens_make, &info.lens_model) {
        (Some(make), Some(model)) if !model.starts_with(make.as_str()) => {
            Some(format!("{make} {model}"))
        }
        (_, Some(model)) => Some(model.clone()),
        (Some(make), None) => Some(make.clone()),
        (None, None) => None,
    };
    if let Some(lens) = lens {
        cam_rows.push((tr(lang, "镜头", "鏡頭", "Lens").into(), lens));
    }
    if let Some(v) = info.focal_length {
        cam_rows.push((
            tr(lang, "焦距", "焦距", "Focal length").into(),
            format_focal_length(v),
        ));
    }
    if let Some(v) = info.equivalent_35mm() {
        cam_rows.push((
            tr(
                lang,
                "等效焦距 (35mm)",
                "等效焦距 (35mm)",
                "35mm equivalent",
            )
            .into(),
            format_focal_length(v),
        ));
    }
    if let Some(v) = info.aperture {
        cam_rows.push((
            tr(lang, "光圈", "光圈", "Aperture").into(),
            format_aperture(v),
        ));
    }
    if let Some(v) = info.exposure_time {
        cam_rows.push((
            tr(lang, "快门速度", "快門速度", "Shutter speed").into(),
            format_exposure_time(v),
        ));
    }
    if let Some(v) = info.iso {
        cam_rows.push(("ISO".into(), format!("ISO {v}")));
    }
    if let Some(v) = info.exposure_bias {
        if v.abs() > 1e-9 {
            cam_rows.push((
                tr(lang, "曝光补偿", "曝光補償", "Exposure bias").into(),
                format_ev(v),
            ));
        }
    }
    if let Some(v) = info.exposure_program {
        cam_rows.push((
            tr(lang, "曝光程序", "曝光程式", "Exposure program").into(),
            exposure_program_label(v, lang).into(),
        ));
    }
    if let Some(v) = info.metering_mode {
        cam_rows.push((
            tr(lang, "测光模式", "測光模式", "Metering").into(),
            metering_label(v, lang).into(),
        ));
    }
    if let Some(v) = info.white_balance {
        cam_rows.push((
            tr(lang, "白平衡", "白平衡", "White balance").into(),
            match v {
                0 => tr(lang, "自动", "自動", "Auto"),
                1 => tr(lang, "手动", "手動", "Manual"),
                _ => tr(lang, "其他", "其他", "Other"),
            }
            .into(),
        ));
    }
    if let Some(v) = info.flash {
        let fired = v & 1 == 1;
        cam_rows.push((
            tr(lang, "闪光灯", "閃光燈", "Flash").into(),
            tr(lang, "已闪光", "已閃光", "Fired")
                .to_string()
                .pipe_if(!fired, || {
                    tr(lang, "未闪光", "未閃光", "Did not fire").to_string()
                }),
        ));
    }
    if let Some(v) = &info.software {
        cam_rows.push((
            tr(lang, "处理软件", "處理軟體", "Software").into(),
            v.clone(),
        ));
    }
    if let Some(v) = info.taken {
        cam_rows.push((
            tr(lang, "拍摄时间", "拍攝時間", "Taken").into(),
            format_date(v),
        ));
    }
    if !cam_rows.is_empty() {
        sections.push(Section {
            title: tr(lang, "拍摄参数 (EXIF)", "拍攝參數 (EXIF)", "Capture (EXIF)").into(),
            rows: cam_rows,
        });
    }

    // 内容 / IPTC
    let mut iptc_rows: Vec<(String, String)> = Vec::new();
    if let Some(v) = &info.title {
        iptc_rows.push((tr(lang, "标题", "標題", "Title").into(), v.clone()));
    }
    if let Some(v) = &info.author {
        iptc_rows.push((tr(lang, "作者", "作者", "Author").into(), v.clone()));
    }
    if let Some(v) = &info.copyright {
        iptc_rows.push((tr(lang, "版权", "版權", "Copyright").into(), v.clone()));
    }
    if !info.keywords.is_empty() {
        iptc_rows.push((
            tr(lang, "关键词", "關鍵字", "Keywords").into(),
            info.keywords.join(", "),
        ));
    }
    if let Some(v) = info.rating {
        iptc_rows.push((
            tr(lang, "评分", "評分", "Rating").into(),
            format!("{v} / 5"),
        ));
    }
    if let Some(v) = &info.description {
        iptc_rows.push((tr(lang, "描述", "描述", "Description").into(), v.clone()));
    }
    if !iptc_rows.is_empty() {
        sections.push(Section {
            title: tr(lang, "内容 (IPTC)", "內容 (IPTC)", "Content (IPTC)").into(),
            rows: iptc_rows,
        });
    }

    // GPS
    if let Some((lat, lon, alt)) = info.gps {
        let mut gps_rows: Vec<(String, String)> = Vec::new();
        gps_rows.push((
            tr(lang, "纬度", "緯度", "Latitude").into(),
            format!("{} ({:.6})", format_coord(lat, "N", "S"), lat),
        ));
        gps_rows.push((
            tr(lang, "经度", "經度", "Longitude").into(),
            format!("{} ({:.6})", format_coord(lon, "E", "W"), lon),
        ));
        if let Some(alt) = alt {
            gps_rows.push((
                tr(lang, "海拔", "海拔", "Altitude").into(),
                format!("{} m", trim_number(alt, 1)),
            ));
        }
        sections.push(Section {
            title: "GPS".into(),
            rows: gps_rows,
        });
    }

    sections
}

trait PipeIf: Sized {
    fn pipe_if(self, cond: bool, f: impl FnOnce() -> Self) -> Self {
        if cond { f() } else { self }
    }
}
impl PipeIf for String {
    fn pipe_if(self, cond: bool, f: impl FnOnce() -> Self) -> Self {
        if cond { f() } else { self }
    }
}

/// 构建右侧边栏：深色背景、左侧分隔线、半固定头部与可滚动内容区。
/// `show_info` 控制图片信息（EXIF）区块，`show_tags` 控制 Finder 风格「标签」子栏；
/// 两者独立开关，右侧边栏在任一开启时显示。
pub fn build_info_panel(
    info: &ImageInfo,
    prefs: &Preferences,
    height: f64,
    top_inset: f64,
    show_info: bool,
    show_tags: bool,
    bottom_reserved: f64,
    target: &AnyObject,
) -> Retained<NSView> {
    let mtm = MainThreadMarker::new().unwrap();
    let width = INFO_PANEL_WIDTH;
    let height = height.max(120.0);
    let root = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
    );
    root.setWantsLayer(true);
    let bg = rgba(0.085, 0.090, 0.105, 0.985);
    if let Some(layer) = root.layer() {
        layer.setBackgroundColor(Some(&bg.CGColor()));
    }
    // 左侧 1pt 分隔线，和画布之间形成清晰边界
    let line = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, height)),
    );
    line.setWantsLayer(true);
    let line_color = rgba(1.0, 1.0, 1.0, 0.14);
    if let Some(layer) = line.layer() {
        layer.setBackgroundColor(Some(&line_color.CGColor()));
    }
    root.addSubview(&line);

    let caption_color = rgba(0.40, 0.68, 1.0, 1.0);
    let title_color = rgba(0.97, 0.98, 1.0, 1.0);
    let dim_color = rgba(0.62, 0.65, 0.70, 1.0);
    let key_color = rgba(0.64, 0.67, 0.72, 1.0);
    let value_color = rgba(0.95, 0.96, 0.98, 1.0);
    let section_color = rgba(0.45, 0.72, 1.0, 1.0);

    let lang = prefs.language;
    let top = height - top_inset;
    let caption_text = if show_info {
        tr(
            lang,
            "图片信息 · EXIF",
            "圖片資訊 · EXIF",
            "IMAGE INFO · EXIF",
        )
    } else {
        tr(lang, "标签", "標籤", "TAGS")
    };
    let caption = make_label(
        caption_text,
        14.0,
        top - 14.0,
        width - 28.0,
        14.0,
        10.0,
        Some(unsafe { NSFontWeightSemibold }),
        &caption_color,
    );
    root.addSubview(&caption);

    let file_name = info
        .path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "-".into());
    let name_label = make_label(
        &file_name,
        14.0,
        top - 38.0,
        width - 28.0,
        21.0,
        14.5,
        Some(unsafe { NSFontWeightSemibold }),
        &title_color,
    );
    name_label.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
    root.addSubview(&name_label);

    let folder = info
        .path
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let folder_label = make_label(
        &folder,
        14.0,
        top - 57.0,
        width - 28.0,
        15.0,
        10.5,
        None,
        &dim_color,
    );
    folder_label.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
    root.addSubview(&folder_label);

    // 底部固定操作提示区预留高度，滚动内容从提示区上方开始，避免被遮挡。
    let body_h = (height - top_inset - 70.0 - bottom_reserved).max(40.0);
    let sections = if show_info {
        build_sections(info, prefs)
    } else {
        Vec::new()
    };
    let tag_rows = 7 + info.finder_tags.len() + 1;
    let tag_block_h = if show_tags {
        22.0 + tag_rows as f64 * 28.0 + 14.0
    } else {
        0.0
    };
    let mut content_h = 8.0 + tag_block_h;
    for section in &sections {
        content_h += 24.0 + section.rows.len() as f64 * 21.0 + 10.0;
    }
    content_h += 8.0;
    let doc_h = content_h.max(body_h);
    let doc = make_flipped_view(
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, doc_h)),
        mtm,
    );
    let key_x = 14.0;
    let val_x = 108.0;
    let key_w = val_x - key_x - 8.0;
    let val_w = width - val_x - 14.0;
    let mut y = 8.0;
    // ---- Finder 风格「标签」子栏：7 种标准色 + 文件自定义标签 + 所有标签… ----
    if show_tags {
        let tags_header = make_label(
            tr(lang, "标签", "標籤", "Tags"),
            14.0,
            y,
            width - 28.0,
            17.0,
            11.0,
            Some(unsafe { NSFontWeightMedium }),
            &rgba(0.62, 0.65, 0.70, 0.95),
        );
        doc.addSubview(&tags_header);
        y += 22.0;

        let row_x = 6.0;
        let row_w = width - 12.0;
        for code in 1..=7u8 {
            let tag = ColorTag::from_code(code);
            let selected = info.color_tag == tag;
            let tip = if selected {
                tr(
                    lang,
                    "再次点击取消标签",
                    "再次點擊取消標籤",
                    "Click again to remove tag",
                )
            } else {
                tr(lang, "设置为该标签", "設定為該標籤", "Set this tag")
            };
            let row = make_tag_row(
                color_tag_label(tag, lang),
                Some(("circle.fill", &tag_color(code), 13.5)),
                selected,
                false,
                TAG_BUTTON_BASE + code as isize,
                tip,
                target,
                row_w,
            );
            row.setFrame(NSRect::new(
                NSPoint::new(row_x, y),
                NSSize::new(row_w, 28.0),
            ));
            doc.addSubview(&row);
            y += 28.0;
        }

        let ring_color = rgba(0.72, 0.75, 0.80, 0.95);
        for (idx, name) in info.finder_tags.iter().enumerate() {
            let tip = tr(
                lang,
                "点击移除此标签",
                "點擊移除此標籤",
                "Click to remove this tag",
            );
            let row = make_tag_row(
                name,
                Some(("circle", &ring_color, 13.0)),
                false,
                false,
                TAG_CUSTOM_BASE + idx as isize,
                tip,
                target,
                row_w,
            );
            row.setFrame(NSRect::new(
                NSPoint::new(row_x, y),
                NSSize::new(row_w, 28.0),
            ));
            doc.addSubview(&row);
            y += 28.0;
        }

        let all_tip = tr(
            lang,
            "编辑本图的自定义标签（用逗号分隔）",
            "編輯本圖的自訂標籤（以逗號分隔）",
            "Edit custom tags for this image (comma-separated)",
        );
        let all_row = make_tag_row(
            tr(lang, "所有标签…", "所有標籤…", "All Tags…"),
            Some(("tag", &ring_color, 13.0)),
            false,
            true,
            TAG_ALL_BUTTON,
            all_tip,
            target,
            row_w,
        );
        all_row.setFrame(NSRect::new(
            NSPoint::new(row_x, y),
            NSSize::new(row_w, 28.0),
        ));
        doc.addSubview(&all_row);
        y += 28.0;

        let sep = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(12.0, y + 4.0), NSSize::new(width - 24.0, 1.0)),
        );
        sep.setWantsLayer(true);
        if let Some(layer) = sep.layer() {
            let c = rgba(1.0, 1.0, 1.0, 0.10);
            layer.setBackgroundColor(Some(&c.CGColor()));
        }
        doc.addSubview(&sep);
        y += 14.0;
    }
    for section in &sections {
        let header = make_label(
            &section.title,
            key_x,
            y,
            width - key_x - 14.0,
            17.0,
            10.5,
            Some(unsafe { NSFontWeightSemibold }),
            &section_color,
        );
        doc.addSubview(&header);
        y += 24.0;
        for (key, value) in &section.rows {
            let key_label = make_label(key, key_x, y, key_w, 18.0, 11.5, None, &key_color);
            let value_label = make_label(
                value,
                val_x,
                y,
                val_w,
                18.0,
                11.5,
                Some(unsafe { NSFontWeightMedium }),
                &value_color,
            );
            doc.addSubview(&key_label);
            doc.addSubview(&value_label);
            y += 21.0;
        }
        y += 10.0;
    }

    let scroll = NSScrollView::initWithFrame(
        NSScrollView::alloc(mtm),
        NSRect::new(
            NSPoint::new(0.0, bottom_reserved),
            NSSize::new(width, body_h),
        ),
    );
    scroll.setHasVerticalScroller(true);
    scroll.setHasHorizontalScroller(false);
    scroll.setAutohidesScrollers(true);
    scroll.setScrollerStyle(NSScrollerStyle::Overlay);
    scroll.setDrawsBackground(false);
    scroll.setDocumentView(Some(&doc));
    root.addSubview(&scroll);
    root
}
