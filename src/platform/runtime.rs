//! AppKit 应用生命周期、原生窗口、视图事件与命令分发。

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSAppearanceNameVibrantDark,
    NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy,
    NSApplicationDelegate, NSAutoresizingMaskOptions, NSBackingStoreType, NSButton,
    NSCellImagePosition, NSColor, NSControl, NSControlStateValueOn, NSCursor, NSDragOperation,
    NSDraggingContext, NSDraggingItem, NSDraggingSession, NSDraggingSource, NSEvent,
    NSEventModifierFlags, NSEventPhase, NSFloatingWindowLevel, NSFontWeightSemibold,
    NSGraphicsContext, NSImage, NSImageSymbolConfiguration, NSMenu, NSMenuItem, NSPanel,
    NSPasteboardItem, NSPasteboardTypeFileURL, NSPopUpButton, NSRunningApplication, NSScreen,
    NSScrollView, NSSlider, NSSquareStatusItemLength, NSStatusBar, NSStatusItem, NSTextField,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSViewBoundsDidChangeNotification, NSWindow,
    NSWindowDelegate, NSWindowOrderingMode, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGContext, CGImage, CGInterpolationQuality};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSData, NSNotification, NSNotificationCenter, NSObject,
    NSObjectProtocol, NSPoint, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSTimer,
    NSURL,
};

use crate::config::{
    DisplayUnit, DoubleClickAction, DragAction, FileChangePolicy, HdrMode, ImageBackground,
    Language, OpenMode, Preferences, Theme, WheelBase, WindowGeometry, ZoomQuality,
};
use crate::domain::edit::{
    CropDrag, EditState, ExportFormat, ExportOptions, crop_to_view, grip_at, is_full_crop,
    move_crop, resize_crop, view_to_image,
};
use crate::domain::image_info::ColorTag;
use crate::domain::shortcuts::{Action, KeyCombo, default_shortcuts, key_name};
use crate::domain::sort::SortKey;
use crate::domain::zoom::{Rect, ZoomMode};
use crate::error::PicasaError;
use crate::platform::async_tasks::{self, Payload, TaskQueue};
use crate::platform::menu::{Command, context_menu, setup_main_menu, status_bar_menu};
use crate::platform::state::{Runtime, SharedRuntime, ViewportPatch};
use crate::platform::{clipboard, dialog, fs, hotkey, imageio, security, vision};
use crate::ui::about::{build_about_window, build_shortcuts_window};
use crate::ui::crop::{build_crop_bar, cursor_for_grip, draw_crop_overlay};
use crate::ui::hints::{build_hints, hints_height};
use crate::ui::info_panel::{
    INFO_PANEL_WIDTH, TAG_ALL_BUTTON, TAG_BUTTON_BASE, TAG_CUSTOM_BASE, build_info_panel,
};
use crate::ui::ocr::{build_ocr_toast, build_ocr_window};
use crate::ui::scroll::scroll_to;
use crate::ui::settings::{
    HotkeyRecorder, SETTING_TAG_BASE, SettingControl, build_settings_window,
};
use crate::ui::shimmer::{ShimmerView, build_shimmer};
use crate::ui::sidebar::{
    SIDEBAR_TAG_BASE, SIDEBAR_WIDTH, SidebarAction, build_sidebar, default_tree_root,
    style_sidebar_item,
};
use crate::ui::slideshow::{SlideshowTimer, build_slideshow_hud};
use crate::ui::thumbnail_bar::{
    THUMB_TAG_BASE, ThumbCache, ThumbKey, apply_thumbnail, bar_button_side, bar_height, bar_item_x,
    bar_step, build_bar, sync_bar_buttons, thumbnail_size_px, visible_index_range,
};
use crate::ui::toolbar::{TOP_BAR_HEIGHT, ToolbarState, build_toolbar};

static LAUNCH_ARGS: OnceLock<Vec<String>> = OnceLock::new();
static LAUNCH_PIN: OnceLock<bool> = OnceLock::new();

/// 应用图标（256px PNG），用于直接运行二进制（非 .app 包）时 Dock 也有正确图标；
/// 打包为 .app 时由 Info.plist + AppIcon.icns 提供全尺寸图标。
static APP_ICON_PNG: &[u8] = include_bytes!("../../assets/AppIcon_256.png");

/// 「隐藏程序坞图标」偏好对应的 AppKit 激活策略。
/// 单独抽出纯函数，便于在不启动 AppKit 的情况下验证映射。
fn activation_policy_for(hide_dock_icon: bool) -> NSApplicationActivationPolicy {
    if hide_dock_icon {
        NSApplicationActivationPolicy::Accessory
    } else {
        NSApplicationActivationPolicy::Regular
    }
}

/// 视口高清补丁允许的最大像素数（约 112MB）；超过时缩小缓冲 padding。
const PATCH_MAX_PIXELS: u64 = 28_000_000;

/// 置顶贴图窗口的最大预览尺寸、最小边长与关闭按钮直径。
const PIN_MAX_WIDTH: f64 = 420.0;
const PIN_MAX_HEIGHT: f64 = 340.0;
const PIN_MIN_SIDE: f64 = 64.0;
const PIN_CLOSE_SIZE: f64 = 20.0;

/// 「拷贝对象」光影扫描动画总时长（秒）。
const SUBJECT_SHIMMER_SECS: f64 = 0.85;

/// 罗技滚动增强：Logi Options+ 驱动常把滚轮映射为偏小的精细增量或离散刻度，
/// 分别放大到等效像素增量；物理滚轮翻页做节流，避免飞轮一次滚过数十张。
const SCROLL_ENHANCE_PRECISE_GAIN: f64 = 12.0;
const SCROLL_ENHANCE_TICK_GAIN: f64 = 10.0;
const SCROLL_ENHANCE_PAGE_INTERVAL: Duration = Duration::from_millis(180);

/// 平滑滚动：每帧消费的剩余增量比例、结束阈值、翻页累积阈值与冷却时间。
const SMOOTH_SCROLL_EASE: f64 = 0.35;
const SMOOTH_SCROLL_EPS: f64 = 0.02;
const SMOOTH_PAGE_THRESHOLD: f64 = 12.0;
const SMOOTH_PAGE_INTERVAL: Duration = Duration::from_millis(120);

/// 裁剪调节柄的可点击半径、边条带宽度（视图点）与选区最小显示边长（视图点）。
const CROP_GRIP_HIT_RADIUS: f64 = 28.0;
const CROP_EDGE_HIT_BAND: f64 = 9.0;
const CROP_MIN_VIEW_SIZE: f64 = 48.0;

/// 解析「仅显示格式 / 排除格式」文本域：逗号、空格、分号或顿号分隔，忽略前导点与大小写。
fn parse_extension_list(s: &str) -> Vec<String> {
    s.split([',', ' ', ';', '、', '\t', '\n'])
        .map(|p| p.trim().trim_start_matches('.').to_lowercase())
        .filter(|p| !p.is_empty())
        .collect()
}

/// 细节代理（长边 `max_long` 像素）对应的宽高。
fn tier_dims(iw: f64, ih: f64, max_long: usize) -> (f64, f64) {
    let l = max_long.max(1) as f64;
    if iw >= ih {
        (l, (ih * l / iw.max(1.0)).max(1.0).round())
    } else {
        ((iw * l / ih.max(1.0)).max(1.0).round(), l)
    }
}

struct AppDelegateIvars {
    runtime: SharedRuntime,
    slideshow: RefCell<SlideshowTimer>,
    fs_timer: RefCell<Option<Retained<NSTimer>>>,
    auxiliary_windows: RefCell<Vec<Retained<NSWindow>>>,
    /// 隐藏 Dock 图标时的菜单栏状态项：保证用户仍能打开偏好设置把开关改回来。
    status_item: RefCell<Option<Retained<NSStatusItem>>>,
    /// 后台任务结果队列（解码 / 缩略图 / Vision）。
    tasks: TaskQueue,
    /// 主线程缩略图缓存，键为 (路径, 像素边长)。
    thumb_cache: RefCell<ThumbCache>,
    /// 已提交但尚未返回的任务，避免重复派发。
    pending_thumbs: RefCell<Vec<ThumbKey>>,
    /// 最近一次状态提示（OCR 等异步操作的即时反馈）。
    status: RefCell<Option<String>>,
    /// 状态提示的自动清除定时器（Common Modes，菜单/跟踪期间也会触发）。
    status_timer: RefCell<Option<Retained<NSTimer>>>,
    /// 当前操作提示视图（用于交互时淡入与静止后淡出）。
    hints_view: RefCell<Option<Retained<NSView>>>,
    hints_sig: Cell<u64>,
    /// 操作提示淡出计时器（停留计时或逐帧淡出）。
    hints_timer: RefCell<Option<Retained<NSTimer>>>,
    /// 最近一次画布交互时间，用于连续拖动/捏合时节流重置提示计时器。
    hints_last_activity: Cell<Option<Instant>>,
    /// 提示卡片是否固定在右侧边栏底部（常驻显示，不参与淡入淡出）。
    hints_docked: Cell<bool>,
    /// 底部缩略图栏滚动视图，用于键盘选中项滚动入视口。
    media_scroll: RefCell<Option<Retained<NSScrollView>>>,
    /// 滚动监听对象（clip view），重建浮层时移除通知。
    media_clip: RefCell<Option<Retained<NSView>>>,
    /// 滚动位置变化后延后到主线程定时器统一按可见区补缩略图。
    media_dirty: Cell<bool>,
    /// 左侧边栏：根视图、动作表、结构签名、展开的文件夹集合。
    sidebar_view: RefCell<Option<Retained<NSView>>>,
    sidebar_rows: RefCell<Vec<SidebarAction>>,
    sidebar_sig: Cell<u64>,
    expanded_folders: RefCell<BTreeSet<PathBuf>>,
    /// 右侧 EXIF 信息面板与签名。
    info_view: RefCell<Option<Retained<NSView>>>,
    info_sig: Cell<u64>,
    /// 底部缩略图栏与签名。
    bar_view: RefCell<Option<Retained<NSScrollView>>>,
    bar_sig: Cell<u64>,
    /// 裁剪模式的浮动「取消 / 完成」按钮条与签名。
    crop_bar_view: RefCell<Option<Retained<NSView>>>,
    crop_bar_sig: Cell<u64>,
    /// 顶部工具栏与签名。
    toolbar_view: RefCell<Option<Retained<NSView>>>,
    toolbar_sig: Cell<u64>,
    /// 幻灯片下一张的预解码结果与在途请求。
    prefetch: RefCell<Option<(PathBuf, imageio::DecodedImage)>>,
    prefetch_pending: RefCell<Option<PathBuf>>,
    /// OCR 临时提示气泡及其自动关闭计时器。
    ocr_toast: RefCell<Option<Retained<NSWindow>>>,
    ocr_toast_timer: RefCell<Option<Retained<NSTimer>>>,
    /// 幻灯片底部控制条与签名。
    slideshow_hud: RefCell<Option<Retained<NSView>>>,
    slideshow_hud_sig: Cell<u64>,
    /// 空状态提示标签。
    empty_view: RefCell<Option<Retained<NSView>>>,
    /// 「拷贝对象」光影扫描动画视图、驱动计时器与起始时间。
    shimmer_view: RefCell<Option<Retained<ShimmerView>>>,
    shimmer_timer: RefCell<Option<Retained<NSTimer>>>,
    shimmer_started: Cell<Option<Instant>>,
    /// 全屏闲置后自动隐藏光标的计时器与当前隐藏状态。
    cursor_hide_timer: RefCell<Option<Retained<NSTimer>>>,
    cursor_hidden: Cell<bool>,
    /// 是否通过系统 openFiles 收到过文件（用于避免 Pin 模式多建空看图窗口）。
    did_receive_open_files: Cell<bool>,
}

/// 长按放大前的视图缩放快照，用于松手恢复；path 用于防止切图后误恢复旧布局。
struct LongPressSnapshot {
    path: Option<PathBuf>,
    zoom_override: Option<ZoomMode>,
    free_zoom: Option<f64>,
    image: Rect,
}

struct ContentViewIvars {
    runtime: SharedRuntime,
    /// 左键长按放大到原图：一次性计时器、光标锚点 (x, y, u, v)、已触发标记与缩放快照。
    long_press_timer: RefCell<Option<Retained<NSTimer>>>,
    long_press_context: Cell<Option<(f64, f64, f64, f64)>>,
    long_press_active: Cell<bool>,
    long_press_saved: RefCell<Option<LongPressSnapshot>>,
    /// 滚动增强下物理滚轮翻页的节流时间点。
    last_wheel_page: Cell<Option<Instant>>,
    /// 平滑滚动：待插值的增量与驱动计时器、翻页累积量与冷却时间点。
    smooth: RefCell<Option<SmoothScroll>>,
    smooth_timer: RefCell<Option<Retained<NSTimer>>>,
    page_accum: Cell<f64>,
    last_smooth_page: Cell<Option<Instant>>,
    /// 挂起的「单击切换界面」：延迟到系统双击间隔后执行，给双击动作让路。
    click_timer: RefCell<Option<Retained<NSTimer>>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SmoothKind {
    Zoom,
    Pan,
}

#[derive(Clone, Copy)]
struct SmoothScroll {
    kind: SmoothKind,
    dx: f64,
    dy: f64,
    anchor: (f64, f64),
    sensitivity: f64,
}

struct PinViewIvars {
    image: RefCell<Option<CFRetained<CGImage>>>,
    /// 窗口基准显示尺寸（适配后的图像尺寸）；滚轮缩放按该尺寸等比调整窗口。
    base_size: Cell<(f64, f64)>,
    /// 相对基准尺寸的缩放倍数。
    zoom: Cell<f64>,
    /// 左上角关闭按钮：仅鼠标位于图片区域内时显示。
    close_button: RefCell<Option<Retained<NSButton>>>,
    /// 鼠标进入/移出跟踪区域，用于控制关闭按钮显隐。
    tracking_area: RefCell<Option<Retained<NSTrackingArea>>>,
    runtime: SharedRuntime,
}

define_class!(
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = AppDelegateIvars]
    struct PicasaAppDelegate;

    unsafe impl NSObjectProtocol for PicasaAppDelegate {}

    unsafe impl NSApplicationDelegate for PicasaAppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, notification: &NSNotification) {
            let mtm = self.mtm();
            let app = unsafe { notification.object() }
                .unwrap()
                .downcast::<NSApplication>()
                .unwrap();
            self.sync_status_item();
            self.apply_theme();
            imageio::set_hdr_mode(self.ivars().runtime.borrow().prefs.hdr_mode);
            self.apply_global_hotkey();
            let icon_data = unsafe {
                NSData::initWithBytes_length(
                    NSData::alloc(),
                    APP_ICON_PNG.as_ptr().cast(),
                    APP_ICON_PNG.len(),
                )
            };
            if let Some(icon) = NSImage::initWithData(NSImage::alloc(), &icon_data) {
                unsafe { app.setApplicationIconImage(Some(&icon)) };
            }
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);

            let prefs = self.ivars().runtime.borrow().prefs.clone();
            setup_main_menu(self, &prefs);
            self.apply_ai_menu_state();
            self.start_fs_timer();

            let args = LAUNCH_ARGS.get().cloned().unwrap_or_default();
            let explicit_pin = LAUNCH_PIN.get().copied().unwrap_or(false);
            let default_pin = self.ivars().runtime.borrow().prefs.open_mode == OpenMode::Pin;
            if args.is_empty() {
                // 直接启动：侧栏与信息面板沿用上次保存的开关状态（首次默认开启），
                // 窗口恢复上次位置与大小。
                if let Some(root) = default_tree_root() {
                    let mut rt = self.ivars().runtime.borrow_mut();
                    if rt.workspace_root.is_none() {
                        rt.workspace_root = Some(root.clone());
                    }
                    drop(rt);
                    self.ivars().expanded_folders.borrow_mut().insert(root);
                }
                // 通过 Finder 双击图片（默认图片浏览器）启动时，命令行参数为空，
                // 文件由 `application:openFiles:` 在 `applicationDidFinishLaunching:` 之前送达，
                // 此时预览窗口已经创建。这里不能再创建第二个窗口，否则会出现一实一空两个重叠窗口，
                // 空窗口的缩略图栏位置留白，且需要点两次关闭按钮才能退出。
                // 打开方式为「钉在桌面」且已通过 openFiles 钉出图片时，不再创建空的看图窗口。
                let opened_as_pin = self.ivars().did_receive_open_files.get()
                    && default_pin
                    && !self.ivars().runtime.borrow().pins.is_empty();
                if opened_as_pin {
                    // 仅保留贴图窗口。
                } else if self.ivars().runtime.borrow().window.is_none() {
                    let rect = self.initial_window_rect();
                    self.create_viewer_window(mtm, rect);
                } else {
                    self.reapply_layout();
                    self.redraw();
                    self.refresh_overlays();
                }
            } else {
                for (i, arg) in args.iter().enumerate() {
                    let path = PathBuf::from(arg);
                    let first = i == 0;
                    // 显式 -p/--pin 仅对第一个生效；「打开方式=钉在桌面」对所有传入图片生效。
                    self.open_path(&path, (explicit_pin && first) || default_pin, mtm);
                }
            }
            if self.ivars().runtime.borrow().prefs.show_launch_guide {
                let prefs = self.ivars().runtime.borrow().prefs.clone();
                let guide = crate::ui::about::build_launch_guide(&prefs, self);
                self.ivars().auxiliary_windows.borrow_mut().push(guide);
            }
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _notification: &NSNotification) {
            let clear_thumb_cache = {
                let mut rt = self.ivars().runtime.borrow_mut();
                if rt.prefs.clear_history_on_exit {
                    rt.prefs.recent_files.clear();
                    rt.prefs.recent_folders.clear();
                    rt.prefs_dirty.set(true);
                }
                rt.force_save_prefs();
                rt.prefs.clear_thumb_cache_on_exit
            };
            if clear_thumb_cache {
                self.ivars().thumb_cache.borrow_mut().clear();
                self.ivars().pending_thumbs.borrow_mut().clear();
                if let Some(home) = std::env::var_os("HOME") {
                    let dir = PathBuf::from(home).join("Library/Caches/picasa/thumbnails");
                    if dir.is_dir() {
                        let _ = std::fs::remove_dir_all(&dir);
                    }
                }
            }
        }

        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window_closed(&self, _sender: &NSApplication) -> bool {
            self.ivars().runtime.borrow().prefs.quit_on_last_window_close
        }

        #[unsafe(method(application:openFile:))]
        fn open_file(&self, _sender: &NSApplication, filename: &NSString) -> bool {
            let mtm = self.mtm();
            self.ivars().did_receive_open_files.set(true);
            let as_pin = self.ivars().runtime.borrow().prefs.open_mode == OpenMode::Pin;
            self.open_path(&PathBuf::from(filename.to_string()), as_pin, mtm);
            true
        }

        #[unsafe(method(application:openFiles:))]
        fn open_files(&self, _sender: &NSApplication, filenames: &objc2_foundation::NSArray<NSString>) {
            let mtm = self.mtm();
            self.ivars().did_receive_open_files.set(true);
            let as_pin = self.ivars().runtime.borrow().prefs.open_mode == OpenMode::Pin;
            for s in filenames.iter() {
                self.open_path(&PathBuf::from(s.to_string()), as_pin, mtm);
            }
        }
    }

    unsafe impl NSWindowDelegate for PicasaAppDelegate {
        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, notification: &NSNotification) {
            let Some(win) = notification
                .object()
                .and_then(|o| o.downcast::<NSWindow>().ok())
            else {
                return;
            };
            let frame = win.frame();
            self.handle_cursor_activity();
            let screen = win
                .screen()
                .map(|s| s.visibleFrame())
                .unwrap_or(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1440.0, 900.0)));
            let size = win
                .contentView()
                .map(|v| v.bounds().size)
                .unwrap_or(frame.size);
            let backing = win.backingScaleFactor();
            {
                let mut rt = self.ivars().runtime.borrow_mut();
                rt.apply_layout(
                    Rect::new(0.0, 0.0, size.width, size.height),
                    Rect::new(
                        screen.origin.x,
                        screen.origin.y,
                        screen.size.width,
                        screen.size.height,
                    ),
                    backing,
                );
            }
            self.save_window_geometry(&win);
            self.redraw();
            self.refresh_overlays();
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn window_did_exit_fullscreen(&self, _notification: &NSNotification) {
            // 退出全屏（含 Esc / 绿色按钮 / 再次触发命令）时恢复沉浸前隐藏的面板。
            let was_immersive = {
                let mut rt = self.ivars().runtime.borrow_mut();
                let was = rt.immersive;
                rt.immersive = false;
                was
            };
            if was_immersive {
                self.reapply_layout();
                self.refresh_overlays();
                self.redraw();
            }
        }

        #[unsafe(method(windowDidMove:))]
        fn window_did_move(&self, notification: &NSNotification) {
            let Some(win) = notification
                .object()
                .and_then(|o| o.downcast::<NSWindow>().ok())
            else {
                return;
            };
            self.save_window_geometry(&win);
        }
    }

    impl PicasaAppDelegate {
        #[unsafe(method(hideCursorIfIdle:))]
        fn hide_cursor_if_idle(&self, _timer: &NSTimer) {
            self.hide_cursor_now();
        }

        #[unsafe(method(menuAction:))]
        fn menu_action(&self, sender: &AnyObject) {
            let tag: isize = if let Some(item) = sender.downcast_ref::<NSMenuItem>() {
                item.tag()
            } else if let Some(control) = sender.downcast_ref::<NSControl>() {
                control.tag()
            } else {
                return;
            };
            if tag >= THUMB_TAG_BASE {
                self.jump_to_index((tag - THUMB_TAG_BASE) as usize);
                self.focus_canvas();
            } else if (TAG_BUTTON_BASE..TAG_BUTTON_BASE + 16).contains(&tag) {
                self.set_current_tag((tag - TAG_BUTTON_BASE) as u8);
                self.focus_canvas();
            } else if (TAG_CUSTOM_BASE..TAG_CUSTOM_BASE + 64).contains(&tag) {
                let idx = (tag - TAG_CUSTOM_BASE) as usize;
                let name = {
                    let rt = self.ivars().runtime.borrow();
                    let current = rt.collection.current_path();
                    rt.decoded
                        .as_ref()
                        .filter(|d| current.as_deref() == Some(d.info.path.as_path()))
                        .and_then(|d| d.info.finder_tags.get(idx).cloned())
                };
                if let Some(name) = name {
                    self.remove_custom_tag(&name);
                    self.focus_canvas();
                }
            } else if tag == TAG_ALL_BUTTON {
                self.edit_custom_tags();
                self.focus_canvas();
            } else if tag >= SIDEBAR_TAG_BASE {
                let idx = (tag - SIDEBAR_TAG_BASE) as usize;
                let action = self.ivars().sidebar_rows.borrow().get(idx).cloned();
                if let Some(action) = action {
                    self.handle_sidebar_action(action);
                    self.focus_canvas();
                }
            } else if tag >= SETTING_TAG_BASE {
                if let Some(control) = SettingControl::from_tag(tag) {
                    self.handle_setting(control, sender);
                }
            } else if let Some(cmd) = Command::from_tag(tag) {
                self.handle_command(cmd);
            }
        }

        #[unsafe(method(settingChanged:))]
        fn setting_changed(&self, sender: &AnyObject) {
            self.menu_action(objc2::sel!(menuAction:), sender);
        }

        /// 延迟生效的激活策略切换（由 0s 定时器在下一次 runloop 触发）。
        #[unsafe(method(applyDockIconPreference:))]
        fn apply_dock_icon_preference_action(&self, _timer: &AnyObject) {
            self.apply_dock_icon_preference();
        }

        /// 策略切换完成后重新夺回前台（见 `reclaim_frontmost`）。
        #[unsafe(method(reclaimFrontmost:))]
        fn reclaim_frontmost_action(&self, _timer: &AnyObject) {
            self.reclaim_frontmost();
        }

        #[unsafe(method(slideshowTick:))]
        fn slideshow_tick(&self, _timer: &AnyObject) {
            self.slideshow_advance();
        }

        #[unsafe(method(shimmerTick:))]
        fn shimmer_tick(&self, _timer: &AnyObject) {
            let Some(started) = self.ivars().shimmer_started.get() else {
                self.clear_subject_shimmer();
                return;
            };
            let progress = started.elapsed().as_secs_f64() / SUBJECT_SHIMMER_SECS;
            if progress >= 1.0 {
                self.clear_subject_shimmer();
            } else if let Some(view) = self.ivars().shimmer_view.borrow().as_ref() {
                view.set_progress(progress);
            }
        }

        #[unsafe(method(dismissOcrToast:))]
        fn dismiss_ocr_toast(&self, _timer: &AnyObject) {
            if let Some(win) = self.ivars().ocr_toast.borrow_mut().take() {
                win.orderOut(None);
            }
            *self.ivars().ocr_toast_timer.borrow_mut() = None;
        }

        #[unsafe(method(clearStatus:))]
        fn clear_status(&self, _timer: &AnyObject) {
            *self.ivars().status_timer.borrow_mut() = None;
            *self.ivars().status.borrow_mut() = None;
            self.update_title();
        }



        #[unsafe(method(cropCancel:))]
        fn crop_cancel_action(&self, _sender: &AnyObject) {
            self.cancel_crop();
        }

        #[unsafe(method(cropDone:))]
        fn crop_done_action(&self, _sender: &AnyObject) {
            self.finish_crop();
        }

        /// 滚动位置变化：标记脏，由 0.12s 主线程定时器统一补充可见区缩略图。
        #[unsafe(method(mediaBoundsChanged:))]
        fn media_bounds_changed(&self, _notification: &NSNotification) {
            self.ivars().media_dirty.set(true);
        }

        #[unsafe(method(hintsFadeStart:))]
        fn hints_fade_start(&self, _timer: &AnyObject) {
            if let Some(old) = self.ivars().hints_timer.borrow_mut().take() {
                old.invalidate();
            }
            let timer = unsafe {
                NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                    0.03,
                    self,
                    objc2::sel!(hintsFadeTick:),
                    None,
                    true,
                )
            };
            *self.ivars().hints_timer.borrow_mut() = Some(timer);
        }

        #[unsafe(method(hintsFadeTick:))]
        fn hints_fade_tick(&self, _timer: &AnyObject) {
            // 固定在右侧边栏底部时保持常驻，取消任何遗留的淡出计时器。
            if self.ivars().hints_docked.get() {
                if let Some(timer) = self.ivars().hints_timer.borrow_mut().take() {
                    timer.invalidate();
                }
                if let Some(view) = self.ivars().hints_view.borrow().as_ref() {
                    view.setAlphaValue(1.0);
                    view.setHidden(false);
                }
                return;
            }
            let alpha = {
                let mut rt = self.ivars().runtime.borrow_mut();
                rt.hints_alpha = (rt.hints_alpha - 0.06).max(0.0);
                rt.hints_alpha
            };
            if let Some(view) = self.ivars().hints_view.borrow().as_ref() {
                view.setAlphaValue(alpha);
                if alpha <= 0.0 {
                    view.setHidden(true);
                }
            }
            if alpha <= 0.0
                && let Some(timer) = self.ivars().hints_timer.borrow_mut().take()
            {
                timer.invalidate();
            }
        }

        #[unsafe(method(fsChangedTick:))]
        fn fs_changed_tick(&self, _timer: &AnyObject) {
            // 后台任务结果先落地，再处理文件系统变动。
            self.task_tick();
            // 全局贴图热键：Carbon 回调只置标志，由主线程派发命令。
            if hotkey::take_pending() {
                self.handle_command(Command::OpenPin);
            }
            let policy = {
                let rt = self.ivars().runtime.borrow();
                if !rt.fs_changed.swap(false, std::sync::atomic::Ordering::AcqRel) {
                    return;
                }
                rt.prefs.file_change_policy
            };
            // Ask 要弹模态框，不能持有 runtime 的 borrow，否则事件循环重入会冲突。
            match policy {
                FileChangePolicy::Ignore => return,
                FileChangePolicy::Ask => {
                    if !dialog::confirm_reload(self.language()) {
                        return;
                    }
                }
                FileChangePolicy::AutoReload => {}
            }
            let mut rt = self.ivars().runtime.borrow_mut();
            // 裁剪是模态会话：目录扫描会重建集合并触发后台重新解码，而解码结果
            // 落地时 reset_for_new_image() 会清掉 crop_active，让用户感觉「被取消」。
            // 因此把变动延后到退出裁剪后再处理（定时器 0.12s 后自动重试）。
            if rt.crop_active {
                rt.fs_changed
                    .store(true, std::sync::atomic::Ordering::Release);
                return;
            }
            if let Some(folder) = rt.collection.folder.clone() {
                let current = rt.collection.current_path();
                let entries = rt.scan_folder(&folder);
                rt.rebuild_collection(Some(folder), entries);
                if let Some(path) = current {
                    rt.collection.jump_to(&path);
                }
                if rt.collection.entries.is_empty() {
                    rt.decoded = None;
                    rt.original = None;
                    rt.last_error = Some("此文件夹中没有可显示的图片".into());
                }
            }
            let edited = rt.edited_since_load;
            drop(rt);
            // 编辑结果尚未写盘：目录刷新只更新文件集合，不用磁盘原图覆盖内存预览。
            if !edited {
                self.request_decode();
            }
            self.redraw();
            self.refresh_overlays();
        }
    }
);

impl PicasaAppDelegate {
    /// 按当前偏好注册全局贴图热键（失败时静默降级为无全局快捷键）。
    fn apply_global_hotkey(&self) {
        let combo = self
            .ivars()
            .runtime
            .borrow()
            .prefs
            .global_pin_shortcut
            .clone();
        hotkey::register(&combo);
    }

    /// 按当前 HdrMode 刷新主画布的 EDR layer 输出。
    fn apply_edr_to_viewer(&self) {
        let view = self
            .ivars()
            .runtime
            .borrow()
            .window
            .as_ref()
            .and_then(|w| w.contentView())
            .and_then(|v| v.downcast::<PicasaContentView>().ok());
        if let Some(view) = view {
            view.apply_edr();
        }
    }

    /// 切换 HdrMode 后按新解码选项重新解码当前文件，保留缩放/平移。
    fn reload_current_for_hdr(&self) {
        let Some(path) = self
            .ivars()
            .runtime
            .borrow()
            .collection
            .current_path()
            .map(|p| p.to_path_buf())
        else {
            return;
        };
        match imageio::load_image(&path) {
            Ok(decoded) => {
                self.ivars()
                    .runtime
                    .borrow_mut()
                    .replace_decoded_keep_view(decoded);
            }
            Err(e) => self.ivars().runtime.borrow_mut().last_error = Some(e.to_string()),
        }
        self.reapply_layout();
        self.redraw();
        self.refresh_overlays();
    }

    /// 按当前主题应用系统外观（Light=Aqua、Dark=DarkAqua、Glass=VibrantDark）。
    fn apply_theme(&self) {
        let theme = self.ivars().runtime.borrow().prefs.theme;
        let name = unsafe {
            match theme {
                Theme::Light => NSAppearanceNameAqua,
                Theme::Dark => NSAppearanceNameDarkAqua,
                Theme::Glass => NSAppearanceNameVibrantDark,
            }
        };
        if let Some(appearance) = NSAppearance::appearanceNamed(name) {
            NSApplication::sharedApplication(self.mtm()).setAppearance(Some(&appearance));
        }
    }

    /// 按 AI 开关刷新主菜单中「文字识别」与「拷贝对象」的可用状态。
    fn apply_ai_menu_state(&self) {
        let (ocr, subject) = {
            let rt = self.ivars().runtime.borrow();
            (rt.prefs.ocr_enabled, rt.prefs.subject_lift_enabled)
        };
        fn sync_menu(menu: &NSMenu, ocr: bool, subject: bool) {
            for item in menu.itemArray().iter() {
                match Command::from_tag(item.tag()) {
                    Some(Command::LiveTextCopy) => item.setEnabled(ocr),
                    Some(Command::CopySubject) => item.setEnabled(subject),
                    _ => {}
                }
                if let Some(sub) = item.submenu() {
                    sync_menu(&sub, ocr, subject);
                }
            }
        }
        if let Some(main) = NSApplication::sharedApplication(self.mtm()).mainMenu() {
            sync_menu(&main, ocr, subject);
        }
    }

    /// 全屏鼠标活动：恢复光标并重置闲置隐藏计时器。
    fn handle_cursor_activity(&self) {
        let (enabled, fullscreen) = {
            let rt = self.ivars().runtime.borrow();
            let fullscreen = rt
                .window
                .as_ref()
                .is_some_and(|w| w.styleMask().contains(NSWindowStyleMask::FullScreen));
            (rt.prefs.cursor_auto_hide_fullscreen, fullscreen)
        };
        if self.ivars().cursor_hidden.replace(false) {
            NSCursor::unhide();
        }
        if let Some(timer) = self.ivars().cursor_hide_timer.borrow_mut().take() {
            unsafe { timer.invalidate() };
        }
        if enabled && fullscreen {
            let timer = unsafe {
                NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                    2.0,
                    self,
                    objc2::sel!(hideCursorIfIdle:),
                    None,
                    false,
                )
            };
            *self.ivars().cursor_hide_timer.borrow_mut() = Some(timer);
        }
    }

    /// 闲置定时器到期：全屏且开关开启时隐藏光标。
    fn hide_cursor_now(&self) {
        if self.ivars().cursor_hidden.get() {
            return;
        }
        let (enabled, fullscreen) = {
            let rt = self.ivars().runtime.borrow();
            let fullscreen = rt
                .window
                .as_ref()
                .is_some_and(|w| w.styleMask().contains(NSWindowStyleMask::FullScreen));
            (rt.prefs.cursor_auto_hide_fullscreen, fullscreen)
        };
        if enabled && fullscreen {
            NSCursor::hide();
            self.ivars().cursor_hidden.set(true);
        }
    }

    fn new(mtm: MainThreadMarker, runtime: SharedRuntime) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(AppDelegateIvars {
            runtime,
            slideshow: RefCell::new(SlideshowTimer::new()),
            fs_timer: RefCell::new(None),
            auxiliary_windows: RefCell::new(Vec::new()),
            status_item: RefCell::new(None),
            tasks: async_tasks::new_queue(),
            thumb_cache: RefCell::new(ThumbCache::new()),
            pending_thumbs: RefCell::new(Vec::new()),
            status: RefCell::new(None),
            status_timer: RefCell::new(None),
            hints_view: RefCell::new(None),
            hints_sig: Cell::new(0),
            hints_timer: RefCell::new(None),
            hints_last_activity: Cell::new(None),
            hints_docked: Cell::new(false),
            media_scroll: RefCell::new(None),
            media_clip: RefCell::new(None),
            media_dirty: Cell::new(false),
            sidebar_view: RefCell::new(None),
            sidebar_rows: RefCell::new(Vec::new()),
            sidebar_sig: Cell::new(0),
            expanded_folders: RefCell::new(BTreeSet::new()),
            info_view: RefCell::new(None),
            info_sig: Cell::new(0),
            bar_view: RefCell::new(None),
            bar_sig: Cell::new(0),
            crop_bar_view: RefCell::new(None),
            crop_bar_sig: Cell::new(0),
            toolbar_view: RefCell::new(None),
            toolbar_sig: Cell::new(0),
            prefetch: RefCell::new(None),
            prefetch_pending: RefCell::new(None),
            ocr_toast: RefCell::new(None),
            ocr_toast_timer: RefCell::new(None),
            slideshow_hud: RefCell::new(None),
            slideshow_hud_sig: Cell::new(0),
            empty_view: RefCell::new(None),
            shimmer_view: RefCell::new(None),
            shimmer_timer: RefCell::new(None),
            shimmer_started: Cell::new(None),
            cursor_hide_timer: RefCell::new(None),
            cursor_hidden: Cell::new(false),
            did_receive_open_files: Cell::new(false),
        });
        unsafe { msg_send![super(this), init] }
    }

    /// 画布交互（点击、拖动、滚轮、捏合、快捷键）时短暂显示操作提示，
    /// 静止约 2.2 秒后逐步隐退；连续交互只节流重置计时器。
    fn show_hints(&self) {
        // 右侧边栏开启时提示卡片常驻显示，无需交互触发与淡出计时。
        if self.ivars().hints_docked.get() {
            return;
        }
        let enabled = {
            let rt = self.ivars().runtime.borrow();
            rt.prefs.show_hints && rt.hints_visible && rt.chrome_visible && rt.decoded.is_some()
        };
        if !enabled {
            return;
        }
        let now = Instant::now();
        let recently = self
            .ivars()
            .hints_last_activity
            .get()
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(250));
        if recently {
            return;
        }
        self.ivars().hints_last_activity.set(Some(now));
        let need_refresh = {
            let mut rt = self.ivars().runtime.borrow_mut();
            rt.hints_alpha = 1.0;
            self.ivars().hints_view.borrow().is_none()
        };
        if need_refresh {
            self.refresh_overlays();
        }
        if let Some(view) = self.ivars().hints_view.borrow().as_ref() {
            view.setHidden(false);
            view.setAlphaValue(1.0);
        }
        if let Some(old) = self.ivars().hints_timer.borrow_mut().take() {
            old.invalidate();
        }
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                2.2,
                self,
                objc2::sel!(hintsFadeStart:),
                None,
                false,
            )
        };
        *self.ivars().hints_timer.borrow_mut() = Some(timer);
    }

    fn start_fs_timer(&self) {
        let sel = objc2::sel!(fsChangedTick:);
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                0.12, self, sel, None, true,
            )
        };
        *self.ivars().fs_timer.borrow_mut() = Some(timer);
    }

    /// 当前查看窗口内容区的完整尺寸（未扣除面板/缩略图栏）。
    fn content_rect(&self) -> Rect {
        self.viewer_content()
            .map(|v| {
                let s = v.bounds().size;
                Rect::new(0.0, 0.0, s.width, s.height)
            })
            .unwrap_or(Rect::new(0.0, 0.0, 900.0, 640.0))
    }

    /// 使用当前内容视图尺寸重新计算布局（面板/栅格开关与窗口缩放后调用）。
    fn reapply_layout(&self) {
        let Some(content) = self.viewer_content() else {
            return;
        };
        let size = content.bounds().size;
        let backing = self.current_backing();
        let screen = self.screen_rect();
        self.ivars().runtime.borrow_mut().apply_layout(
            Rect::new(0.0, 0.0, size.width, size.height),
            screen,
            backing,
        );
    }

    /// 解除旧滚动视图的 bounds 监听并释放引用。
    fn detach_media_scroll(&self) {
        if let Some(clip) = self.ivars().media_clip.borrow_mut().take() {
            let nc = NSNotificationCenter::defaultCenter();
            unsafe {
                nc.removeObserver_name_object(
                    self,
                    Some(unsafe { NSViewBoundsDidChangeNotification }),
                    Some(&*clip),
                );
            }
        }
        *self.ivars().media_scroll.borrow_mut() = None;
    }

    /// 记录底部缩略图栏滚动视图，并监听滚动以按可见区补缩略图。
    fn attach_media_scroll(&self, scroll: Retained<NSScrollView>) {
        self.detach_media_scroll();
        let clip = scroll.contentView();
        clip.setPostsBoundsChangedNotifications(true);
        let nc = NSNotificationCenter::defaultCenter();
        unsafe {
            nc.addObserver_selector_name_object(
                self,
                objc2::sel!(mediaBoundsChanged:),
                Some(unsafe { NSViewBoundsDidChangeNotification }),
                Some(&*clip),
            );
        }
        *self.ivars().media_clip.borrow_mut() = Some(clip.into_super());
        *self.ivars().media_scroll.borrow_mut() = Some(scroll);
    }

    /// 只为底部缩略图栏当前可见（含预取边距）的按钮登记后台缩略图任务。
    fn schedule_visible_media_thumbs(&self) {
        if !self.ivars().runtime.borrow().prefs.generate_thumbnails {
            return;
        }
        let Some(scroll) = self.ivars().media_scroll.borrow().clone() else {
            return;
        };
        let Some(doc) = scroll.documentView() else {
            return;
        };
        let clip = scroll.contentView();
        let visible = clip.bounds();
        // 虚拟化后文档视图里只有可见窗口内的按钮，直接按索引回查集合，
        // 不再为每次滚动克隆整份路径列表。
        let rt = self.ivars().runtime.borrow();
        let thumb_size = rt.prefs.thumbnail_size;
        let size = thumbnail_size_px(thumb_size);
        let margin = 280.0;
        let ax0 = visible.origin.x - margin;
        let ay0 = visible.origin.y - margin;
        let ax1 = visible.origin.x + visible.size.width + margin;
        let ay1 = visible.origin.y + visible.size.height + margin;
        let mut keys: Vec<ThumbKey> = Vec::new();
        {
            let cache = self.ivars().thumb_cache.borrow();
            let pending = self.ivars().pending_thumbs.borrow();
            for sub in doc.subviews().iter() {
                let Some(btn) = sub.downcast_ref::<NSButton>() else {
                    continue;
                };
                let tag = btn.tag();
                if tag < THUMB_TAG_BASE {
                    continue;
                }
                let f = btn.frame();
                if f.origin.x >= ax1
                    || f.origin.y >= ay1
                    || f.origin.x + f.size.width <= ax0
                    || f.origin.y + f.size.height <= ay0
                {
                    continue;
                }
                let idx = (tag - THUMB_TAG_BASE) as usize;
                let Some(entry) = rt.collection.entries.get(idx) else {
                    continue;
                };
                let key = (entry.path.clone(), size);
                if !cache.contains_key(&key) && !pending.contains(&key) && !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        drop(rt);
        if keys.is_empty() {
            return;
        }
        self.schedule_thumbnails(keys);
    }

    /// 缩略图栏虚拟化：按当前滚动位置把文档视图里的按钮增量同步到可见窗口。
    /// 每 0.12s 的定时器与翻页选中态更新都会调用，但只操作几十个按钮。
    fn sync_bar_window(&self) {
        let Some(scroll) = self.ivars().media_scroll.borrow().clone() else {
            return;
        };
        let Some(doc) = scroll.documentView() else {
            return;
        };
        let visible = scroll.contentView().bounds();
        let rt = self.ivars().runtime.borrow();
        let thumb_size = rt.prefs.thumbnail_size;
        let range = visible_index_range(
            visible.origin.x,
            visible.size.width,
            thumb_size,
            rt.collection.entries.len(),
        );
        let cache = self.ivars().thumb_cache.borrow();
        sync_bar_buttons(
            &doc,
            &rt.collection.entries,
            range,
            rt.collection.index,
            thumb_size,
            self,
            &cache,
        );
    }

    /// 把当前选中的缩略图横向滚动到可见区域中央（仅在超出视口时调整）。
    fn scroll_selection_into_view(&self) {
        let Some(scroll) = self.ivars().media_scroll.borrow().clone() else {
            return;
        };
        // 位置由索引直接算，不依赖按钮是否已实例化（虚拟化后远处的按钮可能尚未创建）。
        let (index, thumb_size) = {
            let rt = self.ivars().runtime.borrow();
            (rt.collection.index, rt.prefs.thumbnail_size)
        };
        let clip = scroll.contentView();
        let visible = clip.bounds();
        let origin = visible.origin;
        let left = bar_item_x(index, thumb_size);
        let side = bar_button_side(thumb_size);
        let right = left + side;
        if left < origin.x || right > origin.x + visible.size.width {
            let centered = left - (visible.size.width - side) / 2.0;
            scroll_to(&scroll, centered, origin.y);
        }
    }

    /// 底部缩略图栏可见时的方向键：左右（以及上下）切换图片，翻页键跳跃一屏。
    fn navigate_strip_key(&self, key: &str) {
        let (len, cur, page, loop_enabled) = {
            let rt = self.ivars().runtime.borrow();
            let page = (rt.layout.window.width / bar_step(rt.prefs.thumbnail_size))
                .floor()
                .max(1.0) as usize;
            (
                rt.collection.entries.len(),
                rt.collection.index,
                page,
                rt.collection.loop_enabled,
            )
        };
        if len == 0 {
            return;
        }
        let cur = cur.min(len - 1);
        let target = match key {
            "Left" | "Up" => match cur.checked_sub(1) {
                Some(prev) => prev,
                None if loop_enabled => len - 1,
                None => cur,
            },
            "Right" | "Down" => {
                if cur + 1 < len {
                    cur + 1
                } else if loop_enabled {
                    0
                } else {
                    cur
                }
            }
            "Home" => 0,
            "End" => len - 1,
            "PageUp" => {
                if cur > page {
                    cur - page
                } else if loop_enabled {
                    len.saturating_sub(1).min(cur + len - page)
                } else {
                    0
                }
            }
            "PageDown" => {
                if cur + page < len {
                    cur + page
                } else if loop_enabled {
                    (cur + page) % len
                } else {
                    len - 1
                }
            }
            _ => cur,
        };
        if target != cur {
            self.advance_and_decode(|rt| {
                rt.collection.index = target;
                rt.edit = Default::default();
            });
        }
    }

    fn sidebar_scroll_offset(&self) -> f64 {
        self.ivars()
            .sidebar_view
            .borrow()
            .as_ref()
            .and_then(|root| {
                root.subviews().iter().find_map(|sub| {
                    let scroll = sub.downcast_ref::<NSScrollView>()?;
                    Some(scroll.contentView().bounds().origin.y)
                })
            })
            .unwrap_or(0.0)
    }

    fn set_sidebar_scroll(&self, y: f64) {
        if let Some(root) = self.ivars().sidebar_view.borrow().as_ref()
            && let Some(scroll) = root
                .subviews()
                .iter()
                .find_map(|sub| sub.clone().downcast::<NSScrollView>().ok())
        {
            scroll_to(&scroll, 0.0, y);
        }
    }

    fn resize_sidebar(&self, h: f64) {
        if let Some(root) = self.ivars().sidebar_view.borrow().as_ref() {
            root.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(SIDEBAR_WIDTH, h),
            ));
            if let Some(scroll) = root
                .subviews()
                .iter()
                .find_map(|sub| sub.clone().downcast::<NSScrollView>().ok())
            {
                scroll.setFrame(NSRect::new(
                    NSPoint::new(0.0, 0.0),
                    NSSize::new(SIDEBAR_WIDTH, h),
                ));
            }
        }
    }

    /// 窗口标题：显示当前文件名与序号（有临时状态提示时不覆盖）。
    fn update_title(&self) {
        if self.ivars().status.borrow().is_some() {
            return;
        }
        let title = {
            let rt = self.ivars().runtime.borrow();
            match rt.collection.current() {
                Some(entry) => format!(
                    "{}  —  {} / {}",
                    entry.file_name(),
                    rt.collection.index + 1,
                    rt.collection.entries.len()
                ),
                None => "Picasa".to_owned(),
            }
        };
        if let Some(win) = self.ivars().runtime.borrow().window.as_ref() {
            win.setTitle(&NSString::from_str(&title));
        }
    }

    /// 点击工具栏/侧栏/缩略图后把键盘焦点还给画布，保证方向键继续可用。
    fn focus_canvas(&self) {
        if let Some(content) = self.viewer_content()
            && let Some(win) = self.ivars().runtime.borrow().window.clone()
        {
            win.makeFirstResponder(Some(&content));
        }
    }

    /// 取消裁剪：退出裁剪模式，恢复进入前的缩放视野与面板布局。
    fn cancel_crop(&self) {
        if !self.ivars().runtime.borrow().crop_active {
            return;
        }
        let restore_rect = self.ivars().runtime.borrow_mut().cancel_crop();
        self.reapply_layout();
        if let Some(rect) = restore_rect {
            let mut rt = self.ivars().runtime.borrow_mut();
            rt.layout.image = rect;
            rt.clamp_pan();
            rt.needs_redraw = true;
        }
        // 退出裁剪后不突然弹出操作提示，等下一次交互再淡入。
        self.ivars().runtime.borrow_mut().hints_alpha = 0.0;
        NSCursor::arrowCursor().set();
        self.redraw();
        self.refresh_overlays();
        self.focus_canvas();
        let msg = self.ui_text("已取消裁剪", "已取消裁剪", "Crop canceled");
        self.set_status(msg);
    }

    /// 完成裁剪：应用选区并退出裁剪模式，回到适应窗口显示。
    fn finish_crop(&self) {
        if !self.ivars().runtime.borrow().crop_active {
            return;
        }
        let backing = self.current_backing();
        let result = self.ivars().runtime.borrow_mut().finish_crop(backing);
        match result {
            Ok(applied) => {
                if applied {
                    let job = {
                        let mut rt = self.ivars().runtime.borrow_mut();
                        if rt.lazy_edited_image {
                            rt.lazy_edited_image = false;
                            rt.collection.current_path().and_then(|path| {
                                rt.decoded
                                    .as_ref()
                                    .map(|d| (path, rt.detail_generation, d.image.clone()))
                            })
                        } else {
                            None
                        }
                    };
                    if let Some((path, generation, image)) = job {
                        async_tasks::materialize_edited(
                            &self.ivars().tasks,
                            path,
                            generation,
                            async_tasks::SendImage(image),
                        );
                    }
                }
                self.reapply_layout();
                // 退出裁剪后不突然弹出操作提示，等下一次交互再淡入。
                self.ivars().runtime.borrow_mut().hints_alpha = 0.0;
                NSCursor::arrowCursor().set();
                self.redraw();
                self.refresh_overlays();
                self.focus_canvas();
                let msg = if applied {
                    self.ui_text("已完成裁剪", "已完成裁剪", "Crop applied")
                } else {
                    self.ui_text("已退出裁剪", "已退出裁剪", "Crop closed")
                };
                self.set_status(msg);
            }
            Err(e) => {
                self.redraw();
                let prefix = self.ui_text("裁剪失败", "裁剪失敗", "Crop failed");
                self.show_error(&format!("{prefix}：{e}"));
            }
        }
    }

    /// 启动时的窗口矩形：优先恢复上次保存的位置与大小（屏幕变化时夹回可见区），
    /// 否则使用默认居中尺寸。
    fn initial_window_rect(&self) -> Rect {
        let saved = self.ivars().runtime.borrow().prefs.window_geometry;
        if let Some(g) = saved
            && g.x.is_finite()
            && g.y.is_finite()
            && g.width.is_finite()
            && g.height.is_finite()
            && g.width >= 480.0
            && g.height >= 360.0
        {
            let rect = Rect::new(g.x, g.y, g.width, g.height);
            let screens: Vec<Rect> = NSScreen::screens(self.mtm())
                .iter()
                .map(|s| {
                    let f = s.visibleFrame();
                    Rect::new(f.origin.x, f.origin.y, f.size.width, f.size.height)
                })
                .collect();
            // 至少与某块屏幕有足够重叠才认为位置仍可用（避免窗口跑到已拔掉的显示器上）。
            let visible = screens.iter().any(|s| {
                let ix = (rect.x + rect.width).min(s.x + s.width) - rect.x.max(s.x);
                let iy = (rect.y + rect.height).min(s.y + s.height) - rect.y.max(s.y);
                ix >= 160.0 && iy >= 120.0
            });
            if visible {
                return rect;
            }
            let main = self.screen_rect();
            let w = rect.width.min(main.width);
            let h = rect.height.min(main.height);
            let x = rect.x.clamp(main.x, (main.x + main.width - w).max(main.x));
            let y = rect.y.clamp(main.y, (main.y + main.height - h).max(main.y));
            return Rect::new(x, y, w, h);
        }
        self.default_window_rect()
    }

    /// 记录主窗口位置与内容区尺寸，供下次启动恢复（全屏/最小化期间跳过）。
    fn save_window_geometry(&self, win: &NSWindow) {
        if win.isMiniaturized() || win.styleMask().contains(NSWindowStyleMask::FullScreen) {
            return;
        }
        let frame = win.frame();
        let content_size = win
            .contentView()
            .map(|v| v.bounds().size)
            .unwrap_or(frame.size);
        if content_size.width < 320.0 || content_size.height < 240.0 {
            return;
        }
        let geometry = WindowGeometry {
            x: frame.origin.x,
            y: frame.origin.y,
            width: content_size.width,
            height: content_size.height,
        };
        // AppKit 的 `windowDidMove:` / `windowDidResize:` 是同步通知，可能落在
        // 主线程仍持有 runtime 借用的调用栈里（例如拖拽移动窗口）。此处用
        // try_borrow_mut 兜底：宁可跳过一次几何保存（后续窗口事件会补写），
        // 也不能让 RefCell 重入 panic 穿过 FFI 触发 abort。
        let Ok(mut rt) = self.ivars().runtime.try_borrow_mut() else {
            return;
        };
        if rt.prefs.window_geometry != Some(geometry) {
            rt.prefs.window_geometry = Some(geometry);
            rt.save_prefs();
        }
    }

    /// 默认窗口尺寸：足够宽的看图/资源管理布局，并按当前屏幕收敛。
    fn default_window_rect(&self) -> Rect {
        let screen = self.screen_rect();
        let w = 1320.0_f64.min((screen.width - 60.0).max(720.0));
        let h = 840.0_f64.min((screen.height - 60.0).max(520.0));
        Rect::new(
            screen.x + (screen.width - w) / 2.0,
            screen.y + (screen.height - h) / 2.0,
            w,
            h,
        )
    }

    /// 打开文件夹并进入「侧栏 + 底部缩略图」浏览模式，显示第一张图片。
    fn open_folder_ui(&self, path: &Path, adopt_root: bool, mtm: MainThreadMarker) {
        if self.ivars().runtime.borrow().slideshow_active {
            self.stop_slideshow(false);
        }
        {
            let mut rt = self.ivars().runtime.borrow_mut();
            rt.open_folder(path);
            // 不强制改变侧栏开关：保持用户当前选择（开关状态本身持久化）。
            rt.prefs.show_bottom_thumbnails = true;
            if adopt_root {
                rt.workspace_root = Some(path.to_path_buf());
                self.ivars().expanded_folders.borrow_mut().clear();
            }
            rt.refresh_watcher();
            rt.save_prefs();
        }
        self.ivars()
            .expanded_folders
            .borrow_mut()
            .insert(path.to_path_buf());
        if self.ivars().runtime.borrow().window.is_none() {
            let rect = self.initial_window_rect();
            self.create_viewer_window(mtm, rect);
        } else {
            self.reapply_layout();
        }
        self.request_decode();
        self.redraw();
        self.refresh_overlays();
    }

    fn handle_sidebar_action(&self, action: SidebarAction) {
        let mtm = self.mtm();
        match action {
            SidebarAction::OpenFile => {
                if let Some(p) = dialog::open_image_panel(self.language()) {
                    self.open_path(&p, false, mtm);
                }
            }
            SidebarAction::OpenFolder => {
                if let Some(p) = dialog::open_folder_panel(self.language()) {
                    self.open_folder_ui(&p, true, mtm);
                }
            }
            SidebarAction::OpenRecentFile(p) => self.open_sidebar_file(&p, mtm),
            SidebarAction::OpenRecentFolder(p) => self.open_folder_ui(&p, true, mtm),
            SidebarAction::OpenTreeFolder(p) => self.open_folder_ui(&p, false, mtm),
            SidebarAction::OpenTreeImage(p) => self.open_sidebar_file(&p, mtm),
            SidebarAction::ToggleFolder(p) => {
                let mut expanded = self.ivars().expanded_folders.borrow_mut();
                if !expanded.remove(&p) {
                    expanded.insert(p);
                }
                drop(expanded);
                self.refresh_overlays();
            }
            SidebarAction::ClearRecent => {
                let mut rt = self.ivars().runtime.borrow_mut();
                rt.prefs.recent_files.clear();
                rt.prefs.recent_folders.clear();
                rt.save_prefs();
                drop(rt);
                self.refresh_overlays();
            }
        }
    }

    /// 侧栏文件点击：仅打开当前可预览的格式；不可预览时给出状态提示（按钮本身也已禁用）。
    fn open_sidebar_file(&self, path: &Path, mtm: MainThreadMarker) {
        if !imageio::is_browsable_image(path) {
            let lang = self.ivars().runtime.borrow().prefs.language;
            self.set_status(match lang {
                Language::SimplifiedChinese => "此文件类型暂不支持预览",
                Language::TraditionalChinese => "此檔案類型暫不支援預覽",
                Language::English => "Preview not supported for this file type",
            });
            return;
        }
        self.open_path(path, false, mtm);
    }

    fn apply_sidebar_selection(&self, current_path: Option<&Path>, current_folder: Option<&Path>) {
        let Some(root) = self.ivars().sidebar_view.borrow().clone() else {
            return;
        };
        let rows = self.ivars().sidebar_rows.borrow().clone();
        walk_sidebar_buttons(&root, &rows, current_path, current_folder);
    }

    fn screen_rect(&self) -> Rect {
        let frame = NSScreen::mainScreen(self.mtm())
            .map(|s| s.visibleFrame())
            .unwrap_or(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(1440.0, 900.0),
            ));
        Rect::new(
            frame.origin.x,
            frame.origin.y,
            frame.size.width,
            frame.size.height,
        )
    }

    /// 当前内容的屏幕缩放因子（Retina 为 2.0）。
    fn current_backing(&self) -> f64 {
        {
            let rt = self.ivars().runtime.borrow();
            if let Some(w) = rt.window.as_ref() {
                let b = w.backingScaleFactor();
                if b > 0.0 {
                    return b;
                }
            }
        }
        NSScreen::mainScreen(self.mtm())
            .map(|s| s.backingScaleFactor())
            .filter(|b| *b > 0.0)
            .unwrap_or(2.0)
    }

    fn redraw(&self) {
        {
            let rt = self.ivars().runtime.borrow();
            if let Some(win) = rt.window.as_ref()
                && let Some(content) = win.contentView()
            {
                content.setNeedsDisplay(true);
            }
        }
        self.maybe_request_detail();
        self.maybe_request_hd();
    }

    /// 放大到超过显示层分辨率时，在后台按需生成更大细节代理；
    /// 生成完成前仍用显示层绘制，主线程不做任何同步重采样。
    fn maybe_request_detail(&self) {
        let Some((path, generation, max_px, from_image)) = ({
            let rt = self.ivars().runtime.borrow();
            let Some(decoded) = rt.decoded.as_ref() else {
                return;
            };
            let Some(max_px) = decoded.detail_px else {
                return;
            };
            if decoded.detail.is_some() || rt.detail_requested {
                return;
            }
            let backing = rt
                .window
                .as_ref()
                .map(|w| w.backingScaleFactor())
                .unwrap_or(2.0);
            let display_w = imageio::image_size(&decoded.display).0 as f64;
            // 目标显示像素不超过显示层分辨率时无需细节层。
            if rt.layout.image.width * backing <= display_w * 1.05 {
                return;
            }
            let Some(path) = rt.collection.current_path() else {
                return;
            };
            let from_image = if rt.edited_since_load {
                Some(decoded.image.clone())
            } else {
                None
            };
            Some((path, rt.detail_generation, max_px, from_image))
        }) else {
            return;
        };
        self.ivars().runtime.borrow_mut().detail_requested = true;
        match from_image {
            Some(image) => async_tasks::detail_proxy_from_image(
                &self.ivars().tasks,
                path,
                generation,
                async_tasks::SendImage(image),
                max_px,
            ),
            None => async_tasks::detail_proxy(&self.ivars().tasks, path, generation, max_px),
        }
    }

    /// 超大图放大到细节代理分辨率仍不够时，按需提升到原图清晰度：
    /// 1. 首次在后台构建全分辨率解码位图（只做一次）；
    /// 2. 之后每次视口变化，从原图裁出「可见区 + 20% 缓冲」按屏幕像素 1:1 渲染成
    ///    视口补丁（后台线程，通常几十毫秒），主线程只绘制视口大小的位图。
    ///
    /// 请求期间继续用显示层/细节层绘制，不阻塞主线程；平移小幅移动可直接复用缓冲补丁。
    fn maybe_request_hd(&self) {
        enum Action {
            FullHd {
                path: PathBuf,
                generation: u64,
                long_side: usize,
            },
            Patch {
                path: PathBuf,
                generation: u64,
                full: CFRetained<CGImage>,
                source: (f64, f64, f64, f64),
                out_w: usize,
                out_h: usize,
            },
        }
        let backing = self.current_backing();
        let action = {
            let mut rt = self.ivars().runtime.borrow_mut();
            let win = rt.layout.window;
            let (vw, vh) = (win.width, win.height);
            if vw < 1.0 || vh < 1.0 {
                return;
            }
            let (detail_px, iw, ih, edited, edited_image) = {
                let Some(d) = rt.decoded.as_ref() else {
                    return;
                };
                let Some(dp) = d.detail_px else {
                    return;
                };
                // 切图后台解码尚未完成：旧图不参与新图的请求，避免无谓的全图解码
                if rt.collection.current_path().as_deref() != Some(d.info.path.as_path()) {
                    return;
                }
                let edited = rt.edited_since_load;
                (
                    dp,
                    d.info.pixel_width as f64,
                    d.info.pixel_height as f64,
                    edited,
                    edited.then(|| d.image.clone()),
                )
            };
            if iw <= 0.0 || ih <= 0.0 {
                return;
            }
            let img = rt.layout.image;
            // 视口内可见的图像部分（视图坐标，左上原点）
            let vx0 = img.x.max(0.0);
            let vy0 = img.y.max(0.0);
            let vx1 = (img.x + img.width).min(vw);
            let vy1 = (img.y + img.height).min(vh);
            if vx1 - vx0 < 1.0 || vy1 - vy0 < 1.0 {
                return;
            }
            let sx = img.width / iw; // 每个原图像素占用的屏幕点数
            let sy = img.height / ih;
            if sx <= 0.0 || sy <= 0.0 {
                return;
            }
            // 细节代理的分辨率上限；屏幕需求未超过它时，细节层已足够清晰
            let (dw, dh) = tier_dims(iw, ih, detail_px);
            if img.width * backing <= dw * 1.05 && img.height * backing <= dh * 1.05 {
                return;
            }
            let Some(path) = rt.collection.current_path() else {
                return;
            };
            let generation = rt.hd_generation;
            if !edited && rt.full_hd.is_none() {
                if rt.full_hd_failed || rt.full_hd_requested {
                    return;
                }
                rt.full_hd_requested = true;
                Action::FullHd {
                    path,
                    generation,
                    long_side: iw.max(ih).round() as usize,
                }
            } else {
                if rt.patch_failed {
                    return;
                }
                // 当前可见的原图区域（原图像素坐标，左上原点）
                let need_x0 = (vx0 - img.x) / sx;
                let need_y0 = (vy0 - img.y) / sy;
                let need_w = (vx1 - vx0) / sx;
                let need_h = (vy1 - vy0) / sy;
                let tol = (need_w.max(need_h) * 0.002 + 0.5).min(4.0);
                if let Some(p) = rt.patch.as_ref() {
                    let (px, py, pw, ph) = p.source;
                    let covers = px <= need_x0 + tol
                        && py <= need_y0 + tol
                        && px + pw >= need_x0 + need_w - tol
                        && py + ph >= need_y0 + need_h - tol;
                    let (pw_px, ph_px) = imageio::image_size(&p.image);
                    let density_x = pw_px as f64 / pw.max(1.0);
                    let density_y = ph_px as f64 / ph.max(1.0);
                    let want_x = sx * backing;
                    let want_y = sy * backing;
                    if covers && density_x >= want_x * 0.97 && density_y >= want_y * 0.97 {
                        return;
                    }
                }
                if rt.patch_requested {
                    return;
                }
                // 可见区四周留缓冲：小幅平移可直接复用已有补丁；像素过多时缩小缓冲
                let mut spec = None;
                for factor in [1.0f64, 0.4, 0.0] {
                    let pad_x = ((vx1 - vx0) * 0.20 * factor).clamp(0.0, 320.0);
                    let pad_y = ((vy1 - vy0) * 0.20 * factor).clamp(0.0, 240.0);
                    let tx0 = (vx0 - pad_x).max(img.x).max(0.0);
                    let ty0 = (vy0 - pad_y).max(img.y).max(0.0);
                    let tx1 = (vx1 + pad_x).min(img.x + img.width).min(vw);
                    let ty1 = (vy1 + pad_y).min(img.y + img.height).min(vh);
                    if tx1 - tx0 < 1.0 || ty1 - ty0 < 1.0 {
                        continue;
                    }
                    let out_w = ((tx1 - tx0) * backing).round().max(1.0) as usize;
                    let out_h = ((ty1 - ty0) * backing).round().max(1.0) as usize;
                    if (out_w as u64) * (out_h as u64) <= PATCH_MAX_PIXELS {
                        spec = Some((tx0, ty0, tx1, ty1, out_w, out_h));
                        break;
                    }
                }
                let Some((tx0, ty0, tx1, ty1, out_w, out_h)) = spec else {
                    return;
                };
                let source = (
                    (tx0 - img.x) / sx,
                    (ty0 - img.y) / sy,
                    (tx1 - tx0) / sx,
                    (ty1 - ty0) / sy,
                );
                let full = if let Some(img) = edited_image {
                    img
                } else {
                    let Some(full) = rt.full_hd.clone() else {
                        return;
                    };
                    full
                };
                rt.patch_requested = true;
                Action::Patch {
                    path,
                    generation,
                    full,
                    source,
                    out_w,
                    out_h,
                }
            }
        };
        match action {
            Action::FullHd {
                path,
                generation,
                long_side,
            } => {
                async_tasks::full_resolution(&self.ivars().tasks, path, generation, long_side);
            }
            Action::Patch {
                path,
                generation,
                full,
                source,
                out_w,
                out_h,
            } => {
                async_tasks::viewport_patch(
                    &self.ivars().tasks,
                    path,
                    generation,
                    async_tasks::SendImage(full),
                    source,
                    out_w,
                    out_h,
                );
            }
        }
    }

    fn create_viewer_window(&self, mtm: MainThreadMarker, rect: Rect) -> Retained<NSWindow> {
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(
                    NSPoint::new(rect.x, rect.y),
                    NSSize::new(rect.width, rect.height),
                ),
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable
                    | NSWindowStyleMask::FullSizeContentView,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        // 邮件式一体顶栏：内容延伸到窗口顶部，交通灯悬浮在左上角与工具栏胶囊同排；
        // 标题仍保留给 Window 菜单与辅助功能，但不在界面上显示。
        window.setTitlebarAppearsTransparent(true);
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setTitle(&NSString::from_str("Picasa"));
        window.setDelegate(Some(ProtocolObject::from_ref(self)));
        // 不启用系统背景拖窗：在图片上拖拽用于平移图片，画布空白处的窗口移动由鼠标事件自行处理，
        // 避免系统抢占鼠标导致拖拽图片时整窗跟着移动。
        window.setMovableByWindowBackground(false);

        let content = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(rect.width, rect.height));
        let view = unsafe {
            PicasaContentView::initWithFrame(
                PicasaContentView::alloc(mtm),
                content,
                self.ivars().runtime.clone(),
            )
        };
        window.setContentView(Some(&view));
        window.makeFirstResponder(Some(&view));

        let backing = self.current_backing();
        {
            let mut rt = self.ivars().runtime.borrow_mut();
            rt.window = Some(window.clone());
            rt.apply_layout(
                Rect::new(0.0, 0.0, rect.width, rect.height),
                self.screen_rect(),
                backing,
            );
        }
        window.makeKeyAndOrderFront(None);
        self.refresh_overlays();
        window
    }

    fn open_path(&self, path: &Path, as_pin: bool, mtm: MainThreadMarker) {
        if !as_pin && self.ivars().runtime.borrow().slideshow_active {
            self.stop_slideshow(false);
        }
        self.ivars().prefetch.borrow_mut().take();
        self.ivars().prefetch_pending.borrow_mut().take();
        if path.is_dir() {
            self.open_folder_ui(path, true, mtm);
            return;
        }
        let pin_image = {
            let mut rt = self.ivars().runtime.borrow_mut();
            // 贴图需要立刻拿到图像，保留同步解码；看图窗口走后台解码。
            let result = if as_pin {
                rt.open_image(path)
            } else {
                rt.open_image_meta(path)
            };
            match result {
                Ok(()) => {
                    rt.refresh_watcher();
                    if !as_pin {
                        // 打开图片不改变左侧边栏与信息面板的开关状态（由用户开关并持久化）。
                        rt.save_prefs();
                    }
                    // 贴图窗口同样只绘制显示代理，避免超大图在贴图里缩放卡顿。
                    rt.decoded.as_ref().map(|d| d.display.clone())
                }
                Err(e) => {
                    rt.last_error = Some(e.to_string());
                    None
                }
            }
        };
        if as_pin {
            if let Some(img) = pin_image {
                self.create_pin_window(img, mtm);
            }
            return;
        }
        if let Some(parent) = path.parent() {
            self.ivars()
                .expanded_folders
                .borrow_mut()
                .insert(parent.to_path_buf());
        }
        if self.ivars().runtime.borrow().window.is_none() {
            let rect = self.initial_window_rect();
            self.create_viewer_window(mtm, rect);
        } else {
            self.reapply_layout();
            self.redraw();
            self.refresh_overlays();
        }
        self.request_decode();
    }

    /// 只更新缩略图按钮与侧栏行的选中态，避免翻页时重建整套控件。
    fn update_selection(&self) {
        let Some(content) = self.viewer_content() else {
            return;
        };
        let (index, current_path, current_folder, sidebar_visible) = {
            let rt = self.ivars().runtime.borrow();
            (
                rt.collection.index,
                rt.collection.current_path(),
                rt.collection.folder.clone(),
                rt.prefs.sidebar_visible,
            )
        };
        let mut buttons = Vec::new();
        collect_thumb_buttons(&content, &mut buttons);
        for btn in buttons {
            let selected = btn.tag() - THUMB_TAG_BASE == index as isize;
            crate::ui::thumbnail_bar::style_selection(&btn, selected);
        }
        if sidebar_visible {
            self.apply_sidebar_selection(current_path.as_deref(), current_folder.as_deref());
        }
        // 先把滚动位置对齐到当前项，再补齐新位置上的按钮（按钮自带正确选中态）。
        self.scroll_selection_into_view();
        self.sync_bar_window();
        self.update_title();
    }

    fn viewer_content(&self) -> Option<Retained<NSView>> {
        self.ivars()
            .runtime
            .borrow()
            .window
            .clone()
            .and_then(|w| w.contentView())
    }

    /// 把已完成的缩略图回填到现存按钮上（不重建视图）。
    fn apply_cached_thumbnails(&self) {
        let Some(content) = self.viewer_content() else {
            return;
        };
        let rt = self.ivars().runtime.borrow();
        let cache = self.ivars().thumb_cache.borrow();
        let points = rt.prefs.thumbnail_size;
        let size = thumbnail_size_px(points);
        let mut buttons = Vec::new();
        collect_thumb_buttons(&content, &mut buttons);
        for btn in buttons {
            let idx = (btn.tag() - THUMB_TAG_BASE) as usize;
            let Some(path) = rt.collection.entries.get(idx).map(|e| e.path.clone()) else {
                continue;
            };
            if let Some(cg) = cache.get(&(path, size)) {
                apply_thumbnail(&btn, cg, points);
            }
        }
    }

    /// 提交一批缩略图生成任务，已在途或已缓存的键会去重。
    fn schedule_thumbnails(&self, keys: Vec<ThumbKey>) {
        if !self.ivars().runtime.borrow().prefs.generate_thumbnails {
            return;
        }
        let cache = self.ivars().thumb_cache.borrow();
        let mut pending = self.ivars().pending_thumbs.borrow_mut();
        let fresh: Vec<ThumbKey> = keys
            .into_iter()
            .filter(|k| !cache.contains_key(k) && !pending.contains(k))
            .collect();
        if fresh.is_empty() {
            return;
        }
        pending.extend(fresh.iter().cloned());
        drop(pending);
        drop(cache);
        async_tasks::thumbnail_batch(&self.ivars().tasks, fresh);
    }

    fn set_status(&self, text: &str) {
        *self.ivars().status.borrow_mut() = Some(text.to_string());
        if let Some(win) = self.ivars().runtime.borrow().window.clone() {
            win.setTitle(&NSString::from_str(&format!("Picasa — {text}")));
        }
        if let Some(old) = self.ivars().status_timer.borrow_mut().take() {
            old.invalidate();
        }
        // 用 Common Modes 加入主 runloop：菜单跟踪或鼠标拖拽期间定时器仍会触发，
        // 避免状态文字长时间停留在标题栏（默认模式在跟踪期间被挂起）。
        let timer = unsafe {
            NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                3.0,
                self,
                objc2::sel!(clearStatus:),
                None,
                false,
            )
        };
        unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        *self.ivars().status_timer.borrow_mut() = Some(timer);
    }

    /// 后台任务结果落地（由定时器在主线程调用）。
    fn task_tick(&self) {
        // 偏好去抖写盘：即使没有后台任务也要检查。
        self.ivars().runtime.borrow().flush_prefs();
        if self.ivars().media_dirty.replace(false) {
            self.sync_bar_window();
            self.schedule_visible_media_thumbs();
        }
        let results = async_tasks::drain(&self.ivars().tasks);
        if results.is_empty() {
            return;
        }
        let content_size = self.viewer_content().map(|v| v.bounds().size);
        let mut thumb_done = false;
        let mut decode_done = false;
        let mut detail_done = false;
        let mut hd_done = false;
        let mut edited_done = false;
        let screen = self.screen_rect();
        let backing = self.current_backing();
        for result in results {
            match result {
                Ok(Payload::Thumbnail { path, size, image }) => {
                    let key = (path, size);
                    self.ivars()
                        .thumb_cache
                        .borrow_mut()
                        .insert(key.clone(), image.0);
                    self.ivars()
                        .pending_thumbs
                        .borrow_mut()
                        .retain(|k| k != &key);
                    thumb_done = true;
                }
                Ok(Payload::Decoded { path, decoded }) => {
                    let decoded = (*decoded).0;
                    let mut rt = self.ivars().runtime.borrow_mut();
                    if rt.collection.current_path().as_deref() != Some(path.as_path()) {
                        // 翻页后才返回的过期解码结果，直接丢弃。
                        continue;
                    }
                    // 模态裁剪期间一律不落地解码：打开大图时在途的解码任务、
                    // 或目录变动触发的重新解码若在此刻回填，会走 reset_for_new_image()
                    // 清掉 crop_active，静默把用户正在调整的选区退回预览界面。
                    // 结果本身与当前显示的是同一文件，直接丢弃即可；若文件确被外部
                    // 改动，FSEvents 会置位，退出裁剪后由 fs_changed_tick 补做刷新。
                    if rt.crop_blocks_decode(&path) {
                        continue;
                    }
                    // 编辑结果只在内存里、尚未写盘时，目录变化等原因触发的重新解码
                    // 不能用磁盘原图覆盖掉裁剪预览。
                    let edited_current = rt.edited_since_load
                        && rt.decoded.as_ref().is_some_and(|d| d.info.path == path);
                    if edited_current {
                        continue;
                    }
                    // 同一文件的刷新（目录变动）不能重置用户当前的缩放/视野，
                    // 否则取消裁剪后界面又跳回适应窗口；只有切图才回到默认视野。
                    let same_image = rt.decoded.as_ref().is_some_and(|d| d.info.path == path);
                    let saved_view = same_image.then(|| (rt.zoom_override, rt.free_zoom));
                    rt.original = Some(decoded.image.clone());
                    rt.decoded = Some(decoded);
                    rt.sync_current_tag_from_decoded();
                    rt.frame_index = 0;
                    rt.detail_requested = false;
                    rt.edited_since_load = false;
                    rt.detail_generation = rt.detail_generation.wrapping_add(1);
                    rt.reset_for_new_image();
                    if let Some((mode, free)) = saved_view {
                        rt.zoom_override = mode;
                        rt.free_zoom = free;
                    }
                    rt.last_error = None;
                    if rt.slideshow_active {
                        // 幻灯片始终按适应窗口展示，不受用户全局缩放模式影响。
                        rt.zoom_override = Some(ZoomMode::FitWindow);
                        rt.free_zoom = None;
                        rt.edit = EditState::default();
                    } else if let Err(e) = rt.restore_saved_edit() {
                        rt.last_error = Some(e.to_string());
                    }
                    if let Some(size) = content_size {
                        rt.apply_layout(
                            Rect::new(0.0, 0.0, size.width, size.height),
                            screen,
                            backing,
                        );
                    }
                    decode_done = true;
                }
                Ok(Payload::DecodeFailed { path, message }) => {
                    let mut rt = self.ivars().runtime.borrow_mut();
                    if rt.collection.current_path().as_deref() != Some(path.as_path()) {
                        // 过期失败结果（已切到别的图片），忽略。
                        continue;
                    }
                    if rt.crop_blocks_decode(&path) {
                        continue;
                    }
                    rt.decoded = None;
                    rt.original = None;
                    rt.edit = EditState::default();
                    rt.reset_for_new_image();
                    rt.detail_generation = rt.detail_generation.wrapping_add(1);
                    rt.last_error = Some(message);
                    rt.needs_redraw = true;
                    decode_done = true;
                }
                Ok(Payload::Detail {
                    path,
                    generation,
                    image,
                }) => {
                    let mut rt = self.ivars().runtime.borrow_mut();
                    if rt.detail_generation == generation
                        && rt.collection.current_path().as_deref() == Some(path.as_path())
                        && let Some(decoded) = rt.decoded.as_mut()
                    {
                        decoded.detail = Some(image.0);
                        detail_done = true;
                    }
                }
                Ok(Payload::FullHd {
                    path,
                    generation,
                    image,
                }) => {
                    let mut rt = self.ivars().runtime.borrow_mut();
                    if rt.hd_generation == generation
                        && rt.collection.current_path().as_deref() == Some(path.as_path())
                    {
                        rt.full_hd = Some(image.0);
                        rt.full_hd_requested = false;
                        hd_done = true;
                    }
                }
                Ok(Payload::Viewport {
                    path,
                    generation,
                    image,
                    source,
                }) => {
                    let mut rt = self.ivars().runtime.borrow_mut();
                    if rt.hd_generation == generation
                        && rt.collection.current_path().as_deref() == Some(path.as_path())
                    {
                        rt.patch_requested = false;
                        rt.patch = Some(ViewportPatch {
                            image: image.0,
                            source,
                        });
                        hd_done = true;
                    }
                }
                Ok(Payload::OcrText(text)) => {
                    self.deliver_ocr(text);
                }
                Ok(Payload::Prefetched { path, decoded }) => {
                    let still_needed =
                        self.ivars().prefetch_pending.borrow().as_deref() == Some(path.as_path());
                    if still_needed {
                        self.ivars().prefetch_pending.borrow_mut().take();
                        if self.ivars().runtime.borrow().slideshow_active {
                            *self.ivars().prefetch.borrow_mut() = Some((path, (*decoded).0));
                        }
                    }
                }
                Ok(Payload::Subject(image)) => {
                    if let Err(e) = clipboard::copy_image(&image.0) {
                        let prefix = self.ui_text(
                            "拷贝对象失败：",
                            "拷貝物件失敗：",
                            "Copy subject failed: ",
                        );
                        self.set_status(&format!("{prefix}{e}"));
                    } else {
                        self.set_status(self.ui_text(
                            "已拷贝对象到剪贴板",
                            "已拷貝物件到剪貼簿",
                            "Subject copied to clipboard",
                        ));
                    }
                }
                Ok(Payload::EditedImage {
                    path,
                    generation,
                    image,
                    display,
                }) => {
                    let mut rt = self.ivars().runtime.borrow_mut();
                    if rt.detail_generation == generation
                        && rt.collection.current_path().as_deref() == Some(path.as_path())
                        && let Some(decoded) = rt.decoded.as_mut()
                    {
                        // 物化后的全分辨率位图与显示代理都来自同一张裁剪结果，
                        // 预览不再停留在「旧显示代理的裁剪」，而是与导出内容逐像素同源。
                        decoded.image = image.0;
                        decoded.display = display.0;
                        decoded.detail = None;
                        decoded.detail_px = imageio::detail_proxy_max_pixel(
                            decoded.info.pixel_width as usize,
                            decoded.info.pixel_height as usize,
                        );
                        rt.detail_requested = false;
                        rt.lazy_edited_image = false;
                        edited_done = true;
                    }
                }
                Ok(Payload::Exported { path }) => {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| path.to_string_lossy().into_owned());
                    let prefix = self.ui_text("已导出：", "已匯出：", "Exported: ");
                    self.set_status(&format!("{prefix}{name}"));
                }
                Err(e) => {
                    if e.is_empty() {
                        continue;
                    }
                    if e.starts_with("细节代理") {
                        self.ivars().runtime.borrow_mut().detail_requested = false;
                    } else if e.starts_with("全尺寸位图") {
                        let mut rt = self.ivars().runtime.borrow_mut();
                        rt.full_hd_requested = false;
                        rt.full_hd_failed = true;
                    } else if e.starts_with("高清补丁") {
                        let mut rt = self.ivars().runtime.borrow_mut();
                        rt.patch_requested = false;
                        rt.patch_failed = true;
                    } else if e.contains("文字识别") || e.contains("Vision") {
                        self.show_ocr_toast(&e);
                    } else if e.starts_with("导出失败") {
                        self.show_error(&e);
                    }
                    self.set_status(&e);
                }
            }
        }
        if thumb_done {
            self.apply_cached_thumbnails();
        }
        if decode_done {
            self.redraw();
            self.refresh_overlays();
        } else if detail_done || hd_done {
            self.redraw();
        }
        if edited_done {
            // 显示代理升级后重新评估细节代理与 1:1 视口补丁的需求。
            self.redraw();
            self.maybe_request_detail();
            self.maybe_request_hd();
        }
        if decode_done && self.ivars().runtime.borrow().slideshow_active {
            self.prefetch_slideshow_next();
        }
    }

    /// 主图解码改为后台执行；主线程先只更新集合索引与界面状态。
    /// 在图片显示区域上播放「拷贝对象」光影扫描动画；重复触发会重新开始。
    fn start_subject_shimmer(&self) {
        self.clear_subject_shimmer();
        let Some(content) = self.viewer_content() else {
            return;
        };
        let bounds = content.bounds();
        let target = {
            let rt = self.ivars().runtime.borrow();
            if rt.decoded.is_none() {
                return;
            }
            let img = rt.layout.image;
            if img.width <= 8.0 || img.height <= 8.0 {
                return;
            }
            let x = rt.canvas_left + img.x;
            let y = bounds.size.height - img.y - img.height;
            // 裁剪到窗口内容区，避免图片放大后溢出覆盖侧栏/工具栏。
            let x0 = x.max(0.0);
            let y0 = y.max(0.0);
            let x1 = (x + img.width).min(bounds.size.width);
            let y1 = (y + img.height).min(bounds.size.height);
            if x1 - x0 <= 8.0 || y1 - y0 <= 8.0 {
                return;
            }
            NSRect::new(NSPoint::new(x0, y0), NSSize::new(x1 - x0, y1 - y0))
        };
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let view = build_shimmer(target, mtm);
        content.addSubview(&view);
        *self.ivars().shimmer_view.borrow_mut() = Some(view);
        self.ivars().shimmer_started.set(Some(Instant::now()));
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                1.0 / 50.0,
                self,
                objc2::sel!(shimmerTick:),
                None,
                true,
            )
        };
        *self.ivars().shimmer_timer.borrow_mut() = Some(timer);
    }

    /// 停止并移除光影扫描动画。
    fn clear_subject_shimmer(&self) {
        if let Some(timer) = self.ivars().shimmer_timer.borrow_mut().take() {
            timer.invalidate();
        }
        if let Some(view) = self.ivars().shimmer_view.borrow_mut().take() {
            unsafe { view.removeFromSuperview() };
        }
        self.ivars().shimmer_started.set(None);
    }

    fn request_decode(&self) {
        self.clear_subject_shimmer();
        let path = self.ivars().runtime.borrow().collection.current_path();
        if let Some(path) = path {
            async_tasks::decode_image(&self.ivars().tasks, path);
        }
    }

    /// 只改变集合状态，解码交给后台线程，避免翻页时主线程阻塞。
    fn advance_and_decode<F>(&self, f: F)
    where
        F: FnOnce(&mut Runtime),
    {
        {
            let mut rt = self.ivars().runtime.borrow_mut();
            f(&mut rt);
        }
        self.request_decode();
        self.redraw();
        self.refresh_overlays();
    }

    /// 按组件签名增量刷新窗口上的侧栏、EXIF 面板、缩略图栏、工具栏、提示与标签。
    /// 只有结构变化（开关、目录、窗口尺寸等）才重建对应组件，翻页只更新选中态。
    fn refresh_overlays(&self) {
        let Some(content) = self.viewer_content() else {
            return;
        };
        let bounds = content.bounds();
        let (w, h) = (bounds.size.width, bounds.size.height);

        let (
            sidebar_visible,
            info_visible,
            chrome_visible,
            hints_visible,
            hints_alpha,
            slideshow_active,
            slideshow_paused,
            prefs,
            paths_len,
            index,
            folder,
            workspace_root,
            info,
            detail_gen,
            current_path,
            current_color_tag,
            empty,
            crop_active,
            last_error,
            immersive,
        ) = {
            let rt = self.ivars().runtime.borrow();
            (
                rt.prefs.sidebar_visible,
                rt.prefs.info_visible,
                rt.chrome_visible,
                rt.hints_visible,
                rt.hints_alpha,
                rt.slideshow_active,
                rt.slideshow_paused,
                rt.prefs.clone(),
                rt.collection.entries.len(),
                rt.collection.index,
                rt.collection.folder.clone(),
                rt.workspace_root.clone(),
                rt.decoded.as_ref().map(|d| d.info.clone()),
                rt.detail_generation,
                rt.collection.current_path(),
                rt.collection
                    .current()
                    .map(|e| e.color_tag.code())
                    .unwrap_or(0),
                rt.collection.entries.is_empty(),
                rt.crop_active,
                rt.last_error.clone(),
                rt.immersive,
            )
        };
        let lang = lang_code(prefs.language);
        // 幻灯片播放时进入沉浸演示：隐藏侧栏/信息面板/缩略图/工具栏与提示。
        // 裁剪编辑时隐藏侧栏/信息面板/缩略图栏，使图片与四角调节柄占据完整画布。
        let sidebar_visible = sidebar_visible && !slideshow_active && !crop_active && !immersive;
        // 关闭「自动隐藏标题栏与工具条」时，chrome 常驻显示，单击画布不再切换。
        let chrome_visible = if prefs.auto_hide_chrome {
            chrome_visible
        } else {
            true
        };
        let toolbar_visible =
            chrome_visible && prefs.show_toolbar && !slideshow_active && !immersive;
        if let Some(win) = self.ivars().runtime.borrow().window.as_ref() {
            win.setTitlebarAppearsTransparent(true);
        }
        let panel_visible = (info_visible || prefs.tags_panel_visible)
            && info.is_some()
            && !slideshow_active
            && !crop_active
            && !immersive;
        let bar_visible = prefs.show_bottom_thumbnails
            && !empty
            && !slideshow_active
            && !crop_active
            && !immersive;
        let left = if sidebar_visible { SIDEBAR_WIDTH } else { 0.0 };
        let right = if panel_visible { INFO_PANEL_WIDTH } else { 0.0 };
        let bar_h = if bar_visible {
            bar_height(prefs.thumbnail_size)
        } else {
            0.0
        };
        let canvas_w = (w - left - right).max(1.0);
        let canvas_h = (h - bar_h).max(1.0);
        let top_inset = if toolbar_visible {
            TOP_BAR_HEIGHT + 6.0
        } else {
            // 工具栏隐藏时仍为左上角交通灯留出安全区。
            36.0
        };
        // 右侧边栏开启时，提示卡片固定到其底部并常驻显示；否则悬浮在画布左下角淡入淡出。
        let hints_enabled = hints_visible
            && prefs.show_hints
            && chrome_visible
            && !empty
            && !slideshow_active
            && !crop_active;
        let docked_hints = hints_enabled && panel_visible;
        let hints_h = if docked_hints {
            hints_height(&prefs)
        } else {
            0.0
        };
        self.ivars().hints_docked.set(docked_hints);
        if docked_hints && let Some(old) = self.ivars().hints_timer.borrow_mut().take() {
            old.invalidate();
        }

        // ---- 左侧边栏 ----
        if sidebar_visible {
            let (expanded, sig) = {
                let expanded = self.ivars().expanded_folders.borrow().clone();
                let mut hasher = DefaultHasher::new();
                prefs.recent_files.hash(&mut hasher);
                prefs.recent_folders.hash(&mut hasher);
                lang.hash(&mut hasher);
                workspace_root.hash(&mut hasher);
                folder.hash(&mut hasher);
                paths_len.hash(&mut hasher);
                for p in &expanded {
                    p.hash(&mut hasher);
                }
                top_inset.to_bits().hash(&mut hasher);
                (expanded, hasher.finish())
            };
            if sig != self.ivars().sidebar_sig.get() || self.ivars().sidebar_view.borrow().is_none()
            {
                let scroll_y = self.sidebar_scroll_offset();
                let (view, rows) = build_sidebar(
                    &prefs,
                    SIDEBAR_WIDTH,
                    h,
                    top_inset,
                    workspace_root.as_deref(),
                    folder.as_deref(),
                    current_path.as_deref(),
                    &expanded,
                    self,
                );
                view.setFrame(NSRect::new(
                    NSPoint::new(0.0, 0.0),
                    NSSize::new(SIDEBAR_WIDTH, h),
                ));
                if let Some(old) = self.ivars().sidebar_view.borrow_mut().take() {
                    unsafe { old.removeFromSuperview() };
                }
                content.addSubview(&view);
                *self.ivars().sidebar_view.borrow_mut() = Some(view);
                *self.ivars().sidebar_rows.borrow_mut() = rows;
                self.ivars().sidebar_sig.set(sig);
                self.set_sidebar_scroll(scroll_y);
            } else {
                self.resize_sidebar(h);
            }
        } else if let Some(old) = self.ivars().sidebar_view.borrow_mut().take() {
            unsafe { old.removeFromSuperview() };
            self.ivars().sidebar_sig.set(0);
            self.ivars().sidebar_rows.borrow_mut().clear();
        }

        // ---- 右侧 EXIF 面板 ----
        if panel_visible && let Some(info) = info.as_ref() {
            let mut hasher = DefaultHasher::new();
            info.path.hash(&mut hasher);
            detail_gen.hash(&mut hasher);
            lang.hash(&mut hasher);
            current_color_tag.hash(&mut hasher);
            info.finder_tags.hash(&mut hasher);
            info_visible.hash(&mut hasher);
            prefs.tags_panel_visible.hash(&mut hasher);
            prefs.display_unit.hash(&mut hasher);
            h.to_bits().hash(&mut hasher);
            top_inset.to_bits().hash(&mut hasher);
            hints_h.to_bits().hash(&mut hasher);
            let sig = hasher.finish();
            if sig != self.ivars().info_sig.get() || self.ivars().info_view.borrow().is_none() {
                let panel = build_info_panel(
                    info,
                    &prefs,
                    h,
                    top_inset,
                    info_visible,
                    prefs.tags_panel_visible,
                    hints_h,
                    self,
                );
                panel.setFrameOrigin(NSPoint::new(w - INFO_PANEL_WIDTH, 0.0));
                if let Some(old) = self.ivars().info_view.borrow_mut().take() {
                    unsafe { old.removeFromSuperview() };
                }
                content.addSubview(&panel);
                *self.ivars().info_view.borrow_mut() = Some(panel);
                self.ivars().info_sig.set(sig);
            } else if let Some(panel) = self.ivars().info_view.borrow().as_ref() {
                panel.setFrameOrigin(NSPoint::new(w - INFO_PANEL_WIDTH, 0.0));
            }
        } else if let Some(old) = self.ivars().info_view.borrow_mut().take() {
            unsafe { old.removeFromSuperview() };
            self.ivars().info_sig.set(0);
        }

        // ---- 底部缩略图栏 ----
        if bar_visible {
            let mut hasher = DefaultHasher::new();
            folder.hash(&mut hasher);
            paths_len.hash(&mut hasher);
            prefs.thumbnail_size.to_bits().hash(&mut hasher);
            canvas_w.to_bits().hash(&mut hasher);
            let sig = hasher.finish();
            if sig != self.ivars().bar_sig.get() || self.ivars().bar_view.borrow().is_none() {
                let bar = {
                    let rt = self.ivars().runtime.borrow();
                    let cache = self.ivars().thumb_cache.borrow();
                    build_bar(
                        &rt.collection.entries,
                        index,
                        prefs.thumbnail_size,
                        self,
                        &cache,
                        canvas_w,
                    )
                };
                bar.setFrame(NSRect::new(
                    NSPoint::new(left, 0.0),
                    NSSize::new(canvas_w, bar_h),
                ));
                if let Some(old) = self.ivars().bar_view.borrow_mut().take() {
                    unsafe { old.removeFromSuperview() };
                }
                content.addSubview(&bar);
                *self.ivars().bar_view.borrow_mut() = Some(bar.clone());
                self.ivars().bar_sig.set(sig);
                self.attach_media_scroll(bar);
            } else if let Some(bar) = self.ivars().bar_view.borrow().as_ref() {
                bar.setFrame(NSRect::new(
                    NSPoint::new(left, 0.0),
                    NSSize::new(canvas_w, bar_h),
                ));
            }
        } else if let Some(old) = self.ivars().bar_view.borrow_mut().take() {
            unsafe { old.removeFromSuperview() };
            self.ivars().bar_sig.set(0);
            self.detach_media_scroll();
        }

        // ---- 顶部工具栏（横跨整窗，左中右分布）----
        {
            let state = ToolbarState {
                sidebar: sidebar_visible,
                info: info_visible,
                tags: prefs.tags_panel_visible,
                thumbnails: prefs.show_bottom_thumbnails,
                ocr_button: prefs.show_ocr_button && prefs.ocr_enabled,
                playing: slideshow_active,
                cropping: crop_active,
            };
            let mut hasher = DefaultHasher::new();
            toolbar_visible.hash(&mut hasher);
            w.to_bits().hash(&mut hasher);
            lang.hash(&mut hasher);
            state.sidebar.hash(&mut hasher);
            state.info.hash(&mut hasher);
            state.tags.hash(&mut hasher);
            state.thumbnails.hash(&mut hasher);
            state.ocr_button.hash(&mut hasher);
            state.playing.hash(&mut hasher);
            state.cropping.hash(&mut hasher);
            let sig = hasher.finish();
            if toolbar_visible {
                let frame = NSRect::new(
                    NSPoint::new(0.0, h - TOP_BAR_HEIGHT),
                    NSSize::new(w, TOP_BAR_HEIGHT),
                );
                if sig != self.ivars().toolbar_sig.get()
                    || self.ivars().toolbar_view.borrow().is_none()
                {
                    let toolbar = build_toolbar(self, w, state, prefs.language);
                    toolbar.setFrame(frame);
                    if let Some(old) = self.ivars().toolbar_view.borrow_mut().take() {
                        unsafe { old.removeFromSuperview() };
                    }
                    content.addSubview(&toolbar);
                    *self.ivars().toolbar_view.borrow_mut() = Some(toolbar);
                    self.ivars().toolbar_sig.set(sig);
                } else if let Some(tb) = self.ivars().toolbar_view.borrow().as_ref() {
                    tb.setFrame(frame);
                }
            } else if let Some(old) = self.ivars().toolbar_view.borrow_mut().take() {
                unsafe { old.removeFromSuperview() };
                self.ivars().toolbar_sig.set(0);
            }
        }

        // ---- 裁剪浮动按钮（取消 / 完成）----
        if crop_active {
            let mut hasher = DefaultHasher::new();
            lang.hash(&mut hasher);
            crop_active.hash(&mut hasher);
            let sig = hasher.finish();
            let bottom_margin = 26.0;
            if sig != self.ivars().crop_bar_sig.get()
                || self.ivars().crop_bar_view.borrow().is_none()
            {
                let (bar, bw, _bh) = build_crop_bar(prefs.language, self);
                let x = ((w - bw) / 2.0).max(12.0);
                bar.setFrameOrigin(NSPoint::new(x, bottom_margin));
                if let Some(old) = self.ivars().crop_bar_view.borrow_mut().take() {
                    unsafe { old.removeFromSuperview() };
                }
                content.addSubview(&bar);
                *self.ivars().crop_bar_view.borrow_mut() = Some(bar);
                self.ivars().crop_bar_sig.set(sig);
            } else if let Some(bar) = self.ivars().crop_bar_view.borrow().as_ref() {
                let bw = bar.frame().size.width;
                bar.setFrameOrigin(NSPoint::new(((w - bw) / 2.0).max(12.0), bottom_margin));
            }
        } else if let Some(old) = self.ivars().crop_bar_view.borrow_mut().take() {
            unsafe { old.removeFromSuperview() };
            self.ivars().crop_bar_sig.set(0);
        }

        // ---- 操作提示 ----
        let mut hasher = DefaultHasher::new();
        hints_enabled.hash(&mut hasher);
        docked_hints.hash(&mut hasher);
        lang.hash(&mut hasher);
        prefs.display_unit.hash(&mut hasher);
        prefs.wheel_base.hash(&mut hasher);
        prefs.drag_action.hash(&mut hasher);
        prefs.double_click_action.hash(&mut hasher);
        prefs.global_pin_shortcut.hash(&mut hasher);
        for action in [
            Action::Previous,
            Action::Next,
            Action::ZoomIn,
            Action::ZoomOut,
            Action::CloseWindow,
        ] {
            prefs.shortcut(action).hash(&mut hasher);
        }
        let hints_sig = hasher.finish();
        if hints_enabled {
            if hints_sig != self.ivars().hints_sig.get()
                || self.ivars().hints_view.borrow().is_none()
            {
                let (hints, _) = build_hints(&prefs, docked_hints);
                if let Some(old) = self.ivars().hints_view.borrow_mut().take() {
                    unsafe { old.removeFromSuperview() };
                }
                content.addSubview(&hints);
                *self.ivars().hints_view.borrow_mut() = Some(hints);
                self.ivars().hints_sig.set(hints_sig);
            }
            if let Some(view) = self.ivars().hints_view.borrow().as_ref() {
                if docked_hints {
                    view.setFrame(NSRect::new(
                        NSPoint::new(w - INFO_PANEL_WIDTH, 0.0),
                        NSSize::new(INFO_PANEL_WIDTH, hints_h),
                    ));
                    view.setAlphaValue(1.0);
                    view.setHidden(false);
                } else {
                    view.setFrameOrigin(NSPoint::new(left + 12.0, bar_h + 12.0));
                    view.setAlphaValue(hints_alpha);
                    view.setHidden(hints_alpha <= 0.0);
                }
            }
        } else if let Some(old) = self.ivars().hints_view.borrow_mut().take() {
            unsafe { old.removeFromSuperview() };
            self.ivars().hints_sig.set(0);
        }

        // ---- 幻灯片底部控制条 ----
        if slideshow_active {
            let file_name = current_path
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut hasher = DefaultHasher::new();
            lang.hash(&mut hasher);
            index.hash(&mut hasher);
            paths_len.hash(&mut hasher);
            slideshow_paused.hash(&mut hasher);
            file_name.hash(&mut hasher);
            w.to_bits().hash(&mut hasher);
            h.to_bits().hash(&mut hasher);
            let sig = hasher.finish();
            if sig != self.ivars().slideshow_hud_sig.get()
                || self.ivars().slideshow_hud.borrow().is_none()
            {
                let (hud, _width) = build_slideshow_hud(
                    &prefs,
                    &file_name,
                    index,
                    paths_len,
                    slideshow_paused,
                    self,
                );
                let frame = hud.frame();
                hud.setFrameOrigin(NSPoint::new(((w - frame.size.width) / 2.0).max(0.0), 26.0));
                if let Some(old) = self.ivars().slideshow_hud.borrow_mut().take() {
                    unsafe { old.removeFromSuperview() };
                }
                content.addSubview(&hud);
                *self.ivars().slideshow_hud.borrow_mut() = Some(hud);
                self.ivars().slideshow_hud_sig.set(sig);
            } else if let Some(hud) = self.ivars().slideshow_hud.borrow().as_ref() {
                let width = hud.frame().size.width;
                hud.setFrameOrigin(NSPoint::new(((w - width) / 2.0).max(0.0), 26.0));
            }
        } else if let Some(old) = self.ivars().slideshow_hud.borrow_mut().take() {
            unsafe { old.removeFromSuperview() };
            self.ivars().slideshow_hud_sig.set(0);
        }

        // ---- 空状态 / 解码失败提示 ----
        // 文件夹为空时提示无可显示图片；有图片但当前解码失败（损坏/不受支持）时
        // 明确告知用户，而不是只留一片空白让用户误以为仍在加载。
        let state_message: Option<String> = if empty {
            Some(
                match (folder.is_some(), prefs.language) {
                    (true, Language::SimplifiedChinese) => "此文件夹中没有可显示的图片",
                    (true, Language::TraditionalChinese) => "此資料夾中沒有可顯示的圖片",
                    (true, Language::English) => "No displayable images in this folder",
                    (false, Language::SimplifiedChinese) => "从左侧打开图片或文件夹开始浏览",
                    (false, Language::TraditionalChinese) => "從左側開啟圖片或資料夾開始瀏覽",
                    (false, Language::English) => {
                        "Open an image or folder from the sidebar to start"
                    }
                }
                .to_owned(),
            )
        } else if info.is_none() && last_error.is_some() {
            Some(
                match prefs.language {
                    Language::SimplifiedChinese => "无法显示此图片（文件可能已损坏或格式不受支持）",
                    Language::TraditionalChinese => {
                        "無法顯示此圖片（檔案可能已損壞或格式不受支援）"
                    }
                    Language::English => {
                        "Cannot display this image (the file may be corrupted or unsupported)"
                    }
                }
                .to_owned(),
            )
        } else {
            None
        };
        if let Some(text) = state_message.as_deref() {
            let existing = self.ivars().empty_view.borrow().clone();
            let same_text = existing
                .as_ref()
                .and_then(|v| v.downcast_ref::<NSTextField>())
                .is_some_and(|f| f.stringValue().to_string() == text);
            if !same_text {
                if let Some(old) = existing {
                    unsafe { old.removeFromSuperview() };
                }
                let mtm = self.mtm();
                let label = NSTextField::labelWithString(&NSString::from_str(text), mtm);
                label.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize(15.0)));
                let color = NSColor::colorWithRed_green_blue_alpha(1.0, 1.0, 1.0, 0.55);
                label.setTextColor(Some(&color));
                label.setAlignment(objc2_app_kit::NSTextAlignment::Center);
                label.setDrawsBackground(false);
                let lw = (canvas_w - 40.0).clamp(120.0, 520.0);
                label.setFrame(NSRect::new(
                    NSPoint::new(
                        left + (canvas_w - lw) / 2.0,
                        bar_h + (canvas_h - 24.0) / 2.0,
                    ),
                    NSSize::new(lw, 24.0),
                ));
                content.addSubview(&label);
                *self.ivars().empty_view.borrow_mut() = Some(label.into_super().into_super());
            } else if let Some(label) = self.ivars().empty_view.borrow().as_ref() {
                let lw = (canvas_w - 40.0).clamp(120.0, 520.0);
                label.setFrame(NSRect::new(
                    NSPoint::new(
                        left + (canvas_w - lw) / 2.0,
                        bar_h + (canvas_h - 24.0) / 2.0,
                    ),
                    NSSize::new(lw, 24.0),
                ));
            }
        } else if let Some(old) = self.ivars().empty_view.borrow_mut().take() {
            unsafe { old.removeFromSuperview() };
        }

        // 层级修正：侧栏 / 信息面板 / 缩略图栏在重建时会重新 addSubview 到最顶层，
        // 会把横跨整窗的工具栏两侧图标盖住；每次刷新后统一把浮层提到最上层。
        if let Some(tb) = self.ivars().toolbar_view.borrow().as_ref() {
            content.addSubview_positioned_relativeTo(tb, NSWindowOrderingMode::Above, None);
        }
        if let Some(hints) = self.ivars().hints_view.borrow().as_ref() {
            content.addSubview_positioned_relativeTo(hints, NSWindowOrderingMode::Above, None);
        }
        if let Some(hud) = self.ivars().slideshow_hud.borrow().as_ref() {
            content.addSubview_positioned_relativeTo(hud, NSWindowOrderingMode::Above, None);
        }
        if let Some(bar) = self.ivars().crop_bar_view.borrow().as_ref() {
            content.addSubview_positioned_relativeTo(bar, NSWindowOrderingMode::Above, None);
        }

        self.update_selection();
        self.schedule_visible_media_thumbs();
    }

    fn create_pin_window(&self, image: CFRetained<CGImage>, mtm: MainThreadMarker) {
        let prefs = self.ivars().runtime.borrow().prefs.clone();
        let (iw, ih) = imageio::image_size(&image);
        let iw = iw.max(1) as f64;
        let ih = ih.max(1) as f64;
        // 按最长边适配到合适预览尺寸（最多 100% 原始像素），完整展示整张图片。
        let fit = (PIN_MAX_WIDTH / iw).min(PIN_MAX_HEIGHT / ih).min(1.0);
        let base_w = (iw * fit).clamp(PIN_MIN_SIDE, PIN_MAX_WIDTH);
        let base_h = (ih * fit).clamp(PIN_MIN_SIDE, PIN_MAX_HEIGHT);

        // 显示在当前看图窗口所在的屏幕中央（多屏时跟随窗口），多张贴图逐个错开。
        let visible = {
            let rt = self.ivars().runtime.borrow();
            rt.window
                .as_ref()
                .and_then(|w| w.screen())
                .map(|s| s.visibleFrame())
                .or_else(|| NSScreen::mainScreen(mtm).map(|s| s.visibleFrame()))
                .unwrap_or(NSRect::new(
                    NSPoint::new(0.0, 0.0),
                    NSSize::new(1440.0, 900.0),
                ))
        };
        let (x, y) = {
            let count = self.ivars().runtime.borrow().pins.len();
            let offset = ((count % 8) as f64) * 24.0;
            let min_x = visible.origin.x;
            let min_y = visible.origin.y;
            let max_x = (visible.origin.x + visible.size.width - base_w).max(min_x);
            let max_y = (visible.origin.y + visible.size.height - base_h).max(min_y);
            let cx = min_x + (visible.size.width - base_w) / 2.0 + offset;
            let cy = min_y + (visible.size.height - base_h) / 2.0 - offset;
            (cx.clamp(min_x, max_x), cy.clamp(min_y, max_y))
        };

        let panel = PicasaPinPanel::new(
            mtm,
            NSRect::new(NSPoint::new(x, y), NSSize::new(base_w, base_h)),
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel,
        );
        panel.setFloatingPanel(true);
        panel.setHidesOnDeactivate(false);
        panel.setBecomesKeyOnlyIfNeeded(false);
        panel.setLevel(NSFloatingWindowLevel);
        panel.setHasShadow(prefs.pin_shadow);
        panel.setOpaque(false);
        panel.setAlphaValue(prefs.pin_opacity);
        unsafe { panel.setReleasedWhenClosed(false) };
        let view = unsafe {
            PicasaPinView::initWithFrame(
                PicasaPinView::alloc(mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(base_w, base_h)),
                image,
                (base_w, base_h),
                self.ivars().runtime.clone(),
            )
        };
        // 关闭按钮：macOS 交通灯风格红色圆形关闭按钮，仅鼠标进入图片区域时显示。
        let close = PinCloseButton::new(NSRect::new(
            NSPoint::new(8.0, base_h - 8.0 - PIN_CLOSE_SIZE),
            NSSize::new(PIN_CLOSE_SIZE, PIN_CLOSE_SIZE),
        ));
        close.setBordered(false);
        close.setRefusesFirstResponder(true);
        close.setTitle(&NSString::from_str(""));
        if let Some(symbol) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str("xmark"),
            None,
        ) {
            close.setImage(Some(&symbol));
            close.setImagePosition(NSCellImagePosition::ImageOnly);
            let cfg = unsafe {
                NSImageSymbolConfiguration::configurationWithPointSize_weight(
                    9.0,
                    NSFontWeightSemibold,
                )
            };
            close.setSymbolConfiguration(Some(&cfg));
        }
        // macOS 关闭按钮：红底 + 深色 × 字符，带细描边；非激活时同样可见。
        let glyph = NSColor::colorWithRed_green_blue_alpha(0.30, 0.02, 0.02, 0.88);
        close.setContentTintColor(Some(&glyph));
        let tip = match prefs.language {
            Language::SimplifiedChinese => "关闭（Esc）",
            Language::TraditionalChinese => "關閉（Esc）",
            Language::English => "Close (Esc)",
        };
        close.setToolTip(Some(&NSString::from_str(tip)));
        close.setWantsLayer(true);
        if let Some(layer) = close.layer() {
            let bg = NSColor::colorWithRed_green_blue_alpha(1.0, 0.373, 0.341, 0.96);
            layer.setBackgroundColor(Some(&bg.CGColor()));
            layer.setCornerRadius(PIN_CLOSE_SIZE / 2.0);
            layer.setMasksToBounds(true);
            layer.setBorderWidth(0.6);
            let border = NSColor::colorWithRed_green_blue_alpha(0.36, 0.03, 0.02, 0.38);
            layer.setBorderColor(Some(&border.CGColor()));
        }
        unsafe {
            close.setTarget(Some(&view));
            close.setAction(Some(objc2::sel!(closePin:)));
        }
        close.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewMinYMargin | NSAutoresizingMaskOptions::ViewMaxXMargin,
        );
        close.setHidden(true);
        view.set_close_button(close.clone().into_super());
        view.addSubview(&close);

        panel.setContentView(Some(&view));
        panel.orderFront(None);
        self.ivars()
            .runtime
            .borrow_mut()
            .pins
            .push(panel.into_super());
    }

    fn jump_to_index(&self, index: usize) {
        let (len, reveal) = {
            let mut rt = self.ivars().runtime.borrow_mut();
            let len = rt.collection.entries.len();
            // 点击缩略图时若顶部工具栏此前被隐藏，自动重新调出。
            let reveal = rt.prefs.show_toolbar && !rt.chrome_visible;
            if reveal {
                rt.chrome_visible = true;
            }
            (len, reveal)
        };
        if index >= len {
            return;
        }
        let _ = reveal;
        self.advance_and_decode(|rt| {
            rt.collection.index = index;
            rt.edit = Default::default();
        });
    }

    /// 当前界面语言；系统级对话框的文案要跟着偏好设置走。
    fn language(&self) -> Language {
        self.ivars().runtime.borrow().prefs.language
    }

    /// 把「隐藏程序坞图标」偏好排到下一次 runloop 再应用。
    /// 切换激活策略会让 AppKit 拆除菜单栏、Dock 图块并派发 deactivate / window
    /// / bounds 通知，直接在控件的 action 调用栈里调用既可能触发 AppKit 自身
    /// 的重入，也可能让定时器回调撞上尚未释放的 `runtime.borrow_mut()`。
    fn schedule_dock_icon_policy(&self) {
        unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                0.0,
                self,
                objc2::sel!(applyDockIconPreference:),
                None,
                false,
            );
        }
    }

    /// 按当前偏好设置应用激活策略；仅在策略确实不同时调用 AppKit。
    /// 调用方必须保证未持有 `runtime` 借用（见 `schedule_dock_icon_policy`）。
    fn apply_dock_icon_preference(&self) {
        let hide = self.ivars().runtime.borrow().prefs.hide_dock_icon;
        let desired = activation_policy_for(hide);
        let app = NSApplication::sharedApplication(self.mtm());
        let changed = app.activationPolicy() != desired;
        if changed && !app.setActivationPolicy(desired) {
            self.show_error(self.ui_text(
                "切换程序坞图标失败，请重新启动应用使该设置生效",
                "切換 Dock 圖示失敗，請重新啟動程式使此設定生效",
                "Could not change the Dock icon setting; restart the app to apply it",
            ));
        }
        // Accessory 没有菜单栏也没有 Dock 图标，必须同步状态栏入口，
        // 否则用户无法再打开偏好设置把开关改回来。
        self.sync_status_item();
        if changed {
            // 切换策略会让 AppKit 同步/异步派发 applicationDidResignActive，
            // 把窗口推到别的 app 后面（用户感知为「闪退」）。策略稳定后重新激活。
            self.schedule_reclaim_frontmost();
        }
    }

    /// 策略切换后的下一次 runloop 再激活，避开 AppKit 自身的 deactivate 派发。
    fn schedule_reclaim_frontmost(&self) {
        unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                0.05,
                self,
                objc2::sel!(reclaimFrontmost:),
                None,
                false,
            );
        }
    }

    /// 把应用的全部窗口带回前台。accessory 应用可以被程序化激活，但不会
    /// 拥有系统菜单栏（ownsMenuBar 恒为 false），菜单由状态栏入口承载。
    fn reclaim_frontmost(&self) {
        let app = NSApplication::sharedApplication(self.mtm());
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        #[allow(deprecated)]
        let options = NSApplicationActivationOptions::ActivateAllWindows
            | NSApplicationActivationOptions::ActivateIgnoringOtherApps;
        NSRunningApplication::currentApplication().activateWithOptions(options);
    }

    /// 隐藏 Dock 图标时创建菜单栏状态项，恢复时移除。
    /// 状态项菜单复用 `menuAction:` 分派，与原有命令 tag 一致。
    fn sync_status_item(&self) {
        let hide = self.ivars().runtime.borrow().prefs.hide_dock_icon;
        let mut slot = self.ivars().status_item.borrow_mut();
        if !hide {
            if let Some(item) = slot.take() {
                NSStatusBar::systemStatusBar().removeStatusItem(&item);
            }
            return;
        }
        if let Some(item) = slot.as_ref() {
            // 已存在时只重建菜单（语言切换等场景需要同步文案）。
            let prefs = self.ivars().runtime.borrow().prefs.clone();
            let menu = status_bar_menu(self, &prefs);
            item.setMenu(Some(&menu));
            return;
        }
        let mtm = self.mtm();
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSSquareStatusItemLength);
        if let Some(button) = item.button(mtm) {
            let icon_data = unsafe {
                NSData::initWithBytes_length(
                    NSData::alloc(),
                    APP_ICON_PNG.as_ptr().cast(),
                    APP_ICON_PNG.len(),
                )
            };
            if let Some(image) = NSImage::initWithData(NSImage::alloc(), &icon_data) {
                image.setSize(NSSize::new(18.0, 18.0));
                image.setTemplate(true);
                button.setImage(Some(&image));
            } else {
                button.setTitle(&NSString::from_str("P"));
            }
            button.setToolTip(Some(&NSString::from_str("Picasa")));
        }
        // 系统菜单栏在 accessory 策略下不会出现，状态项菜单承载完整命令集。
        let prefs = self.ivars().runtime.borrow().prefs.clone();
        let menu = status_bar_menu(self, &prefs);
        item.setMenu(Some(&menu));
        *slot = Some(item);
    }

    fn ui_text(&self, zh: &'static str, tw: &'static str, en: &'static str) -> &'static str {
        match self.ivars().runtime.borrow().prefs.language {
            Language::SimplifiedChinese => zh,
            Language::TraditionalChinese => tw,
            Language::English => en,
        }
    }

    /// 错误提示统一在这里注入当前语言，调用点只需关心消息内容。
    fn show_error(&self, message: &str) {
        dialog::show_error(message, self.language());
    }

    fn toggle_slideshow(&self) {
        if self.ivars().runtime.borrow().slideshow_active {
            self.stop_slideshow(true);
        } else {
            self.start_slideshow();
        }
    }

    /// 开始幻灯片播放：进入沉浸式全屏演示、隐藏界面浮层、显示底部控制条，
    /// 并立即预解码下一张以便无缝切换。
    fn start_slideshow(&self) {
        let has_image = {
            let rt = self.ivars().runtime.borrow();
            !rt.collection.entries.is_empty() && rt.decoded.is_some()
        };
        if !has_image {
            let msg = self.ui_text(
                "当前没有可播放的图片",
                "目前沒有可播放的圖片",
                "No image to play",
            );
            self.set_status(msg);
            return;
        }
        let backing = self.current_backing();
        let (win, enter_fullscreen) = {
            let mut rt = self.ivars().runtime.borrow_mut();
            if rt.slideshow_active {
                return;
            }
            rt.slideshow_active = true;
            rt.slideshow_paused = false;
            rt.slideshow_saved_chrome = rt.chrome_visible;
            rt.slideshow_saved_zoom = Some((rt.zoom_override, rt.free_zoom));
            rt.chrome_visible = false;
            rt.clear_crop_state();
            rt.set_zoom_override(ZoomMode::FitWindow, backing);
            // 进入系统全屏演示（若已在全屏则保持现状，退出时不重复切换）。
            // 注意：`toggleFullScreen` 会同步回调 `windowDidResize:`，
            // 必须先在作用域内释放 `runtime` 借用再调用，避免 RefCell 重入 panic。
            let win = rt.window.clone();
            let enter_fullscreen = win
                .as_ref()
                .is_some_and(|w| !w.styleMask().contains(NSWindowStyleMask::FullScreen));
            if enter_fullscreen {
                rt.slideshow_entered_fullscreen = true;
            }
            (win, enter_fullscreen)
        };
        if let Some(win) = win {
            win.setBackgroundColor(Some(&NSColor::blackColor()));
            if enter_fullscreen {
                win.toggleFullScreen(None);
            }
        }
        let interval = self.ivars().runtime.borrow().prefs.slideshow_interval;
        self.ivars().slideshow.borrow_mut().start(interval, self);
        self.reapply_layout();
        self.refresh_overlays();
        self.redraw();
        self.prefetch_slideshow_next();
    }

    /// 结束幻灯片播放：恢复界面/缩放/全屏状态，并给出明确的结束提示。
    fn stop_slideshow(&self, show_status: bool) {
        if !self.ivars().runtime.borrow().slideshow_active {
            return;
        }
        self.ivars().slideshow.borrow_mut().stop();
        *self.ivars().prefetch.borrow_mut() = None;
        self.ivars().prefetch_pending.borrow_mut().take();
        let (win, exit_fullscreen) = {
            let mut rt = self.ivars().runtime.borrow_mut();
            rt.slideshow_active = false;
            rt.slideshow_paused = false;
            rt.chrome_visible = rt.slideshow_saved_chrome;
            if let Some((zoom_override, free_zoom)) = rt.slideshow_saved_zoom.take() {
                rt.zoom_override = zoom_override;
                rt.free_zoom = free_zoom;
            }
            let entered = std::mem::take(&mut rt.slideshow_entered_fullscreen);
            let win = rt.window.clone();
            let exit_fullscreen = entered
                && win
                    .as_ref()
                    .is_some_and(|w| w.styleMask().contains(NSWindowStyleMask::FullScreen));
            (win, exit_fullscreen)
        };
        if let Some(win) = win {
            win.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
            if exit_fullscreen {
                win.toggleFullScreen(None);
            }
        }
        self.reapply_layout();
        self.refresh_overlays();
        self.redraw();
        if show_status {
            let msg = self.ui_text("幻灯片播放已结束", "投影片播放已結束", "Slideshow ended");
            self.set_status(msg);
        }
    }

    fn toggle_slideshow_pause(&self) {
        let paused = {
            let mut rt = self.ivars().runtime.borrow_mut();
            if !rt.slideshow_active {
                return;
            }
            rt.slideshow_paused = !rt.slideshow_paused;
            rt.slideshow_paused
        };
        if paused {
            self.ivars().slideshow.borrow_mut().stop();
        } else {
            let interval = self.ivars().runtime.borrow().prefs.slideshow_interval;
            self.ivars().slideshow.borrow_mut().start(interval, self);
        }
        self.refresh_overlays();
    }

    fn slideshow_advance(&self) {
        let (active, paused, random, loop_enabled, len, index) = {
            let rt = self.ivars().runtime.borrow();
            (
                rt.slideshow_active,
                rt.slideshow_paused,
                rt.prefs.slideshow_random,
                rt.prefs.slideshow_loop,
                rt.collection.entries.len(),
                rt.collection.index,
            )
        };
        if !active || paused || len <= 1 {
            return;
        }
        if random {
            self.slideshow_show_index(random_other_index(len, index));
            return;
        }
        if index + 1 < len {
            self.slideshow_show_index(index + 1);
        } else if loop_enabled {
            self.slideshow_show_index(0);
        } else {
            self.stop_slideshow(true);
        }
    }

    fn slideshow_step(&self, forward: bool) {
        let (active, random, loop_enabled, len, index) = {
            let rt = self.ivars().runtime.borrow();
            (
                rt.slideshow_active,
                rt.prefs.slideshow_random,
                rt.prefs.slideshow_loop,
                rt.collection.entries.len(),
                rt.collection.index,
            )
        };
        if !active || len == 0 {
            return;
        }
        if random {
            self.slideshow_show_index(random_other_index(len, index));
            return;
        }
        let target = if forward {
            if index + 1 < len {
                index + 1
            } else if loop_enabled {
                0
            } else {
                index
            }
        } else if index > 0 {
            index - 1
        } else if loop_enabled {
            len - 1
        } else {
            index
        };
        if target != index {
            self.slideshow_show_index(target);
        }
    }

    /// 切换幻灯片到指定索引：命中预解码结果时立即显示，否则触发后台解码。
    fn slideshow_show_index(&self, target: usize) {
        let content_size = self.viewer_content().map(|v| v.bounds().size);
        let screen = self.screen_rect();
        let backing = self.current_backing();
        let mut installed = false;
        {
            let mut rt = self.ivars().runtime.borrow_mut();
            let Some(path) = rt.collection.entries.get(target).map(|e| e.path.clone()) else {
                return;
            };
            rt.collection.index = target;
            rt.edit = Default::default();
            rt.clear_crop_state();
            let pf = self.ivars().prefetch.borrow_mut().take();
            if let Some((ppath, decoded)) = pf
                && ppath == path
            {
                rt.original = Some(decoded.image.clone());
                rt.decoded = Some(decoded);
                rt.sync_current_tag_from_decoded();
                rt.frame_index = 0;
                rt.detail_requested = false;
                rt.edited_since_load = false;
                rt.detail_generation = rt.detail_generation.wrapping_add(1);
                rt.reset_for_new_image();
                rt.last_error = None;
                if let Some(size) = content_size {
                    rt.apply_layout(
                        Rect::new(0.0, 0.0, size.width, size.height),
                        screen,
                        backing,
                    );
                }
                installed = true;
            }
        }
        if !installed {
            self.request_decode();
        }
        self.redraw();
        self.refresh_overlays();
        self.prefetch_slideshow_next();
    }

    /// 提前在后台解码幻灯片下一张，翻页时直接使用，避免每次等待解码。
    fn prefetch_slideshow_next(&self) {
        let (path, current) = {
            let rt = self.ivars().runtime.borrow();
            if !rt.slideshow_active || rt.prefs.slideshow_random {
                return;
            }
            let len = rt.collection.entries.len();
            let index = rt.collection.index;
            if len == 0 {
                return;
            }
            let next_idx = if index + 1 < len {
                index + 1
            } else if rt.prefs.slideshow_loop {
                0
            } else {
                return;
            };
            if next_idx == index {
                return;
            }
            (
                rt.collection.entries[next_idx].path.clone(),
                rt.collection.current_path(),
            )
        };
        if current.as_deref() == Some(path.as_path()) {
            return;
        }
        if self
            .ivars()
            .prefetch
            .borrow()
            .as_ref()
            .is_some_and(|(p, _)| p == &path)
        {
            return;
        }
        if self.ivars().prefetch_pending.borrow().as_deref() == Some(path.as_path()) {
            return;
        }
        *self.ivars().prefetch.borrow_mut() = None;
        *self.ivars().prefetch_pending.borrow_mut() = Some(path.clone());
        async_tasks::prefetch_image(&self.ivars().tasks, path);
    }

    /// 设置当前图片的系统标签，并同步更新集合与详情信息。
    fn set_current_tag(&self, code: u8) {
        let Some(path) = self.ivars().runtime.borrow().collection.current_path() else {
            return;
        };
        // 点击已选中的标签视为取消标签（与标签菜单的切换体验一致）。
        let current = self
            .ivars()
            .runtime
            .borrow()
            .collection
            .current()
            .map(|e| e.color_tag)
            .unwrap_or(ColorTag::None);
        let requested = ColorTag::from_code(code);
        let tag = if code == 0 || current == requested {
            ColorTag::None
        } else {
            requested
        };
        if let Err(e) = imageio::set_color_tag(&path, tag) {
            let msg = format!(
                "{}: {e}",
                self.ui_text("设置标签失败", "設定標籤失敗", "Failed to set tag")
            );
            self.show_error(&msg);
            return;
        }
        {
            let mut rt = self.ivars().runtime.borrow_mut();
            let idx = rt.collection.index;
            if let Some(entry) = rt.collection.entries.get_mut(idx)
                && entry.path == path
            {
                entry.color_tag = tag;
            }
            if let Some(decoded) = rt.decoded.as_mut()
                && decoded.info.path == path
            {
                decoded.info.color_tag = tag;
            }
        }
        self.refresh_overlays();
    }

    fn current_decoded_tags(&self) -> Option<(PathBuf, Vec<String>)> {
        let rt = self.ivars().runtime.borrow();
        let current = rt.collection.current_path();
        rt.decoded.as_ref().and_then(|d| {
            if current.as_deref() == Some(d.info.path.as_path()) {
                Some((d.info.path.clone(), d.info.finder_tags.clone()))
            } else {
                None
            }
        })
    }

    fn apply_custom_tags(&self, path: &Path, tags: Vec<String>) {
        if let Err(e) = imageio::set_custom_tags(path, &tags) {
            let msg = format!(
                "{}: {e}",
                self.ui_text("设置标签失败", "設定標籤失敗", "Failed to set tags")
            );
            self.show_error(&msg);
            return;
        }
        {
            let mut rt = self.ivars().runtime.borrow_mut();
            if let Some(decoded) = rt.decoded.as_mut()
                && decoded.info.path == path
            {
                decoded.info.finder_tags = tags;
            }
        }
        self.refresh_overlays();
    }

    fn remove_custom_tag(&self, name: &str) {
        let Some((path, tags)) = self.current_decoded_tags() else {
            return;
        };
        let remaining: Vec<String> = tags.into_iter().filter(|t| t != name).collect();
        self.apply_custom_tags(&path, remaining);
    }

    fn edit_custom_tags(&self) {
        let Some((path, existing)) = self.current_decoded_tags() else {
            return;
        };
        let Some(input) = dialog::prompt_text(
            self.ui_text("编辑标签", "編輯標籤", "Edit Tags"),
            self.ui_text(
                "多个标签用逗号分隔；标准标签请在上方列表选择。",
                "多個標籤以逗號分隔；標準標籤請在上方列表選擇。",
                "Separate tags with commas. Use the list above for standard tags.",
            ),
            &existing.join(", "),
            self.ui_text("好", "好", "OK"),
            self.ui_text("取消", "取消", "Cancel"),
        ) else {
            return;
        };
        let mut tags: Vec<String> = Vec::new();
        for part in input.split([',', '，', ';', '；', '\n']) {
            let name = part.trim();
            if !name.is_empty() && !tags.iter().any(|t| t == name) {
                tags.push(name.to_string());
            }
        }
        self.apply_custom_tags(&path, tags);
    }

    /// 交付 OCR 结果：成功时在鼠标附近弹出自适应结果窗口，失败/无文字时弹出近光标提示气泡。
    fn deliver_ocr(&self, text: String) {
        let lang = self.ivars().runtime.borrow().prefs.language;
        let tr = |zh: &'static str, tw: &'static str, en: &'static str| match lang {
            Language::SimplifiedChinese => zh,
            Language::TraditionalChinese => tw,
            Language::English => en,
        };
        if text.is_empty() {
            let msg = tr("未识别到文字", "未辨識到文字", "No text found");
            self.set_status(msg);
            self.show_ocr_toast(msg);
            return;
        }
        match clipboard::copy_text(&text) {
            Ok(()) => {
                let count = text.chars().count();
                let msg = match lang {
                    Language::SimplifiedChinese => {
                        format!("已识别 {count} 字并复制到剪贴板")
                    }
                    Language::TraditionalChinese => {
                        format!("已辨識 {count} 字並複製到剪貼簿")
                    }
                    Language::English => {
                        format!("Recognized {count} characters and copied")
                    }
                };
                self.set_status(&msg);
            }
            Err(e) => {
                let msg = format!("{}: {e}", tr("复制文字失败", "複製文字失敗", "Copy failed"));
                self.set_status(&msg);
                self.show_ocr_toast(&msg);
            }
        }
        let win = build_ocr_window(&text, lang);
        self.ivars().auxiliary_windows.borrow_mut().push(win);
    }

    fn show_ocr_toast(&self, text: &str) {
        let lang = self.ivars().runtime.borrow().prefs.language;
        if let Some(old) = self.ivars().ocr_toast.borrow_mut().take() {
            old.orderOut(None);
        }
        if let Some(timer) = self.ivars().ocr_toast_timer.borrow_mut().take() {
            timer.invalidate();
        }
        let panel = build_ocr_toast(text, lang);
        *self.ivars().ocr_toast.borrow_mut() = Some(panel.into_super());
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                1.9,
                self,
                objc2::sel!(dismissOcrToast:),
                None,
                false,
            )
        };
        *self.ivars().ocr_toast_timer.borrow_mut() = Some(timer);
    }

    fn handle_command(&self, cmd: Command) {
        let mtm = self.mtm();
        // 裁剪编辑为模态过程：仅允许缩放/视野相关与窗口级命令，其余提示先完成或取消。
        if self.ivars().runtime.borrow().crop_active {
            let allowed = matches!(
                cmd,
                Command::Crop
                    | Command::ZoomIn
                    | Command::ZoomOut
                    | Command::ActualSize
                    | Command::FitWindow
                    | Command::Fullscreen
                    | Command::CloseWindow
                    | Command::CloseAllWindows
                    | Command::Quit
                    | Command::About
                    | Command::Settings
            );
            if !allowed {
                let msg = self.ui_text(
                    "请先完成或取消裁剪",
                    "請先完成或取消裁剪",
                    "Finish or cancel the crop first",
                );
                self.set_status(msg);
                return;
            }
        }
        match cmd {
            Command::About => {
                let prefs = self.ivars().runtime.borrow().prefs.clone();
                let win = build_about_window(&prefs, self);
                self.ivars().auxiliary_windows.borrow_mut().push(win);
            }
            Command::Settings => {
                let win = build_settings_window(&self.ivars().runtime.borrow().prefs, self);
                self.ivars().auxiliary_windows.borrow_mut().push(win);
            }
            Command::HideApp => NSApplication::sharedApplication(mtm).hide(None),
            Command::Quit => NSApplication::sharedApplication(mtm).terminate(None),
            Command::OpenFile => {
                if let Some(p) = dialog::open_image_panel(self.language()) {
                    self.open_path(&p, false, mtm);
                }
            }
            Command::OpenFolder => {
                if let Some(p) = dialog::open_folder_panel(self.language()) {
                    self.open_path(&p, false, mtm);
                }
            }
            Command::OpenPin => {
                // 钉住当前正在查看的图片（置顶显示），而不是再弹出打开文件对话框。
                let image = self
                    .ivars()
                    .runtime
                    .borrow()
                    .decoded
                    .as_ref()
                    .map(|d| d.display.clone());
                if let Some(image) = image {
                    self.create_pin_window(image, mtm);
                } else {
                    let lang = self.ivars().runtime.borrow().prefs.language;
                    self.set_status(match lang {
                        Language::SimplifiedChinese => "当前没有可置顶的图片",
                        Language::TraditionalChinese => "目前沒有可置頂的圖片",
                        Language::English => "No image to pin right now",
                    });
                }
            }
            Command::PasteAsPin => match clipboard::read_pasteboard() {
                clipboard::PasteboardContent::Image(img) => self.create_pin_window(img, mtm),
                clipboard::PasteboardContent::Text(text) => {
                    let p = self.ivars().runtime.borrow().prefs.clone();
                    match imageio::render_text_to_image(
                        &text,
                        &p.pin_text_font,
                        p.pin_text_font_size,
                        p.pin_text_margin,
                        p.pin_text_max_width,
                    ) {
                        Ok(img) => self.create_pin_window(img, mtm),
                        Err(e) => self.show_error(&e.to_string()),
                    }
                }
                clipboard::PasteboardContent::Files(files) => {
                    if let Some(first) = files.first() {
                        self.open_path(first, true, mtm);
                    }
                }
                clipboard::PasteboardContent::Empty => self.show_error(self.ui_text(
                    "剪贴板中没有可用内容",
                    "剪貼板中沒有可用內容",
                    "No usable content on the clipboard",
                )),
            },
            Command::CloseWindow => {
                let app = NSApplication::sharedApplication(mtm);
                if let Some(win) = app.keyWindow() {
                    win.close();
                }
            }
            Command::CloseAllWindows => {
                if let Some(win) = self.ivars().runtime.borrow().window.clone() {
                    win.close();
                }
                for pin in self.ivars().runtime.borrow().pins.clone() {
                    pin.close();
                }
                for win in self.ivars().auxiliary_windows.borrow().iter() {
                    win.close();
                }
            }
            Command::Export | Command::ExportStripExif => {
                let current = self
                    .ivars()
                    .runtime
                    .borrow()
                    .decoded
                    .as_ref()
                    .map(|d| d.image.clone());
                let source = self.ivars().runtime.borrow().collection.current_path();
                let default_name = source
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .map(|s| format!("{}-export.png", s.to_string_lossy()))
                    .unwrap_or_else(|| "Picasa-export.png".into());
                if let (Some(img), Some(dest)) = (
                    current,
                    dialog::save_export_panel(&default_name, "png", self.language()),
                ) {
                    let ext = dest
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("png")
                        .to_ascii_lowercase();
                    let format = match ext.as_str() {
                        "jpg" | "jpeg" => ExportFormat::Jpg,
                        _ => ExportFormat::Png,
                    };
                    let opts = ExportOptions {
                        format,
                        strip_metadata: cmd == Command::ExportStripExif,
                        ..Default::default()
                    };
                    let msg = self.ui_text("正在导出…", "正在匯出…", "Exporting…");
                    self.set_status(msg);
                    async_tasks::export_image_task(
                        &self.ivars().tasks,
                        async_tasks::SendImage(img),
                        dest,
                        opts,
                        source,
                    );
                }
            }
            Command::Delete | Command::DeleteSilent => {
                let name = self
                    .ivars()
                    .runtime
                    .borrow()
                    .collection
                    .current()
                    .and_then(|e| e.path.file_name())
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if !dialog::confirm_delete(&name, cmd == Command::DeleteSilent, self.language()) {
                    return;
                }
                let result = self.ivars().runtime.borrow_mut().delete_current();
                if let Err(e) = result {
                    self.show_error(&format!(
                        "{}{e}",
                        self.ui_text("删除失败：", "刪除失敗：", "Delete failed: ")
                    ));
                }
                self.redraw();
                self.refresh_overlays();
            }
            Command::RevealInFinder => {
                if let Some(path) = self.ivars().runtime.borrow().collection.current_path() {
                    fs::reveal_in_finder(&path);
                }
            }
            Command::OpenWithExternal => {
                if let Some(path) = self.ivars().runtime.borrow().collection.current_path() {
                    fs::open_in_default_app(&path);
                }
            }
            Command::ZoomIn => {
                let anchor = self.anchor_center();
                self.ivars().runtime.borrow_mut().zoom_by(1.25, anchor);
                self.redraw();
            }
            Command::ZoomOut => {
                let anchor = self.anchor_center();
                self.ivars().runtime.borrow_mut().zoom_by(0.8, anchor);
                self.redraw();
            }
            Command::ActualSize => {
                let backing = self.current_backing();
                self.ivars()
                    .runtime
                    .borrow_mut()
                    .set_zoom_override(ZoomMode::ActualSize, backing);
                self.redraw();
            }
            Command::FitWindow => {
                let backing = self.current_backing();
                self.ivars()
                    .runtime
                    .borrow_mut()
                    .set_zoom_override(ZoomMode::FitWindow, backing);
                self.redraw();
            }
            Command::Fullscreen => {
                // `toggleFullScreen:` 会同步回调 `windowDidResize:`，后者需要
                // `runtime.borrow_mut()`。必须先 clone 窗口并结束借用，否则
                // `if let` 的 scrutinee 临时 Ref 会活到语句体结束，触发 RefCell
                // 重入 panic（跨 ObjC 回调边界会 abort，表现为全屏即闪退）。
                let win = self.ivars().runtime.borrow().window.clone();
                if let Some(win) = win {
                    let entering = !win.styleMask().contains(NSWindowStyleMask::FullScreen);
                    if entering {
                        // 沉浸式「全屏浏览」：进入全屏时同时隐藏侧栏/信息/缩略图/工具栏，
                        // 退出全屏由 windowDidExitFullScreen: 恢复。
                        self.ivars().runtime.borrow_mut().immersive = true;
                    }
                    win.toggleFullScreen(None);
                    self.reapply_layout();
                    self.refresh_overlays();
                    self.redraw();
                }
            }
            Command::HideUi => {
                let mut rt = self.ivars().runtime.borrow_mut();
                rt.chrome_visible = !rt.chrome_visible;
                drop(rt);
                self.refresh_overlays();
            }
            Command::ToggleThumbnails => {
                let mut rt = self.ivars().runtime.borrow_mut();
                rt.prefs.show_bottom_thumbnails = !rt.prefs.show_bottom_thumbnails;
                rt.save_prefs();
                drop(rt);
                self.reapply_layout();
                self.refresh_overlays();
                self.redraw();
            }
            Command::ToggleSidebar => {
                {
                    let mut rt = self.ivars().runtime.borrow_mut();
                    rt.prefs.sidebar_visible = !rt.prefs.sidebar_visible;
                    if rt.prefs.sidebar_visible && rt.workspace_root.is_none() {
                        rt.workspace_root = rt.collection.folder.clone().or_else(default_tree_root);
                    }
                    if let Some(root) = rt.workspace_root.clone() {
                        self.ivars().expanded_folders.borrow_mut().insert(root);
                    }
                    rt.save_prefs();
                }
                self.reapply_layout();
                self.refresh_overlays();
                self.redraw();
            }
            Command::ToggleHints => {
                let mut rt = self.ivars().runtime.borrow_mut();
                rt.hints_visible = !rt.hints_visible;
                rt.prefs.show_hints = rt.hints_visible;
                rt.hints_alpha = 0.0;
                rt.save_prefs();
                let enabled = rt.hints_visible;
                drop(rt);
                self.refresh_overlays();
                if enabled {
                    self.show_hints();
                }
            }
            Command::ToggleTagsView => {
                // 「标签」与「图片信息」是右侧边栏的两个独立区块：
                // 仅切换标签子栏自身，不再连带点亮图片信息；右侧边栏在任一开启时显示。
                {
                    let mut rt = self.ivars().runtime.borrow_mut();
                    rt.prefs.tags_panel_visible = !rt.prefs.tags_panel_visible;
                    rt.save_prefs();
                }
                self.reapply_layout();
                self.refresh_overlays();
                self.redraw();
            }
            Command::ShowInfo => {
                let mut rt = self.ivars().runtime.borrow_mut();
                rt.prefs.info_visible = !rt.prefs.info_visible;
                rt.save_prefs();
                drop(rt);
                self.reapply_layout();
                self.refresh_overlays();
                self.redraw();
            }
            Command::RotateLeft
            | Command::RotateRight
            | Command::FlipHorizontal
            | Command::FlipVertical => {
                let backing = self.current_backing();
                let edit_fail_prefix = self.ui_text("编辑失败：", "編輯失敗：", "Edit failed: ");
                let write_ori_fail_prefix = self.ui_text(
                    "写入旋转信息失败：",
                    "寫入旋轉資訊失敗：",
                    "Write orientation failed: ",
                );
                let rotate_fail_prefix =
                    self.ui_text("旋转失败：", "旋轉失敗：", "Rotation failed: ");
                let mut edit_error: Option<String> = None;
                // 旋转：同步写入文件原生方向（JPEG/PNG 的 EXIF Orientation、
                // HEIC/HEIF 的 irot），不重新编码像素，下次打开及其他应用都能保持旋转结果。
                let mut written_orientation: Option<u8> = None;
                let mut write_error: Option<String> = None;
                let is_rotate = matches!(cmd, Command::RotateLeft | Command::RotateRight);
                let rotate_path = if is_rotate {
                    self.ivars().runtime.borrow().collection.current_path()
                } else {
                    None
                };
                if is_rotate {
                    // 先把内存原图渲染成独立位图：PNG/JPEG 的 CGImage 可能仍以懒加载方式
                    // 引用磁盘文件，若先写入方向信息（文件被原子替换/字节偏移变化），
                    // 随后再对原图做 Core Image 变换会解码出全黑像素。
                    let mut rt = self.ivars().runtime.borrow_mut();
                    if let Some(original) = rt.original.clone() {
                        rt.original = Some(imageio::materialize_image(&original));
                    }
                }
                if let Some(path) = rotate_path.as_ref() {
                    let q_old = self
                        .ivars()
                        .runtime
                        .borrow()
                        .edit
                        .rotation_quarters
                        .rem_euclid(4) as i32;
                    let delta_ccw: i32 = if cmd == Command::RotateLeft { 1 } else { -1 };
                    let q_total = (q_old + delta_ccw).rem_euclid(4);
                    let file_orientation = imageio::read_metadata(path)
                        .map(|info| info.orientation)
                        .unwrap_or(1);
                    let target = imageio::rotate_orientation(file_orientation, q_total);
                    match imageio::write_orientation(path, target) {
                        Ok(()) => written_orientation = Some(target),
                        Err(PicasaError::UnsupportedFormat(_)) => {
                            // 不支持的原生方向字段：保持仅内存旋转。
                        }
                        Err(e) => {
                            write_error = Some(format!("{write_ori_fail_prefix}{e}"));
                        }
                    }
                }
                {
                    let mut rt = self.ivars().runtime.borrow_mut();
                    match cmd {
                        Command::RotateLeft => rt.edit.rotate_left(),
                        Command::RotateRight => rt.edit.rotate_right(),
                        Command::FlipHorizontal => {
                            rt.edit.flip_horizontal = !rt.edit.flip_horizontal
                        }
                        Command::FlipVertical => rt.edit.flip_vertical = !rt.edit.flip_vertical,
                        _ => unreachable!(),
                    }
                    if let Some(target_ori) = written_orientation {
                        // 文件已记录新方向：把纯旋转折进原图、清零旋转计数，
                        // 保留翻转/裁剪等其余编辑状态；随后文件重载不会二次旋转。
                        if let Some(original) = rt.original.clone() {
                            let q_total = rt.edit.rotation_quarters.rem_euclid(4);
                            if q_total != 0 {
                                let rot = EditState {
                                    rotation_quarters: q_total,
                                    ..Default::default()
                                };
                                match imageio::apply_edit(&original, &rot) {
                                    Ok(new_original) => {
                                        rt.original = Some(new_original);
                                    }
                                    Err(e) => {
                                        write_error = Some(format!("{rotate_fail_prefix}{e}"));
                                    }
                                }
                            }
                            if let Some(decoded) = rt.decoded.as_mut() {
                                decoded.info.orientation = target_ori;
                            }
                        }
                        // 即使原图尚未加载完成，方向已写入文件；清零计数避免解码完成后二次旋转。
                        rt.edit.rotation_quarters = 0;
                    }
                    if let Err(e) = rt.apply_edit_to_decoded() {
                        // 此处仍持有 runtime.borrow_mut()，不能调用会再次 borrow 的
                        // show_error / ui_text；先收集消息，出作用域再弹框。
                        edit_error = Some(format!("{edit_fail_prefix}{e}"));
                    } else {
                        rt.remember_edit();
                    }
                    rt.set_zoom_override(ZoomMode::FitWindow, backing);
                }
                if let Some(msg) = edit_error {
                    self.show_error(&msg);
                }
                if let Some(msg) = write_error {
                    self.show_error(&msg);
                }
                if written_orientation.is_some()
                    && let Some(path) = rotate_path
                {
                    // 旋转后缩略图缓存可能仍是旧方向，清理当前图片的缓存并重新生成可见缩略图。
                    self.ivars()
                        .thumb_cache
                        .borrow_mut()
                        .retain(|(p, _), _| p != &path);
                    self.ivars()
                        .pending_thumbs
                        .borrow_mut()
                        .retain(|(p, _)| p != &path);
                    self.schedule_visible_media_thumbs();
                }
                self.redraw();
                self.refresh_overlays();
            }
            Command::Crop => {
                let (has_image, already) = {
                    let rt = self.ivars().runtime.borrow();
                    (rt.decoded.is_some(), rt.crop_active)
                };
                if !has_image {
                    let msg = self.ui_text("当前没有图片", "目前沒有圖片", "No image to crop");
                    self.set_status(msg);
                    return;
                }
                if already {
                    let msg = self.ui_text(
                        "拖动四角或四边调节裁剪范围",
                        "拖曳四角或四邊調整裁剪範圍",
                        "Drag the corner or edge handles to adjust the crop",
                    );
                    self.set_status(msg);
                    return;
                }
                if !self.ivars().runtime.borrow_mut().begin_crop() {
                    return;
                }
                if let Some(win) = self.ivars().runtime.borrow().window.as_ref() {
                    win.setAcceptsMouseMovedEvents(true);
                }
                self.reapply_layout();
                self.refresh_overlays();
                self.redraw();
                self.focus_canvas();
                let msg = self.ui_text(
                    "拖动四角或四边调整裁剪范围；滚轮或捏合缩放，拖动图片平移；点击「完成」或按 Return 应用，点击「取消」或按 Esc 放弃",
                    "拖曳四角或四邊調整裁剪範圍；滾輪或捏合縮放，拖曳圖片平移；點擊「完成」或按 Return 套用，點擊「取消」或按 Esc 放棄",
                    "Drag the corners or edges to crop. Scroll or pinch to zoom, drag to pan. Done / Return applies, Cancel / Esc discards.",
                );
                self.set_status(msg);
            }
            Command::CropOverwrite => {
                let current = self
                    .ivars()
                    .runtime
                    .borrow()
                    .decoded
                    .as_ref()
                    .map(|d| d.image.clone());
                let source = self.ivars().runtime.borrow().collection.current_path();
                if let (Some(img), Some(dest)) = (current, source) {
                    let opts = ExportOptions {
                        format: ExportFormat::Original,
                        overwrite: true,
                        ..Default::default()
                    };
                    let msg = self.ui_text("正在保存…", "正在儲存…", "Saving…");
                    self.set_status(msg);
                    async_tasks::export_image_task(
                        &self.ivars().tasks,
                        async_tasks::SendImage(img),
                        dest.clone(),
                        opts,
                        Some(dest),
                    );
                }
            }
            Command::CopyImage => {
                if let Some(img) = self
                    .ivars()
                    .runtime
                    .borrow()
                    .decoded
                    .as_ref()
                    .map(|d| d.image.clone())
                    && let Err(e) = clipboard::copy_image(&img)
                {
                    self.show_error(&format!(
                        "{}{e}",
                        self.ui_text("拷贝图像失败：", "拷貝圖像失敗：", "Copy image failed: ")
                    ));
                }
            }
            Command::CopySubject => {
                if !self.ivars().runtime.borrow().prefs.subject_lift_enabled {
                    self.set_status(self.ui_text(
                        "主体抠取已在偏好设置中关闭",
                        "主體去背已在偏好設定中關閉",
                        "Subject lift is disabled in settings",
                    ));
                    return;
                }
                let img = self
                    .ivars()
                    .runtime
                    .borrow()
                    .decoded
                    .as_ref()
                    .map(|d| d.image.clone());
                if let Some(img) = img {
                    self.set_status(self.ui_text(
                        "正在拷贝对象…",
                        "正在拷貝物件…",
                        "Copying subject…",
                    ));
                    self.start_subject_shimmer();
                    let send = async_tasks::SendImage(img);
                    async_tasks::spawn_batch(&self.ivars().tasks, move || {
                        vec![
                            vision::lift_subject(&send.0)
                                .map(|cg| Payload::Subject(async_tasks::SendImage(cg)))
                                .map_err(|e| e.to_string()),
                        ]
                    });
                } else {
                    self.set_status(self.ui_text("当前没有图片", "目前沒有圖片", "No image"));
                }
            }
            Command::LiveTextCopy => {
                if !self.ivars().runtime.borrow().prefs.ocr_enabled {
                    self.set_status(self.ui_text(
                        "文字识别已在偏好设置中关闭",
                        "文字辨識已在偏好設定中關閉",
                        "Live Text is disabled in settings",
                    ));
                    return;
                }
                let img = self
                    .ivars()
                    .runtime
                    .borrow()
                    .decoded
                    .as_ref()
                    .map(|d| d.image.clone());
                if let Some(img) = img {
                    self.set_status(self.ui_text(
                        "正在识别文字…",
                        "正在辨識文字…",
                        "Recognizing text…",
                    ));
                    let send = async_tasks::SendImage(img);
                    async_tasks::spawn_batch(&self.ivars().tasks, move || {
                        vec![
                            vision::recognized_text_plain(&send.0)
                                .map(Payload::OcrText)
                                .map_err(|e| e.to_string()),
                        ]
                    });
                } else {
                    self.set_status(self.ui_text("当前没有图片", "目前沒有圖片", "No image"));
                }
            }
            Command::Slideshow => self.toggle_slideshow(),
            Command::SlideshowPause => self.toggle_slideshow_pause(),
            Command::SlideshowPrev => self.slideshow_step(false),
            Command::SlideshowNext => self.slideshow_step(true),
            Command::SlideshowStop => self.stop_slideshow(true),
            Command::RandomPage => self.advance_and_decode(|rt| {
                rt.collection.random_page();
            }),
            Command::Next => self.advance_and_decode(|rt| rt.step_collection(true)),
            Command::Previous => self.advance_and_decode(|rt| rt.step_collection(false)),
            Command::First => self.advance_and_decode(|rt| {
                rt.collection.first();
            }),
            Command::Last => self.advance_and_decode(|rt| {
                rt.collection.last();
            }),
            Command::SortByName | Command::SortByDate | Command::SortBySize => {
                let key = match cmd {
                    Command::SortByName => SortKey::Name,
                    Command::SortByDate => SortKey::Taken,
                    _ => SortKey::Size,
                };
                self.ivars().runtime.borrow_mut().set_sort(key, true);
                self.refresh_overlays();
            }
            Command::TagRed
            | Command::TagOrange
            | Command::TagYellow
            | Command::TagGreen
            | Command::TagBlue
            | Command::TagPurple
            | Command::TagGray => {
                let code = (cmd as isize - Command::TagRed as isize + 1) as u8;
                self.set_current_tag(code);
            }
            Command::ClearTags => {
                let paths: Vec<PathBuf> = self
                    .ivars()
                    .runtime
                    .borrow()
                    .collection
                    .entries
                    .iter()
                    .map(|e| e.path.clone())
                    .collect();
                if let Err(e) = imageio::clear_all_color_tags(&paths) {
                    self.show_error(&format!(
                        "{}{e}",
                        self.ui_text("清除标签失败：", "清除標籤失敗：", "Clear tags failed: ")
                    ));
                }
                {
                    let mut rt = self.ivars().runtime.borrow_mut();
                    for entry in rt.collection.entries.iter_mut() {
                        entry.color_tag = ColorTag::None;
                    }
                    if let Some(decoded) = rt.decoded.as_mut() {
                        decoded.info.color_tag = ColorTag::None;
                    }
                }
                self.refresh_overlays();
            }
            Command::FilterUntagged => {
                let mut f = self.ivars().runtime.borrow().filter_from_prefs();
                f.untagged_only = !f.untagged_only;
                self.ivars().runtime.borrow_mut().set_filter(f);
                self.redraw();
                self.refresh_overlays();
            }
            Command::ClearRecent => {
                let mut rt = self.ivars().runtime.borrow_mut();
                rt.prefs.recent_files.clear();
                rt.prefs.recent_folders.clear();
                rt.save_prefs();
            }
            Command::ShowShortcuts => {
                let win = build_shortcuts_window(&self.ivars().runtime.borrow().prefs, self);
                self.ivars().auxiliary_windows.borrow_mut().push(win);
            }
            Command::GrantFullDisk => security::open_full_disk_access_settings(),
            Command::AddAuthorizedFolder => match security::choose_authorized_folders() {
                Ok(bookmarks) if !bookmarks.is_empty() => {
                    let mut rt = self.ivars().runtime.borrow_mut();
                    rt.prefs.authorized_folders.extend(bookmarks);
                    rt.prefs.full_disk_access = security::has_full_disk_access();
                    rt.save_prefs();
                }
                Ok(_) => {}
                Err(e) => self.show_error(&format!(
                    "{}{e}",
                    self.ui_text("授权失败：", "授權失敗：", "Authorization failed: ")
                )),
            },
            Command::SetDefaultApp => {
                if let Err(e) = security::set_as_default_viewer() {
                    self.show_error(&format!(
                        "{}{e}",
                        self.ui_text(
                            "设为默认应用失败：",
                            "設為預設應用程式失敗：",
                            "Set as default app failed: "
                        )
                    ));
                }
            }
            Command::PermissionsOk => {
                {
                    let mut rt = self.ivars().runtime.borrow_mut();
                    rt.prefs.show_launch_guide = false;
                    rt.prefs.full_disk_access = security::has_full_disk_access();
                    rt.save_prefs();
                }
                // 点击「完成」后关闭引导窗口，避免它继续遮挡主窗口。
                let mut aux = self.ivars().auxiliary_windows.borrow_mut();
                aux.retain(|win| {
                    let is_guide = win.contentView().is_some_and(|content| {
                        content.subviews().iter().any(|view| {
                            view.downcast_ref::<NSButton>()
                                .is_some_and(|btn| btn.tag() == Command::PermissionsOk.tag())
                        })
                    });
                    if is_guide {
                        win.close();
                    }
                    !is_guide
                });
            }
            Command::ZoomModeCycle => {
                let screen = self.screen_rect();
                let backing = self.current_backing();
                let wr = self.content_rect();
                let mut rt = self.ivars().runtime.borrow_mut();
                let next = (rt.prefs.zoom_mode.index() + 1) % ZoomMode::ALL.len();
                rt.prefs.zoom_mode = ZoomMode::ALL[next];
                rt.zoom_override = None;
                rt.free_zoom = None;
                rt.apply_layout(wr, screen, backing);
                rt.save_prefs();
                drop(rt);
                self.redraw();
            }
            Command::WheelActionCycle => {
                let mut rt = self.ivars().runtime.borrow_mut();
                rt.prefs.wheel_base = match rt.prefs.wheel_base {
                    WheelBase::Zoom => WheelBase::Page,
                    WheelBase::Page => WheelBase::Pan,
                    WheelBase::Pan => WheelBase::Zoom,
                };
                rt.save_prefs();
            }
            Command::LanguageCycle => {
                let mut rt = self.ivars().runtime.borrow_mut();
                rt.prefs.language = match rt.prefs.language {
                    Language::SimplifiedChinese => Language::TraditionalChinese,
                    Language::TraditionalChinese => Language::English,
                    Language::English => Language::SimplifiedChinese,
                };
                rt.save_prefs();
                drop(rt);
                self.apply_language_change();
            }
            Command::HdrModeCycle => {
                let mut rt = self.ivars().runtime.borrow_mut();
                rt.prefs.hdr_mode = match rt.prefs.hdr_mode {
                    HdrMode::Auto => HdrMode::Always,
                    HdrMode::Always => HdrMode::Never,
                    HdrMode::Never => HdrMode::Auto,
                };
                imageio::set_hdr_mode(rt.prefs.hdr_mode);
                rt.save_prefs();
                drop(rt);
                self.apply_edr_to_viewer();
                self.reload_current_for_hdr();
                self.show_hints();
            }
            Command::ResetConfig => {
                match Preferences::reset(&self.ivars().runtime.borrow().config_path.clone()) {
                    Ok(prefs) => {
                        let mut rt = self.ivars().runtime.borrow_mut();
                        rt.prefs = prefs;
                        imageio::set_hdr_mode(rt.prefs.hdr_mode);
                        drop(rt);
                        self.apply_theme();
                        self.apply_global_hotkey();
                        self.apply_edr_to_viewer();
                        self.apply_language_change();
                        self.reload_current_for_hdr();
                        self.reapply_layout();
                        self.refresh_overlays();
                        self.redraw();
                    }
                    Err(e) => self.show_error(&format!(
                        "{}{e}",
                        self.ui_text(
                            "重置配置失败：",
                            "重設配置失敗：",
                            "Reset settings failed: "
                        )
                    )),
                }
            }
            Command::SlideshowTick => self.slideshow_tick(objc2::sel!(slideshowTick:), self),
            Command::FsChangedTick => self.fs_changed_tick(objc2::sel!(fsChangedTick:), self),
        }
    }

    fn anchor_center(&self) -> (f64, f64) {
        let rt = self.ivars().runtime.borrow();
        (rt.layout.window.width / 2.0, rt.layout.window.height / 2.0)
    }

    fn handle_setting(&self, control: SettingControl, sender: &AnyObject) {
        // 语言下拉会重建设置窗口：先记下宿主窗口，稍后关闭并用新语言重开。
        let host_window = sender.downcast_ref::<NSView>().and_then(|v| v.window());
        let mut language_changed = false;
        let screen = self.screen_rect();
        let backing = self.current_backing();
        let content_rect = self.content_rect();
        let popup_idx = || {
            sender
                .downcast_ref::<NSPopUpButton>()
                .map(|p| p.indexOfSelectedItem() as usize)
        };
        let checkbox = || {
            sender
                .downcast_ref::<NSButton>()
                .map(|b| b.state() == NSControlStateValueOn)
        };
        let slider = || sender.downcast_ref::<NSSlider>().map(|s| s.doubleValue());
        let text = || {
            sender
                .downcast_ref::<NSTextField>()
                .map(|f| f.stringValue().to_string())
        };
        // 错误弹框与激活策略切换必须放到 runtime 借用释放之后，否则
        // AppKit 重入/模态事件循环会撞上 RefCell 的独占借用而 panic。
        let mut invalid_hotkey = false;
        let mut dock_policy_changed = false;
        let mut rescan_current = false;
        {
            let mut rt = self.ivars().runtime.borrow_mut();
            match control {
                SettingControl::Language => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.language = [
                            Language::SimplifiedChinese,
                            Language::TraditionalChinese,
                            Language::English,
                        ][i.min(2)];
                        language_changed = true;
                    }
                }
                SettingControl::Theme => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.theme = [Theme::Light, Theme::Dark, Theme::Glass][i.min(2)];
                    }
                }
                SettingControl::OpenMode => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.open_mode = if i == 0 {
                            OpenMode::Viewer
                        } else {
                            OpenMode::Pin
                        };
                    }
                }
                SettingControl::ZoomMode => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.zoom_mode = ZoomMode::ALL[i.min(ZoomMode::ALL.len() - 1)];
                    }
                }
                SettingControl::WheelBase => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.wheel_base =
                            [WheelBase::Zoom, WheelBase::Page, WheelBase::Pan][i.min(2)];
                    }
                }
                SettingControl::DragAction => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.drag_action = if i == 0 {
                            DragAction::MoveWindow
                        } else {
                            DragAction::CopyImage
                        };
                    }
                }
                SettingControl::DoubleClick => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.double_click_action = [
                            DoubleClickAction::ZoomToggle,
                            DoubleClickAction::Fullscreen,
                            DoubleClickAction::Close,
                            DoubleClickAction::None,
                        ][i.min(3)];
                    }
                }
                SettingControl::HdrMode => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.hdr_mode =
                            [HdrMode::Auto, HdrMode::Always, HdrMode::Never][i.min(2)];
                        imageio::set_hdr_mode(rt.prefs.hdr_mode);
                    }
                }
                SettingControl::ZoomQuality => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.zoom_quality = if i == 0 {
                            ZoomQuality::Linear
                        } else {
                            ZoomQuality::Nearest
                        };
                    }
                }
                SettingControl::DisplayUnit => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.display_unit = if i == 0 {
                            DisplayUnit::Point
                        } else {
                            DisplayUnit::Pixel
                        };
                    }
                }
                SettingControl::Background => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.background = [
                            ImageBackground::Checkerboard,
                            ImageBackground::Dark,
                            ImageBackground::White,
                        ][i.min(2)];
                    }
                }
                SettingControl::SortKey => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.sort_key = SortKey::ALL[i.min(8)];
                        rt.collection.sort_key = rt.prefs.sort_key;
                        rt.ensure_color_tags();
                        rt.collection.apply_sort_and_filter();
                    }
                }
                SettingControl::SlideshowInterval => {
                    if let Some(v) = slider() {
                        rt.prefs.slideshow_interval = v;
                    }
                }
                SettingControl::PinOpacity => {
                    if let Some(v) = slider() {
                        rt.prefs.pin_opacity = v;
                        for pin in rt.pins.iter() {
                            pin.setAlphaValue(v);
                        }
                    }
                }
                SettingControl::ThumbSize => {
                    if let Some(v) = slider() {
                        rt.prefs.thumbnail_size = v;
                    }
                }
                SettingControl::ZoomSensitivity => {
                    if let Some(v) = slider() {
                        rt.prefs.zoom_sensitivity = v;
                    }
                }
                SettingControl::AutoHideChrome => {
                    if let Some(v) = checkbox() {
                        rt.prefs.auto_hide_chrome = v;
                    }
                }
                SettingControl::FixedTitlebar => {}
                SettingControl::ShowBottomThumbnails => {
                    if let Some(v) = checkbox() {
                        rt.prefs.show_bottom_thumbnails = v;
                    }
                }
                SettingControl::ShowHints => {
                    if let Some(v) = checkbox() {
                        rt.prefs.show_hints = v;
                        rt.hints_visible = v;
                        rt.hints_alpha = 0.0;
                    }
                }
                SettingControl::LoopBrowsing => {
                    if let Some(v) = checkbox() {
                        rt.prefs.loop_browsing = v;
                        rt.collection.loop_enabled = v;
                    }
                }
                SettingControl::RandomPage => {
                    if let Some(v) = checkbox() {
                        rt.prefs.random_page = v;
                    }
                }
                SettingControl::RecursiveSubfolders => {
                    if let Some(v) = checkbox() {
                        rt.prefs.recursive_subfolders = v;
                        rescan_current = true;
                    }
                }
                SettingControl::ScrollEnhance => {
                    if let Some(v) = checkbox() {
                        rt.prefs.scroll_enhance = v;
                    }
                }
                SettingControl::ScrollSmoothing => {
                    if let Some(v) = checkbox() {
                        rt.prefs.scroll_smoothing = v;
                    }
                }
                SettingControl::LongPressZoom => {
                    if let Some(v) = checkbox() {
                        rt.prefs.long_press_zoom = v;
                    }
                }
                SettingControl::LogitechSideNav => {
                    if let Some(v) = checkbox() {
                        rt.prefs.logitech_side_nav = v;
                    }
                }
                SettingControl::PinShadow => {
                    if let Some(v) = checkbox() {
                        rt.prefs.pin_shadow = v;
                        for pin in rt.pins.iter() {
                            pin.setHasShadow(v);
                        }
                    }
                }
                SettingControl::OcrEnabled => {
                    if let Some(v) = checkbox() {
                        rt.prefs.ocr_enabled = v;
                    }
                }
                SettingControl::ShowOcrButton => {
                    if let Some(v) = checkbox() {
                        rt.prefs.show_ocr_button = v;
                    }
                }
                SettingControl::SubjectLift => {
                    if let Some(v) = checkbox() {
                        rt.prefs.subject_lift_enabled = v;
                    }
                }
                SettingControl::HideDockIcon => {
                    if let Some(v) = checkbox() {
                        rt.prefs.hide_dock_icon = v;
                        // 立即落盘：即使后续 AppKit 策略切换失败，重启时
                        // `applicationDidFinishLaunching` 仍会按此偏好生效。
                        rt.force_save_prefs();
                        dock_policy_changed = true;
                    }
                }
                SettingControl::QuitOnLastClose => {
                    if let Some(v) = checkbox() {
                        rt.prefs.quit_on_last_window_close = v;
                    }
                }
                SettingControl::ClearHistoryOnExit => {
                    if let Some(v) = checkbox() {
                        rt.prefs.clear_history_on_exit = v;
                    }
                }
                SettingControl::ClearThumbCacheOnExit => {
                    if let Some(v) = checkbox() {
                        rt.prefs.clear_thumb_cache_on_exit = v;
                    }
                }
                SettingControl::ShowLaunchGuide => {
                    if let Some(v) = checkbox() {
                        rt.prefs.show_launch_guide = v;
                    }
                }
                SettingControl::GenerateThumbnails => {
                    if let Some(v) = checkbox() {
                        rt.prefs.generate_thumbnails = v;
                    }
                }
                SettingControl::CursorAutoHide => {
                    if let Some(v) = checkbox() {
                        rt.prefs.cursor_auto_hide_fullscreen = v;
                    }
                }
                SettingControl::SortAscending => {
                    if let Some(i) = popup_idx() {
                        let key = rt.prefs.sort_key;
                        rt.set_sort(key, i == 0);
                    }
                }
                SettingControl::FormatFilter | SettingControl::ExcludedExtensions => {
                    if let Some(s) = text() {
                        let list = parse_extension_list(&s);
                        if control == SettingControl::FormatFilter {
                            rt.prefs.format_filter = list;
                        } else {
                            rt.prefs.excluded_extensions = list;
                        }
                        rt.apply_filter_from_prefs();
                    }
                }
                SettingControl::ColorTagFilter => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.color_tag_filter = (i > 0 && i <= 7).then_some(i as u8);
                        rt.apply_filter_from_prefs();
                    }
                }
                SettingControl::SlideshowRandom => {
                    if let Some(v) = checkbox() {
                        rt.prefs.slideshow_random = v;
                    }
                }
                SettingControl::SlideshowLoop => {
                    if let Some(v) = checkbox() {
                        rt.prefs.slideshow_loop = v;
                    }
                }
                SettingControl::ShowToolbar => {
                    if let Some(v) = checkbox() {
                        rt.prefs.show_toolbar = v;
                    }
                }
                SettingControl::DoubleClickZoomFactor => {
                    if let Some(v) = slider() {
                        rt.prefs.double_click_zoom_factor = v;
                    }
                }
                SettingControl::FileChangePolicy => {
                    if let Some(i) = popup_idx() {
                        rt.prefs.file_change_policy = [
                            FileChangePolicy::AutoReload,
                            FileChangePolicy::Ask,
                            FileChangePolicy::Ignore,
                        ][i.min(2)];
                    }
                }
                SettingControl::GlobalPinShortcut => {
                    // 组合键由录制器按键生成（或一键清除为空），不再从文本框解析。
                    let combo = sender
                        .downcast_ref::<HotkeyRecorder>()
                        .map(|r| r.combo())
                        .unwrap_or_default();
                    if hotkey::register(&combo) {
                        rt.prefs.global_pin_shortcut = combo;
                    } else {
                        invalid_hotkey = true;
                    }
                }
                SettingControl::PinTextFont => {
                    if let Some(s) = text() {
                        let font = s.trim().to_owned();
                        if !font.is_empty() {
                            rt.prefs.pin_text_font = font;
                        }
                    }
                }
                SettingControl::PinTextFontSize => {
                    if let Some(v) = slider() {
                        rt.prefs.pin_text_font_size = v;
                    }
                }
                SettingControl::PinTextMargin => {
                    if let Some(v) = slider() {
                        rt.prefs.pin_text_margin = v;
                    }
                }
                SettingControl::PinTextMaxWidth => {
                    if let Some(v) = slider() {
                        rt.prefs.pin_text_max_width = v;
                    }
                }
            }
            if matches!(control, SettingControl::ZoomMode) {
                rt.zoom_override = None;
                rt.free_zoom = None;
                rt.apply_layout(content_rect, screen, backing);
            }
            rt.save_prefs();
        }
        if dock_policy_changed {
            self.schedule_dock_icon_policy();
        }
        if rescan_current {
            // 切换「穿透子文件夹」后立即按新范围重扫当前文件夹，而不是等用户重开文件夹。
            let folder = self.ivars().runtime.borrow().collection.folder.clone();
            if let Some(folder) = folder {
                {
                    let mut rt = self.ivars().runtime.borrow_mut();
                    let current = rt.collection.current_path();
                    let entries = rt.scan_folder(&folder);
                    rt.rebuild_collection(Some(folder), entries);
                    if let Some(path) = current {
                        rt.collection.jump_to(&path);
                    }
                    rt.last_error = if rt.collection.entries.is_empty() {
                        Some("此文件夹中没有可显示的图片".into())
                    } else {
                        None
                    };
                }
                self.request_decode();
            }
        }
        if invalid_hotkey {
            if let Some(recorder) = sender.downcast_ref::<HotkeyRecorder>() {
                let saved = self
                    .ivars()
                    .runtime
                    .borrow()
                    .prefs
                    .global_pin_shortcut
                    .clone();
                recorder.set_combo(&saved);
            }
            self.show_error(self.ui_text(
                "快捷键注册失败：请换一组未被系统占用的「修饰键+按键」",
                "快捷鍵註冊失敗：請換一組未被系統佔用的「修飾鍵+按鍵」",
                "Hotkey registration failed: try another free \"modifier+key\" combination",
            ));
        }
        if matches!(control, SettingControl::Theme) {
            self.apply_theme();
        }
        if matches!(control, SettingControl::HdrMode) {
            self.apply_edr_to_viewer();
            self.reload_current_for_hdr();
        }
        if matches!(control, SettingControl::CursorAutoHide) {
            self.handle_cursor_activity();
        }
        if matches!(control, SettingControl::GenerateThumbnails) {
            if self.ivars().runtime.borrow().prefs.generate_thumbnails {
                self.schedule_visible_media_thumbs();
            } else {
                self.ivars().pending_thumbs.borrow_mut().clear();
            }
        }
        if matches!(
            control,
            SettingControl::OcrEnabled
                | SettingControl::ShowOcrButton
                | SettingControl::SubjectLift
        ) {
            self.apply_ai_menu_state();
        }
        if matches!(
            control,
            SettingControl::ShowBottomThumbnails
                | SettingControl::ThumbSize
                | SettingControl::ShowToolbar
        ) {
            self.reapply_layout();
        }
        if matches!(
            control,
            SettingControl::SortAscending
                | SettingControl::FormatFilter
                | SettingControl::ExcludedExtensions
                | SettingControl::ColorTagFilter
        ) {
            self.request_decode();
        }
        if language_changed {
            self.apply_language_change();
        } else {
            self.redraw();
            self.refresh_overlays();
        }
        if language_changed {
            // 关闭旧语言下的设置窗口并立即用新语言重开，保持同一操作位置。
            if let Some(win) = host_window {
                win.close();
                self.ivars()
                    .auxiliary_windows
                    .borrow_mut()
                    .retain(|w| w != &win);
            }
            let prefs = self.ivars().runtime.borrow().prefs.clone();
            let win = build_settings_window(&prefs, self);
            self.ivars().auxiliary_windows.borrow_mut().push(win);
        }
        if matches!(control, SettingControl::ShowHints)
            && self.ivars().runtime.borrow().prefs.show_hints
        {
            self.show_hints();
        }
    }

    /// 语言切换后刷新所有依赖当前语言的界面：主菜单（含快捷键）、状态栏菜单、
    /// 工具栏、侧栏、信息面板、空状态与提示。
    fn apply_language_change(&self) {
        let prefs = self.ivars().runtime.borrow().prefs.clone();
        setup_main_menu(self, &prefs);
        self.apply_ai_menu_state();
        self.sync_status_item();
        self.reapply_layout();
        self.refresh_overlays();
        self.redraw();
        if prefs.show_hints {
            self.show_hints();
        }
    }
}

impl PicasaContentView {
    /// 按 HdrMode 启用或关闭主画布 backing layer 的 EDR 内容输出。
    fn apply_edr(&self) {
        let mode = self.ivars().runtime.borrow().prefs.hdr_mode;
        self.setWantsLayer(true);
        if let Some(layer) = self.layer() {
            #[allow(deprecated)]
            layer.setWantsExtendedDynamicRangeContent(mode != HdrMode::Never);
        }
    }

    /// 清空平滑滚动队列与翻页累积量。
    fn cancel_smooth_scroll(&self) {
        if let Some(timer) = self.ivars().smooth_timer.borrow_mut().take() {
            timer.invalidate();
        }
        *self.ivars().smooth.borrow_mut() = None;
        self.ivars().page_accum.set(0.0);
    }

    /// 将滚轮增量入队，由 60Hz 计时器按指数阻尼逐帧消费。
    fn enqueue_smooth_scroll(
        &self,
        kind: SmoothKind,
        dx: f64,
        dy: f64,
        anchor: (f64, f64),
        sensitivity: f64,
    ) {
        {
            let mut pending = self.ivars().smooth.borrow_mut();
            match pending.as_mut() {
                Some(cur) if cur.kind == kind => {
                    cur.dx += dx;
                    cur.dy += dy;
                    cur.anchor = anchor;
                    cur.sensitivity = sensitivity;
                }
                _ => {
                    *pending = Some(SmoothScroll {
                        kind,
                        dx,
                        dy,
                        anchor,
                        sensitivity,
                    });
                }
            }
        }
        if self.ivars().smooth_timer.borrow().is_none() {
            let timer = unsafe {
                NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                    1.0 / 60.0,
                    self,
                    objc2::sel!(smoothScrollTick:),
                    None,
                    true,
                )
            };
            *self.ivars().smooth_timer.borrow_mut() = Some(timer);
        }
    }

    /// 取消挂起的「单击切换界面」动作（双击的第二次按下会取消第一次的单击）。
    fn cancel_pending_click(&self) {
        if let Some(timer) = self.ivars().click_timer.borrow_mut().take() {
            timer.invalidate();
        }
    }

    /// 单击动作延后到系统双击判定窗口之后，避免双击动作被第一次单击抢先。
    fn schedule_single_click(&self) {
        self.cancel_pending_click();
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                NSEvent::doubleClickInterval(),
                self,
                objc2::sel!(singleClickAction:),
                None,
                false,
            )
        };
        *self.ivars().click_timer.borrow_mut() = Some(timer);
    }

    /// 取消尚未触发的长按放大计时器，不影响已触发的临时原图放大。
    fn cancel_long_press(&self) {
        if let Some(timer) = self.ivars().long_press_timer.borrow_mut().take() {
            timer.invalidate();
        }
        self.ivars().long_press_context.set(None);
    }

    /// 结束长按放大并恢复缩放前的布局；若期间切图则只恢复缩放模式，不套用旧布局。
    /// 返回是否确实处于长按放大状态。
    fn end_long_press(&self) -> bool {
        self.cancel_long_press();
        let active = self.ivars().long_press_active.replace(false);
        let saved = self.ivars().long_press_saved.borrow_mut().take();
        if !active {
            return false;
        }
        if let Some(snapshot) = saved {
            let mut rt = self.ivars().runtime.borrow_mut();
            let same_image = rt.collection.current_path().map(|p| p.to_path_buf()) == snapshot.path;
            rt.zoom_override = snapshot.zoom_override;
            rt.free_zoom = snapshot.free_zoom;
            if same_image {
                rt.layout.image = snapshot.image;
                rt.clamp_pan();
            }
            rt.needs_redraw = true;
        }
        self.setNeedsDisplay(true);
        self.notify_viewport_changed();
        self.notify_hints();
        true
    }

    /// 以当前图片文件 URL 启动原生拖拽会话（拖到 Finder / 其他应用即复制文件）。
    fn start_file_drag(&self, path: &Path, frame: Rect, event: &NSEvent) {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let Some(url_str) = url.absoluteString() else {
            return;
        };
        let pasteboard_item = NSPasteboardItem::new();
        unsafe { pasteboard_item.setString_forType(&url_str, &NSPasteboardTypeFileURL) };
        let drag_item = NSDraggingItem::initWithPasteboardWriter(
            NSDraggingItem::alloc(),
            ProtocolObject::from_ref(&*pasteboard_item),
        );
        drag_item.setDraggingFrame(NSRect::new(
            NSPoint::new(frame.x, frame.y),
            NSSize::new(frame.width.max(24.0), frame.height.max(24.0)),
        ));
        let items = NSArray::from_slice(&[drag_item.as_ref()]);
        let _ = self.beginDraggingSessionWithItems_event_source(
            &items,
            event,
            ProtocolObject::from_ref(self),
        );
    }

    #[allow(non_snake_case)]
    fn initWithFrame(
        this: objc2::rc::Allocated<Self>,
        frame: NSRect,
        runtime: SharedRuntime,
    ) -> Retained<Self> {
        let this = this.set_ivars(ContentViewIvars {
            runtime,
            long_press_timer: RefCell::new(None),
            long_press_context: Cell::new(None),
            long_press_active: Cell::new(false),
            long_press_saved: RefCell::new(None),
            last_wheel_page: Cell::new(None),
            smooth: RefCell::new(None),
            smooth_timer: RefCell::new(None),
            page_accum: Cell::new(0.0),
            last_smooth_page: Cell::new(None),
            click_timer: RefCell::new(None),
        });
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        // HDR 渲染需要 layer-backed 视图与 EDR 内容输出。
        this.apply_edr();
        // 裁剪模式需要跟踪鼠标移动以切换光标（四角/四边缩放、选区移动、平移）。
        let options = NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::ActiveInKeyWindow
            | NSTrackingAreaOptions::InVisibleRect;
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                this.bounds(),
                options,
                Some(&*this),
                None,
            )
        };
        this.addTrackingArea(&area);
        this
    }

    /// 画布交互后触发操作提示短暂显示并自动淡出。
    fn notify_hints(&self) {
        if let Some(delegate) = self
            .window()
            .and_then(|w| w.delegate())
            .and_then(|d| d.downcast::<PicasaAppDelegate>().ok())
        {
            delegate.show_hints();
        }
    }

    /// 统一的画布平移入口：鼠标在图片上拖拽与 ⌥ + 滚轮「图片内移动」共用同一套逻辑，
    /// 只是触发方式不同。
    fn pan_viewport(&self, dx: f64, dy: f64) {
        {
            let mut rt = self.ivars().runtime.borrow_mut();
            rt.pan(dx, dy);
        }
        self.setNeedsDisplay(true);
        self.notify_viewport_changed();
        self.notify_hints();
    }

    /// 视口缩放/布局变化后通知委托：请求细节代理与视口高清补丁。
    fn notify_viewport_changed(&self) {
        if let Some(delegate) = self
            .window()
            .and_then(|w| w.delegate())
            .and_then(|d| d.downcast::<PicasaAppDelegate>().ok())
        {
            delegate.maybe_request_detail();
            delegate.maybe_request_hd();
        }
    }

    /// 指针是否落在画布本身（而不是工具栏、裁剪浮动按钮等子视图）上。
    fn pointer_on_canvas(&self, window_loc: NSPoint) -> bool {
        let local = self.convertPoint_fromView(window_loc, None);
        let Some(hit) = self.hitTest(local) else {
            return false;
        };
        std::ptr::eq(Retained::as_ptr(&hit) as *const Self, self as *const Self)
    }

    /// 根据指针位置更新裁剪光标：四角为对角缩放、上下边为上下缩放、左右边为左右缩放，
    /// 选区内（可移动）或图片超出窗口（可平移）时为张手，按住拖拽时为抓拳。
    /// 非裁剪模式或指针位于浮层控件上时恢复默认箭头。
    fn update_crop_cursor(&self, window_loc: NSPoint) {
        if !self.pointer_on_canvas(window_loc) {
            NSCursor::arrowCursor().set();
            return;
        }
        let cursor = {
            let rt = self.ivars().runtime.borrow();
            if !rt.crop_active {
                NSCursor::arrowCursor()
            } else if let (Some(crop), Some(decoded)) = (rt.crop_rect, rt.decoded.as_ref()) {
                let h = self.bounds().size.height;
                let p = (window_loc.x, h - window_loc.y);
                let image_px = (
                    decoded.info.pixel_width as f64,
                    decoded.info.pixel_height as f64,
                );
                let img = rt.layout.image;
                let left = rt.canvas_left;
                let view_rect =
                    crop_to_view(crop, left + img.x, img.y, img.width, img.height, image_px);
                let grip = grip_at(view_rect, p, CROP_GRIP_HIT_RADIUS, CROP_EDGE_HIT_BAND);
                let inside = p.0 >= view_rect.x
                    && p.0 <= view_rect.x + view_rect.width
                    && p.1 >= view_rect.y
                    && p.1 <= view_rect.y + view_rect.height;
                let can_move = inside && !is_full_crop(crop, image_px);
                let avail_h =
                    (rt.layout.window.height - rt.layout_top_inset - rt.layout_bottom_inset)
                        .max(1.0);
                let pannable =
                    img.width > rt.layout.window.width + 0.5 || img.height > avail_h + 0.5;
                if let Some(grip) = grip {
                    cursor_for_grip(grip)
                } else if can_move || pannable {
                    NSCursor::openHandCursor()
                } else {
                    NSCursor::arrowCursor()
                }
            } else {
                NSCursor::arrowCursor()
            }
        };
        cursor.set();
    }
}

define_class!(
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[ivars = ContentViewIvars]
    struct PicasaContentView;

    unsafe impl NSObjectProtocol for PicasaContentView {}

    impl PicasaContentView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        /// 单击延迟到期且未出现第二次按下：切换界面显隐（工具栏等）。
        #[unsafe(method(singleClickAction:))]
        fn single_click_action(&self, _timer: &NSTimer) {
            *self.ivars().click_timer.borrow_mut() = None;
            if !self.ivars().runtime.borrow().prefs.auto_hide_chrome {
                return;
            }
            {
                let mut rt = self.ivars().runtime.borrow_mut();
                rt.chrome_visible = !rt.chrome_visible;
            }
            if let Some(delegate) = self
                .window()
                .and_then(|w| w.delegate())
                .and_then(|d| d.downcast::<PicasaAppDelegate>().ok())
            {
                delegate.refresh_overlays();
            }
        }

        /// 左键长按计时器回调：临时以光标下的图像点为锚放大到 1:1 原图。
        #[unsafe(method(longPressActualSize:))]
        fn long_press_actual_size(&self, _timer: &NSTimer) {
            *self.ivars().long_press_timer.borrow_mut() = None;
            let Some((ax, ay, u, v)) = self.ivars().long_press_context.get() else {
                return;
            };
            self.ivars().long_press_context.set(None);
            let anchor = (ax, ay);
            let backing = self.window().map(|w| w.backingScaleFactor()).unwrap_or(2.0);
            let mut rt = self.ivars().runtime.borrow_mut();
            if rt.crop_active || rt.slideshow_active || rt.decoded.is_none() {
                return;
            }
            *self.ivars().long_press_saved.borrow_mut() = Some(LongPressSnapshot {
                path: rt.collection.current_path().map(|p| p.to_path_buf()),
                zoom_override: rt.zoom_override,
                free_zoom: rt.free_zoom,
                image: rt.layout.image,
            });
            rt.set_zoom_override(ZoomMode::ActualSize, backing);
            let img = rt.layout.image;
            rt.layout.image.x = anchor.0 - u * img.width;
            rt.layout.image.y = anchor.1 - v * img.height;
            rt.clamp_pan();
            rt.needs_redraw = true;
            // 放大后继续拖动可在原图下平移查看。
            rt.drag_pan_image = true;
            self.ivars().long_press_active.set(true);
            drop(rt);
            self.setNeedsDisplay(true);
            self.notify_viewport_changed();
            self.notify_hints();
        }

        /// 平滑滚动逐帧回调：按指数阻尼消费累积的缩放/平移增量。
        #[unsafe(method(smoothScrollTick:))]
        fn smooth_scroll_tick(&self, _timer: &NSTimer) {
            let Some(s) = *self.ivars().smooth.borrow() else {
                return;
            };
            let step_dx = s.dx * SMOOTH_SCROLL_EASE;
            let step_dy = s.dy * SMOOTH_SCROLL_EASE;
            let done = (s.dx - step_dx).abs() < SMOOTH_SCROLL_EPS
                && (s.dy - step_dy).abs() < SMOOTH_SCROLL_EPS;
            if done {
                self.cancel_smooth_scroll();
            } else if let Some(cur) = self.ivars().smooth.borrow_mut().as_mut() {
                cur.dx -= step_dx;
                cur.dy -= step_dy;
            }
            let abort = {
                let mut rt = self.ivars().runtime.borrow_mut();
                if rt.slideshow_active || rt.crop_active || rt.decoded.is_none() {
                    true
                } else {
                    if s.kind == SmoothKind::Zoom {
                        let factor = (1.0 + step_dy * 0.002 * s.sensitivity).clamp(0.2, 8.0);
                        rt.zoom_by(factor, s.anchor);
                    }
                    false
                }
            };
            if abort {
                self.cancel_smooth_scroll();
                return;
            }
            if s.kind == SmoothKind::Pan {
                self.pan_viewport(step_dx, -step_dy);
            }
            self.setNeedsDisplay(true);
            self.notify_viewport_changed();
            self.notify_hints();
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty_rect: NSRect) {
            let bounds = self.bounds();
            let h = bounds.size.height;
            let rt = self.ivars().runtime.borrow();
            let Some(ctx) = NSGraphicsContext::currentContext() else {
                return;
            };
            let cg = ctx.CGContext();
            let left = rt.canvas_left;
            unsafe { CGContext::save_g_state(Some(&cg)) };

            let bg = if rt.slideshow_active {
                [0.0, 0.0, 0.0, 1.0]
            } else {
                match rt.prefs.background {
                    ImageBackground::Dark => [0.08, 0.08, 0.09, 1.0],
                    ImageBackground::White => [1.0, 1.0, 1.0, 1.0],
                    ImageBackground::Checkerboard => [0.18, 0.18, 0.19, 1.0],
                }
            };
            unsafe {
                CGContext::set_fill_color(Some(&cg), bg.as_ptr());
                CGContext::fill_rect(Some(&cg), CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(bounds.size.width, bounds.size.height)));
            }
            if !rt.slideshow_active && rt.prefs.background == ImageBackground::Checkerboard {
                let tile = 12.0;
                let cols = (bounds.size.width / tile).ceil() as usize;
                let rows = (bounds.size.height / tile).ceil() as usize;
                unsafe { CGContext::set_fill_color(Some(&cg), [0.24, 0.24, 0.25, 1.0].as_ptr()) };
                for r in 0..rows {
                    for c in 0..cols {
                        if (r + c) % 2 == 0 {
                            unsafe {
                                CGContext::fill_rect(
                                    Some(&cg),
                                    CGRect::new(CGPoint::new(c as f64 * tile, r as f64 * tile), CGSize::new(tile, tile)),
                                );
                            }
                        }
                    }
                }
            }

            if let Some(decoded) = rt.decoded.as_ref() {
                let img = rt.layout.image;
                let backing = self
                    .window()
                    .map(|w| w.backingScaleFactor())
                    .unwrap_or(2.0);
                let (iw, ih) = (
                    decoded.info.pixel_width as f64,
                    decoded.info.pixel_height as f64,
                );
                // 当前视口内可见的图像区域（视图坐标，左上原点）
                let vx0 = img.x.max(0.0);
                let vy0 = img.y.max(0.0);
                let vx1 = (img.x + img.width).min(bounds.size.width);
                let vy1 = (img.y + img.height).min(bounds.size.height);
                // 高清补丁完全覆盖可见区域时，跳过底层整图绘制（避免每帧重采样大图）
                let patch_covers = rt.patch.as_ref().is_some_and(|p| {
                    iw > 0.0
                        && ih > 0.0
                        && vx1 > vx0
                        && vy1 > vy0
                        && {
                            let (px, py, pw, ph) = p.source;
                            let rx0 = img.x + px / iw * img.width + 0.5;
                            let ry0 = img.y + py / ih * img.height + 0.5;
                            let rx1 = img.x + (px + pw) / iw * img.width - 0.5;
                            let ry1 = img.y + (py + ph) / ih * img.height - 0.5;
                            rx0 <= vx0 && ry0 <= vy0 && rx1 >= vx1 && ry1 >= vy1
                        }
                });
                let quality = match rt.prefs.zoom_quality {
                    ZoomQuality::Linear => CGInterpolationQuality::High,
                    ZoomQuality::Nearest => CGInterpolationQuality::None,
                };
                if !patch_covers {
                    let rect = CGRect::new(
                        CGPoint::new(left + img.x, h - img.y - img.height),
                        CGSize::new(img.width, img.height),
                    );
                    // 显示层始终是降采样代理（或普通图本身），避免对原图做全量重采样；
                    // 放大超过显示层分辨率且细节层已就绪时，改用细节层保留清晰度。
                    let display_w = imageio::image_size(&decoded.display).0 as f64;
                    let source = match decoded.detail.as_ref() {
                        Some(detail) if img.width * backing > display_w * 1.05 => detail,
                        _ => &decoded.display,
                    };
                    unsafe {
                        CGContext::set_interpolation_quality(Some(&cg), quality);
                        CGContext::draw_image(Some(&cg), rect, Some(source));
                    }
                }
                // 视口高清补丁：按原图区域映射回当前布局，1:1 屏幕像素绘制
                if let Some(patch) = rt.patch.as_ref()
                    && iw > 0.0
                    && ih > 0.0
                {
                    let (px, py, pw, ph) = patch.source;
                    let pr = Rect {
                        x: img.x + px / iw * img.width,
                        y: img.y + py / ih * img.height,
                        width: pw / iw * img.width,
                        height: ph / ih * img.height,
                    };
                    if pr.x < bounds.size.width
                        && pr.y < bounds.size.height
                        && pr.x + pr.width > 0.0
                        && pr.y + pr.height > 0.0
                    {
                        let rect = CGRect::new(
                            CGPoint::new(left + pr.x, h - pr.y - pr.height),
                            CGSize::new(pr.width, pr.height),
                        );
                        unsafe {
                            CGContext::set_interpolation_quality(Some(&cg), quality);
                            CGContext::draw_image(Some(&cg), rect, Some(&patch.image));
                        }
                    }
                }
            }
            if rt.crop_active
                && let Some(crop) = rt.crop_rect
                && let Some(decoded) = rt.decoded.as_ref()
            {
                let img = rt.layout.image;
                let image_px = (
                    decoded.info.pixel_width as f64,
                    decoded.info.pixel_height as f64,
                );
                let selection = crop_to_view(
                    crop,
                    left + img.x,
                    img.y,
                    img.width,
                    img.height,
                    image_px,
                );
                draw_crop_overlay(
                    &cg,
                    bounds.size.width,
                    h,
                    selection,
                    rt.crop_drag.is_some(),
                );
            }
            unsafe { CGContext::restore_g_state(Some(&cg)) };
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let Some(chars) = event.charactersIgnoringModifiers() else {
                return;
            };
            let key = key_name(&chars.to_string(), event.keyCode());
            let delegate = self
                .window()
                .and_then(|w| w.delegate())
                .and_then(|d| d.downcast::<PicasaAppDelegate>().ok());
            // 幻灯片播放中：Esc 退出、空格暂停/继续、左右方向键手动翻页。
            if self.ivars().runtime.borrow().slideshow_active {
                if let Some(delegate) = delegate.as_ref() {
                    match key.as_str() {
                        "Esc" => delegate.stop_slideshow(true),
                        "Space" => delegate.toggle_slideshow_pause(),
                        "Left" | "Up" => delegate.slideshow_step(false),
                        "Right" | "Down" => delegate.slideshow_step(true),
                        _ => {}
                    }
                }
                return;
            }
            // 裁剪编辑中：Esc 取消、Return 完成，其余快捷键暂不响应，避免误切图或触发其他编辑。
            if self.ivars().runtime.borrow().crop_active {
                if let Some(delegate) = delegate.as_ref() {
                    match key.as_str() {
                        "Esc" => delegate.cancel_crop(),
                        "Return" => delegate.finish_crop(),
                        _ => {}
                    }
                }
                return;
            }
            // 底部缩略图栏可见时：方向键直接切换图片（左右/上下）并滚动选中项，
            // 不依赖快捷键自定义，避免点击缩略图后键盘失效。
            if self.ivars().runtime.borrow().bottom_bar_visible()
                && matches!(
                    key.as_str(),
                    "Left" | "Right" | "Up" | "Down" | "Home" | "End" | "PageUp" | "PageDown"
                )
                && let Some(delegate) = delegate.as_ref()
            {
                delegate.navigate_strip_key(&key);
                delegate.show_hints();
                return;
            }
            let flags = event.modifierFlags();
            let cmd = flags.contains(NSEventModifierFlags::Command);
            let alt = flags.contains(NSEventModifierFlags::Option);
            let ctrl = flags.contains(NSEventModifierFlags::Control);
            let shift = flags.contains(NSEventModifierFlags::Shift);
            let rt = self.ivars().runtime.borrow();
            let prefs = rt.prefs.clone();
            drop(rt);

            let mut matched = None;
            for action in Action::ALL {
                let combo = KeyCombo::parse(prefs.shortcut(action).unwrap_or_else(|| default_combo(action)));
                if combo.matches(&key, cmd, alt, ctrl, shift) {
                    matched = Some(action);
                    break;
                }
            }
            let Some(action) = matched else { return };
            let delegate = self.window().and_then(|w| w.delegate()).and_then(|d| d.downcast::<PicasaAppDelegate>().ok());
            if let Some(delegate) = delegate {                if let Some(cmd) = action_to_command(action) {
                    delegate.handle_command(cmd);
                }
                delegate.show_hints();
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(cancelOperation:))]
        fn cancel_operation(&self, _sender: Option<&AnyObject>) {
            let (slideshow_active, crop_active, crop_dragging) = {
                let rt = self.ivars().runtime.borrow();
                (rt.slideshow_active, rt.crop_active, rt.crop_drag.is_some())
            };
            if crop_active {
                // 系统可能把被判定为「取消」的手势转发成 cancelOperation:；
                // 正在拖动调节柄/平移时忽略，避免选区调整被意外中断。
                if crop_dragging {
                    return;
                }
                if let Some(delegate) = self
                    .window()
                    .and_then(|w| w.delegate())
                    .and_then(|d| d.downcast::<PicasaAppDelegate>().ok())
                {
                    delegate.cancel_crop();
                }
                return;
            }
            if slideshow_active
                && let Some(delegate) = self
                    .window()
                    .and_then(|w| w.delegate())
                    .and_then(|d| d.downcast::<PicasaAppDelegate>().ok())
            {
                delegate.stop_slideshow(true);
            }
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            if self.ivars().runtime.borrow().slideshow_active {
                return;
            }
            let flags = event.modifierFlags();
            let cmd = flags.contains(NSEventModifierFlags::Command);
            let alt = flags.contains(NSEventModifierFlags::Option);
            let (mut dy, mut dx) = (event.scrollingDeltaY(), event.scrollingDeltaX());
            let rt = self.ivars().runtime.borrow_mut();
            // 物理滚轮（鼠标）的 phase 与 momentumPhase 均为 None；触控板滚动带相位，
            // 因此「滑动增强」只作用于罗技等鼠标滚轮，不干扰触控板惯性滚动。
            let enhance = rt.prefs.scroll_enhance
                && event.phase() == NSEventPhase::None
                && event.momentumPhase() == NSEventPhase::None;
            if enhance {
                let gain = if event.hasPreciseScrollingDeltas() {
                    SCROLL_ENHANCE_PRECISE_GAIN
                } else {
                    SCROLL_ENHANCE_TICK_GAIN
                };
                dy *= gain;
                dx *= gain;
            }
            let loc = event.locationInWindow();
            let h = self.bounds().size.height;
            let lx = loc.x - rt.canvas_left;
            let ly = h - loc.y;
            if lx < 0.0 || ly < 0.0 || lx > rt.layout.window.width || ly > rt.layout.window.height {
                return;
            }
            let anchor = (lx, ly);
            // 裁剪编辑中：滚轮/捏合缩放图片，⌥ + 滚轮平移，让四角调节柄可以进入视野；
            // 不响应翻页，避免裁剪过程被切图打断。
            let cropping = rt.crop_active;
            let action = if rt.crop_active {
                if alt { WheelBase::Pan } else { WheelBase::Zoom }
            } else if cmd {
                WheelBase::Page
            } else if alt {
                WheelBase::Pan
            } else {
                rt.prefs.wheel_base
            };
            let sensitivity = rt.prefs.zoom_sensitivity;
            // 平滑滚动：把缩放/平移增量入队做指数阻尼插值；系统已在做触控板惯性滚动时不二次插值。
            let smooth = rt.prefs.scroll_smoothing
                && !cropping
                && event.momentumPhase() == NSEventPhase::None;
            drop(rt);
            if action == WheelBase::Pan {
                // 滚轮「图片内移动」/ ⌥ + 滚轮：走统一的画布平移入口，遵守“自然滚动”偏好。
                let scale = if enhance || event.hasPreciseScrollingDeltas() {
                    1.0
                } else {
                    40.0
                };
                let (px, py) = (dx * scale, dy * scale);
                if smooth {
                    self.enqueue_smooth_scroll(SmoothKind::Pan, px, py, anchor, 1.0);
                } else {
                    self.cancel_smooth_scroll();
                    self.pan_viewport(px, py);
                }
                if cropping {
                    self.update_crop_cursor(event.locationInWindow());
                }
                return;
            }
            match action {
                WheelBase::Zoom => {
                    if smooth {
                        self.enqueue_smooth_scroll(SmoothKind::Zoom, dx, dy, anchor, sensitivity);
                    } else {
                        self.cancel_smooth_scroll();
                        let factor = (1.0 + dy * 0.002 * sensitivity).clamp(0.2, 8.0);
                        self.ivars().runtime.borrow_mut().zoom_by(factor, anchor);
                    }
                }
                WheelBase::Page => {
                    let signed = -dy + dx;
                    let forward = dy + dx < 0.0;
                    let now = Instant::now();
                    if smooth {
                        // 累积滚轮增量到阈值才翻页，方向反转立即重置，避免一次轻滚连翻多张。
                        let prev = self.ivars().page_accum.get();
                        let accum = if prev.signum() != 0.0 && prev.signum() != signed.signum() {
                            signed
                        } else {
                            prev + signed
                        };
                        let cooldown_ok = self.ivars().last_smooth_page.get().is_none_or(|t| {
                            now.duration_since(t) >= SMOOTH_PAGE_INTERVAL
                        });
                        if accum.abs() >= SMOOTH_PAGE_THRESHOLD && cooldown_ok {
                            self.ivars().page_accum.set(0.0);
                            self.ivars().last_smooth_page.set(Some(now));
                            self.ivars().runtime.borrow_mut().step_collection(forward);
                        } else {
                            self.ivars().page_accum.set(accum);
                        }
                    } else {
                        self.ivars().page_accum.set(0.0);
                        if signed.abs() > 8.0 {
                            let throttled = enhance
                                && self
                                    .ivars()
                                    .last_wheel_page
                                    .get()
                                    .is_some_and(|t| now.duration_since(t) < SCROLL_ENHANCE_PAGE_INTERVAL);
                            if !throttled {
                                self.ivars().runtime.borrow_mut().step_collection(forward);
                                if enhance {
                                    self.ivars().last_wheel_page.set(Some(now));
                                }
                            }
                        }
                    }
                }
                WheelBase::Pan => {}
            }
            self.setNeedsDisplay(true);
            self.notify_viewport_changed();
            self.notify_hints();
            if cropping {
                self.update_crop_cursor(event.locationInWindow());
            }
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.end_long_press();
            {
                let rt = self.ivars().runtime.borrow();
                if rt.slideshow_active || rt.crop_active {
                    return;
                }
            }
            // 菜单项 action 是 `menuAction:`，挂在 AppDelegate 上，而不是本视图。
            let Some(delegate) = self
                .window()
                .and_then(|w| w.delegate())
                .and_then(|d| d.downcast::<PicasaAppDelegate>().ok())
            else {
                return;
            };
            let menu = context_menu(&delegate, &delegate.ivars().runtime.borrow().prefs);
            // popUpMenu 的坐标相对 `inView`，需把窗口坐标转成本视图坐标。
            let point = self.convertPoint_fromView(event.locationInWindow(), None);
            menu.popUpMenuPositioningItem_atLocation_inView(None, point, Some(self));
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            if self.ivars().runtime.borrow().slideshow_active {
                return;
            }
            // 双击的第二次按下取消第一次单击挂起的界面切换，让双击动作独立生效。
            // 「无操作」不应吞掉普通单击，此时保留挂起的单击动作。
            let has_double_click_action = self.ivars().runtime.borrow().prefs.double_click_action
                != DoubleClickAction::None;
            if event.clickCount() >= 2 && has_double_click_action {
                self.cancel_pending_click();
            }
            // 点击画布即终止残留的平滑滚动动量。
            self.cancel_smooth_scroll();
            // 上一次长按放大尚未松手就再次按下：先恢复缩放再处理本次点击。
            if self.ivars().long_press_active.get() {
                self.end_long_press();
            } else {
                self.cancel_long_press();
            }
            let loc = event.locationInWindow();
            let backing = self.window().map(|w| w.backingScaleFactor()).unwrap_or(2.0);
            let h = self.bounds().size.height;
            let mut rt = self.ivars().runtime.borrow_mut();
            let lx = loc.x - rt.canvas_left;
            if rt.crop_active {
                rt.drag_start = None;
                rt.drag_window_origin = None;
                rt.drag_pan_image = false;
                rt.drag_moved = false;
                rt.drag_distance = 0.0;
                let Some(crop) = rt.crop_rect else {
                    return;
                };
                let image_px = match rt.decoded.as_ref() {
                    Some(d) => (
                        d.info.pixel_width as f64,
                        d.info.pixel_height as f64,
                    ),
                    None => return,
                };
                let img = rt.layout.image;
                let left = rt.canvas_left;
                let p = (loc.x, h - loc.y);
                let view_rect = crop_to_view(
                    crop,
                    left + img.x,
                    img.y,
                    img.width,
                    img.height,
                    image_px,
                );
                let pointer_img = view_to_image(
                    p.0,
                    p.1,
                    left + img.x,
                    img.y,
                    img.width,
                    img.height,
                    image_px,
                );
                let alt = event
                    .modifierFlags()
                    .contains(NSEventModifierFlags::Option);
                let inside = p.0 >= view_rect.x
                    && p.0 <= view_rect.x + view_rect.width
                    && p.1 >= view_rect.y
                    && p.1 <= view_rect.y + view_rect.height;
                rt.crop_drag = if !alt
                    && let Some(grip) =
                        grip_at(view_rect, p, CROP_GRIP_HIT_RADIUS, CROP_EDGE_HIT_BAND)
                {
                    let corner = grip.corner(crop);
                    Some(CropDrag::Resize {
                        grip,
                        start: crop,
                        grab_offset: (pointer_img.0 - corner.0, pointer_img.1 - corner.1),
                    })
                } else if !alt && inside && !is_full_crop(crop, image_px) {
                    // 选区未占满整图时：在选区内拖拽移动裁剪框。
                    Some(CropDrag::Move {
                        start: crop,
                        start_pointer: pointer_img,
                    })
                } else {
                    // 其余情况（选区为整图、点选区外或按住 ⌥）：拖拽平移图片。
                    Some(CropDrag::Pan { last_view: p })
                };
                let cursor = match rt.crop_drag {
                    Some(CropDrag::Resize { grip, .. }) => cursor_for_grip(grip),
                    _ => NSCursor::closedHandCursor(),
                };
                cursor.set();
                drop(rt);
                self.setNeedsDisplay(true);
                return;
            }
            let img = rt.layout.image;
            let ly = h - loc.y;
            // 落在图片上：本次拖拽走与 ⌥ + 滚轮相同的平移逻辑；空白处仍按设置移动窗口。
            let inside_image = rt.decoded.is_some()
                && lx >= img.x
                && lx <= img.x + img.width
                && ly >= img.y
                && ly <= img.y + img.height;
            rt.drag_pan_image = inside_image && rt.prefs.drag_action != DragAction::CopyImage;
            rt.drag_start = Some((lx, loc.y));
            // 记住窗口原点相对鼠标屏幕坐标的偏移，拖动时用屏幕绝对坐标定位窗口。
            rt.drag_window_origin = self.window().map(|w| {
                let f = w.frame();
                let mouse = NSEvent::mouseLocation();
                (f.origin.x - mouse.x, f.origin.y - mouse.y)
            });
            rt.drag_moved = false;
            rt.drag_distance = 0.0;
            // 左键长按放大到原图：仅单击、落在图片内时启动一次性计时器。
            if event.clickCount() == 1 && rt.prefs.long_press_zoom && inside_image {
                let u = ((lx - img.x) / img.width.max(1.0)).clamp(0.0, 1.0);
                let v = ((ly - img.y) / img.height.max(1.0)).clamp(0.0, 1.0);
                self.ivars()
                    .long_press_context
                    .set(Some((lx, ly, u, v)));
                let timer = unsafe {
                    NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                        0.38,
                        self,
                        objc2::sel!(longPressActualSize:),
                        None,
                        false,
                    )
                };
                *self.ivars().long_press_timer.borrow_mut() = Some(timer);
            }
            if event.clickCount() == 2 {
                let action = rt.prefs.double_click_action;
                if action == DoubleClickAction::ZoomToggle {
                    if rt.zoom_toggle_saved.take().is_some() {
                        rt.set_zoom_override(ZoomMode::FitWindow, backing);
                    } else {
                        rt.zoom_toggle_saved = Some(rt.layout.image);
                        let factor = rt.prefs.double_click_zoom_factor;
                        rt.zoom_by(factor, (lx, h - loc.y));
                    }
                }
                // 双击动作已在按下时处理，抬起时不再作为单击切换界面。
                rt.drag_start = None;
                rt.drag_window_origin = None;
                rt.drag_pan_image = false;
                rt.drag_moved = false;
                drop(rt);
                // `toggleFullScreen:` / `close` 会同步触发窗口回调
                // （`windowDidResize:` 需要 `runtime.borrow_mut()`），必须在
                // 借用释放之后调用，避免 RefCell 重入 panic。
                match action {
                    DoubleClickAction::Fullscreen => {
                        // 与菜单「全屏浏览」一致：走命令分发以获得沉浸式全屏与退出恢复。
                        if let Some(delegate) = self
                            .window()
                            .and_then(|w| w.delegate())
                            .and_then(|d| d.downcast::<PicasaAppDelegate>().ok())
                        {
                            delegate.handle_command(Command::Fullscreen);
                        }
                    }
                    DoubleClickAction::Close => {
                        if let Some(win) = self.window() {
                            win.close();
                        }
                    }
                    _ => {}
                }
                // zoom_by / set_zoom_override 只改布局，notify_viewport_changed
                // 仅负责后台细节解码；必须显式标脏画布，否则要等下一次系统绘制
                // （如右键菜单收起）才能看到放大/恢复的结果。
                self.setNeedsDisplay(true);
                self.notify_viewport_changed();
                self.notify_hints();
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let mut rt = self.ivars().runtime.borrow_mut();
            let loc = event.locationInWindow();
            let h = self.bounds().size.height;
            let lx = loc.x - rt.canvas_left;
            if rt.crop_active {
                let Some(drag) = rt.crop_drag else {
                    return;
                };
                let p = (loc.x, h - loc.y);
                match drag {
                    CropDrag::Pan { last_view } => {
                        let dx = p.0 - last_view.0;
                        let dy = p.1 - last_view.1;
                        rt.crop_drag = Some(CropDrag::Pan { last_view: p });
                        rt.pan(dx, dy);
                        drop(rt);
                        self.setNeedsDisplay(true);
                        self.notify_viewport_changed();
                        return;
                    }
                    CropDrag::Move {
                        start,
                        start_pointer,
                    } => {
                        let Some(decoded) = rt.decoded.as_ref() else {
                            return;
                        };
                        let image_px = (
                            decoded.info.pixel_width as f64,
                            decoded.info.pixel_height as f64,
                        );
                        let img = rt.layout.image;
                        let left = rt.canvas_left;
                        let cur_img = view_to_image(
                            p.0,
                            p.1,
                            left + img.x,
                            img.y,
                            img.width,
                            img.height,
                            image_px,
                        );
                        let delta = (cur_img.0 - start_pointer.0, cur_img.1 - start_pointer.1);
                        rt.crop_rect = Some(move_crop(start, delta, image_px));
                    }
                    CropDrag::Resize {
                        grip,
                        start,
                        grab_offset,
                    } => {
                        let Some(decoded) = rt.decoded.as_ref() else {
                            return;
                        };
                        let image_px = (
                            decoded.info.pixel_width as f64,
                            decoded.info.pixel_height as f64,
                        );
                        let img = rt.layout.image;
                        let left = rt.canvas_left;
                        let cur_img = view_to_image(
                            p.0,
                            p.1,
                            left + img.x,
                            img.y,
                            img.width,
                            img.height,
                            image_px,
                        );
                        let target = (cur_img.0 - grab_offset.0, cur_img.1 - grab_offset.1);
                        let sx = img.width / image_px.0.max(1.0);
                        let sy = img.height / image_px.1.max(1.0);
                        let min_px = (
                            (CROP_MIN_VIEW_SIZE / sx.max(1e-6)).clamp(1.0, image_px.0),
                            (CROP_MIN_VIEW_SIZE / sy.max(1e-6)).clamp(1.0, image_px.1),
                        );
                        rt.crop_rect = Some(resize_crop(start, grip, target, image_px, min_px));
                    }
                }
                self.setNeedsDisplay(true);
                return;
            }
            let Some(start) = rt.drag_start else {
                return;
            };
            let dx = lx - start.0;
            let dy = loc.y - start.1;
            rt.drag_start = Some((lx, loc.y));
            rt.drag_distance += (dx * dx + dy * dy).sqrt();
            if rt.drag_distance > 2.0 {
                rt.drag_moved = true;
            }
            // 拖动超过阈值说明用户是要平移/拖文件，取消尚未触发的长按放大。
            if rt.drag_distance > 6.0 && !self.ivars().long_press_active.get() {
                self.cancel_long_press();
            }
            if rt.prefs.drag_action == DragAction::CopyImage
                && !self.ivars().long_press_active.get()
                && rt.drag_distance > 6.0
                && let Some(path) = rt.collection.current_path()
            {
                let frame = rt.layout.image;
                rt.drag_start = None;
                rt.drag_window_origin = None;
                drop(rt);
                self.start_file_drag(&path, frame, event);
                return;
            }
            if rt.drag_pan_image {
                // 在预览图片上拖拽：与 ⌥ + 滚轮「图片内移动」共用同一平移逻辑，内容跟随鼠标。
                drop(rt);
                self.pan_viewport(dx, -dy);
                return;
            }
            let move_window = rt.prefs.drag_action == DragAction::MoveWindow;
            let grab_offset = rt.drag_window_origin;
            // `setFrameOrigin` 会同步回调 `windowDidMove:`，后者经
            // `save_window_geometry` 需要 `runtime.borrow_mut()`。必须先释放当前
            // 借用再移动窗口，否则 RefCell 重入 panic 穿过 FFI 直接 abort（闪退）。
            drop(rt);
            if move_window
                && let Some((gx, gy)) = grab_offset
                && let Some(win) = self.window()
            {
                // 用鼠标屏幕坐标直接锚定窗口原点（原点 = 鼠标 + 按下时的抓取偏移）。
                // 不能累加事件相对窗口的坐标增量：窗口一移动，同一鼠标位置对应的
                // 窗口坐标立即反向变化，形成正反馈——y 轴放量冲向屏幕底部，x 轴
                // 左右振荡。
                let mouse = NSEvent::mouseLocation();
                win.setFrameOrigin(NSPoint::new(mouse.x + gx, mouse.y + gy));
            }
            self.notify_hints();
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            let was_long_press = self.end_long_press();
            let mut rt = self.ivars().runtime.borrow_mut();
            // 只有“按下后未发生拖动”的单击才切换界面；拖拽平移与长按放大都不误触工具栏显隐。
            let was_click = rt.drag_start.is_some()
                && !rt.drag_moved
                && !rt.crop_active
                && !was_long_press;
            rt.drag_start = None;
            rt.drag_window_origin = None;
            rt.drag_pan_image = false;
            rt.drag_moved = false;
            rt.drag_distance = 0.0;
            if rt.crop_active {
                // 松手只结束拖拽，裁剪选区保持显示，等待浮动按钮「完成」或「取消」。
                rt.crop_drag = None;
                drop(rt);
                self.setNeedsDisplay(true);
                self.notify_viewport_changed();
                self.notify_hints();
                // 回到悬停状态：若指针仍停在角/边上恢复对应缩放光标，否则按可移动/可平移情况显示张手。
                self.update_crop_cursor(event.locationInWindow());
                return;
            }
            drop(rt);
            let auto_hide_chrome = self.ivars().runtime.borrow().prefs.auto_hide_chrome;
            if was_click && auto_hide_chrome {
                // 延迟执行：若在系统双击间隔内出现第二次按下，会被 cancel_pending_click 取消。
                self.schedule_single_click();
            }
            self.notify_viewport_changed();
            self.notify_hints();
        }

        /// 鼠标移动时按所在位置（四角/四边调节柄、选区内、可平移区域）切换裁剪光标。
        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.update_crop_cursor(event.locationInWindow());
            if let Some(delegate) = self
                .window()
                .and_then(|w| w.delegate())
                .and_then(|d| d.downcast::<PicasaAppDelegate>().ok())
            {
                delegate.handle_cursor_activity();
            }
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            self.update_crop_cursor(event.locationInWindow());
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            // 指针移出画布后可能收不到 mouseUp，直接结束长按放大并恢复缩放。
            self.end_long_press();
            NSCursor::arrowCursor().set();
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            self.end_long_press();
            {
                let rt = self.ivars().runtime.borrow();
                if rt.crop_active || rt.slideshow_active {
                    return;
                }
                if !rt.prefs.logitech_side_nav {
                    return;
                }
            }
            {
                let mut rt = self.ivars().runtime.borrow_mut();
                match event.buttonNumber() {
                    3 => rt.step_collection(false),
                    4 => rt.step_collection(true),
                    _ => {}
                }
            }
            self.setNeedsDisplay(true);
            self.notify_hints();
        }

        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, event: &NSEvent) {
            if self.ivars().runtime.borrow().slideshow_active {
                return;
            }
            let factor = 1.0 + event.magnification() * 0.5;
            let loc = event.locationInWindow();
            let h = self.bounds().size.height;
            let (left, cropping) = {
                let rt = self.ivars().runtime.borrow();
                (rt.canvas_left, rt.crop_active)
            };
            self.ivars()
                .runtime
                .borrow_mut()
                .zoom_by(factor.clamp(0.5, 2.0), (loc.x - left, h - loc.y));
            self.setNeedsDisplay(true);
            self.notify_viewport_changed();
            self.notify_hints();
            if cropping {
                self.update_crop_cursor(loc);
            }
        }

        #[unsafe(method(swipeWithEvent:))]
        fn swipe(&self, event: &NSEvent) {
            if self.ivars().runtime.borrow().crop_active {
                return;
            }
            let dx = event.deltaX();
            // 幻灯片播放中：双指左右滑动按沉浸模式翻页（与方向键一致），不打断预解码流程。
            if self.ivars().runtime.borrow().slideshow_active {
                let delegate = self
                    .window()
                    .and_then(|w| w.delegate())
                    .and_then(|d| d.downcast::<PicasaAppDelegate>().ok());
                if let Some(delegate) = delegate.as_ref() {
                    if dx > 0.0 {
                        delegate.slideshow_step(false);
                    } else if dx < 0.0 {
                        delegate.slideshow_step(true);
                    }
                }
                return;
            }
            let mut rt = self.ivars().runtime.borrow_mut();
            if dx > 0.0 {
                rt.step_collection(false);
            } else if dx < 0.0 {
                rt.step_collection(true);
            }
            drop(rt);
            self.setNeedsDisplay(true);
            self.notify_hints();
        }
    }

    unsafe impl NSDraggingSource for PicasaContentView {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn dragging_session_source_operation_mask_for_dragging_context(
            &self,
            _session: &NSDraggingSession,
            _context: NSDraggingContext,
        ) -> NSDragOperation {
            NSDragOperation::Copy
        }
    }
);

define_class!(
    /// 置顶贴图面板：无边框但可成为 key window，点击后接收 ESC 关闭。
    #[unsafe(super = NSPanel)]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    struct PicasaPinPanel;

    unsafe impl NSObjectProtocol for PicasaPinPanel {}

    impl PicasaPinPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            false
        }
    }
);

impl PicasaPinPanel {
    fn new(mtm: MainThreadMarker, rect: NSRect, style: NSWindowStyleMask) -> Retained<Self> {
        let alloc = Self::alloc(mtm).set_ivars(());
        unsafe {
            msg_send![
                super(alloc),
                initWithContentRect: rect,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        }
    }
}

define_class!(
    /// 贴图关闭按钮：即使应用未激活也响应首次点击。
    #[unsafe(super = NSButton)]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    struct PinCloseButton;

    unsafe impl NSObjectProtocol for PinCloseButton {}

    impl PinCloseButton {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: &NSEvent) -> bool {
            true
        }
    }
);

impl PinCloseButton {
    fn new(frame: NSRect) -> Retained<Self> {
        let mtm = MainThreadMarker::new().unwrap();
        let alloc = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(alloc), initWithFrame: frame] }
    }
}

impl PicasaPinView {
    #[allow(non_snake_case)]
    fn initWithFrame(
        this: objc2::rc::Allocated<Self>,
        frame: NSRect,
        image: CFRetained<CGImage>,
        base_size: (f64, f64),
        runtime: SharedRuntime,
    ) -> Retained<Self> {
        let this = this.set_ivars(PinViewIvars {
            image: RefCell::new(Some(image)),
            base_size: Cell::new(base_size),
            zoom: Cell::new(1.0),
            close_button: RefCell::new(None),
            tracking_area: RefCell::new(None),
            runtime,
        });
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

define_class!(
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[ivars = PinViewIvars]
    struct PicasaPinView;

    unsafe impl NSObjectProtocol for PicasaPinView {}

    impl PicasaPinView {
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: &NSEvent) -> bool {
            true
        }

        /// 跟踪鼠标进入/移出图片视图，控制关闭按钮显隐。
        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            if let Some(old) = self.ivars().tracking_area.borrow_mut().take() {
                self.removeTrackingArea(&old);
            }
            let options = NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::ActiveAlways
                | NSTrackingAreaOptions::InVisibleRect;
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    NSTrackingArea::alloc(),
                    self.bounds(),
                    options,
                    Some(self),
                    None,
                )
            };
            self.addTrackingArea(&area);
            *self.ivars().tracking_area.borrow_mut() = Some(area);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            let inside = {
                let loc = self.convertPoint_fromView(event.locationInWindow(), None);
                self.point_in_image(loc)
            };
            self.set_close_visible(inside);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.set_close_visible(false);
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let bounds = self.bounds();
            let Some(ctx) = NSGraphicsContext::currentContext() else {
                return;
            };
            let cg = ctx.CGContext();
            unsafe { CGContext::save_g_state(Some(&cg)) };
            unsafe { CGContext::clear_rect(Some(&cg), bounds) };
            if let Some(img) = self.ivars().image.borrow().as_ref() {
                let (iw, ih) = imageio::image_size(img);
                let iw = iw.max(1) as f64;
                let ih = ih.max(1) as f64;
                // 始终按窗口等比完整绘制整张图片并居中，避免只显示局部。
                let fit = (bounds.size.width / iw).min(bounds.size.height / ih);
                let w = iw * fit;
                let h = ih * fit;
                let rect = CGRect::new(
                    CGPoint::new((bounds.size.width - w) / 2.0, (bounds.size.height - h) / 2.0),
                    CGSize::new(w, h),
                );
                unsafe {
                    CGContext::set_interpolation_quality(Some(&cg), CGInterpolationQuality::High);
                    CGContext::draw_image(Some(&cg), rect, Some(img));
                }
            }
            unsafe { CGContext::restore_g_state(Some(&cg)) };
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let is_esc = event.keyCode() == 53
                || event
                    .charactersIgnoringModifiers()
                    .is_some_and(|chars| {
                        let text = chars.to_string();
                        text == "\u{1b}" || text.eq_ignore_ascii_case("esc")
                    });
            if is_esc {
                self.close_window();
            }
        }

        #[unsafe(method(cancelOperation:))]
        fn cancel_operation(&self, _sender: Option<&AnyObject>) {
            self.close_window();
        }

        #[unsafe(method(closePin:))]
        fn close_pin(&self, _sender: Option<&AnyObject>) {
            self.close_window();
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let dy = event.scrollingDeltaY();
            let old_zoom = self.ivars().zoom.get();
            let desired = (old_zoom * (1.0 + dy * 0.003).clamp(0.5, 2.0)).clamp(0.25, 6.0);
            let (base_w, base_h) = self.ivars().base_size.get();
            let Some(win) = self.window() else {
                return;
            };
            let screen = win
                .screen()
                .or_else(|| NSScreen::mainScreen(self.mtm()))
                .map(|s| s.visibleFrame());
            let mut new_zoom = desired;
            if let Some(visible) = screen {
                let max_zoom = ((visible.size.width * 0.9) / base_w)
                    .min((visible.size.height * 0.9) / base_h)
                    .max(0.25);
                new_zoom = new_zoom.min(max_zoom);
            }
            let nw = (base_w * new_zoom).max(32.0);
            let nh = (base_h * new_zoom).max(32.0);
            let frame = win.frame();
            let cx = frame.origin.x + frame.size.width / 2.0;
            let cy = frame.origin.y + frame.size.height / 2.0;
            let mut nx = cx - nw / 2.0;
            let mut ny = cy - nh / 2.0;
            if let Some(visible) = screen {
                nx = nx.clamp(
                    visible.origin.x,
                    (visible.origin.x + visible.size.width - nw).max(visible.origin.x),
                );
                ny = ny.clamp(
                    visible.origin.y,
                    (visible.origin.y + visible.size.height - nh).max(visible.origin.y),
                );
            }
            win.setFrame_display(NSRect::new(NSPoint::new(nx, ny), NSSize::new(nw, nh)), true);
            self.ivars().zoom.set(new_zoom);
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            // 点击贴图先让它成为 key window 并取得焦点，之后可直接按 ESC 关闭。
            if let Some(win) = self.window() {
                win.makeKeyAndOrderFront(None);
                win.makeFirstResponder(Some(self));
            }
            if event.clickCount() == 2 {
                self.close_window();
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            if let Some(win) = self.window() {
                let frame = win.frame();
                win.setFrameOrigin(NSPoint::new(
                    frame.origin.x + event.deltaX(),
                    frame.origin.y - event.deltaY(),
                ));
            }
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _event: &NSEvent) {
            self.close_window();
        }
    }
);

impl PicasaPinView {
    fn set_close_button(&self, button: Retained<NSButton>) {
        button.setHidden(true);
        *self.ivars().close_button.borrow_mut() = Some(button);
    }

    fn set_close_visible(&self, visible: bool) {
        if let Some(button) = self.ivars().close_button.borrow().as_ref() {
            button.setHidden(!visible);
        }
    }

    /// 点（视图坐标，左下原点）是否位于图片实际显示区域内。
    fn point_in_image(&self, point: NSPoint) -> bool {
        let bounds = self.bounds();
        let Some(img) = self.ivars().image.borrow().clone() else {
            return false;
        };
        let (iw, ih) = imageio::image_size(&img);
        let iw = iw.max(1) as f64;
        let ih = ih.max(1) as f64;
        let fit = (bounds.size.width / iw).min(bounds.size.height / ih);
        let w = iw * fit;
        let h = ih * fit;
        let x = (bounds.size.width - w) / 2.0;
        let y = (bounds.size.height - h) / 2.0;
        point.x >= x && point.x <= x + w && point.y >= y && point.y <= y + h
    }

    fn close_window(&self) {
        if let Some(win) = self.window() {
            let ptr = Retained::as_ptr(&win) as usize;
            win.close();
            let runtime = self.ivars().runtime.clone();
            runtime
                .borrow_mut()
                .pins
                .retain(|pin| Retained::as_ptr(pin) as usize != ptr);
        }
    }
}

fn random_other_index(len: usize, current: usize) -> usize {
    if len <= 1 {
        return 0;
    }
    let salt = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as usize)
        .unwrap_or(1);
    let mut n = salt % len;
    if n == current {
        n = (n + 1) % len;
    }
    n
}

fn default_combo(action: Action) -> &'static str {
    default_shortcuts()
        .into_iter()
        .find(|(a, _)| *a == action)
        .map(|(_, c)| c)
        .unwrap_or("")
}

/// 语言枚举转哈希用编码。
fn lang_code(lang: Language) -> u8 {
    match lang {
        Language::SimplifiedChinese => 0,
        Language::TraditionalChinese => 1,
        Language::English => 2,
    }
}

/// 递归更新侧栏行按钮的选中态（文件夹 / 当前图片 / 最近文件）。
fn walk_sidebar_buttons(
    view: &NSView,
    rows: &[SidebarAction],
    current_path: Option<&Path>,
    current_folder: Option<&Path>,
) {
    for sub in view.subviews().iter() {
        if let Some(btn) = sub.downcast_ref::<NSButton>() {
            let tag = btn.tag();
            if tag < SIDEBAR_TAG_BASE {
                continue;
            }
            let idx = (tag - SIDEBAR_TAG_BASE) as usize;
            let Some(action) = rows.get(idx) else {
                continue;
            };
            let selected = match action {
                SidebarAction::OpenTreeImage(p) | SidebarAction::OpenRecentFile(p) => {
                    current_path.is_some_and(|c| c == p.as_path())
                }
                SidebarAction::OpenTreeFolder(p) | SidebarAction::OpenRecentFolder(p) => {
                    current_folder.is_some_and(|c| c == p.as_path())
                }
                _ => false,
            };
            style_sidebar_item(btn, selected);
        } else {
            walk_sidebar_buttons(&sub, rows, current_path, current_folder);
        }
    }
}

fn action_to_command(action: Action) -> Option<Command> {
    Some(match action {
        Action::Next => Command::Next,
        Action::Previous => Command::Previous,
        Action::First => Command::First,
        Action::Last => Command::Last,
        Action::ZoomIn => Command::ZoomIn,
        Action::ZoomOut => Command::ZoomOut,
        Action::ZoomActual => Command::ActualSize,
        Action::ZoomFit => Command::FitWindow,
        Action::CloseWindow => Command::CloseWindow,
        Action::DeleteSilent => Command::DeleteSilent,
        Action::DeleteAsk => Command::Delete,
        Action::Slideshow => Command::Slideshow,
        Action::PinToDesktop => Command::OpenPin,
        Action::RotateLeft => Command::RotateLeft,
        Action::RotateRight => Command::RotateRight,
        Action::FlipVertical => Command::FlipVertical,
        Action::FlipHorizontal => Command::FlipHorizontal,
        Action::Crop => Command::Crop,
        Action::ToggleFullscreen => Command::Fullscreen,
        Action::ToggleGallery => Command::ToggleThumbnails,
        Action::ToggleSidebar => Command::ToggleSidebar,
        Action::ToggleThumbnails => Command::ToggleThumbnails,
        Action::ToggleHints => Command::ToggleHints,
        Action::ToggleTagsView => Command::ToggleTagsView,
        Action::ToggleChrome => Command::HideUi,
        Action::OpenSettings => Command::Settings,
        Action::ShowInfo => Command::ShowInfo,
        Action::CopyImage => Command::CopyImage,
        Action::Paste => Command::PasteAsPin,
        Action::RandomPage => Command::RandomPage,
        Action::ScrollMode => Command::HideUi,
        Action::ShowShortcuts => Command::ShowShortcuts,
    })
}

/// 递归收集浮层里的缩略图按钮（跳过工具栏等其它按钮）。
fn collect_thumb_buttons(view: &NSView, out: &mut Vec<Retained<NSButton>>) {
    for sub in view.subviews().iter() {
        if let Ok(btn) = sub.clone().downcast::<NSButton>() {
            let tag = btn.tag();
            if tag >= THUMB_TAG_BASE {
                out.push(btn);
            }
        } else {
            collect_thumb_buttons(&sub, out);
        }
    }
}

/// 启动应用主循环。
pub fn run(args: Vec<String>, pin: bool) -> anyhow::Result<()> {
    let _ = LAUNCH_ARGS.set(args);
    let _ = LAUNCH_PIN.set(pin);
    let mtm = MainThreadMarker::new().ok_or_else(|| anyhow::anyhow!("必须在主线程启动"))?;
    let config_path = Preferences::default_path()?;
    // 从 Finder 启动时 stderr 不进终端，panic 会变成一次「无声闪退」。
    // 落一份 panic.log，便于下次直接定位而不必猜测崩溃原因。
    let panic_log = config_path.with_file_name("panic.log");
    std::panic::set_hook(Box::new(move |info| {
        use std::io::Write;
        let msg = format!("{info}");
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&panic_log)
        {
            let _ = writeln!(f, "{msg}");
        }
        eprintln!("{msg}");
    }));
    let prefs = Preferences::load(&config_path)?;
    let runtime = Runtime::new(prefs, config_path);
    let shared = std::rc::Rc::new(std::cell::RefCell::new(runtime));
    let app = NSApplication::sharedApplication(mtm);
    let delegate = PicasaAppDelegate::new(mtm, shared);
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // Dock 磁贴由 Launch Services 在进程启动时决定，必须在进入 runloop、
    // 创建任何窗口之前就确定策略；放到 applicationDidFinishLaunching: 太晚，
    // macOS 27 上会出现 Dock 图标闪现或残留（Apple DTS thread/735682）。
    let hide = delegate.ivars().runtime.borrow().prefs.hide_dock_icon;
    app.setActivationPolicy(activation_policy_for(hide));
    app.run();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_and_navigation_keys_map_by_keycode() {
        assert_eq!(key_name("\u{F702}", 123), "Left");
        assert_eq!(key_name("\u{F703}", 124), "Right");
        assert_eq!(key_name("", 125), "Down");
        assert_eq!(key_name("", 126), "Up");
        assert_eq!(key_name("", 115), "Home");
        assert_eq!(key_name("", 119), "End");
        assert_eq!(key_name("", 116), "PageUp");
        assert_eq!(key_name("", 121), "PageDown");
        assert_eq!(key_name("\u{1b}", 53), "Esc");
        assert_eq!(key_name("g", 5), "g");
    }

    #[test]
    fn dock_icon_preference_maps_to_activation_policy() {
        assert_eq!(
            activation_policy_for(true),
            NSApplicationActivationPolicy::Accessory
        );
        assert_eq!(
            activation_policy_for(false),
            NSApplicationActivationPolicy::Regular
        );
    }

    #[test]
    fn extension_list_parses_mixed_separators() {
        assert_eq!(
            parse_extension_list("JPG, .png; HEIC  、gif"),
            vec!["jpg", "png", "heic", "gif"]
        );
        assert!(parse_extension_list("  , ; 、").is_empty());
    }
}
