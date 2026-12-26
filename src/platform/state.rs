//! 主线程运行时状态与核心业务逻辑（打开、翻页、缩放、编辑、贴图）。

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2_app_kit::NSWindow;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;

use crate::config::Preferences;
use crate::domain::cache::ImageCache;
use crate::domain::collection::{Collection, Filter, ImageEntry};
use crate::domain::edit::EditState;
use crate::domain::image_info::ColorTag;
use crate::domain::sort::SortKey;
use crate::domain::zoom::{LayoutResult, Rect, ZoomMode, compute_layout, zoom_around};
use crate::error::{PicasaError, Result};
use crate::platform::fs::FolderWatcher;
use crate::platform::imageio::{
    self, DecodedImage, SUPPORTED_EXTENSIONS, is_browsable_image, is_supported_image,
};

/// 放大后的视口高清补丁：从原图区域按当前屏幕像素渲染出的位图。
/// 坐标系按原图像素（左上原点），绘制时按当前布局映射回视图。
#[derive(Debug)]
pub struct ViewportPatch {
    pub image: CFRetained<CGImage>,
    /// 对应的原图像素区域（左上原点）：x, y, w, h
    pub source: (f64, f64, f64, f64),
}

/// 应用运行时状态，仅在主线程访问。
pub struct Runtime {
    pub prefs: Preferences,
    pub config_path: PathBuf,
    pub collection: Collection,
    pub decoded: Option<DecodedImage>,
    pub original: Option<CFRetained<CGImage>>,
    pub layout: LayoutResult,
    pub edit: EditState,
    pub cache: ImageCache,
    pub thumb_cache: ImageCache,
    pub window: Option<Retained<NSWindow>>,
    pub pins: Vec<Retained<objc2_app_kit::NSPanel>>,
    pub chrome_visible: bool,
    pub slideshow_active: bool,
    /// 幻灯片当前是否暂停（暂停时保持播放界面与 HUD，不自动翻页）。
    pub slideshow_paused: bool,
    /// 进入幻灯片时是否由本应用触发了全屏（退出播放时恢复）。
    pub slideshow_entered_fullscreen: bool,
    /// 进入幻灯片前的界面显隐状态（退出播放时恢复）。
    pub slideshow_saved_chrome: bool,
    /// 进入幻灯片前的缩放状态（临时覆盖、自由缩放比例）。
    pub slideshow_saved_zoom: Option<(Option<ZoomMode>, Option<f64>)>,
    pub scroll_mode: bool,
    /// 文件夹树的工作区根目录；从侧栏或对话框打开文件夹时更新。
    pub workspace_root: Option<PathBuf>,
    /// 画布在内容视图中的左侧偏移（等于侧栏宽度）。
    pub canvas_left: f64,
    pub hints_visible: bool,
    /// 操作提示当前不透明度（0 隐藏，1 完全显示）；静态不显示，交互后淡出。
    pub hints_alpha: f64,
    pub fs_changed: Arc<AtomicBool>,
    pub watcher: Option<FolderWatcher>,
    pub last_error: Option<String>,
    pub drag_start: Option<(f64, f64)>,
    /// 拖拽起始点是否落在图片上：落在图片上时拖拽用于平移图片，不移动窗口。
    pub drag_pan_image: bool,
    /// 本次按下后是否发生了实际拖动（用于区分“点击切换界面”与“拖拽平移”）。
    pub drag_moved: bool,
    /// 本次按下后的累计拖动距离（超过阈值才视为拖拽，过滤触控板点击抖动）。
    pub drag_distance: f64,
    pub drag_window_origin: Option<(f64, f64)>,
    pub crop_active: bool,
    pub crop_start: Option<(f64, f64)>,
    pub crop_preview: Option<crate::domain::edit::CropRect>,
    pub zoom_toggle_saved: Option<crate::domain::zoom::Rect>,
    pub frame_index: usize,
    pub needs_redraw: bool,
    /// 偏好写盘去抖状态：拖动滑块等连续操作不会每次都落盘。
    pub prefs_dirty: Cell<bool>,
    pub last_prefs_save: Cell<Option<Instant>>,
    /// 当前图片是否已请求过后台细节代理，避免重复派发。
    pub detail_requested: bool,
    /// 当前显示图像是否经过编辑（细节代理需从内存图像生成而非磁盘）。
    pub edited_since_load: bool,
    /// 细节代理请求代数：切换图片或编辑后递增，用于丢弃过期的后台结果。
    pub detail_generation: u64,
    /// 临时缩放形态覆盖（不写盘）；`None` 时采用 `prefs.zoom_mode`。
    /// 滚轮/捏合/双击缩放后进入 `Free`，菜单「适应窗口/实际大小」也可临时切换。
    pub zoom_override: Option<ZoomMode>,
    /// 自由缩放时每个图像像素占用的屏幕点数。
    pub free_zoom: Option<f64>,
    /// 超大图全分辨率解码位图（放大到原像素级别时延迟构建）。
    pub full_hd: Option<CFRetained<CGImage>>,
    pub full_hd_requested: bool,
    pub full_hd_failed: bool,
    /// 当前视口的高清补丁（原图区域，1:1 屏幕像素）。
    pub patch: Option<ViewportPatch>,
    pub patch_requested: bool,
    pub patch_failed: bool,
    /// 高清资源代数：切图/编辑后递增，用于丢弃过期的后台结果。
    pub hd_generation: u64,
}

pub type SharedRuntime = Rc<RefCell<Runtime>>;

impl Runtime {
    pub fn new(prefs: Preferences, config_path: PathBuf) -> Self {
        let cache_capacity = 16;
        let thumb_capacity = 256;
        let hints_visible = prefs.show_hints;
        Self {
            prefs,
            config_path,
            collection: Collection::default(),
            decoded: None,
            original: None,
            layout: LayoutResult {
                window: Rect::new(100.0, 100.0, 900.0, 640.0),
                image: Rect::new(0.0, 0.0, 900.0, 640.0),
                zoom: 1.0,
            },
            edit: EditState::default(),
            cache: ImageCache::new(cache_capacity),
            thumb_cache: ImageCache::new(thumb_capacity),
            window: None,
            pins: Vec::new(),
            chrome_visible: true,
            slideshow_active: false,
            slideshow_paused: false,
            slideshow_entered_fullscreen: false,
            slideshow_saved_chrome: true,
            slideshow_saved_zoom: None,
            scroll_mode: false,
            workspace_root: None,
            canvas_left: 0.0,
            hints_visible,
            hints_alpha: 0.0,
            fs_changed: Arc::new(AtomicBool::new(false)),
            watcher: None,
            last_error: None,
            drag_start: None,
            drag_pan_image: false,
            drag_moved: false,
            drag_distance: 0.0,
            drag_window_origin: None,
            crop_active: false,
            crop_start: None,
            crop_preview: None,
            zoom_toggle_saved: None,
            frame_index: 0,
            needs_redraw: true,
            prefs_dirty: Cell::new(false),
            last_prefs_save: Cell::new(None),
            detail_requested: false,
            edited_since_load: false,
            detail_generation: 0,
            zoom_override: None,
            free_zoom: None,
            full_hd: None,
            full_hd_requested: false,
            full_hd_failed: false,
            patch: None,
            patch_requested: false,
            patch_failed: false,
            hd_generation: 0,
        }
    }

    /// 丢弃高清层缓存并作废在途请求（切图或编辑时调用）。
    fn clear_hd(&mut self) {
        self.full_hd = None;
        self.full_hd_requested = false;
        self.full_hd_failed = false;
        self.patch = None;
        self.patch_requested = false;
        self.patch_failed = false;
        self.hd_generation = self.hd_generation.wrapping_add(1);
    }

    /// 新图片开始加载：清空临时缩放与高清层，回到偏好设置的缩放模式。
    pub fn reset_for_new_image(&mut self) {
        self.zoom_override = None;
        self.free_zoom = None;
        self.clear_hd();
    }

    pub fn filter_from_prefs(&self) -> Filter {
        Filter {
            extensions: self.prefs.format_filter.clone(),
            excluded_extensions: self.prefs.excluded_extensions.clone(),
            color_tag: self.prefs.color_tag_filter.map(ColorTag::from_code),
            untagged_only: false,
        }
    }

    /// 扫描目录生成图片集合；`recursive` 控制是否穿透子文件夹。
    pub fn scan_folder(&self, folder: &Path) -> Vec<ImageEntry> {
        let mut entries = Vec::new();
        let mut order = 0u32;
        let mut stack = vec![folder.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(read_dir) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut children: Vec<PathBuf> =
                read_dir.filter_map(|e| e.ok().map(|e| e.path())).collect();
            children.sort();
            for path in children {
                if path.is_dir() {
                    if self.prefs.recursive_subfolders {
                        stack.push(path);
                    }
                    continue;
                }
                if !is_browsable_image(&path) {
                    continue;
                }
                let meta = std::fs::metadata(&path).ok();
                let created = meta
                    .as_ref()
                    .and_then(|m| m.created().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs_f64());
                let modified = meta
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs_f64());
                let extension = path
                    .extension()
                    .map(|e| e.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let color_tag = imageio::read_color_tag(&path);
                order += 1;
                entries.push(ImageEntry {
                    path,
                    extension,
                    file_size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                    created,
                    modified,
                    taken: None,
                    color_tag,
                    finder_order: order,
                    pixel_size: None,
                });
            }
        }
        entries
    }

    /// 打开指定图片（同步解码，仅贴图等需要立即拿到图像的场景使用）。
    pub fn open_image(&mut self, path: &Path) -> Result<()> {
        self.open_image_meta(path)?;
        self.decode_current()
    }

    /// 只建立所在文件夹的连续浏览集合、不解码；解码由后台任务完成。
    pub fn open_image_meta(&mut self, path: &Path) -> Result<()> {
        if !is_supported_image(path) {
            return Err(PicasaError::UnsupportedFormat(
                path.extension()
                    .map(|e| e.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "未知".into()),
            ));
        }
        let folder = path.parent().map(Path::to_path_buf);
        let entries = match folder.as_deref() {
            Some(dir) => self.scan_folder(dir),
            None => Vec::new(),
        };
        self.collection = Collection::from_entries(
            folder.clone(),
            entries,
            self.prefs.sort_key,
            self.prefs.sort_ascending,
            self.prefs.loop_browsing,
            self.filter_from_prefs(),
        );
        if let Some(dir) = folder {
            self.prefs.push_recent_folder(dir.to_string_lossy());
        }
        self.prefs.push_recent_file(path.to_string_lossy());
        self.collection.jump_to(path);
        if self.collection.current_path().is_none() {
            // 被筛选条件排除时，直接插入当前图片
            self.collection.entries.insert(
                0,
                ImageEntry {
                    path: path.to_path_buf(),
                    extension: path
                        .extension()
                        .map(|e| e.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    file_size: std::fs::metadata(path).map(|m| m.len()).unwrap_or(0),
                    created: None,
                    modified: None,
                    taken: None,
                    color_tag: ColorTag::None,
                    finder_order: 0,
                    pixel_size: None,
                },
            );
            self.collection.index = 0;
        }
        self.edit = EditState::default();
        self.frame_index = 0;
        self.reset_for_new_image();
        self.save_prefs();
        Ok(())
    }

    /// 只扫描并切换到文件夹，不解码；解码由后台任务完成。
    /// 文件夹浏览始终从第一张可显示图片开始，并清除上一文件夹的解码结果。
    pub fn open_folder(&mut self, folder: &Path) {
        let entries = self.scan_folder(folder);
        self.collection = Collection::from_entries(
            Some(folder.to_path_buf()),
            entries,
            self.prefs.sort_key,
            self.prefs.sort_ascending,
            self.prefs.loop_browsing,
            self.filter_from_prefs(),
        );
        self.collection.index = 0;
        self.edit = EditState::default();
        self.frame_index = 0;
        self.decoded = None;
        self.original = None;
        self.reset_for_new_image();
        self.last_error = if self.collection.entries.is_empty() {
            Some("此文件夹中没有可显示的图片".into())
        } else {
            None
        };
        self.prefs.push_recent_folder(folder.to_string_lossy());
        self.save_prefs();
    }

    /// 底部缩略图栏是否显示（打开文件夹时自动开启 `show_bottom_thumbnails`）。
    pub fn bottom_bar_visible(&self) -> bool {
        self.prefs.show_bottom_thumbnails && !self.collection.entries.is_empty()
    }

    /// 右侧边栏是否显示：图片信息或标签任一开启，且已有已解码图片。
    pub fn info_panel_visible(&self) -> bool {
        (self.prefs.info_visible || self.prefs.tags_panel_visible) && self.decoded.is_some()
    }

    pub fn decode_current(&mut self) -> Result<()> {
        self.reset_for_new_image();
        let Some(path) = self.collection.current_path() else {
            self.decoded = None;
            self.last_error = Some("没有图片".into());
            self.needs_redraw = true;
            return Ok(());
        };
        let decoded = imageio::load_image(&path)?;
        self.original = Some(decoded.image.clone());
        self.decoded = Some(decoded);
        self.frame_index = 0;
        self.detail_requested = false;
        self.edited_since_load = false;
        self.detail_generation = self.detail_generation.wrapping_add(1);
        self.last_error = None;
        self.needs_redraw = true;
        Ok(())
    }

    /// 将当前编辑状态（旋转/翻转/裁剪）应用到原始图像。
    pub fn apply_edit_to_decoded(&mut self) -> Result<()> {
        let Some(original) = self.original.as_ref() else {
            return Ok(());
        };
        let edited = imageio::apply_edit(original, &self.edit)?;
        let (w, h) = imageio::image_size(&edited);
        let display = imageio::display_for_image(&edited);
        let detail_px = imageio::detail_proxy_max_pixel(w, h);
        if let Some(decoded) = self.decoded.as_mut() {
            decoded.display = display;
            decoded.detail = None;
            decoded.detail_px = detail_px;
            decoded.image = edited.clone();
            decoded.info.pixel_width = w as u32;
            decoded.info.pixel_height = h as u32;
        }
        self.edited_since_load = true;
        self.detail_requested = false;
        self.detail_generation = self.detail_generation.wrapping_add(1);
        self.clear_hd();
        self.needs_redraw = true;
        Ok(())
    }

    /// 标记偏好已变更；真正写盘由 `flush_prefs` 去抖执行。
    pub fn save_prefs(&self) {
        self.prefs_dirty.set(true);
        self.flush_prefs();
    }

    /// 距上次写盘至少 500ms 才真正落盘；由主线程定时器定期调用保证最终一致。
    pub fn flush_prefs(&self) {
        if !self.prefs_dirty.get() {
            return;
        }
        if let Some(last) = self.last_prefs_save.get()
            && last.elapsed() < Duration::from_millis(500)
        {
            return;
        }
        if let Err(e) = self.prefs.save(&self.config_path) {
            eprintln!("保存偏好设置失败：{e}");
        }
        self.prefs_dirty.set(false);
        self.last_prefs_save.set(Some(Instant::now()));
    }

    /// 退出前强制写盘，忽略去抖窗口。
    pub fn force_save_prefs(&self) {
        self.last_prefs_save.set(None);
        self.flush_prefs();
    }

    /// 为当前文件夹重建 FSEvents 监听。
    pub fn refresh_watcher(&mut self) {
        self.watcher = None;
        self.fs_changed
            .store(false, std::sync::atomic::Ordering::Release);
        if let Some(folder) = self.collection.folder.as_deref() {
            self.watcher = FolderWatcher::new(folder, self.fs_changed.clone());
        }
    }

    /// 删除当前图片（移到废纸篓），并刷新集合。
    pub fn delete_current(&mut self) -> Result<()> {
        let Some(path) = self.collection.current_path() else {
            return Ok(());
        };
        crate::platform::fs::trash_file(&path)?;
        let folder = self.collection.folder.clone();
        if let Some(dir) = folder.as_deref() {
            let entries = self.scan_folder(dir);
            self.collection = Collection::from_entries(
                folder,
                entries,
                self.prefs.sort_key,
                self.prefs.sort_ascending,
                self.prefs.loop_browsing,
                self.filter_from_prefs(),
            );
        } else {
            self.collection.remove_current();
        }
        self.edit = EditState::default();
        self.decode_current()
    }

    pub fn current_path(&self) -> Option<PathBuf> {
        self.collection.current_path()
    }

    pub fn next(&mut self) -> Result<()> {
        self.collection.next();
        self.decode_current()
    }

    pub fn previous(&mut self) -> Result<()> {
        self.collection.previous();
        self.decode_current()
    }

    pub fn first(&mut self) -> Result<()> {
        self.collection.first();
        self.decode_current()
    }

    pub fn last(&mut self) -> Result<()> {
        self.collection.last();
        self.decode_current()
    }

    pub fn random_page(&mut self) -> Result<()> {
        self.collection.random_page();
        self.decode_current()
    }

    /// 按当前缩放形态重新布局（窗口尺寸变化、切换图片或切换模式时调用）。
    ///
    /// - `window_rect`：视口尺寸（仅使用宽高，左上原点）
    /// - `screen_rect`：当前屏幕区域（保留参数以兼容调用方）
    /// - `backing`：屏幕缩放因子（Retina 为 2.0）；`actual_size` 按 1 图像像素 = 1 物理像素
    pub fn apply_layout(&mut self, window_rect: Rect, _screen_rect: Rect, backing: f64) {
        let backing = if backing > 0.0 { backing } else { 2.0 };
        // 画布只占「内容视图减去左侧栏、右侧信息面板与底部缩略图栏」的区域，
        // 图片在剩余区域内居中，不会被面板或缩略图遮挡。
        let mut window_rect = window_rect;
        // 幻灯片播放为沉浸式演示：隐藏左右栏/缩略图/工具栏，图片占满整个窗口。
        let slideshow = self.slideshow_active;
        let left = if !slideshow && self.prefs.sidebar_visible {
            crate::ui::sidebar::SIDEBAR_WIDTH
        } else {
            0.0
        };
        let right = if !slideshow && self.info_panel_visible() {
            crate::ui::info_panel::INFO_PANEL_WIDTH
        } else {
            0.0
        };
        self.canvas_left = left;
        window_rect.width = (window_rect.width - left - right).max(1.0);
        if !slideshow && self.bottom_bar_visible() {
            let bar_h = crate::ui::thumbnail_bar::bar_height(self.prefs.thumbnail_size);
            window_rect.height = (window_rect.height - bar_h).max(1.0);
        }
        let (iw, ih) = self
            .decoded
            .as_ref()
            .map(|d| (d.info.pixel_width as f64, d.info.pixel_height as f64))
            .unwrap_or((window_rect.width, window_rect.height));
        let points_per_pixel = 1.0 / backing;
        let active = if slideshow {
            ZoomMode::FitWindow
        } else {
            self.zoom_override.unwrap_or(self.prefs.zoom_mode)
        };
        let win = Rect::new(0.0, 0.0, window_rect.width, window_rect.height);
        let result = if !slideshow
            && active == ZoomMode::Free
            && let Some(s) = self.free_zoom
            && iw > 0.0
            && ih > 0.0
            && self.layout.image.width > 1.0
        {
            // 自由缩放：保持缩放比例与视野中心对应的图像位置
            let old = self.layout;
            let cx =
                ((old.window.width / 2.0 - old.image.x) / old.image.width.max(1.0)).clamp(0.0, 1.0);
            let cy = ((old.window.height / 2.0 - old.image.y) / old.image.height.max(1.0))
                .clamp(0.0, 1.0);
            let w = iw * s;
            let h = ih * s;
            LayoutResult {
                window: win,
                image: Rect::new(win.width / 2.0 - cx * w, win.height / 2.0 - cy * h, w, h),
                zoom: s,
            }
        } else {
            compute_layout(active, win, (iw, ih), points_per_pixel)
        };
        self.layout = result;
        self.clamp_pan();
        self.needs_redraw = true;
    }

    /// 限制图片位置：超出视口的维度可平移，但图片边缘不能脱离视口；
    /// 不超出视口的维度保持居中。
    pub fn clamp_pan(&mut self) {
        let (w, h) = (self.layout.window.width, self.layout.window.height);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let img = &mut self.layout.image;
        if img.width <= w {
            img.x = (w - img.width) / 2.0;
        } else {
            img.x = img.x.clamp(w - img.width, 0.0);
        }
        if img.height <= h {
            img.y = (h - img.height) / 2.0;
        } else {
            img.y = img.y.clamp(h - img.height, 0.0);
        }
    }

    /// 立即切换到指定缩放形态（临时覆盖，不写盘）。
    pub fn set_zoom_override(&mut self, mode: ZoomMode, backing: f64) {
        let Some(decoded) = self.decoded.as_ref() else {
            return;
        };
        let iw = decoded.info.pixel_width as f64;
        let ih = decoded.info.pixel_height as f64;
        if iw <= 0.0 || ih <= 0.0 {
            return;
        }
        let backing = if backing > 0.0 { backing } else { 2.0 };
        let win = self.layout.window;
        self.layout = compute_layout(
            mode,
            Rect::new(0.0, 0.0, win.width, win.height),
            (iw, ih),
            1.0 / backing,
        );
        self.zoom_override = Some(mode);
        self.free_zoom = None;
        self.clamp_pan();
        self.needs_redraw = true;
    }

    pub fn zoom_by(&mut self, factor: f64, anchor: (f64, f64)) {
        let iw = self
            .decoded
            .as_ref()
            .map(|d| d.info.pixel_width as f64)
            .unwrap_or(0.0);
        if iw <= 0.0 {
            return;
        }
        let img = zoom_around(self.layout.image, anchor, factor);
        self.free_zoom = Some(img.width / iw);
        self.layout.image = img;
        self.zoom_override = Some(ZoomMode::Free);
        self.clamp_pan();
        self.needs_redraw = true;
    }

    pub fn pan(&mut self, dx: f64, dy: f64) {
        let before = self.layout.image;
        self.layout.image.x += dx;
        self.layout.image.y += dy;
        self.clamp_pan();
        let after = self.layout.image;
        let moved = (after.x - before.x).abs() > 1e-6 || (after.y - before.y).abs() > 1e-6;
        if moved {
            // 平移生效后统一进入自由缩放形态：后续任何布局重算（面板开关、窗口尺寸变化等）
            // 都按当前比例与中心位置保持，不再按适配窗口/实际大小重新居中复位。
            if self.zoom_override != Some(ZoomMode::Free)
                && let Some(decoded) = self.decoded.as_ref()
            {
                let iw = decoded.info.pixel_width as f64;
                if iw > 0.0 && after.width > 1.0 {
                    self.free_zoom = Some(after.width / iw);
                    self.zoom_override = Some(ZoomMode::Free);
                }
            }
            self.needs_redraw = true;
        }
    }

    pub fn set_sort(&mut self, key: SortKey, ascending: bool) {
        self.prefs.sort_key = key;
        self.prefs.sort_ascending = ascending;
        self.collection.sort_key = key;
        self.collection.ascending = ascending;
        self.collection.apply_sort_and_filter();
        self.needs_redraw = true;
    }

    pub fn set_filter(&mut self, filter: Filter) {
        self.collection.filter = filter;
        self.collection.apply_sort_and_filter();
        self.needs_redraw = true;
    }

    pub fn preload_neighbors(&mut self) {
        let paths: Vec<PathBuf> = self
            .collection
            .entries
            .iter()
            .map(|e| e.path.clone())
            .collect();
        let targets = self.cache.preload_targets(&paths, self.collection.index, 2);
        for target in targets {
            if let Ok(decoded) = imageio::load_image(&target) {
                self.cache.insert(
                    target,
                    crate::domain::cache::CachedImage {
                        width: decoded.info.pixel_width,
                        height: decoded.info.pixel_height,
                        data: Vec::new(),
                        inserted: std::time::Instant::now(),
                    },
                );
            }
        }
    }

    pub fn supported_extensions() -> &'static [&'static str] {
        SUPPORTED_EXTENSIONS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn laid_out_runtime(window: Rect, image: Rect) -> Runtime {
        let mut rt = Runtime::new(
            Preferences::default(),
            PathBuf::from("/tmp/picasa-test.json"),
        );
        rt.layout = LayoutResult {
            window,
            image,
            zoom: 2.0,
        };
        rt
    }

    #[test]
    fn pan_moves_and_clamps_inside_viewport() {
        let mut rt = laid_out_runtime(
            Rect::new(0.0, 0.0, 400.0, 300.0),
            Rect::new(-100.0, -80.0, 800.0, 500.0),
        );
        rt.pan(30.0, -25.0);
        assert_eq!((rt.layout.image.x, rt.layout.image.y), (-70.0, -105.0));
        rt.pan(1000.0, 1000.0);
        assert_eq!((rt.layout.image.x, rt.layout.image.y), (0.0, 0.0));
        rt.pan(-2000.0, -2000.0);
        assert_eq!((rt.layout.image.x, rt.layout.image.y), (-400.0, -200.0));
    }

    #[test]
    fn pan_keeps_non_overflowing_axis_centered() {
        let mut rt = laid_out_runtime(
            Rect::new(0.0, 0.0, 400.0, 300.0),
            Rect::new(-100.0, 50.0, 800.0, 200.0),
        );
        rt.pan(30.0, 25.0);
        assert_eq!(rt.layout.image.x, -70.0);
        assert_eq!(rt.layout.image.y, 50.0);
    }
}
