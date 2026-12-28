//! 主线程运行时状态与核心业务逻辑（打开、翻页、缩放、编辑、贴图）。

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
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
use crate::domain::edit::{
    CropDrag, CropRect, EditState, compose_crop, full_crop_rect, is_full_crop, snap_crop,
};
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
    /// 每张图片的编辑状态（按路径保存，会话内非破坏性保留；切图返回后自动恢复）。
    pub edits: HashMap<PathBuf, EditState>,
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
    /// 是否处于裁剪编辑模式（模态：显示四角调节柄与取消/完成浮层）。
    pub crop_active: bool,
    /// 当前裁剪选区（以当前显示图的像素为坐标）。
    pub crop_rect: Option<CropRect>,
    /// 裁剪模式下正在进行的拖拽（调整角点 / 移动选区 / 平移图片）。
    pub crop_drag: Option<CropDrag>,
    /// 进入裁剪前的缩放状态与图片显示矩形，未做缩放/平移时取消可原样恢复。
    pub crop_saved_view: Option<(Option<ZoomMode>, Option<f64>, Rect)>,
    /// 裁剪期间是否发生过缩放或平移；取消时据此保留当前视野而不跳回进入前状态。
    pub crop_view_modified: bool,
    /// 画布顶部/底部为悬浮工具栏与裁剪浮动按钮预留的内边距（仅裁剪编辑时非零）。
    pub layout_top_inset: f64,
    pub layout_bottom_inset: f64,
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
    /// 「全屏浏览」临时沉浸态：隐藏侧栏、信息面板、缩略图栏与工具栏（不写盘）。
    pub immersive: bool,
    /// 当前 `decoded.image` 是懒裁剪子图，尚未在后台物化为独立位图。
    pub lazy_edited_image: bool,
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
    /// 当前集合是否已为全部条目补读过系统标签（按需加载，见 `ensure_color_tags`）。
    pub tags_loaded: bool,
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
            edits: HashMap::new(),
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
            crop_rect: None,
            crop_drag: None,
            crop_saved_view: None,
            crop_view_modified: false,
            layout_top_inset: 0.0,
            layout_bottom_inset: 0.0,
            zoom_toggle_saved: None,
            frame_index: 0,
            needs_redraw: true,
            prefs_dirty: Cell::new(false),
            last_prefs_save: Cell::new(None),
            detail_requested: false,
            edited_since_load: false,
            immersive: false,
            lazy_edited_image: false,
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
            tags_loaded: false,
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
        self.edited_since_load = false;
        self.lazy_edited_image = false;
        self.clear_crop_state();
        self.clear_hd();
    }

    /// 模态裁剪会话期间，当前图片的后台主图解码结果是否必须延后落地。
    ///
    /// 落地解码会调用 `reset_for_new_image()` → `clear_crop_state()`，把正在调整的
    /// 选区静默清掉并跳回预览界面；因此打开大图时在途的解码、以及目录变动触发的
    /// 重新解码，都不能在裁剪期间回填。
    pub fn crop_blocks_decode(&self, path: &Path) -> bool {
        self.crop_active && self.collection.current_path().as_deref() == Some(path)
    }

    /// 丢弃裁剪会话但保留编辑状态（切图、外部重载等场景）。
    pub fn clear_crop_state(&mut self) {
        self.crop_active = false;
        self.crop_rect = None;
        self.crop_drag = None;
        self.crop_saved_view = None;
        self.crop_view_modified = false;
    }

    /// 进入裁剪模式：选区初始为整张当前显示图，并记录进入前的缩放视野。
    pub fn begin_crop(&mut self) -> bool {
        let Some(decoded) = self.decoded.as_ref() else {
            return false;
        };
        if self.crop_active {
            return true;
        }
        let iw = decoded.info.pixel_width as f64;
        let ih = decoded.info.pixel_height as f64;
        if iw <= 0.0 || ih <= 0.0 {
            return false;
        }
        self.crop_active = true;
        self.crop_rect = Some(full_crop_rect((iw, ih)));
        self.crop_drag = None;
        self.crop_view_modified = false;
        self.crop_saved_view = Some((self.zoom_override, self.free_zoom, self.layout.image));
        self.needs_redraw = true;
        true
    }

    /// 取消裁剪：放弃选区。裁剪期间做过缩放/平移时保留当前视野（由随后的布局
    /// 按自由缩放延续缩放比例与视野中心，不跳回进入裁剪前）；否则恢复进入前状态。
    /// 返回需要恢复的显示矩形（仅未修改且自由缩放时由调用方在重新布局后写回）。
    pub fn cancel_crop(&mut self) -> Option<Rect> {
        let saved = self.crop_saved_view.take();
        let modified = self.crop_view_modified;
        self.crop_active = false;
        self.crop_rect = None;
        self.crop_drag = None;
        self.crop_view_modified = false;
        self.needs_redraw = true;
        if modified && self.zoom_override == Some(ZoomMode::Free) {
            return None;
        }
        let (mode, free, image_rect) = saved?;
        self.zoom_override = mode;
        self.free_zoom = free;
        let free_active = self.zoom_override == Some(ZoomMode::Free)
            || (self.zoom_override.is_none() && self.prefs.zoom_mode == ZoomMode::Free);
        if free_active { Some(image_rect) } else { None }
    }

    /// 完成裁剪：将选区合成进当前编辑状态并应用；选区未变化时直接退出裁剪模式。
    pub fn finish_crop(&mut self, backing: f64) -> Result<bool> {
        if !self.crop_active {
            return Ok(false);
        }
        let Some(selection) = self.crop_rect else {
            self.clear_crop_state();
            return Ok(false);
        };
        let Some(decoded) = self.decoded.as_ref() else {
            self.clear_crop_state();
            return Ok(false);
        };
        let image_px = (
            decoded.info.pixel_width as f64,
            decoded.info.pixel_height as f64,
        );
        let mut applied = false;
        if image_px.0 > 0.0 && image_px.1 > 0.0 {
            // 选区对齐到整像素后再与已有裁剪合成，保证每次应用的结果与界面选区逐像素一致。
            let selection = snap_crop(selection, image_px);
            if !is_full_crop(selection, image_px) {
                let new_crop = compose_crop(self.edit.crop, selection, image_px);
                let previous = self.edit.crop;
                self.edit.crop = Some(new_crop);
                if let Err(e) = self.apply_crop_to_decoded(selection) {
                    self.edit.crop = previous;
                    return Err(e);
                }
                applied = true;
            }
        }
        self.clear_crop_state();
        self.set_zoom_override(ZoomMode::FitWindow, backing);
        if applied {
            self.remember_edit();
        }
        Ok(applied)
    }

    /// 记录当前图片的编辑状态（非破坏性）：切到其他图片后再次返回时恢复。
    /// 若编辑已全部撤销（恒等状态），则从记录中移除。
    pub fn remember_edit(&mut self) {
        let Some(path) = self.collection.current_path() else {
            return;
        };
        if self.edit.is_identity() {
            self.edits.remove(&path);
        } else {
            self.edits.insert(path, self.edit);
        }
    }

    /// 取回当前图片保存过的编辑状态并应用到已解码图像。
    /// 解码完成或切回已编辑图片时调用；无记录时回到恒等编辑状态。
    pub fn restore_saved_edit(&mut self) -> Result<()> {
        let Some(path) = self.collection.current_path() else {
            return Ok(());
        };
        let saved = self.edits.get(&path).copied().unwrap_or_default();
        self.edit = saved;
        if saved.is_identity() {
            return Ok(());
        }
        if let Err(e) = self.apply_edit_to_decoded() {
            self.edit = EditState::default();
            return Err(e);
        }
        Ok(())
    }

    /// 只在排序/筛选真正依赖标签时，才为整个集合补读系统标签。
    ///
    /// 实测 `read_color_tag` 约 58µs/文件（`NSURL resourceValuesForKeys`）；穿透子文件夹
    /// 后动辄数万张图，普通按名称/日期浏览不需要为此阻塞主线程。标签由解码结果
    /// 回填当前项（`sync_current_tag_from_decoded`），所以面板与「点击已选标签取消」
    /// 仍然准确。
    /// 返回本次是否真的补读了标签（调用方据此决定是否重排）。
    pub fn ensure_color_tags(&mut self) -> bool {
        if self.tags_loaded {
            return false;
        }
        let needs_tags = self.collection.filter.color_tag.is_some()
            || self.collection.filter.untagged_only
            || self.collection.sort_key == SortKey::ColorTag;
        if !needs_tags {
            return false;
        }
        for entry in &mut self.collection.entries {
            entry.color_tag = imageio::read_color_tag(&entry.path);
        }
        self.tags_loaded = true;
        true
    }

    /// 重建集合：标签必须在 `from_entries` 之前补读，因为构造时的 `retain` 会用标签
    /// 做筛选，事后再补就已经被过滤空了。
    pub fn rebuild_collection(&mut self, folder: Option<PathBuf>, mut entries: Vec<ImageEntry>) {
        let filter = self.filter_from_prefs();
        let needs_tags = filter.color_tag.is_some()
            || filter.untagged_only
            || self.prefs.sort_key == SortKey::ColorTag;
        if needs_tags {
            for entry in &mut entries {
                entry.color_tag = imageio::read_color_tag(&entry.path);
            }
        }
        self.tags_loaded = needs_tags;
        self.collection = Collection::from_entries(
            folder,
            entries,
            self.prefs.sort_key,
            self.prefs.sort_ascending,
            self.prefs.loop_browsing,
            filter,
        );
    }

    /// 后台解码结果里带有真实系统标签，回填到当前集合项（O(1)）。
    pub fn sync_current_tag_from_decoded(&mut self) {
        let Some(decoded) = self.decoded.as_ref() else {
            return;
        };
        let tag = decoded.info.color_tag;
        let path = decoded.info.path.clone();
        if let Some(entry) = self.collection.entries.get_mut(self.collection.index)
            && entry.path == path
        {
            entry.color_tag = tag;
        }
    }

    /// 把偏好中的格式/标签过滤同步到当前集合并重新排序过滤。
    /// 当前图被过滤掉时 `Collection::apply_sort_and_filter` 会自动选到新的当前图。
    pub fn apply_filter_from_prefs(&mut self) {
        self.collection.filter = self.filter_from_prefs();
        self.ensure_color_tags();
        self.collection.apply_sort_and_filter();
        self.needs_redraw = true;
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
    ///
    /// 每文件只做一次 `metadata`（尺寸/时间），目录判定用 readdir 自带的 `file_type`
    /// 而非再发一次 stat；系统标签不在扫描时逐文件读取，见 `ensure_color_tags`。
    pub fn scan_folder(&self, folder: &Path) -> Vec<ImageEntry> {
        let mut entries = Vec::new();
        let mut order = 0u32;
        let mut stack = vec![folder.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(read_dir) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut children: Vec<(PathBuf, std::fs::FileType)> = read_dir
                .filter_map(|e| {
                    let e = e.ok()?;
                    Some((e.path(), e.file_type().ok()?))
                })
                .collect();
            children.sort_by(|a, b| a.0.cmp(&b.0));
            for (path, kind) in children {
                // 保持与旧版 path.is_dir() 一致：符号链接指向目录时仍然穿透。
                if kind.is_dir() || (kind.is_symlink() && path.is_dir()) {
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
                order += 1;
                entries.push(ImageEntry {
                    path,
                    extension,
                    file_size: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                    created,
                    modified,
                    taken: None,
                    color_tag: ColorTag::None,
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
        self.rebuild_collection(folder.clone(), entries);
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
        self.rebuild_collection(Some(folder.to_path_buf()), entries);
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
        self.sync_current_tag_from_decoded();
        self.frame_index = 0;
        self.detail_requested = false;
        self.edited_since_load = false;
        self.detail_generation = self.detail_generation.wrapping_add(1);
        self.last_error = None;
        self.restore_saved_edit()?;
        self.needs_redraw = true;
        Ok(())
    }

    /// 替换当前解码结果但保留视图缩放/平移（切换 HDR 模式时调用）。
    pub fn replace_decoded_keep_view(&mut self, decoded: imageio::DecodedImage) {
        self.original = Some(decoded.image.clone());
        self.decoded = Some(decoded);
        self.sync_current_tag_from_decoded();
        self.detail_requested = false;
        self.detail_generation = self.detail_generation.wrapping_add(1);
        self.clear_hd();
        self.edited_since_load = false;
        self.last_error = None;
        if let Err(e) = self.restore_saved_edit() {
            self.last_error = Some(e.to_string());
        }
        self.needs_redraw = true;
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
        self.lazy_edited_image = false;
        self.detail_requested = false;
        self.detail_generation = self.detail_generation.wrapping_add(1);
        self.clear_hd();
        self.needs_redraw = true;
        Ok(())
    }

    /// 仅裁剪当前已解码/已编辑的图像：全分辨率层用懒子图（瞬间完成），
    /// 显示代理直接从现有显示代理裁剪，避免在「完成」时重新渲染整张超大图。
    fn apply_crop_to_decoded(&mut self, selection: CropRect) -> Result<()> {
        let Some(decoded) = self.decoded.as_mut() else {
            return Ok(());
        };
        let old_w = decoded.info.pixel_width as f64;
        let old_h = decoded.info.pixel_height as f64;
        if old_w <= 0.0 || old_h <= 0.0 {
            return Ok(());
        }
        let x = selection.x.round().clamp(0.0, (old_w - 1.0).max(0.0));
        let y = selection.y.round().clamp(0.0, (old_h - 1.0).max(0.0));
        let w = selection.width.round().clamp(1.0, (old_w - x).max(1.0));
        let h = selection.height.round().clamp(1.0, (old_h - y).max(1.0));
        let full_crop = imageio::crop_subimage(&decoded.image, x, y, w, h)
            .ok_or_else(|| PicasaError::Edit("裁剪图像失败".into()))?;
        let (dw, dh) = imageio::image_size(&decoded.display);
        let sx = dw as f64 / old_w;
        let sy = dh as f64 / old_h;
        let dx = (x * sx).round().clamp(0.0, dw.saturating_sub(1) as f64);
        let dy = (y * sy).round().clamp(0.0, dh.saturating_sub(1) as f64);
        let cw = (w * sx).round().clamp(1.0, (dw as f64 - dx).max(1.0));
        let ch = (h * sy).round().clamp(1.0, (dh as f64 - dy).max(1.0));
        let display_crop = imageio::crop_subimage(&decoded.display, dx, dy, cw, ch)
            .unwrap_or_else(|| decoded.display.clone());
        let new_w = w.round().max(1.0) as usize;
        let new_h = h.round().max(1.0) as usize;
        decoded.image = full_crop;
        decoded.display = display_crop;
        decoded.detail = None;
        decoded.detail_px = imageio::detail_proxy_max_pixel(new_w, new_h);
        decoded.info.pixel_width = new_w as u32;
        decoded.info.pixel_height = new_h as u32;
        self.edited_since_load = true;
        self.lazy_edited_image = true;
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
        self.edits.remove(&path);
        let folder = self.collection.folder.clone();
        if let Some(dir) = folder.as_deref() {
            let entries = self.scan_folder(dir);
            self.rebuild_collection(folder, entries);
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

    /// 按「随机翻页」偏好切换集合中的当前项（不触发解码，由调用方统一调度）。
    pub fn step_collection(&mut self, forward: bool) {
        if self.prefs.random_page {
            self.collection.random_page();
        } else if forward {
            self.collection.next();
        } else {
            self.collection.previous();
        }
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
        // 裁剪编辑期间隐藏左右面板与缩略图栏，让图片与四角调节柄占据完整画布。
        let crop_focus = self.crop_active;
        let immersive = self.immersive;
        let left = if !slideshow && !crop_focus && !immersive && self.prefs.sidebar_visible {
            crate::ui::sidebar::SIDEBAR_WIDTH
        } else {
            0.0
        };
        let right = if !slideshow && !crop_focus && !immersive && self.info_panel_visible() {
            crate::ui::info_panel::INFO_PANEL_WIDTH
        } else {
            0.0
        };
        self.canvas_left = left;
        window_rect.width = (window_rect.width - left - right).max(1.0);
        if !slideshow && !crop_focus && !immersive && self.bottom_bar_visible() {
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
        // 裁剪编辑时顶部留给悬浮工具栏、底部留给「取消 / 完成」浮动按钮，
        // 保证图片四角调节柄始终位于可点击区域、不被浮层遮挡。
        let (top_inset, bottom_inset) = if crop_focus {
            let top = if self.chrome_visible && self.prefs.show_toolbar {
                crate::ui::toolbar::TOOLBAR_HEIGHT + crate::ui::toolbar::TOOLBAR_MARGIN * 2.0 + 6.0
            } else {
                12.0
            };
            (top, 86.0)
        } else {
            (0.0, 0.0)
        };
        let old_top = self.layout_top_inset;
        let old_bottom = self.layout_bottom_inset;
        let full_window = Rect::new(0.0, 0.0, window_rect.width, window_rect.height);
        let avail_h = (window_rect.height - top_inset - bottom_inset).max(1.0);
        let avail_window = Rect::new(0.0, 0.0, window_rect.width, avail_h);
        let mut result = if !slideshow
            && active == ZoomMode::Free
            && let Some(s) = self.free_zoom
            && iw > 0.0
            && ih > 0.0
            && self.layout.image.width > 1.0
        {
            // 自由缩放：保持缩放比例与视野中心对应的图像位置
            let old = self.layout;
            let old_avail_h = (old.window.height - old_top - old_bottom).max(1.0);
            let old_center_y = old_top + old_avail_h / 2.0;
            let cx =
                ((old.window.width / 2.0 - old.image.x) / old.image.width.max(1.0)).clamp(0.0, 1.0);
            let cy = ((old_center_y - old.image.y) / old.image.height.max(1.0)).clamp(0.0, 1.0);
            let w = iw * s;
            let h = ih * s;
            LayoutResult {
                window: full_window,
                image: Rect::new(
                    full_window.width / 2.0 - cx * w,
                    top_inset + avail_h / 2.0 - cy * h,
                    w,
                    h,
                ),
                zoom: s,
            }
        } else {
            let r = compute_layout(active, avail_window, (iw, ih), points_per_pixel);
            LayoutResult {
                window: full_window,
                image: Rect::new(
                    r.image.x,
                    r.image.y + top_inset,
                    r.image.width,
                    r.image.height,
                ),
                zoom: r.zoom,
            }
        };
        result.window = full_window;
        self.layout_top_inset = top_inset;
        self.layout_bottom_inset = bottom_inset;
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
        let top = self.layout_top_inset.clamp(0.0, (h - 1.0).max(0.0));
        let bottom = self
            .layout_bottom_inset
            .clamp(0.0, (h - top - 1.0).max(0.0));
        let avail_h = (h - top - bottom).max(1.0);
        let img = &mut self.layout.image;
        if img.width <= w {
            img.x = (w - img.width) / 2.0;
        } else {
            img.x = img.x.clamp(w - img.width, 0.0);
        }
        if img.height <= avail_h {
            img.y = top + (avail_h - img.height) / 2.0;
        } else {
            img.y = img.y.clamp(h - bottom - img.height, top);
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
        let top = self.layout_top_inset;
        let bottom = self.layout_bottom_inset;
        let avail_h = (win.height - top - bottom).max(1.0);
        let r = compute_layout(
            mode,
            Rect::new(0.0, 0.0, win.width, avail_h),
            (iw, ih),
            1.0 / backing,
        );
        self.layout = LayoutResult {
            window: win,
            image: Rect::new(r.image.x, r.image.y + top, r.image.width, r.image.height),
            zoom: r.zoom,
        };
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
        let before = self.layout.image;
        let img = zoom_around(self.layout.image, anchor, factor);
        self.free_zoom = Some(img.width / iw);
        self.layout.image = img;
        self.zoom_override = Some(ZoomMode::Free);
        self.clamp_pan();
        if self.crop_active
            && ((self.layout.image.width - before.width).abs() > 1e-6
                || (self.layout.image.x - before.x).abs() > 1e-6
                || (self.layout.image.y - before.y).abs() > 1e-6)
        {
            self.crop_view_modified = true;
        }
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
            if self.crop_active {
                self.crop_view_modified = true;
            }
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
        self.ensure_color_tags();
        self.collection.apply_sort_and_filter();
        self.needs_redraw = true;
    }

    pub fn set_filter(&mut self, filter: Filter) {
        self.collection.filter = filter;
        self.ensure_color_tags();
        self.collection.apply_sort_and_filter();
        self.needs_redraw = true;
    }

    pub fn preload_neighbors(&mut self) {
        // 只克隆当前索引附近的路径，避免大集合下预加载先复制整份清单。
        let index = self.collection.index;
        let start = index.saturating_sub(2);
        let end = (index + 3).min(self.collection.entries.len());
        let paths: Vec<PathBuf> = self.collection.entries[start..end]
            .iter()
            .map(|e| e.path.clone())
            .collect();
        let targets = self.cache.preload_targets(&paths, 0, paths.len());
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

    #[test]
    fn finish_crop_uses_lazy_subimage_and_keeps_pixels() {
        use crate::domain::image_info::ImageInfo;
        use objc2_core_graphics::{
            CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext,
            CGImageAlphaInfo, CGInterpolationQuality,
        };
        let space = CGColorSpace::new_device_rgb().expect("rgb");
        let ctx = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                4,
                4,
                8,
                16,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("ctx");
        unsafe {
            // 左半绿色、右半蓝色。
            CGContext::set_rgb_fill_color(Some(&ctx), 0.0, 1.0, 0.0, 1.0);
            CGContext::fill_rect(
                Some(&ctx),
                objc2_core_foundation::CGRect::new(
                    objc2_core_foundation::CGPoint::new(0.0, 0.0),
                    objc2_core_foundation::CGSize::new(2.0, 4.0),
                ),
            );
            CGContext::set_rgb_fill_color(Some(&ctx), 0.0, 0.0, 1.0, 1.0);
            CGContext::fill_rect(
                Some(&ctx),
                objc2_core_foundation::CGRect::new(
                    objc2_core_foundation::CGPoint::new(2.0, 0.0),
                    objc2_core_foundation::CGSize::new(2.0, 4.0),
                ),
            );
        }
        let img = unsafe { CGBitmapContextCreateImage(Some(&ctx)) }.expect("img");
        let mut rt = laid_out_runtime(
            Rect::new(0.0, 0.0, 400.0, 300.0),
            Rect::new(0.0, 0.0, 400.0, 300.0),
        );
        rt.decoded = Some(DecodedImage {
            image: img.clone(),
            display: img.clone(),
            detail: None,
            detail_px: None,
            info: ImageInfo {
                pixel_width: 4,
                pixel_height: 4,
                ..Default::default()
            },
            frame_count: 1,
            animated: false,
        });
        rt.crop_active = true;
        rt.crop_rect = Some(CropRect {
            x: 2.0,
            y: 1.0,
            width: 2.0,
            height: 2.0,
        });
        let applied = rt.finish_crop(2.0).expect("finish crop");
        assert!(applied);
        assert_eq!(
            rt.edit.crop,
            Some(CropRect {
                x: 2.0,
                y: 1.0,
                width: 2.0,
                height: 2.0
            })
        );
        assert!(rt.lazy_edited_image);
        let decoded = rt.decoded.as_ref().expect("decoded");
        assert_eq!(
            (decoded.info.pixel_width, decoded.info.pixel_height),
            (2, 2)
        );
        assert_eq!(imageio::image_size(&decoded.display), (2, 2));
        // 校验懒裁剪结果确实是右侧蓝色区域。
        let check = unsafe {
            CGBitmapContextCreate(
                std::ptr::null_mut(),
                2,
                2,
                8,
                8,
                Some(&space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }
        .expect("check");
        unsafe {
            CGContext::set_interpolation_quality(Some(&check), CGInterpolationQuality::None);
            CGContext::draw_image(
                Some(&check),
                objc2_core_foundation::CGRect::new(
                    objc2_core_foundation::CGPoint::new(0.0, 0.0),
                    objc2_core_foundation::CGSize::new(2.0, 2.0),
                ),
                Some(&decoded.image),
            );
        }
        let data =
            unsafe { objc2_core_graphics::CGBitmapContextGetData(Some(&check)) } as *const u8;
        let px = unsafe { std::slice::from_raw_parts(data, 16) };
        assert!(
            px[0] < 40 && px[2] > 200,
            "cropped pixels should be blue: {px:?}"
        );
    }

    #[test]
    fn cancel_crop_restores_saved_view_when_unmodified() {
        let mut rt = laid_out_runtime(
            Rect::new(0.0, 0.0, 400.0, 300.0),
            Rect::new(40.0, 20.0, 320.0, 240.0),
        );
        rt.crop_active = true;
        rt.crop_saved_view = Some((
            Some(ZoomMode::Free),
            Some(0.7),
            Rect::new(10.0, 12.0, 280.0, 196.0),
        ));
        rt.crop_view_modified = false;
        let restored = rt.cancel_crop();
        assert_eq!(restored, Some(Rect::new(10.0, 12.0, 280.0, 196.0)));
        assert_eq!(rt.zoom_override, Some(ZoomMode::Free));
        assert_eq!(rt.free_zoom, Some(0.7));
    }

    #[test]
    fn cancel_crop_keeps_view_after_zoom_or_pan() {
        let mut rt = laid_out_runtime(
            Rect::new(0.0, 0.0, 400.0, 300.0),
            Rect::new(40.0, 20.0, 320.0, 240.0),
        );
        rt.crop_active = true;
        rt.crop_saved_view = Some((
            Some(ZoomMode::FitWindow),
            None,
            Rect::new(40.0, 20.0, 320.0, 240.0),
        ));
        rt.crop_view_modified = true;
        rt.zoom_override = Some(ZoomMode::Free);
        rt.free_zoom = Some(2.0);
        let restored = rt.cancel_crop();
        assert_eq!(restored, None);
        assert_eq!(rt.zoom_override, Some(ZoomMode::Free));
        assert_eq!(rt.free_zoom, Some(2.0));
        assert!(!rt.crop_view_modified);
    }

    fn runtime_with_two_images() -> (Runtime, PathBuf, PathBuf) {
        let mut rt = laid_out_runtime(
            Rect::new(0.0, 0.0, 400.0, 300.0),
            Rect::new(40.0, 20.0, 320.0, 240.0),
        );
        let current = PathBuf::from("/tmp/picasa-test/a.jpg");
        let other = PathBuf::from("/tmp/picasa-test/b.jpg");
        let entry = |path: &Path| ImageEntry {
            path: path.to_path_buf(),
            extension: "jpg".to_owned(),
            file_size: 0,
            created: None,
            modified: None,
            taken: None,
            color_tag: ColorTag::None,
            finder_order: 0,
            pixel_size: None,
        };
        rt.collection.entries = vec![entry(&current), entry(&other)];
        rt.collection.index = 0;
        (rt, current, other)
    }

    #[test]
    fn crop_blocks_decode_defers_current_image_only_while_cropping() {
        let (mut rt, current, other) = runtime_with_two_images();
        assert!(!rt.crop_blocks_decode(&current));
        rt.crop_active = true;
        rt.crop_rect = Some(full_crop_rect((400.0, 300.0)));
        // 正在调整选区时，当前图片的在途解码必须延后，别的图片的过期结果不算。
        assert!(rt.crop_blocks_decode(&current));
        assert!(!rt.crop_blocks_decode(&other));
        // 这就是必须延后的原因：落地解码会清掉整个裁剪会话并跳回预览。
        rt.reset_for_new_image();
        assert!(!rt.crop_active);
        assert!(rt.crop_rect.is_none());
    }

    #[test]
    fn decode_can_install_after_crop_is_canceled() {
        let (mut rt, current, _) = runtime_with_two_images();
        rt.crop_active = true;
        rt.crop_saved_view = Some((
            Some(ZoomMode::FitWindow),
            None,
            Rect::new(40.0, 20.0, 320.0, 240.0),
        ));
        assert!(rt.crop_blocks_decode(&current));
        let _ = rt.cancel_crop();
        assert!(!rt.crop_blocks_decode(&current));
    }
}
