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

/// 裁剪选区调节柄：四角可同时调整宽高，四边可沿对应方向调整。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropGrip {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Top,
    Bottom,
    Left,
    Right,
}

impl CropGrip {
    pub const CORNERS: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    pub const EDGES: [Self; 4] = [Self::Top, Self::Bottom, Self::Left, Self::Right];

    /// 该柄的锚点：角柄为选区角点，边柄为对应边的中点（图片像素坐标）。
    pub fn corner(self, rect: CropRect) -> (f64, f64) {
        match self {
            Self::TopLeft => (rect.x, rect.y),
            Self::TopRight => (rect.x + rect.width, rect.y),
            Self::BottomLeft => (rect.x, rect.y + rect.height),
            Self::BottomRight => (rect.x + rect.width, rect.y + rect.height),
            Self::Top => (rect.x + rect.width / 2.0, rect.y),
            Self::Bottom => (rect.x + rect.width / 2.0, rect.y + rect.height),
            Self::Left => (rect.x, rect.y + rect.height / 2.0),
            Self::Right => (rect.x + rect.width, rect.y + rect.height / 2.0),
        }
    }
}

/// 裁剪模式下一次鼠标拖拽的状态。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CropDrag {
    /// 拖拽四角或四边调节柄：记录柄、起始选区，以及按下点相对锚点的像素偏移。
    Resize {
        grip: CropGrip,
        start: CropRect,
        grab_offset: (f64, f64),
    },
    /// 在选区内拖拽移动整个裁剪框。
    Move {
        start: CropRect,
        start_pointer: (f64, f64),
    },
    /// 拖拽图片平移视口（缩放超出窗口时用于把角点调节柄移入视野）。
    Pan { last_view: (f64, f64) },
}

/// 整图裁剪选区（图片像素坐标）。
pub fn full_crop_rect(image_px: (f64, f64)) -> CropRect {
    CropRect {
        x: 0.0,
        y: 0.0,
        width: image_px.0.max(1.0),
        height: image_px.1.max(1.0),
    }
}

/// 选区是否覆盖整张图片（允许亚像素误差）。
pub fn is_full_crop(rect: CropRect, image_px: (f64, f64)) -> bool {
    let eps = 0.6;
    rect.x <= eps
        && rect.y <= eps
        && (rect.width - rect.x) >= image_px.0 - eps
        && (rect.height - rect.y) >= image_px.1 - eps
}

/// 将图片像素坐标的选区映射为视图坐标（左上原点）。
pub fn crop_to_view(
    crop: CropRect,
    image_x: f64,
    image_y: f64,
    image_w: f64,
    image_h: f64,
    image_px: (f64, f64),
) -> CropRect {
    let sx = image_w / image_px.0.max(1.0);
    let sy = image_h / image_px.1.max(1.0);
    CropRect {
        x: image_x + crop.x * sx,
        y: image_y + crop.y * sy,
        width: crop.width * sx,
        height: crop.height * sy,
    }
}

/// 视图坐标（左上原点）转为图片像素坐标。
pub fn view_to_image(
    vx: f64,
    vy: f64,
    image_x: f64,
    image_y: f64,
    image_w: f64,
    image_h: f64,
    image_px: (f64, f64),
) -> (f64, f64) {
    let sx = image_w / image_px.0.max(1.0);
    let sy = image_h / image_px.1.max(1.0);
    ((vx - image_x) / sx.max(1e-6), (vy - image_y) / sy.max(1e-6))
}

/// 命中测试：四角优先（方形半径内取最近角点），其次落在四边条带内时取最近的边。
/// 角点用于同时调整宽高，边用于单方向调整。
pub fn grip_at(
    crop_view: CropRect,
    point: (f64, f64),
    corner_radius: f64,
    edge_radius: f64,
) -> Option<CropGrip> {
    let mut best: Option<(CropGrip, f64)> = None;
    for grip in CropGrip::CORNERS {
        let (cx, cy) = grip.corner(crop_view);
        let dx = (point.0 - cx).abs();
        let dy = (point.1 - cy).abs();
        if dx <= corner_radius && dy <= corner_radius {
            let d = dx * dx + dy * dy;
            if best.is_none_or(|(_, bd)| d < bd) {
                best = Some((grip, d));
            }
        }
    }
    if let Some((grip, _)) = best {
        return Some(grip);
    }
    let left = crop_view.x;
    let top = crop_view.y;
    let right = crop_view.x + crop_view.width;
    let bottom = crop_view.y + crop_view.height;
    let (px, py) = point;
    let candidates = [
        (CropGrip::Top, (py - top).abs(), px >= left && px <= right),
        (
            CropGrip::Bottom,
            (py - bottom).abs(),
            px >= left && px <= right,
        ),
        (CropGrip::Left, (px - left).abs(), py >= top && py <= bottom),
        (
            CropGrip::Right,
            (px - right).abs(),
            py >= top && py <= bottom,
        ),
    ];
    let mut edge: Option<(CropGrip, f64)> = None;
    for (grip, dist, within) in candidates {
        if within && dist <= edge_radius && edge.is_none_or(|(_, d)| dist < d) {
            edge = Some((grip, dist));
        }
    }
    edge.map(|(grip, _)| grip)
}

/// 拖拽调节柄后的新选区（角柄保持对角固定、边柄只动对应边，夹在图片内并满足最小尺寸）。
pub fn resize_crop(
    start: CropRect,
    grip: CropGrip,
    target: (f64, f64),
    image_px: (f64, f64),
    min_size_px: (f64, f64),
) -> CropRect {
    let (iw, ih) = (image_px.0.max(1.0), image_px.1.max(1.0));
    let min_w = min_size_px.0.clamp(1.0, iw);
    let min_h = min_size_px.1.clamp(1.0, ih);
    let left0 = start.x.clamp(0.0, iw);
    let top0 = start.y.clamp(0.0, ih);
    let right0 = (start.x + start.width).clamp(left0, iw);
    let bottom0 = (start.y + start.height).clamp(top0, ih);
    let mut left = left0;
    let mut right = right0;
    let mut top = top0;
    let mut bottom = bottom0;
    match grip {
        CropGrip::TopLeft => {
            left = target.0.clamp(0.0, (right0 - min_w).max(0.0));
            top = target.1.clamp(0.0, (bottom0 - min_h).max(0.0));
        }
        CropGrip::TopRight => {
            right = target.0.clamp((left0 + min_w).min(iw), iw);
            top = target.1.clamp(0.0, (bottom0 - min_h).max(0.0));
        }
        CropGrip::BottomLeft => {
            left = target.0.clamp(0.0, (right0 - min_w).max(0.0));
            bottom = target.1.clamp((top0 + min_h).min(ih), ih);
        }
        CropGrip::BottomRight => {
            right = target.0.clamp((left0 + min_w).min(iw), iw);
            bottom = target.1.clamp((top0 + min_h).min(ih), ih);
        }
        CropGrip::Top => {
            top = target.1.clamp(0.0, (bottom0 - min_h).max(0.0));
        }
        CropGrip::Bottom => {
            bottom = target.1.clamp((top0 + min_h).min(ih), ih);
        }
        CropGrip::Left => {
            left = target.0.clamp(0.0, (right0 - min_w).max(0.0));
        }
        CropGrip::Right => {
            right = target.0.clamp((left0 + min_w).min(iw), iw);
        }
    }
    CropRect {
        x: left,
        y: top,
        width: (right - left).max(1.0),
        height: (bottom - top).max(1.0),
    }
}

/// 拖拽移动选区（保持尺寸，夹在图片内）。
pub fn move_crop(rect: CropRect, delta: (f64, f64), image_px: (f64, f64)) -> CropRect {
    let max_x = (image_px.0 - rect.width).max(0.0);
    let max_y = (image_px.1 - rect.height).max(0.0);
    CropRect {
        x: (rect.x + delta.0).clamp(0.0, max_x),
        y: (rect.y + delta.1).clamp(0.0, max_y),
        width: rect.width.min(image_px.0.max(1.0)),
        height: rect.height.min(image_px.1.max(1.0)),
    }
}

/// 将选区对齐到整像素（图片左上原点），至少保留 1px 并夹在图片范围内。
pub fn snap_crop(rect: CropRect, image_px: (f64, f64)) -> CropRect {
    let iw = image_px.0.max(1.0).round();
    let ih = image_px.1.max(1.0).round();
    let left = rect.x.round().clamp(0.0, iw - 1.0);
    let top = rect.y.round().clamp(0.0, ih - 1.0);
    let right = (rect.x + rect.width).round().clamp(left + 1.0, iw);
    let bottom = (rect.y + rect.height).round().clamp(top + 1.0, ih);
    CropRect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

/// 将相对「当前显示图」的新选区合成为相对原图（旋转/翻转后）的裁剪矩形。
/// `existing` 为当前编辑状态里已有的裁剪；新选区坐标以已裁剪后的显示图为基准。
pub fn compose_crop(
    existing: Option<CropRect>,
    selection: CropRect,
    displayed_px: (f64, f64),
) -> CropRect {
    let sel = CropRect {
        x: selection.x.clamp(0.0, displayed_px.0),
        y: selection.y.clamp(0.0, displayed_px.1),
        width: selection.width.clamp(1.0, displayed_px.0.max(1.0)),
        height: selection.height.clamp(1.0, displayed_px.1.max(1.0)),
    };
    let Some(e) = existing else {
        return sel;
    };
    let x = (e.x + sel.x).clamp(e.x, (e.x + e.width - 1.0).max(e.x));
    let y = (e.y + sel.y).clamp(e.y, (e.y + e.height - 1.0).max(e.y));
    let width = sel.width.min(e.width).min(e.x + e.width - x).max(1.0);
    let height = sel.height.min(e.height).min(e.y + e.height - y).max(1.0);
    CropRect {
        x,
        y,
        width,
        height,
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

    #[test]
    fn crop_grip_resize_keeps_opposite_corner_and_min_size() {
        let img = (200.0, 100.0);
        let start = full_crop_rect(img);
        let r = resize_crop(start, CropGrip::TopLeft, (40.0, 20.0), img, (10.0, 10.0));
        assert_eq!((r.x, r.y), (40.0, 20.0));
        assert_eq!((r.x + r.width, r.y + r.height), (200.0, 100.0));

        // 拖过对角：保持最小尺寸且不翻转。
        let r = resize_crop(start, CropGrip::TopLeft, (500.0, 500.0), img, (10.0, 10.0));
        assert_eq!(r.width, 10.0);
        assert_eq!(r.height, 10.0);
        assert_eq!((r.x, r.y), (190.0, 90.0));

        let r = resize_crop(
            start,
            CropGrip::BottomRight,
            (150.0, 80.0),
            img,
            (10.0, 10.0),
        );
        assert_eq!((r.x, r.y, r.width, r.height), (0.0, 0.0, 150.0, 80.0));

        // 越界夹在图片内。
        let r = resize_crop(start, CropGrip::TopRight, (999.0, -20.0), img, (10.0, 10.0));
        assert_eq!((r.x, r.y, r.width, r.height), (0.0, 0.0, 200.0, 100.0));
    }

    #[test]
    fn crop_move_is_clamped_inside_image() {
        let r = CropRect {
            x: 10.0,
            y: 10.0,
            width: 50.0,
            height: 40.0,
        };
        let moved = move_crop(r, (300.0, -100.0), (200.0, 100.0));
        assert_eq!((moved.x, moved.y), (150.0, 0.0));
        assert_eq!((moved.width, moved.height), (50.0, 40.0));
    }

    #[test]
    fn crop_composition_offsets_existing_crop() {
        let existing = CropRect {
            x: 20.0,
            y: 30.0,
            width: 100.0,
            height: 80.0,
        };
        let sel = CropRect {
            x: 10.0,
            y: 5.0,
            width: 40.0,
            height: 30.0,
        };
        let out = compose_crop(Some(existing), sel, (100.0, 80.0));
        assert_eq!(
            (out.x, out.y, out.width, out.height),
            (30.0, 35.0, 40.0, 30.0)
        );
        let sel_full = full_crop_rect((100.0, 80.0));
        let out = compose_crop(Some(existing), sel_full, (100.0, 80.0));
        assert_eq!(out, existing);
    }

    #[test]
    fn crop_view_mapping_and_grip_hit() {
        // 图片像素 200x100 显示在视图 (50, 20) 大小 400x200（放大 2 倍）。
        let view = crop_to_view(
            CropRect {
                x: 10.0,
                y: 20.0,
                width: 50.0,
                height: 30.0,
            },
            50.0,
            20.0,
            400.0,
            200.0,
            (200.0, 100.0),
        );
        assert_eq!(
            (view.x, view.y, view.width, view.height),
            (70.0, 60.0, 100.0, 60.0)
        );
        assert_eq!(
            view_to_image(70.0, 60.0, 50.0, 20.0, 400.0, 200.0, (200.0, 100.0)),
            (10.0, 20.0)
        );
        assert_eq!(
            grip_at(view, (72.0, 58.0), 20.0, 8.0),
            Some(CropGrip::TopLeft)
        );
        assert_eq!(
            grip_at(view, (170.0, 122.0), 20.0, 8.0),
            Some(CropGrip::BottomRight)
        );
        assert_eq!(grip_at(view, (120.0, 90.0), 20.0, 8.0), None);
        // 边条带命中：靠近上边/右边（避开角点半径）。
        assert_eq!(grip_at(view, (120.0, 62.0), 20.0, 8.0), Some(CropGrip::Top));
        assert_eq!(
            grip_at(view, (168.0, 90.0), 20.0, 8.0),
            Some(CropGrip::Right)
        );
        assert!(is_full_crop(full_crop_rect((200.0, 100.0)), (200.0, 100.0)));
    }

    #[test]
    fn crop_edge_grips_resize_single_axis_and_respect_min_size() {
        let start = CropRect {
            x: 20.0,
            y: 30.0,
            width: 100.0,
            height: 80.0,
        };
        let img = (200.0, 150.0);
        let min = (10.0, 10.0);
        // 上边只改上边界。
        let r = resize_crop(start, CropGrip::Top, (999.0, 10.0), img, min);
        assert_eq!((r.x, r.y, r.width, r.height), (20.0, 10.0, 100.0, 100.0));
        // 右边只改右边界，并夹在图片内。
        let r = resize_crop(start, CropGrip::Right, (400.0, -20.0), img, min);
        assert_eq!((r.x, r.y, r.width, r.height), (20.0, 30.0, 180.0, 80.0));
        // 下边不能越过最小高度。
        let r = resize_crop(start, CropGrip::Bottom, (0.0, 0.0), img, min);
        assert_eq!((r.x, r.y, r.width, r.height), (20.0, 30.0, 100.0, 10.0));
        // 左边夹在图片左缘与最小宽度之间。
        let r = resize_crop(start, CropGrip::Left, (180.0, 0.0), img, min);
        assert_eq!((r.x, r.y, r.width, r.height), (110.0, 30.0, 10.0, 80.0));
    }

    #[test]
    fn snap_crop_rounds_to_pixels_and_stays_inside() {
        let img = (100.0, 80.0);
        let r = snap_crop(
            CropRect {
                x: 10.4,
                y: 20.6,
                width: 29.4,
                height: 40.3,
            },
            img,
        );
        assert_eq!((r.x, r.y, r.width, r.height), (10.0, 21.0, 30.0, 40.0));
        // 边界：贴边裁剪仍至少保留 1px，且不越出图片。
        let r = snap_crop(
            CropRect {
                x: 99.7,
                y: 79.9,
                width: 0.1,
                height: 0.1,
            },
            img,
        );
        assert_eq!((r.x, r.y, r.width, r.height), (99.0, 79.0, 1.0, 1.0));
    }
}
