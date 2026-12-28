//! 左侧资源管理器边栏（VS Code 风格）：
//! - 打开图片 / 打开文件夹
//! - 最近文件与最近文件夹（各最多 10 条，优先保留最新记录）
//! - 当前工作区的文件夹树（可展开子文件夹；不可预览的文件灰显且不可点击）
//!
//! 所有可点击行都通过 tag 映射到 `SidebarAction`，由运行时按索引分发。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSButton,
    NSCellImagePosition, NSColor, NSFont, NSFontWeightMedium, NSFontWeightSemibold, NSImage,
    NSScrollView, NSScrollerStyle, NSTextField, NSView,
};
use objc2_foundation::{MainThreadMarker, NSEdgeInsets, NSPoint, NSRect, NSSize, NSString};

use crate::config::{Language, Preferences};
use crate::platform::imageio::is_browsable_image;
use crate::ui::scroll::{make_flipped_view, scroll_to};

/// Finder 风格的本地化目录名：带 `.localized` 标记的目录（如 ~/Pictures、~/Downloads）
/// 优先使用标记文件里的自定义名称；空标记文件代表系统标准目录，按当前界面语言映射。
pub fn localized_folder_name(dir: &Path, lang: Language) -> String {
    let raw = dir
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| dir.to_string_lossy().into_owned());
    let Ok(content) = std::fs::read(dir.join(".localized")) else {
        return raw;
    };
    let custom = String::from_utf8_lossy(&content).trim().to_string();
    if !custom.is_empty() {
        return custom;
    }
    let (sc, tc, en) = match raw.as_str() {
        "Applications" => ("应用程序", "應用程式", "Applications"),
        "Desktop" => ("桌面", "桌面", "Desktop"),
        "Documents" => ("文稿", "文件", "Documents"),
        "Downloads" => ("下载", "下載", "Downloads"),
        "Library" => ("资源库", "資源庫", "Library"),
        "Movies" => ("影片", "影片", "Movies"),
        "Music" => ("音乐", "音樂", "Music"),
        "Pictures" => ("图片", "圖片", "Pictures"),
        "Public" => ("公共", "公用", "Public"),
        "System" => ("系统", "系統", "System"),
        "Users" => ("用户", "使用者", "Users"),
        "Volumes" => ("宗卷", "卷宗", "Volumes"),
        _ => return raw,
    };
    match lang {
        Language::SimplifiedChinese => sc,
        Language::TraditionalChinese => tc,
        Language::English => en,
    }
    .to_string()
}

/// 左侧边栏宽度（点）。画布与底部缩略图栏从该偏移之后开始。
pub const SIDEBAR_WIDTH: f64 = 264.0;
/// 侧栏行按钮 tag 基线，需高于设置项 tag 区间（SETTING_TAG_BASE = 20_000）。
pub const SIDEBAR_TAG_BASE: isize = 30_000;

const ROW_H: f64 = 27.0;
const PAD_X: f64 = 8.0;
/// 文件夹树最多渲染行数，避免超大目录把侧栏拖慢。
const MAX_TREE_ROWS: usize = 400;

/// 侧栏文件行的可用性。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileRowState {
    /// 可预览且可点击打开。
    Previewable,
    /// 文件存在但当前格式无法预览：灰显、不可点击。
    Unsupported,
    /// 历史记录中的文件已不存在：灰显、不可点击。
    Missing,
}

/// 判断侧栏文件行状态（文件是否存在、格式是否可预览）。
pub fn file_row_state(path: &Path) -> FileRowState {
    if !path.is_file() {
        FileRowState::Missing
    } else if is_browsable_image(path) {
        FileRowState::Previewable
    } else {
        FileRowState::Unsupported
    }
}

#[derive(Debug, Clone)]
pub enum SidebarAction {
    OpenFile,
    OpenFolder,
    OpenRecentFile(PathBuf),
    OpenRecentFolder(PathBuf),
    ToggleFolder(PathBuf),
    OpenTreeFolder(PathBuf),
    OpenTreeImage(PathBuf),
    ClearRecent,
}

fn rgba(r: f64, g: f64, b: f64, a: f64) -> Retained<NSColor> {
    NSColor::colorWithRed_green_blue_alpha(r, g, b, a)
}

fn symbol_image(name: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)
}

fn make_label(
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
        NSFont::systemFontOfSize(size)
    };
    field.setFont(Some(&font));
    field.setTextColor(Some(color));
    field.setDrawsBackground(false);
    field.setEditable(false);
    field.setSelectable(false);
    field.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
    field
}

fn item_color() -> Retained<NSColor> {
    rgba(0.88, 0.90, 0.93, 1.0)
}
fn dim_color() -> Retained<NSColor> {
    rgba(0.56, 0.60, 0.67, 1.0)
}
fn section_color() -> Retained<NSColor> {
    rgba(0.52, 0.57, 0.65, 1.0)
}
/// 不可预览/不可点击文件的文字与图标颜色（明显比可点击项暗）。
fn disabled_color() -> Retained<NSColor> {
    rgba(0.44, 0.47, 0.53, 0.85)
}
fn selected_color() -> Retained<NSColor> {
    rgba(1.0, 1.0, 1.0, 1.0)
}
fn selected_bg() -> Retained<NSColor> {
    rgba(0.23, 0.47, 0.95, 0.30)
}

/// 设置侧栏行按钮的选中态（高亮底色 + 文字提亮）。
pub fn style_sidebar_item(btn: &NSButton, selected: bool) {
    btn.setWantsLayer(true);
    if let Some(layer) = btn.layer() {
        if selected {
            let bg = selected_bg();
            layer.setBackgroundColor(Some(&bg.CGColor()));
            layer.setCornerRadius(5.0);
        } else {
            let clear = NSColor::clearColor();
            layer.setBackgroundColor(Some(&clear.CGColor()));
        }
    }
    let color = if selected {
        selected_color()
    } else {
        item_color()
    };
    btn.setContentTintColor(Some(&color));
}

struct RowStyle<'a> {
    icon: Option<&'a str>,
    tooltip: Option<String>,
    selected: bool,
    dim: bool,
    weight_medium: bool,
    enabled: bool,
}

fn make_row_button(
    title: &str,
    action_tag: isize,
    target: &AnyObject,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    style: RowStyle<'_>,
) -> Retained<NSButton> {
    let mtm = MainThreadMarker::new().unwrap();
    let btn = NSButton::initWithFrame(
        NSButton::alloc(mtm),
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)),
    );
    btn.setTitle(&NSString::from_str(title));
    btn.setBordered(false);
    btn.setAlignment(objc2_app_kit::NSTextAlignment::Left);
    btn.setRefusesFirstResponder(true);
    let font = if style.weight_medium {
        NSFont::systemFontOfSize_weight(12.5, unsafe { NSFontWeightMedium })
    } else {
        NSFont::systemFontOfSize(12.5)
    };
    btn.setFont(Some(&font));
    if let Some(name) = style.icon
        && let Some(img) = symbol_image(name)
    {
        btn.setImage(Some(&img));
        btn.setImagePosition(NSCellImagePosition::ImageLeft);
        btn.setImageHugsTitle(true);
        if let Some(cfg) = Some(
            objc2_app_kit::NSImageSymbolConfiguration::configurationWithPointSize_weight(
                13.0,
                unsafe { NSFontWeightMedium },
            ),
        ) {
            btn.setSymbolConfiguration(Some(&cfg));
        }
    }
    btn.setTag(action_tag);
    if let Some(tip) = style.tooltip.as_deref() {
        btn.setToolTip(Some(&NSString::from_str(tip)));
    }
    if style.enabled {
        unsafe {
            btn.setTarget(Some(target));
            btn.setAction(Some(objc2::sel!(menuAction:)));
        }
    }
    style_sidebar_item(&btn, style.selected);
    if style.dim {
        btn.setContentTintColor(Some(&dim_color()));
    }
    if !style.enabled {
        // 不可预览的文件：灰显并禁用点击，仍保留在侧栏中以清晰区分可用项。
        btn.setTag(0);
        btn.setEnabled(false);
        btn.setContentTintColor(Some(&disabled_color()));
    }
    btn
}

struct Builder<'a> {
    mtm: MainThreadMarker,
    target: &'a AnyObject,
    doc: Retained<NSView>,
    rows: Vec<SidebarAction>,
    /// 已渲染的可见行数（含不可预览灰显行），用于目录树截断上限。
    rendered: usize,
    y: f64,
    width: f64,
    lang: Language,
}

impl<'a> Builder<'a> {
    fn tr<'b>(&self, s: &'b str, t: &'b str, e: &'b str) -> &'b str {
        match self.lang {
            Language::SimplifiedChinese => s,
            Language::TraditionalChinese => t,
            Language::English => e,
        }
    }

    fn push_action(&mut self, action: SidebarAction) -> isize {
        self.rows.push(action);
        SIDEBAR_TAG_BASE + (self.rows.len() - 1) as isize
    }

    fn section(&mut self, title: &str) {
        self.y += if self.rows.is_empty() { 0.0 } else { 8.0 };
        let label = make_label(
            title,
            PAD_X + 4.0,
            self.y,
            self.width - PAD_X * 2.0 - 4.0,
            18.0,
            10.5,
            true,
            &section_color(),
        );
        self.doc.addSubview(&label);
        self.y += 20.0;
    }

    fn row(
        &mut self,
        action: SidebarAction,
        title: &str,
        icon: Option<&str>,
        tooltip: Option<String>,
        selected: bool,
    ) -> Option<Retained<NSButton>> {
        if self.rows.len() > 1200 {
            return None;
        }
        let tag = self.push_action(action);
        let btn = make_row_button(
            title,
            tag,
            self.target,
            PAD_X,
            self.y,
            self.width - PAD_X * 2.0,
            ROW_H,
            RowStyle {
                icon,
                tooltip,
                selected,
                dim: false,
                weight_medium: true,
                enabled: true,
            },
        );
        self.doc.addSubview(&btn);
        self.y += ROW_H;
        self.rendered += 1;
        Some(btn)
    }

    /// 不可预览文件行：灰显且不可点击，仅用于展示目录内容。
    fn disabled_file_row(&mut self, title: &str, icon: &str, tooltip: String, x: f64, w: f64) {
        let btn = make_row_button(
            title,
            0,
            self.target,
            x,
            self.y,
            w,
            ROW_H,
            RowStyle {
                icon: Some(icon),
                tooltip: Some(tooltip),
                selected: false,
                dim: true,
                weight_medium: false,
                enabled: false,
            },
        );
        self.doc.addSubview(&btn);
        self.y += ROW_H;
        self.rendered += 1;
    }

    fn hint(&mut self, text: &str) {
        let label = make_label(
            text,
            PAD_X + 8.0,
            self.y,
            self.width - PAD_X * 2.0 - 8.0,
            ROW_H,
            12.0,
            false,
            &dim_color(),
        );
        self.doc.addSubview(&label);
        self.y += ROW_H;
        self.rendered += 1;
    }

    /// 文件夹树节点。返回是否达到行数上限。
    fn tree(
        &mut self,
        dir: &Path,
        depth: usize,
        current_folder: Option<&Path>,
        current_image: Option<&Path>,
        expanded: &BTreeSet<PathBuf>,
        force_expanded: bool,
    ) -> bool {
        if self.rows.len() > 1200 || self.rendered >= MAX_TREE_ROWS || depth > 12 {
            return true;
        }
        let name = localized_folder_name(dir, self.lang);
        let indent = PAD_X + depth as f64 * 12.0;
        let is_open = force_expanded || expanded.contains(dir);
        let is_current = current_folder.is_some_and(|c| c == dir);
        // 折叠/展开三角按钮
        let arrow_tag = self.push_action(SidebarAction::ToggleFolder(dir.to_path_buf()));
        let mtm = self.mtm;
        let arrow = NSButton::initWithFrame(
            NSButton::alloc(mtm),
            NSRect::new(NSPoint::new(indent, self.y), NSSize::new(16.0, ROW_H)),
        );
        arrow.setTitle(&NSString::from_str(if is_open { "▾" } else { "▸" }));
        arrow.setBordered(false);
        arrow.setRefusesFirstResponder(true);
        arrow.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        arrow.setContentTintColor(Some(&dim_color()));
        arrow.setTag(arrow_tag);
        unsafe {
            arrow.setTarget(Some(self.target));
            arrow.setAction(Some(objc2::sel!(menuAction:)));
        }
        self.doc.addSubview(&arrow);

        let open_tag = self.push_action(SidebarAction::OpenTreeFolder(dir.to_path_buf()));
        let btn = make_row_button(
            &name,
            open_tag,
            self.target,
            indent + 16.0,
            self.y,
            self.width - indent - 16.0 - PAD_X,
            ROW_H,
            RowStyle {
                icon: Some("folder"),
                tooltip: Some(dir.to_string_lossy().into_owned()),
                selected: is_current,
                dim: false,
                weight_medium: is_current,
                enabled: true,
            },
        );
        self.doc.addSubview(&btn);
        self.y += ROW_H;
        self.rendered += 1;

        if !is_open {
            return false;
        }
        let Ok(read_dir) = std::fs::read_dir(dir) else {
            return false;
        };
        let mut dirs: Vec<PathBuf> = Vec::new();
        let mut files: Vec<PathBuf> = Vec::new();
        for entry in read_dir.flatten() {
            let path = entry.path();
            let Some(fname) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if fname.starts_with('.') {
                continue;
            }
            if path.is_dir() {
                dirs.push(path);
            } else if path.is_file() {
                // 所有文件都列出：可预览的显示为可点击项，其余灰显且不可点击。
                files.push(path);
            }
        }
        let key = |p: &PathBuf| {
            p.file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        };
        dirs.sort_by_key(key);
        files.sort_by_key(key);

        for sub in dirs {
            if self.tree(
                &sub,
                depth + 1,
                current_folder,
                current_image,
                expanded,
                false,
            ) {
                return true;
            }
        }
        let img_indent = PAD_X + (depth as f64 + 1.0) * 12.0 + 16.0;
        let row_w = self.width - img_indent - PAD_X;
        for file in files {
            if self.rendered >= MAX_TREE_ROWS {
                self.hint(self.tr(
                    "… 其余项目已省略",
                    "… 其餘項目已省略",
                    "… more items hidden",
                ));
                return true;
            }
            let fname = file
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let path_text = file.to_string_lossy().into_owned();
            match file_row_state(&file) {
                FileRowState::Previewable => {
                    let selected = current_image.is_some_and(|c| c == file.as_path());
                    let tag = self.push_action(SidebarAction::OpenTreeImage(file.clone()));
                    let btn = make_row_button(
                        &fname,
                        tag,
                        self.target,
                        img_indent,
                        self.y,
                        row_w,
                        ROW_H,
                        RowStyle {
                            icon: Some("photo"),
                            tooltip: Some(path_text),
                            selected,
                            dim: false,
                            weight_medium: false,
                            enabled: true,
                        },
                    );
                    self.doc.addSubview(&btn);
                    self.y += ROW_H;
                    self.rendered += 1;
                }
                FileRowState::Unsupported | FileRowState::Missing => {
                    let note = self.tr(
                        "此文件类型暂不支持预览",
                        "此檔案類型暫不支援預覽",
                        "Preview not supported for this file type",
                    );
                    self.disabled_file_row(
                        &fname,
                        "doc",
                        format!("{path_text}\n{note}"),
                        img_indent,
                        row_w,
                    );
                }
            }
        }
        false
    }
}

/// 默认文件夹树根：优先 `~/Pictures`，否则用户主目录。
pub fn default_tree_root() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let pictures = home.join("Pictures");
    if pictures.is_dir() {
        Some(pictures)
    } else if home.is_dir() {
        Some(home)
    } else {
        None
    }
}

/// 构建侧栏视图，同时返回按 tag 索引的动作表。
///
/// `top_inset` 为顶部工具栏预留的空白高度（内容从工具栏下方开始）。
#[allow(clippy::too_many_arguments)]
pub fn build_sidebar(
    prefs: &Preferences,
    width: f64,
    height: f64,
    top_inset: f64,
    workspace_root: Option<&Path>,
    current_folder: Option<&Path>,
    current_image: Option<&Path>,
    expanded: &BTreeSet<PathBuf>,
    target: &AnyObject,
) -> (Retained<NSView>, Vec<SidebarAction>) {
    let mtm = MainThreadMarker::new().unwrap();
    let width = if width > 0.0 { width } else { SIDEBAR_WIDTH };
    let height = height.max(120.0);
    let root = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
    );
    root.setWantsLayer(true);
    // 固定深色外观：侧栏按钮文字/图标在浅色系统主题下也保持高对比度。
    let dark = unsafe { NSAppearanceNameDarkAqua };
    if let Some(appearance) = NSAppearance::appearanceNamed(dark) {
        root.setAppearance(Some(&appearance));
    }
    let bg = rgba(0.095, 0.100, 0.115, 0.985);
    if let Some(layer) = root.layer() {
        layer.setBackgroundColor(Some(&bg.CGColor()));
    }
    // 右侧 1pt 分隔线
    let line = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(width - 1.0, 0.0), NSSize::new(1.0, height)),
    );
    line.setWantsLayer(true);
    let line_color = rgba(1.0, 1.0, 1.0, 0.10);
    if let Some(layer) = line.layer() {
        layer.setBackgroundColor(Some(&line_color.CGColor()));
    }
    root.addSubview(&line);

    let doc = make_flipped_view(
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
        mtm,
    );
    let mut b = Builder {
        mtm,
        target,
        doc,
        rows: Vec::new(),
        rendered: 0,
        // 与右侧「图片信息」头部共用 top_inset 基准，保证两侧初始行齐平。
        y: top_inset,
        width,
        lang: prefs.language,
    };

    // 快捷操作
    b.row(
        SidebarAction::OpenFile,
        b.tr("打开图片…", "開啟圖片…", "Open Image…"),
        Some("photo"),
        None,
        false,
    );
    b.row(
        SidebarAction::OpenFolder,
        b.tr("打开文件夹…", "開啟資料夾…", "Open Folder…"),
        Some("folder"),
        None,
        false,
    );

    // 最近文件（最多 10 条）
    b.section(b.tr("最近文件", "最近檔案", "RECENT FILES"));
    let mut recent_file_count = 0usize;
    let row_w = width - PAD_X * 2.0;
    for raw in &prefs.recent_files {
        if recent_file_count >= crate::config::RECENT_LIMIT {
            break;
        }
        let path = PathBuf::from(raw);
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| raw.clone());
        let state = file_row_state(&path);
        match state {
            FileRowState::Previewable => {
                b.row(
                    SidebarAction::OpenRecentFile(path),
                    &name,
                    Some("photo"),
                    Some(raw.clone()),
                    false,
                );
            }
            FileRowState::Unsupported | FileRowState::Missing => {
                let note = match state {
                    FileRowState::Missing => b.tr(
                        "文件已移动或删除",
                        "檔案已移動或刪除",
                        "File has been moved or deleted",
                    ),
                    _ => b.tr(
                        "此文件类型暂不支持预览",
                        "此檔案類型暫不支援預覽",
                        "Preview not supported for this file type",
                    ),
                };
                b.disabled_file_row(&name, "doc", format!("{raw}\n{note}"), PAD_X, row_w);
            }
        }
        recent_file_count += 1;
    }
    if recent_file_count == 0 {
        b.hint(b.tr("暂无历史文件", "暫無歷史檔案", "No recent files"));
    }

    // 最近文件夹（最多 10 条）
    b.section(b.tr("最近文件夹", "最近資料夾", "RECENT FOLDERS"));
    let mut recent_folder_count = 0usize;
    for raw in &prefs.recent_folders {
        if recent_folder_count >= crate::config::RECENT_LIMIT {
            break;
        }
        let path = PathBuf::from(raw);
        let name = localized_folder_name(&path, b.lang);
        if path.is_dir() {
            b.row(
                SidebarAction::OpenRecentFolder(path),
                &name,
                Some("folder"),
                Some(raw.clone()),
                current_folder.is_some_and(|c| c == Path::new(raw.as_str())),
            );
        } else {
            let note = b.tr(
                "文件夹已不存在",
                "資料夾已不存在",
                "Folder no longer exists",
            );
            b.disabled_file_row(&name, "folder", format!("{raw}\n{note}"), PAD_X, row_w);
        }
        recent_folder_count += 1;
    }
    if recent_folder_count == 0 {
        b.hint(b.tr("暂无历史文件夹", "暫無歷史資料夾", "No recent folders"));
    }

    // 清除历史记录：紧跟在最近文件 / 最近文件夹列表下方，让用户一眼看到该入口。
    b.y += 6.0;
    let clear_tag = b.push_action(SidebarAction::ClearRecent);
    let clear_color = item_color();
    let clear = make_row_button(
        b.tr("清除历史记录", "清除歷史記錄", "Clear History"),
        clear_tag,
        target,
        PAD_X,
        b.y,
        width - PAD_X * 2.0,
        ROW_H,
        RowStyle {
            icon: Some("trash"),
            tooltip: Some(
                b.tr(
                    "清空最近打开的文件与文件夹（不会删除磁盘上的文件）",
                    "清空最近開啟的檔案與資料夾（不會刪除磁碟上的檔案）",
                    "Clear recently opened files and folders (files on disk are kept)",
                )
                .to_owned(),
            ),
            selected: false,
            dim: false,
            weight_medium: false,
            enabled: true,
        },
    );
    clear.setContentTintColor(Some(&clear_color));
    b.doc.addSubview(&clear);
    b.y += ROW_H;

    // 文件夹树（工作区目录树）
    let tree_title = b.tr("文件夹", "資料夾", "EXPLORER");
    b.section(tree_title);
    let root_dir = workspace_root
        .map(Path::to_path_buf)
        .or_else(|| current_folder.map(Path::to_path_buf))
        .or_else(default_tree_root);
    if let Some(root_dir) = root_dir.as_deref().filter(|p| p.is_dir()) {
        b.tree(root_dir, 0, current_folder, current_image, expanded, true);
    } else {
        b.hint(b.tr("未打开文件夹", "未開啟資料夾", "No folder opened"));
    }

    let doc_h = (b.y + 14.0).max(height);
    b.doc.setFrameSize(NSSize::new(width, doc_h));

    let scroll = NSScrollView::initWithFrame(
        NSScrollView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, height)),
    );
    scroll.setHasVerticalScroller(true);
    scroll.setHasHorizontalScroller(false);
    scroll.setAutohidesScrollers(true);
    scroll.setScrollerStyle(NSScrollerStyle::Overlay);
    scroll.setDrawsBackground(false);
    // 一体顶栏下 AppKit 会按透明标题栏自动补一段顶部 content inset，
    // 把侧栏首行额外下推约 38pt；留白已由 top_inset 精确控制，这里关掉自动调整。
    scroll.setAutomaticallyAdjustsContentInsets(false);
    let no_insets = NSEdgeInsets {
        top: 0.0,
        left: 0.0,
        bottom: 0.0,
        right: 0.0,
    };
    scroll.setContentInsets(no_insets);
    scroll.setDocumentView(Some(&b.doc));
    // clipView 自身也会按安全区补内边距，显式清零，确保首行只受 top_inset 控制。
    let clip = scroll.contentView();
    clip.setAutomaticallyAdjustsContentInsets(false);
    clip.setContentInsets(no_insets);
    root.addSubview(&scroll);
    scroll_to(&scroll, 0.0, 0.0);

    (root, b.rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_file_row_states() {
        let dir = std::env::temp_dir().join("picasa_sidebar_row_state_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("mkdir");
        let jpg = dir.join("a.jpg");
        let pdf = dir.join("b.pdf");
        let missing = dir.join("gone.jpg");
        std::fs::write(&jpg, b"x").expect("write jpg");
        std::fs::write(&pdf, b"x").expect("write pdf");

        assert_eq!(file_row_state(&jpg), FileRowState::Previewable);
        assert_eq!(file_row_state(&pdf), FileRowState::Unsupported);
        assert_eq!(file_row_state(&missing), FileRowState::Missing);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn localized_folder_names_follow_localized_marker_and_language() {
        let root = std::env::temp_dir().join(format!(
            "picasa_localized_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let pictures = root.join("Pictures");
        std::fs::create_dir_all(&pictures).expect("mkdir");
        // 无 .localized 标记：保持物理名称（Finder 行为）。
        assert_eq!(
            localized_folder_name(&pictures, Language::SimplifiedChinese),
            "Pictures"
        );
        std::fs::write(pictures.join(".localized"), b"").expect("marker");
        assert_eq!(
            localized_folder_name(&pictures, Language::SimplifiedChinese),
            "图片"
        );
        assert_eq!(
            localized_folder_name(&pictures, Language::TraditionalChinese),
            "圖片"
        );
        assert_eq!(
            localized_folder_name(&pictures, Language::English),
            "Pictures"
        );
        // 标记文件带自定义名称时优先使用其内容。
        std::fs::write(pictures.join(".localized"), "我的照片").expect("custom");
        assert_eq!(
            localized_folder_name(&pictures, Language::SimplifiedChinese),
            "我的照片"
        );
        std::fs::write(pictures.join(".localized"), "").expect("reset");
        let downloads = root.join("Downloads");
        std::fs::create_dir_all(&downloads).expect("mkdir");
        std::fs::write(downloads.join(".localized"), b"").expect("marker");
        assert_eq!(
            localized_folder_name(&downloads, Language::SimplifiedChinese),
            "下载"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
