//! 6 种图片缩放形态：
//!
//! - 不缩放（整图收进窗口）：等比适应窗口 / 拉伸适应窗口
//! - 缩放（锁定纵横比，超出窗口后可平移）：按窗口宽度适配 / 按窗口高度适配
//! - 实际大小（1 图像像素 = 1 屏幕物理像素）与自由比例缩放
//!
//! 坐标系采用视图左上角原点、单位为屏幕点；转为 Cocoa 左下原点在平台层完成。
//! `LayoutResult.zoom` 记录「每个图像像素占多少屏幕点」。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ZoomMode {
    /// 等比缩放到整个窗口：完整显示、不变形、不裁切。
    #[default]
    #[serde(
        alias = "WindowFixedImageFit",
        alias = "WindowAndImageFitScreen",
        alias = "WindowAndImageScaleToScreen",
        alias = "WindowFixedImageScaleToWindow",
        alias = "WindowScreenRegionFit",
        alias = "WindowAndImageFitFixedArea"
    )]
    FitWindow,
    /// 拉伸铺满整个窗口：不保持纵横比，铺满窗口、不裁切。
    #[serde(alias = "WindowFixedImageCover", alias = "WindowScreenRegionCover")]
    StretchWindow,
    /// 锁定纵横比，图片宽度恰好等于窗口宽度；高度超出时可上下平移。
    FitWidth,
    /// 锁定纵横比，图片高度恰好等于窗口高度；宽度超出时可左右平移。
    FitHeight,
    /// 实际大小：1 图像像素 = 1 屏幕物理像素。
    #[serde(alias = "WindowFixedImageActual", alias = "ImageActualWindowFit")]
    ActualSize,
    /// 自由比例缩放：保持当前缩放比例与视野中心（滚轮/捏合/双击缩放时进入）。
    Free,
}

impl ZoomMode {
    pub const ALL: [Self; 6] = [
        Self::FitWindow,
        Self::StretchWindow,
        Self::FitWidth,
        Self::FitHeight,
        Self::ActualSize,
        Self::Free,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::FitWindow => "等比适应窗口（完整显示）",
            Self::StretchWindow => "拉伸铺满窗口（不保持比例）",
            Self::FitWidth => "按窗口宽度适配（长图/竖图，可上下平移）",
            Self::FitHeight => "按窗口高度适配（宽图，可左右平移）",
            Self::ActualSize => "实际大小（100%，1 像素 = 1 屏幕像素）",
            Self::Free => "自由缩放（当前比例，可平移）",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width: width.max(1.0),
            height: height.max(1.0),
        }
    }

    pub fn clamp_inside(self, area: Rect) -> Rect {
        let width = self.width.min(area.width);
        let height = self.height.min(area.height);
        let x = self.x.clamp(area.x, area.x + area.width - width);
        let y = self.y.clamp(area.y, area.y + area.height - height);
        Rect::new(x, y, width, height)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutResult {
    /// 视口矩形（视图坐标，左上原点；用于布局与平移边界）
    pub window: Rect,
    /// 图片在视口中的显示矩形（视图坐标，左上原点）
    pub image: Rect,
    /// 每个图像像素占用的屏幕点数（= 显示尺寸 / 图像像素）
    pub zoom: f64,
}

/// 等比 contain 缩放（不裁切）。
pub fn contain_scale(
    image_w: f64,
    image_h: f64,
    box_w: f64,
    box_h: f64,
    allow_upscale: bool,
) -> f64 {
    if image_w <= 0.0 || image_h <= 0.0 {
        return 1.0;
    }
    let s = (box_w / image_w).min(box_h / image_h);
    if allow_upscale { s } else { s.min(1.0) }
}

fn centered_image(image_w: f64, image_h: f64, box_w: f64, box_h: f64, scale: f64) -> Rect {
    let w = image_w * scale;
    let h = image_h * scale;
    Rect::new((box_w - w) / 2.0, (box_h - h) / 2.0, w, h)
}

/// 按指定模式计算布局。
///
/// - `mode`：缩放形态；`Free` 由运行时按 `free_zoom` 处理，此处按 `FitWindow` 兜底
/// - `window`：视口矩形（视图坐标，左上原点，尺寸即窗口内容区）
/// - `image_px`：图片原始像素尺寸
/// - `points_per_pixel`：实际大小时每图像像素占用的屏幕点数（1 / 屏幕缩放因子）
pub fn compute_layout(
    mode: ZoomMode,
    window: Rect,
    image_px: (f64, f64),
    points_per_pixel: f64,
) -> LayoutResult {
    let (iw, ih) = (image_px.0.max(1.0), image_px.1.max(1.0));
    let win = Rect::new(0.0, 0.0, window.width, window.height);
    match mode {
        ZoomMode::FitWindow | ZoomMode::Free => {
            let s = (win.width / iw).min(win.height / ih);
            LayoutResult {
                window: win,
                image: centered_image(iw, ih, win.width, win.height, s),
                zoom: s,
            }
        }
        ZoomMode::StretchWindow => LayoutResult {
            window: win,
            image: Rect::new(0.0, 0.0, win.width, win.height),
            zoom: win.width / iw,
        },
        ZoomMode::FitWidth => {
            let s = win.width / iw;
            let h = ih * s;
            LayoutResult {
                window: win,
                image: Rect::new(0.0, (win.height - h) / 2.0, win.width, h),
                zoom: s,
            }
        }
        ZoomMode::FitHeight => {
            let s = win.height / ih;
            let w = iw * s;
            LayoutResult {
                window: win,
                image: Rect::new((win.width - w) / 2.0, 0.0, w, win.height),
                zoom: s,
            }
        }
        ZoomMode::ActualSize => {
            let s = points_per_pixel.max(1e-6);
            LayoutResult {
                window: win,
                image: centered_image(iw, ih, win.width, win.height, s),
                zoom: s,
            }
        }
    }
}

/// 交互式缩放：围绕指定锚点缩放，保持锚点下方的图像位置不变。
///
/// 宽高必须同时乘以同一个系数，否则某一维先触到上限时纵横比会被拉坏。
pub fn zoom_around(image: Rect, anchor: (f64, f64), factor: f64) -> Rect {
    const MIN_DIM: f64 = 16.0;
    const MAX_DIM: f64 = 131072.0;
    let iw = image.width.max(1.0);
    let ih = image.height.max(1.0);
    let lo = (MIN_DIM / iw).max(MIN_DIM / ih);
    let hi = (MAX_DIM / iw).min(MAX_DIM / ih);
    let f = if lo <= hi {
        factor.max(0.0).clamp(lo, hi)
    } else {
        factor.max(0.0)
    };
    let w = iw * f;
    let h = ih * f;
    let rx = (anchor.0 - image.x) / iw;
    let ry = (anchor.1 - image.y) / ih;
    Rect::new(anchor.0 - w * rx, anchor.1 - h * ry, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: Rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 1200.0,
        height: 800.0,
    };

    #[test]
    fn fit_window_shows_whole_image_by_ratio() {
        // 4:3 图片放进 3:2 窗口：高度贴合，左右留白
        let r = compute_layout(ZoomMode::FitWindow, VIEW, (4000.0, 3000.0), 0.5);
        assert!((r.image.height - 800.0).abs() < 1e-9);
        assert!((r.image.width - 800.0 * 4.0 / 3.0).abs() < 1e-9);
        assert!(r.image.x >= 0.0 && r.image.y >= 0.0);
        assert!(r.image.x + r.image.width <= 1200.0 + 1e-9);
    }

    #[test]
    fn fit_window_scales_up_small_images() {
        // 不缩放组 = 整图适配窗口，小图同样放大到窗口
        let r = compute_layout(ZoomMode::FitWindow, VIEW, (100.0, 100.0), 1.0);
        assert_eq!(r.image.width, 800.0);
        assert_eq!(r.zoom, 8.0);
    }

    #[test]
    fn stretch_window_fills_both_dimensions() {
        let r = compute_layout(ZoomMode::StretchWindow, VIEW, (4000.0, 3000.0), 0.5);
        assert_eq!(r.image, Rect::new(0.0, 0.0, 1200.0, 800.0));
    }

    #[test]
    fn fit_width_matches_width_and_centers_tall_image() {
        // 竖长图 1000x4000：宽度贴合 1200，高度 4800 超出窗口并可上下平移
        let r = compute_layout(ZoomMode::FitWidth, VIEW, (1000.0, 4000.0), 0.5);
        assert_eq!(r.image.width, 1200.0);
        assert_eq!(r.image.height, 4800.0);
        assert!(r.image.y < 0.0);
        assert!((r.image.y - (800.0 - 4800.0) / 2.0).abs() < 1e-9);
    }

    #[test]
    fn fit_height_matches_height_and_centers_wide_image() {
        // 宽图 4000x1000：高度贴合 800，宽度 3200 超出窗口并可左右平移
        let r = compute_layout(ZoomMode::FitHeight, VIEW, (4000.0, 1000.0), 0.5);
        assert_eq!(r.image.height, 800.0);
        assert_eq!(r.image.width, 3200.0);
        assert!((r.image.x - (1200.0 - 3200.0) / 2.0).abs() < 1e-9);
    }

    #[test]
    fn actual_size_maps_pixel_to_physical_pixel() {
        // Retina(2x)：1 图像像素 = 0.5 点，1000px 宽显示为 500pt = 1000 物理像素
        let r = compute_layout(ZoomMode::ActualSize, VIEW, (1000.0, 500.0), 0.5);
        assert_eq!(r.image.width, 500.0);
        assert_eq!(r.image.height, 250.0);
        assert_eq!(r.zoom, 0.5);
    }

    #[test]
    fn zoom_around_keeps_anchor_fixed() {
        let r = zoom_around(Rect::new(0.0, 0.0, 100.0, 100.0), (30.0, 40.0), 2.0);
        assert!((r.x - (-30.0)).abs() < 1e-9);
        assert!((r.y - (-40.0)).abs() < 1e-9);
        assert_eq!(r.width, 200.0);
    }

    #[test]
    fn zoom_around_never_distorts_at_size_limits() {
        // 放大到尺寸上限后继续放大：宽高仍保持 3:2
        let base = Rect::new(0.0, 0.0, 3000.0, 2000.0);
        let r = zoom_around(base, (1500.0, 1000.0), 1e6);
        assert!((r.width / r.height - 1.5).abs() < 1e-9);
        assert!(r.width <= 131072.0 + 1e-6 && r.height <= 131072.0 + 1e-6);
        assert!((r.width - 131072.0).abs() < 1e-6);
        // 缩小到尺寸下限：宽高仍保持 3:2
        let s = zoom_around(base, (0.0, 0.0), 1e-6);
        assert!((s.width / s.height - 1.5).abs() < 1e-9);
        assert!(s.width >= 16.0 - 1e-6 && s.height >= 16.0 - 1e-6);
    }
}
