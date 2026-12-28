//! 图像元信息模型（EXIF / IPTC / 标签 / HDR / 35mm 等效焦距）。

use std::path::PathBuf;

/// 系统标签颜色（1..=7 对应红、橙、黄、绿、蓝、紫、灰）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum ColorTag {
    #[default]
    None,
    Red = 1,
    Orange = 2,
    Yellow = 3,
    Green = 4,
    Blue = 5,
    Purple = 6,
    Gray = 7,
}

impl ColorTag {
    pub fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Red,
            2 => Self::Orange,
            3 => Self::Yellow,
            4 => Self::Green,
            5 => Self::Blue,
            6 => Self::Purple,
            7 => Self::Gray,
            _ => Self::None,
        }
    }

    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::None => "无标签",
            Self::Red => "红色",
            Self::Orange => "橙色",
            Self::Yellow => "黄色",
            Self::Green => "绿色",
            Self::Blue => "蓝色",
            Self::Purple => "紫色",
            Self::Gray => "灰色",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ImageInfo {
    pub path: PathBuf,
    pub format: String,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub dpi: Option<(f64, f64)>,
    pub file_size: u64,
    pub created: Option<f64>,
    pub modified: Option<f64>,
    pub taken: Option<f64>,
    pub color_tag: ColorTag,
    /// 用户添加的自定义标签文本（标准标签由 `color_tag` 表示）。
    pub finder_tags: Vec<String>,
    pub hdr: bool,
    pub has_alpha: bool,
    pub animated: bool,
    // EXIF / IPTC
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens_make: Option<String>,
    pub lens_model: Option<String>,
    pub iso: Option<u32>,
    pub aperture: Option<f64>,
    pub exposure_time: Option<f64>,
    pub focal_length: Option<f64>,
    pub focal_length_35mm: Option<f64>,
    pub exposure_bias: Option<f64>,
    pub exposure_program: Option<u32>,
    pub metering_mode: Option<u32>,
    pub flash: Option<u32>,
    pub white_balance: Option<u32>,
    pub color_space: Option<String>,
    pub software: Option<String>,
    pub orientation: u8,
    pub depth: Option<u32>,
    pub gps: Option<(f64, f64, Option<f64>)>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub copyright: Option<String>,
    pub keywords: Vec<String>,
    pub rating: Option<u8>,
    pub description: Option<String>,
}

impl ImageInfo {
    pub fn megapixels(&self) -> f64 {
        self.pixel_width as f64 * self.pixel_height as f64 / 1_000_000.0
    }

    pub fn print_size_cm(&self) -> Option<(f64, f64)> {
        let (dx, dy) = self.dpi?;
        if dx <= 0.0 || dy <= 0.0 {
            return None;
        }
        Some((
            self.pixel_width as f64 / dx * 2.54,
            self.pixel_height as f64 / dy * 2.54,
        ))
    }

    /// 按 35mm 全画幅（36×24mm）计算等效焦距。
    pub fn equivalent_35mm(&self) -> Option<f64> {
        if let Some(exif_eq) = self.focal_length_35mm {
            return Some(exif_eq);
        }
        let focal = self.focal_length?;
        let (w, h) = self.dpi?;
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let sensor_w_mm = self.pixel_width as f64 / w * 25.4;
        let sensor_h_mm = self.pixel_height as f64 / h * 25.4;
        if sensor_w_mm <= 0.0 || sensor_h_mm <= 0.0 {
            return None;
        }
        let crop = 36.0 / sensor_w_mm.max(sensor_h_mm * 1.5);
        Some(focal * crop)
    }

    /// 原始宽高比（不依赖标签文字），用于专业 EXIF 面板。
    pub fn aspect_ratio_value(&self) -> Option<f64> {
        if self.pixel_height == 0 {
            None
        } else {
            Some(self.pixel_width as f64 / self.pixel_height as f64)
        }
    }

    pub fn aspect_ratio_label(&self, lang: crate::config::Language) -> String {
        if self.pixel_height == 0 {
            return "-".into();
        }
        let gcd = gcd(self.pixel_width, self.pixel_height).max(1);
        let w = self.pixel_width / gcd;
        let h = self.pixel_height / gcd;
        let orientation = match (w.cmp(&h), lang) {
            (std::cmp::Ordering::Greater, crate::config::Language::SimplifiedChinese) => "横向",
            (std::cmp::Ordering::Less, crate::config::Language::SimplifiedChinese) => "纵向",
            (std::cmp::Ordering::Equal, crate::config::Language::SimplifiedChinese) => "方形",
            (std::cmp::Ordering::Greater, crate::config::Language::TraditionalChinese) => "橫向",
            (std::cmp::Ordering::Less, crate::config::Language::TraditionalChinese) => "縱向",
            (std::cmp::Ordering::Equal, crate::config::Language::TraditionalChinese) => "方形",
            (std::cmp::Ordering::Greater, crate::config::Language::English) => "Landscape",
            (std::cmp::Ordering::Less, crate::config::Language::English) => "Portrait",
            (std::cmp::Ordering::Equal, crate::config::Language::English) => "Square",
        };
        if w > 32 || h > 32 {
            let ratio = self.pixel_width as f64 / self.pixel_height as f64;
            format!("{ratio:.2}:1 ({orientation})")
        } else {
            format!("{w}:{h} ({orientation})")
        }
    }
}

/// 人类可读的文件大小。
pub fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= KB * KB * KB {
        format!("{:.2} GB", b / (KB * KB * KB))
    } else if b >= KB * KB {
        format!("{:.2} MB", b / (KB * KB))
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// 去掉小数末尾多余的零。
pub fn trim_number(v: f64, decimals: usize) -> String {
    if !v.is_finite() {
        return "-".into();
    }
    let mut s = format!("{v:.decimals$}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    if s == "-0" {
        s = "0".into();
    }
    s
}

/// 快门时间：小于 1 秒优先写成分数（如 1/250 s）。
pub fn format_exposure_time(t: f64) -> String {
    if !t.is_finite() || t <= 0.0 {
        return "-".into();
    }
    if t < 1.0 {
        let denom = (1.0 / t).round();
        if denom >= 1.0 && ((1.0 / denom) - t).abs() / t < 0.03 {
            return format!("1/{} s", denom as u64);
        }
        format!("{} s", trim_number(t, 3))
    } else if (t - t.round()).abs() < 0.01 {
        format!("{} s", t.round() as u64)
    } else {
        format!("{} s", trim_number(t, 1))
    }
}

pub fn format_aperture(f: f64) -> String {
    format!("f/{}", trim_number(f, 1))
}

pub fn format_focal_length(mm: f64) -> String {
    format!("{} mm", trim_number(mm, 1))
}

pub fn format_ev(v: f64) -> String {
    if v > 0.0 {
        format!("+{} EV", trim_number(v, 2))
    } else {
        format!("{} EV", trim_number(v, 2))
    }
}

/// 经纬度：度分秒 + 半球。
pub fn format_coord(v: f64, positive: &str, negative: &str) -> String {
    if !v.is_finite() {
        return "-".into();
    }
    let hemi = if v >= 0.0 { positive } else { negative };
    let a = v.abs();
    let deg = a.floor();
    let min_total = (a - deg) * 60.0;
    let min = min_total.floor();
    let sec = (min_total - min) * 60.0;
    format!("{deg:.0}°{min:02.0}′{sec:04.1}″{hemi}")
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equivalent_focal_uses_exif_value_first() {
        let info = ImageInfo {
            focal_length: Some(50.0),
            focal_length_35mm: Some(75.0),
            ..Default::default()
        };
        assert_eq!(info.equivalent_35mm(), Some(75.0));
    }

    #[test]
    fn formats_file_size_and_exposure() {
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(2048), "2.0 KB");
        assert_eq!(format_file_size(5 * 1024 * 1024), "5.00 MB");
        assert_eq!(format_exposure_time(1.0 / 250.0), "1/250 s");
        assert_eq!(format_exposure_time(2.0), "2 s");
        assert_eq!(format_aperture(1.8), "f/1.8");
        assert_eq!(format_ev(0.33), "+0.33 EV");
        assert_eq!(format_coord(-33.8688, "N", "S"), "33°52′07.7″S");
    }

    #[test]
    fn print_size_from_dpi() {
        let info = ImageInfo {
            pixel_width: 300,
            pixel_height: 200,
            dpi: Some((300.0, 300.0)),
            ..Default::default()
        };
        let (w, h) = info.print_size_cm().unwrap();
        assert!((w - 2.54).abs() < 1e-6);
        assert!((h - 1.693333).abs() < 1e-5);
    }
}
