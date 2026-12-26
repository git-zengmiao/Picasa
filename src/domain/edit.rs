//! 图像编辑的纯计算部分：裁剪比例预设、旋转/翻转、导出参数。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportFormat {
    #[default]
    Png,
    Jpg,
    Original,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CropPreset {
    #[default]
    Free,
    Square,
    Ratio2By3,
    Ratio3By2,
    Ratio4By3,
    Ratio16By9,
    Original,
}

impl CropPreset {
    pub fn ratio(self, original: (f64, f64)) -> Option<f64> {
        match self {
            Self::Free => None,
            Self::Square => Some(1.0),
            Self::Ratio2By3 => Some(2.0 / 3.0),
            Self::Ratio3By2 => Some(3.0 / 2.0),
            Self::Ratio4By3 => Some(4.0 / 3.0),
            Self::Ratio16By9 => Some(16.0 / 9.0),
            Self::Original => {
                if original.1 > 0.0 {
                    Some(original.0 / original.1)
                } else {
                    None
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct EditState {
    pub rotation_quarters: i8,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub crop: Option<CropRect>,
}

impl EditState {
    /// 逆时针旋转 90°（与「向左旋转」图标方向一致）。
    /// `rotation_quarters` 为正表示逆时针 90° 的倍数，`apply_edit` 中正角度即逆时针。
    pub fn rotate_left(&mut self) {
        self.rotation_quarters = (self.rotation_quarters + 1) % 4;
    }

    /// 顺时针旋转 90°（与「向右旋转」图标方向一致）。
    pub fn rotate_right(&mut self) {
        self.rotation_quarters = (self.rotation_quarters + 3) % 4;
    }

    pub fn is_identity(&self) -> bool {
        self.rotation_quarters == 0
            && !self.flip_horizontal
            && !self.flip_vertical
            && self.crop.is_none()
    }

    /// 经过旋转后的显示尺寸（像素）。
    pub fn output_size(&self, original: (u32, u32)) -> (u32, u32) {
        if self.rotation_quarters % 2 == 0 {
            original
        } else {
            (original.1, original.0)
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ExportOptions {
    pub format: ExportFormat,
    pub quality: f64,
    pub strip_metadata: bool,
    pub overwrite: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            format: ExportFormat::Png,
            quality: 0.92,
            strip_metadata: false,
            overwrite: false,
        }
    }
}

/// 将裁剪矩形限制在图片范围内并应用比例约束。
pub fn constrain_crop(rect: CropRect, bounds: (f64, f64), ratio: Option<f64>) -> CropRect {
    let (bw, bh) = bounds;
    let x = rect.x.clamp(0.0, bw.max(0.0));
    let y = rect.y.clamp(0.0, bh.max(0.0));
    let mut w = rect.width.clamp(1.0, bw - x);
    let mut h = rect.height.clamp(1.0, bh - y);
    if let Some(r) = ratio.filter(|r| *r > 0.0) {
        if w / h > r {
            w = h * r;
        } else {
            h = w / r;
        }
        w = w.min(bw - x);
        h = h.min(bh - y);
    }
    CropRect {
        x,
        y,
        width: w,
        height: h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotate_left_then_right_restores() {
        let mut e = EditState::default();
        e.rotate_left();
        assert_eq!(e.rotation_quarters, 1);
        e.rotate_right();
        assert!(e.is_identity());
    }

    #[test]
    fn crop_respects_square_ratio() {
        let c = constrain_crop(
            CropRect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 60.0,
            },
            (100.0, 100.0),
            Some(1.0),
        );
        assert!((c.width - c.height).abs() < 1e-9);
    }
}
