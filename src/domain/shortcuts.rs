//! 快捷键动作与默认键位（可在偏好设置中自定义）。

use std::fmt;

use crate::config::Language;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    Next,
    Previous,
    First,
    Last,
    ZoomIn,
    ZoomOut,
    ZoomActual,
    ZoomFit,
    CloseWindow,
    DeleteSilent,
    DeleteAsk,
    Slideshow,
    PinToDesktop,
    RotateLeft,
    RotateRight,
    FlipVertical,
    FlipHorizontal,
    Crop,
    ToggleFullscreen,
    ToggleGallery,
    ToggleSidebar,
    ToggleThumbnails,
    ToggleHints,
    ToggleTagsView,
    ToggleChrome,
    OpenSettings,
    ShowInfo,
    CopyImage,
    Paste,
    RandomPage,
    ScrollMode,
    ShowShortcuts,
}

impl Action {
    pub const ALL: [Self; 32] = [
        Self::Next,
        Self::Previous,
        Self::First,
        Self::Last,
        Self::ZoomIn,
        Self::ZoomOut,
        Self::ZoomActual,
        Self::ZoomFit,
        Self::CloseWindow,
        Self::DeleteSilent,
        Self::DeleteAsk,
        Self::Slideshow,
        Self::PinToDesktop,
        Self::RotateLeft,
        Self::RotateRight,
        Self::FlipVertical,
        Self::FlipHorizontal,
        Self::Crop,
        Self::ToggleFullscreen,
        Self::ToggleGallery,
        Self::ToggleSidebar,
        Self::ToggleThumbnails,
        Self::ToggleHints,
        Self::ToggleTagsView,
        Self::ToggleChrome,
        Self::OpenSettings,
        Self::ShowInfo,
        Self::CopyImage,
        Self::Paste,
        Self::RandomPage,
        Self::ScrollMode,
        Self::ShowShortcuts,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Next => "next",
            Self::Previous => "previous",
            Self::First => "first",
            Self::Last => "last",
            Self::ZoomIn => "zoom_in",
            Self::ZoomOut => "zoom_out",
            Self::ZoomActual => "zoom_actual",
            Self::ZoomFit => "zoom_fit",
            Self::CloseWindow => "close_window",
            Self::DeleteSilent => "delete_silent",
            Self::DeleteAsk => "delete_ask",
            Self::Slideshow => "slideshow",
            Self::PinToDesktop => "pin_to_desktop",
            Self::RotateLeft => "rotate_left",
            Self::RotateRight => "rotate_right",
            Self::FlipVertical => "flip_vertical",
            Self::FlipHorizontal => "flip_horizontal",
            Self::Crop => "crop",
            Self::ToggleFullscreen => "toggle_fullscreen",
            Self::ToggleGallery => "toggle_gallery",
            Self::ToggleSidebar => "toggle_sidebar",
            Self::ToggleThumbnails => "toggle_thumbnails",
            Self::ToggleHints => "toggle_hints",
            Self::ToggleTagsView => "toggle_tags_view",
            Self::ToggleChrome => "toggle_chrome",
            Self::OpenSettings => "open_settings",
            Self::ShowInfo => "show_info",
            Self::CopyImage => "copy_image",
            Self::Paste => "paste",
            Self::RandomPage => "random_page",
            Self::ScrollMode => "scroll_mode",
            Self::ShowShortcuts => "show_shortcuts",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Next => "下一张",
            Self::Previous => "上一张",
            Self::First => "第一张",
            Self::Last => "最后一张",
            Self::ZoomIn => "放大",
            Self::ZoomOut => "缩小",
            Self::ZoomActual => "缩放到 1:1",
            Self::ZoomFit => "缩放到适应窗口",
            Self::CloseWindow => "关闭窗口",
            Self::DeleteSilent => "静默删除",
            Self::DeleteAsk => "删除（询问）",
            Self::Slideshow => "幻灯片播放",
            Self::PinToDesktop => "钉在桌面",
            Self::RotateLeft => "向左旋转",
            Self::RotateRight => "向右旋转",
            Self::FlipVertical => "垂直翻转",
            Self::FlipHorizontal => "水平翻转",
            Self::Crop => "裁剪",
            Self::ToggleFullscreen => "全屏",
            Self::ToggleGallery => "缩略图栏",
            Self::ToggleSidebar => "侧边栏",
            Self::ToggleThumbnails => "切换缩略图",
            Self::ToggleHints => "操作提示",
            Self::ToggleTagsView => "标签",
            Self::ToggleChrome => "隐藏/显示界面",
            Self::OpenSettings => "偏好设置",
            Self::ShowInfo => "图片信息",
            Self::CopyImage => "拷贝图像",
            Self::Paste => "粘贴",
            Self::RandomPage => "随机翻页",
            Self::ScrollMode => "连续滚动模式",
            Self::ShowShortcuts => "快捷键列表",
        }
    }

    pub fn label_tw(self) -> &'static str {
        match self {
            Self::Next => "下一張",
            Self::Previous => "上一張",
            Self::First => "第一張",
            Self::Last => "最後一張",
            Self::ZoomIn => "放大",
            Self::ZoomOut => "縮小",
            Self::ZoomActual => "縮放到 1:1",
            Self::ZoomFit => "縮放到適應視窗",
            Self::CloseWindow => "關閉視窗",
            Self::DeleteSilent => "靜默刪除",
            Self::DeleteAsk => "刪除（詢問）",
            Self::Slideshow => "投影片播放",
            Self::PinToDesktop => "釘在桌面",
            Self::RotateLeft => "向左旋轉",
            Self::RotateRight => "向右旋轉",
            Self::FlipVertical => "垂直翻轉",
            Self::FlipHorizontal => "水平翻轉",
            Self::Crop => "裁剪",
            Self::ToggleFullscreen => "全螢幕",
            Self::ToggleGallery => "縮圖列",
            Self::ToggleSidebar => "側邊欄",
            Self::ToggleThumbnails => "切換縮圖",
            Self::ToggleHints => "操作提示",
            Self::ToggleTagsView => "標籤",
            Self::ToggleChrome => "隱藏/顯示介面",
            Self::OpenSettings => "偏好設定",
            Self::ShowInfo => "圖片資訊",
            Self::CopyImage => "拷貝圖像",
            Self::Paste => "貼上",
            Self::RandomPage => "隨機翻頁",
            Self::ScrollMode => "連續滾動模式",
            Self::ShowShortcuts => "快捷鍵列表",
        }
    }

    pub fn label_en(self) -> &'static str {
        match self {
            Self::Next => "Next Image",
            Self::Previous => "Previous Image",
            Self::First => "First Image",
            Self::Last => "Last Image",
            Self::ZoomIn => "Zoom In",
            Self::ZoomOut => "Zoom Out",
            Self::ZoomActual => "Actual Size (1:1)",
            Self::ZoomFit => "Fit to Window",
            Self::CloseWindow => "Close Window",
            Self::DeleteSilent => "Delete Silently",
            Self::DeleteAsk => "Delete (Ask)",
            Self::Slideshow => "Slideshow",
            Self::PinToDesktop => "Pin to Desktop",
            Self::RotateLeft => "Rotate Left",
            Self::RotateRight => "Rotate Right",
            Self::FlipVertical => "Flip Vertical",
            Self::FlipHorizontal => "Flip Horizontal",
            Self::Crop => "Crop",
            Self::ToggleFullscreen => "Full Screen",
            Self::ToggleGallery => "Thumbnail Bar",
            Self::ToggleSidebar => "Sidebar",
            Self::ToggleThumbnails => "Toggle Thumbnails",
            Self::ToggleHints => "Hover Hints",
            Self::ToggleTagsView => "Tags",
            Self::ToggleChrome => "Show/Hide Interface",
            Self::OpenSettings => "Preferences",
            Self::ShowInfo => "Image Info",
            Self::CopyImage => "Copy Image",
            Self::Paste => "Paste",
            Self::RandomPage => "Random Page",
            Self::ScrollMode => "Continuous Scroll Mode",
            Self::ShowShortcuts => "Keyboard Shortcuts",
        }
    }

    pub fn label(self, lang: Language) -> &'static str {
        match lang {
            Language::SimplifiedChinese => self.label_zh(),
            Language::TraditionalChinese => self.label_tw(),
            Language::English => self.label_en(),
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.as_str() == s)
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label_zh())
    }
}

/// 返回默认快捷键映射（官网「键盘操作」+ 更新日志补充）。
pub fn default_shortcuts() -> Vec<(Action, &'static str)> {
    use Action::*;
    vec![
        (Next, "Right"),
        (Previous, "Left"),
        (First, "Home"),
        (Last, "End"),
        (ZoomIn, "="),
        (ZoomOut, "-"),
        (ZoomActual, "1"),
        (ZoomFit, "0"),
        (CloseWindow, "Esc"),
        (DeleteSilent, "Cmd+Backspace"),
        (DeleteAsk, "Backspace"),
        (Slideshow, "Return"),
        (PinToDesktop, "Cmd+D"),
        (RotateLeft, "Cmd+L"),
        (RotateRight, "Cmd+R"),
        (FlipVertical, "Cmd+T"),
        (FlipHorizontal, "Shift+Cmd+T"),
        (Crop, "C"),
        (ToggleFullscreen, "Ctrl+Cmd+F"),
        (ToggleGallery, "G"),
        (ToggleSidebar, "Shift+G"),
        (ToggleThumbnails, "T"),
        (ToggleHints, "H"),
        (ToggleTagsView, "Shift+T"),
        (ToggleChrome, "Option+Z"),
        (OpenSettings, "Cmd+,"),
        (ShowInfo, "I"),
        (CopyImage, "Cmd+C"),
        (Paste, "Cmd+V"),
        (RandomPage, "R"),
        (ScrollMode, "X"),
        (ShowShortcuts, "K"),
    ]
}

/// 组合键描述解析结果，用于匹配 `NSEvent`。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyCombo {
    pub key: String,
    pub cmd: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
}

impl KeyCombo {
    pub fn parse(text: &str) -> Self {
        let mut combo = Self::default();
        let mut key = text.trim();
        loop {
            let (prefix, rest) = if let Some(r) = key.strip_prefix("Shift+") {
                (Some("shift"), r)
            } else if let Some(r) = key.strip_prefix("Alt+") {
                (Some("alt"), r)
            } else if let Some(r) = key.strip_prefix("Option+") {
                (Some("alt"), r)
            } else if let Some(r) = key.strip_prefix("Cmd+") {
                (Some("cmd"), r)
            } else if let Some(r) = key.strip_prefix("Command+") {
                (Some("cmd"), r)
            } else if let Some(r) = key.strip_prefix("Ctrl+") {
                (Some("ctrl"), r)
            } else if let Some(r) = key.strip_prefix("Control+") {
                (Some("ctrl"), r)
            } else {
                (None, key)
            };
            match prefix {
                Some("shift") => combo.shift = true,
                Some("alt") => combo.alt = true,
                Some("cmd") => combo.cmd = true,
                Some("ctrl") => combo.ctrl = true,
                _ => {
                    combo.key = normalize_key(rest);
                    break;
                }
            }
            key = rest;
        }
        combo
    }

    pub fn matches(&self, key: &str, cmd: bool, alt: bool, ctrl: bool, shift: bool) -> bool {
        normalize_key(key) == self.key
            && self.cmd == cmd
            && self.alt == alt
            && self.ctrl == ctrl
            && self.shift == shift
    }
}

fn normalize_key(key: &str) -> String {
    match key {
        "ESC" | "Escape" => "Esc".to_owned(),
        "Return" | "Enter" => "Return".to_owned(),
        "Backspace" | "Delete" | "⌫" => "Backspace".to_owned(),
        "←" => "Left".to_owned(),
        "→" => "Right".to_owned(),
        "↑" => "Up".to_owned(),
        "↓" => "Down".to_owned(),
        "↵" => "Return".to_owned(),
        other if other.chars().count() == 1 => other.to_ascii_lowercase(),
        other => other.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_combo_and_match() {
        let c = KeyCombo::parse("Shift+Cmd+T");
        assert!(c.matches("t", true, false, false, true));
        assert!(!c.matches("t", true, false, false, false));
    }

    #[test]
    fn all_actions_have_defaults() {
        assert_eq!(default_shortcuts().len(), Action::ALL.len());
        for (a, _) in default_shortcuts() {
            assert!(Action::from_str(a.as_str()).is_some());
        }
    }
}
