//! 偏好设置模型。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::domain::shortcuts::{Action, default_shortcuts};
use crate::domain::sort::SortKey;
use crate::domain::zoom::ZoomMode;
use crate::error::{PicasaError, Result};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    SimplifiedChinese,
    TraditionalChinese,
    English,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpenMode {
    #[default]
    Viewer,
    Pin,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileChangePolicy {
    #[default]
    AutoReload,
    Ask,
    Ignore,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DragAction {
    #[default]
    MoveWindow,
    CopyImage,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DoubleClickAction {
    #[default]
    ZoomToggle,
    Fullscreen,
    Close,
    None,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WheelBase {
    #[default]
    Zoom,
    Page,
    Pan,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum HdrMode {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ZoomQuality {
    #[default]
    Linear,
    Nearest,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DisplayUnit {
    #[default]
    Point,
    Pixel,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    #[default]
    Light,
    Dark,
    Glass,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageBackground {
    #[default]
    Checkerboard,
    Dark,
    White,
}

/// 主窗口位置与大小（屏幕坐标，左下原点；宽高为内容区尺寸）。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowGeometry {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// 完整偏好设置。所有字段均有默认值，便于增量升级配置文件。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    // 通用 / 打开
    pub language: Language,
    pub theme: Theme,
    pub open_mode: OpenMode,
    pub show_launch_guide: bool,
    pub full_disk_access: bool,
    pub authorized_folders: Vec<String>,
    pub file_change_policy: FileChangePolicy,
    pub hide_dock_icon: bool,
    pub quit_on_last_window_close: bool,
    pub clear_history_on_exit: bool,
    pub clear_thumb_cache_on_exit: bool,
    pub recent_files: Vec<String>,
    pub recent_folders: Vec<String>,

    // 窗口与面板状态（退出时记录，下次启动恢复）
    /// 左侧资源管理器边栏是否展开。
    pub sidebar_visible: bool,
    /// 右侧 EXIF 信息面板是否展开。
    pub info_visible: bool,
    /// 右侧信息面板内的「标签」子栏是否展开。
    pub tags_panel_visible: bool,
    /// 主窗口上次的位置与大小；`None` 使用默认居中尺寸。
    pub window_geometry: Option<WindowGeometry>,

    // 看图 / 浏览
    pub zoom_mode: ZoomMode,
    pub drag_action: DragAction,
    pub double_click_action: DoubleClickAction,
    pub double_click_zoom_factor: f64,
    pub long_press_zoom: bool,
    pub logitech_side_nav: bool,
    pub fixed_titlebar: bool,
    pub auto_hide_chrome: bool,
    pub show_toolbar: bool,
    pub show_hints: bool,
    pub cursor_auto_hide_fullscreen: bool,
    pub zoom_quality: ZoomQuality,
    pub display_unit: DisplayUnit,
    pub show_bottom_thumbnails: bool,
    pub thumbnail_size: f64,
    pub generate_thumbnails: bool,
    pub background: ImageBackground,
    pub hdr_mode: HdrMode,

    // 鼠标与翻页
    pub wheel_base: WheelBase,
    pub scroll_enhance: bool,
    pub scroll_smoothing: bool,
    pub zoom_sensitivity: f64,
    pub loop_browsing: bool,
    pub random_page: bool,

    // 文件夹扫描
    pub recursive_subfolders: bool,
    pub sort_key: SortKey,
    pub sort_ascending: bool,
    pub format_filter: Vec<String>,
    pub excluded_extensions: Vec<String>,
    pub color_tag_filter: Option<u8>,

    // 幻灯片
    pub slideshow_interval: f64,
    pub slideshow_random: bool,
    pub slideshow_loop: bool,

    // 贴图 / 钉图
    pub pin_opacity: f64,
    pub pin_shadow: bool,
    pub pin_text_font: String,
    pub pin_text_font_size: f64,
    pub pin_text_margin: f64,
    pub pin_text_max_width: f64,

    // AI
    pub show_ocr_button: bool,
    pub ocr_enabled: bool,
    pub subject_lift_enabled: bool,

    // 快捷键：动作名 -> 按键组合描述，如 "Cmd+D"、"Left"
    pub shortcuts: BTreeMap<String, String>,
    pub global_pin_shortcut: String,
}

impl Default for Preferences {
    fn default() -> Self {
        let shortcuts = default_shortcuts()
            .into_iter()
            .map(|(action, combo)| (action.as_str().to_owned(), combo.to_owned()))
            .collect();
        Self {
            language: Language::SimplifiedChinese,
            theme: Theme::Light,
            open_mode: OpenMode::Viewer,
            show_launch_guide: true,
            full_disk_access: false,
            authorized_folders: Vec::new(),
            file_change_policy: FileChangePolicy::AutoReload,
            hide_dock_icon: false,
            quit_on_last_window_close: true,
            clear_history_on_exit: false,
            clear_thumb_cache_on_exit: true,
            recent_files: Vec::new(),
            recent_folders: Vec::new(),

            sidebar_visible: true,
            info_visible: true,
            tags_panel_visible: true,
            window_geometry: None,

            zoom_mode: ZoomMode::FitWindow,
            drag_action: DragAction::MoveWindow,
            double_click_action: DoubleClickAction::ZoomToggle,
            double_click_zoom_factor: 2.0,
            long_press_zoom: true,
            logitech_side_nav: true,
            fixed_titlebar: false,
            auto_hide_chrome: true,
            show_toolbar: true,
            show_hints: true,
            cursor_auto_hide_fullscreen: true,
            zoom_quality: ZoomQuality::Linear,
            display_unit: DisplayUnit::Point,
            show_bottom_thumbnails: false,
            thumbnail_size: 64.0,
            generate_thumbnails: true,
            background: ImageBackground::Checkerboard,
            hdr_mode: HdrMode::Auto,

            wheel_base: WheelBase::Zoom,
            scroll_enhance: false,
            scroll_smoothing: true,
            zoom_sensitivity: 1.0,
            loop_browsing: true,
            random_page: false,

            recursive_subfolders: false,
            sort_key: SortKey::Name,
            sort_ascending: true,
            format_filter: Vec::new(),
            excluded_extensions: Vec::new(),
            color_tag_filter: None,

            slideshow_interval: 3.0,
            slideshow_random: false,
            slideshow_loop: true,

            pin_opacity: 1.0,
            pin_shadow: true,
            pin_text_font: "PingFang SC".to_owned(),
            pin_text_font_size: 14.0,
            pin_text_margin: 12.0,
            pin_text_max_width: 480.0,

            show_ocr_button: true,
            ocr_enabled: true,
            subject_lift_enabled: true,

            shortcuts,
            global_pin_shortcut: "Option+Command+N".to_owned(),
        }
    }
}

/// 历史记录最多保留条数（最近文件 / 最近文件夹各自按此上限，优先保留最新记录）。
pub const RECENT_LIMIT: usize = 10;

/// 把旧版 Windows 风格修饰键名统一成 macOS 术语（Alt→Option、Cmd→Command、Ctrl→Control）。
/// 只替换 `+` 分隔的 token，键名部分（包括作为键名的 `+` 自身）保持不变。
fn normalize_shortcut_spelling(text: &str) -> String {
    fn canonical(part: &str) -> &str {
        match part {
            "Alt" => "Option",
            "Cmd" => "Command",
            "Ctrl" => "Control",
            other => other,
        }
    }
    let mut parts = text.split('+');
    let Some(first) = parts.next() else {
        return String::new();
    };
    let mut out = String::from(canonical(first));
    for part in parts {
        out.push('+');
        out.push_str(canonical(part));
    }
    out
}

impl Preferences {
    /// 升级旧配置文件里的修饰键拼写，返回是否发生变化。
    /// `KeyCombo::parse` 仍同时接受新旧拼写，这里只统一存储与 UI 展示。
    fn normalize_shortcut_names(&mut self) -> bool {
        let mut changed = false;
        let normalized = normalize_shortcut_spelling(&self.global_pin_shortcut);
        if normalized != self.global_pin_shortcut {
            self.global_pin_shortcut = normalized;
            changed = true;
        }
        for combo in self.shortcuts.values_mut() {
            let normalized = normalize_shortcut_spelling(combo);
            if normalized != *combo {
                *combo = normalized;
                changed = true;
            }
        }
        changed
    }

    /// 默认配置路径：`~/Library/Application Support/picasa/config.json`。
    pub fn default_path() -> Result<PathBuf> {
        let home = std::env::var_os("HOME")
            .ok_or_else(|| PicasaError::Config("无法定位 HOME 目录".into()))?;
        Ok(PathBuf::from(home)
            .join("Library/Application Support/picasa")
            .join("config.json"))
    }

    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = std::fs::read_to_string(path)?;
        let mut prefs: Self = serde_json::from_str(&text)
            .map_err(|e| PicasaError::Config(format!("配置解析失败：{e}")))?;
        // 旧配置里的 "Alt+Cmd+N" / "Alt+Z" 等拼写迁移为 macOS 术语，
        // 一次性写回；磁盘不可写时忽略，内存中的值已归一化，不影响启动。
        if prefs.normalize_shortcut_names() {
            let _ = prefs.save(path);
        }
        Ok(prefs)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| PicasaError::Config(format!("配置序列化失败：{e}")))?;
        std::fs::write(path, text)?;
        Ok(())
    }

    /// 重置为默认配置（等价于官网 `defaults delete` 后重启）。
    pub fn reset(path: &Path) -> Result<Self> {
        let defaults = Self::default();
        defaults.save(path)?;
        Ok(defaults)
    }

    pub fn shortcut(&self, action: Action) -> Option<&str> {
        self.shortcuts.get(action.as_str()).map(String::as_str)
    }

    pub fn set_shortcut(&mut self, action: Action, combo: impl Into<String>) {
        self.shortcuts
            .insert(action.as_str().to_owned(), combo.into());
    }

    pub fn push_recent_file(&mut self, path: impl Into<String>) {
        let path = path.into();
        self.recent_files.retain(|p| p != &path);
        self.recent_files.insert(0, path);
        self.recent_files.truncate(RECENT_LIMIT);
    }

    pub fn push_recent_folder(&mut self, path: impl Into<String>) {
        let path = path.into();
        self.recent_folders.retain(|p| p != &path);
        self.recent_folders.insert(0, path);
        self.recent_folders.truncate(RECENT_LIMIT);
    }
}

#[cfg(test)]
mod recent_tests {
    use super::*;

    #[test]
    fn panel_and_window_state_roundtrip() {
        let mut prefs = Preferences::default();
        assert!(prefs.sidebar_visible);
        assert!(prefs.info_visible);
        assert_eq!(prefs.window_geometry, None);

        prefs.sidebar_visible = false;
        prefs.info_visible = false;
        prefs.window_geometry = Some(WindowGeometry {
            x: 120.0,
            y: 80.0,
            width: 1280.0,
            height: 760.0,
        });
        let path = std::env::temp_dir().join("picasa_test_config_state.json");
        prefs.save(&path).expect("save config");
        let loaded = Preferences::load(&path).expect("load config");
        let _ = std::fs::remove_file(&path);
        assert!(!loaded.sidebar_visible);
        assert!(!loaded.info_visible);
        assert_eq!(loaded.window_geometry, prefs.window_geometry);

        // 旧配置文件缺少新字段时回落默认值（侧栏与信息面板默认开启）。
        let mut legacy = serde_json::to_value(Preferences::default()).expect("json");
        if let Some(map) = legacy.as_object_mut() {
            map.remove("sidebar_visible");
            map.remove("info_visible");
            map.remove("window_geometry");
        }
        let parsed: Preferences = serde_json::from_value(legacy).expect("legacy config");
        assert!(parsed.sidebar_visible);
        assert!(parsed.info_visible);
        assert_eq!(parsed.window_geometry, None);
    }

    #[test]
    fn recent_history_keeps_latest_ten() {
        let mut prefs = Preferences::default();
        for i in 0..12 {
            prefs.push_recent_file(format!("/tmp/f{i}.jpg"));
            prefs.push_recent_folder(format!("/tmp/d{i}"));
        }
        assert_eq!(prefs.recent_files.len(), RECENT_LIMIT);
        assert_eq!(prefs.recent_folders.len(), RECENT_LIMIT);
        assert_eq!(prefs.recent_files[0], "/tmp/f11.jpg");
        assert_eq!(prefs.recent_folders[0], "/tmp/d11");
        assert!(!prefs.recent_files.contains(&"/tmp/f0.jpg".to_owned()));
    }

    #[test]
    fn shortcut_spelling_only_rewrites_modifier_tokens() {
        assert_eq!(normalize_shortcut_spelling("Alt+Cmd+N"), "Option+Command+N");
        assert_eq!(normalize_shortcut_spelling("Alt+Z"), "Option+Z");
        assert_eq!(
            normalize_shortcut_spelling("Shift+Cmd+T"),
            "Shift+Command+T"
        );
        assert_eq!(
            normalize_shortcut_spelling("Ctrl+Cmd+F"),
            "Control+Command+F"
        );
        // 键名与已是 macOS 术语的串不受影响。
        assert_eq!(normalize_shortcut_spelling("Esc"), "Esc");
        assert_eq!(
            normalize_shortcut_spelling("Option+Command+N"),
            "Option+Command+N"
        );
        assert_eq!(normalize_shortcut_spelling("Shift++"), "Shift++");
    }

    #[test]
    fn load_migrates_legacy_shortcut_spelling() {
        let path = std::env::temp_dir().join("picasa_test_config_legacy_shortcut.json");
        let mut legacy = Preferences {
            global_pin_shortcut: "Alt+Cmd+N".to_owned(),
            ..Preferences::default()
        };
        legacy.set_shortcut(crate::domain::shortcuts::Action::ToggleChrome, "Alt+Z");
        legacy.save(&path).expect("save legacy config");

        let loaded = Preferences::load(&path).expect("load config");
        assert_eq!(loaded.global_pin_shortcut, "Option+Command+N");
        assert_eq!(
            loaded.shortcut(crate::domain::shortcuts::Action::ToggleChrome),
            Some("Option+Z")
        );
        // 迁移结果已写回磁盘，下次加载不会重复迁移。
        let text = std::fs::read_to_string(&path).expect("read migrated config");
        assert!(text.contains("Option+Command+N"));
        assert!(text.contains("Option+Z"));
        let _ = std::fs::remove_file(&path);
    }
}
