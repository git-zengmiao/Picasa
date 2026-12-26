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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DragAction {
    #[default]
    MoveWindow,
    CopyImage,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DoubleClickAction {
    #[default]
    ZoomToggle,
    Fullscreen,
    Close,
    None,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum WheelBase {
    #[default]
    Zoom,
    Page,
    Pan,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScrollDirection {
    #[default]
    Normal,
    Reverse,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DisplayUnit {
    #[default]
    Point,
    Pixel,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Theme {
    Dark,
    #[default]
    Light,
    Glass,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageBackground {
    #[default]
    Checkerboard,
    Dark,
    White,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThumbnailSortFollow {
    #[default]
    Custom,
    FinderList,
    Random,
    ColorTag,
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
    pub close_recent_on_exit: bool,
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
    pub show_titlebar: bool,
    pub show_toolbar: bool,
    pub show_hints: bool,
    pub show_page_indicator: bool,
    pub show_loading_indicator: bool,
    pub cursor_auto_hide_fullscreen: bool,
    pub show_big_arrows: bool,
    pub zoom_quality: ZoomQuality,
    pub display_unit: DisplayUnit,
    pub fixed_area_width: f64,
    pub fixed_area_height: f64,
    pub show_bottom_thumbnails: bool,
    pub thumbnail_size: f64,
    pub sidebar_width: f64,
    pub generate_thumbnails: bool,
    pub background: ImageBackground,
    pub hdr_mode: HdrMode,

    // 鼠标与翻页
    pub wheel_base: WheelBase,
    pub scroll_enhance: bool,
    pub scroll_smoothing: bool,
    pub zoom_sensitivity: f64,
    pub page_sensitivity: f64,
    pub page_direction: ScrollDirection,
    pub loop_browsing: bool,
    pub random_page: bool,
    pub follow_finder_sort: ThumbnailSortFollow,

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
    pub pin_close_viewer_after_pin: bool,

    // AI
    pub show_ocr_button: bool,
    pub ocr_enabled: bool,
    pub subject_lift_enabled: bool,
    pub show_tags_view: bool,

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
            close_recent_on_exit: false,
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
            show_titlebar: true,
            show_toolbar: true,
            show_hints: true,
            show_page_indicator: true,
            show_loading_indicator: true,
            cursor_auto_hide_fullscreen: true,
            show_big_arrows: false,
            zoom_quality: ZoomQuality::Linear,
            display_unit: DisplayUnit::Point,
            fixed_area_width: 1200.0,
            fixed_area_height: 800.0,
            show_bottom_thumbnails: false,
            thumbnail_size: 64.0,
            sidebar_width: 180.0,
            generate_thumbnails: true,
            background: ImageBackground::Checkerboard,
            hdr_mode: HdrMode::Auto,

            wheel_base: WheelBase::Zoom,
            scroll_enhance: false,
            scroll_smoothing: true,
            zoom_sensitivity: 1.0,
            page_sensitivity: 1.0,
            page_direction: ScrollDirection::Normal,
            loop_browsing: true,
            random_page: false,
            follow_finder_sort: ThumbnailSortFollow::Custom,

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
            pin_close_viewer_after_pin: false,

            show_ocr_button: true,
            ocr_enabled: true,
            subject_lift_enabled: true,
            show_tags_view: false,

            shortcuts,
            global_pin_shortcut: "Alt+Cmd+N".to_owned(),
        }
    }
}

/// 历史记录最多保留条数（最近文件 / 最近文件夹各自按此上限，优先保留最新记录）。
pub const RECENT_LIMIT: usize = 10;

impl Preferences {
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
        serde_json::from_str(&text).map_err(|e| PicasaError::Config(format!("配置解析失败：{e}")))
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
}
