//! 后台耗时任务队列。
//!
//! ImageIO 解码、缩略图生成与 Vision 推理都是同步阻塞调用；放在主线程执行会
//! 触发 macOS 的彩色转圈光标。后台线程只产出可 `Send` 的数据，主线程由定时器
//! 定期 `drain` 后统一更新 UI，保证 `Rc<RefCell<Runtime>>` 永远不跨线程。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use objc2_core_foundation::CFRetained;
use objc2_core_graphics::CGImage;

use crate::domain::edit::ExportOptions;
use crate::platform::imageio::DecodedImage;
use std::sync::atomic::{AtomicUsize, Ordering};

/// `CGImage` 是不可变的 CoreFoundation 对象，Apple 允许跨线程传递与读取。
pub struct SendImage(pub CFRetained<CGImage>);
unsafe impl Send for SendImage {}

pub struct SendDecoded(pub DecodedImage);
unsafe impl Send for SendDecoded {}

pub enum Payload {
    /// 后台完成的主图解码结果，携带源路径用于过期校验。
    Decoded {
        path: PathBuf,
        decoded: Box<SendDecoded>,
    },
    /// 主图解码失败（文件损坏、格式不受支持等），携带源路径用于过期校验。
    DecodeFailed { path: PathBuf, message: String },
    /// 后台生成的缩略图，size 为生成时请求的像素边长。
    Thumbnail {
        path: PathBuf,
        size: usize,
        image: SendImage,
    },
    /// 放大后按需生成的超大图细节代理。
    Detail {
        path: PathBuf,
        /// 请求时的运行时代数，用于丢弃编辑/切换图片后才返回的过期结果。
        generation: u64,
        image: SendImage,
    },
    /// 超大图的全分辨率解码位图。
    FullHd {
        path: PathBuf,
        generation: u64,
        image: SendImage,
    },
    /// 后台把懒裁剪的编辑结果物化为独立全分辨率位图，并重建与之同源的显示代理。
    EditedImage {
        path: PathBuf,
        /// 请求时的编辑代数，用于丢弃再次编辑/切图后才返回的过期结果。
        generation: u64,
        image: SendImage,
        /// 从物化后的全分辨率位图重采样的显示代理（与磁盘保存结果同源）。
        display: SendImage,
    },
    /// 后台导出完成。
    Exported { path: PathBuf },
    /// 当前视口的高清补丁（原图区域，1:1 屏幕像素渲染）。
    Viewport {
        path: PathBuf,
        generation: u64,
        image: SendImage,
        /// 对应的原图区域（图像像素，左上原点）：x, y, w, h
        source: (f64, f64, f64, f64),
    },
    /// Live Text 识别出的纯文本。
    OcrText(String),
    /// 主体抠取结果。
    Subject(SendImage),
    /// 幻灯片下一张的预解码结果。
    Prefetched {
        path: PathBuf,
        decoded: Box<SendDecoded>,
    },
}

pub type TaskResult = Result<Payload, String>;
pub type TaskQueue = Arc<Mutex<Vec<TaskResult>>>;

pub fn new_queue() -> TaskQueue {
    Arc::new(Mutex::new(Vec::new()))
}

/// 取出全部已完成任务（主线程调用）。
pub fn drain(queue: &TaskQueue) -> Vec<TaskResult> {
    queue
        .lock()
        .map(|mut guard| std::mem::take(&mut *guard))
        .unwrap_or_default()
}

/// 在独立线程执行一批任务，结果按完成顺序推入队列。
/// 一批只起一个线程，避免为每张缩略图创建线程。
pub fn spawn_batch<F>(queue: &TaskQueue, f: F)
where
    F: FnOnce() -> Vec<TaskResult> + Send + 'static,
{
    let queue = Arc::clone(queue);
    std::thread::spawn(move || {
        let results = f();
        if results.is_empty() {
            return;
        }
        if let Ok(mut guard) = queue.lock() {
            guard.extend(results);
        }
    });
}

/// 并发生成一批缩略图：多线程处理，每完成一张立即推入队列，
/// 主线程在下一个 tick 就能回填，不必等整批完成；每张缩略图优先使用内嵌缩略图。
pub fn thumbnail_batch(queue: &TaskQueue, jobs: Vec<(PathBuf, usize)>) {
    if jobs.is_empty() {
        return;
    }
    let workers = jobs
        .len()
        .min(
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(4),
        )
        .clamp(1, 4);
    let jobs = Arc::new(jobs);
    let next = Arc::new(AtomicUsize::new(0));
    for _ in 0..workers {
        let queue = Arc::clone(queue);
        let jobs = Arc::clone(&jobs);
        let next = Arc::clone(&next);
        std::thread::spawn(move || {
            loop {
                let idx = next.fetch_add(1, Ordering::Relaxed);
                let Some((path, size)) = jobs.get(idx) else {
                    break;
                };
                let result = match crate::platform::imageio::load_thumbnail(path, *size) {
                    Ok(image) => Ok(Payload::Thumbnail {
                        path: path.clone(),
                        size: *size,
                        image: SendImage(image),
                    }),
                    Err(e) => Err(format!("缩略图 {}: {e}", path.display())),
                };
                if let Ok(mut guard) = queue.lock() {
                    guard.push(result);
                }
            }
        });
    }
}

/// 生成一个「主图解码」任务。
pub fn decode_image(queue: &TaskQueue, path: PathBuf) {
    spawn_batch(queue, move || {
        vec![match crate::platform::imageio::load_image(&path) {
            Ok(decoded) => Ok(Payload::Decoded {
                path,
                decoded: Box::new(SendDecoded(decoded)),
            }),
            Err(e) => Ok(Payload::DecodeFailed {
                message: e.to_string(),
                path,
            }),
        }]
    });
}

/// 从磁盘按更大分辨率重新解码细节代理（超大图放大后触发）。
pub fn detail_proxy(queue: &TaskQueue, path: PathBuf, generation: u64, max_px: usize) {
    spawn_batch(queue, move || {
        vec![
            match crate::platform::imageio::load_detail_proxy(&path, max_px) {
                Ok(image) => Ok(Payload::Detail {
                    path,
                    generation,
                    image: SendImage(image),
                }),
                Err(e) => Err(format!("细节代理 {}: {e}", path.display())),
            },
        ]
    });
}

/// 从内存中的图像降采样生成细节代理（编辑后的图像使用，避免与磁盘内容不一致）。
pub fn detail_proxy_from_image(
    queue: &TaskQueue,
    path: PathBuf,
    generation: u64,
    image: SendImage,
    max_px: usize,
) {
    spawn_batch(queue, move || {
        let detail = crate::platform::imageio::downsample_image(&image.0, max_px);
        vec![Ok(Payload::Detail {
            path,
            generation,
            image: SendImage(detail),
        })]
    });
}

/// 后台解码全分辨率位图（超大图放大到原像素级别时触发）。
pub fn full_resolution(queue: &TaskQueue, path: PathBuf, generation: u64, long_side: usize) {
    spawn_batch(queue, move || {
        vec![
            match crate::platform::imageio::load_full_resolution_bitmap(&path, long_side) {
                Ok(image) => Ok(Payload::FullHd {
                    path,
                    generation,
                    image: SendImage(image),
                }),
                Err(e) => Err(format!("全尺寸位图 {}: {e}", path.display())),
            },
        ]
    });
}

/// 从全分辨率位图渲染当前视口的高清补丁。
pub fn viewport_patch(
    queue: &TaskQueue,
    path: PathBuf,
    generation: u64,
    full: SendImage,
    source: (f64, f64, f64, f64),
    out_w: usize,
    out_h: usize,
) {
    spawn_batch(queue, move || {
        vec![
            match crate::platform::imageio::render_viewport_patch(&full.0, source, out_w, out_h) {
                Some(image) => Ok(Payload::Viewport {
                    path,
                    generation,
                    image: SendImage(image),
                    source,
                }),
                None => Err(format!("高清补丁渲染失败：{}", path.display())),
            },
        ]
    });
}

/// 后台把懒裁剪的编辑结果物化为独立位图，供后续导出/高清补丁快速使用。
pub fn materialize_edited(queue: &TaskQueue, path: PathBuf, generation: u64, image: SendImage) {
    spawn_batch(queue, move || {
        let materialized = crate::platform::imageio::materialize_image(&image.0);
        let display = crate::platform::imageio::display_for_image(&materialized);
        vec![Ok(Payload::EditedImage {
            path,
            generation,
            image: SendImage(materialized),
            display: SendImage(display),
        })]
    });
}

/// 后台导出图片（编码大图时保持界面可交互）。
pub fn export_image_task(
    queue: &TaskQueue,
    image: SendImage,
    dest: PathBuf,
    opts: ExportOptions,
    source_path: Option<PathBuf>,
) {
    spawn_batch(queue, move || {
        // 覆盖保存（dest 与源文件相同）时，若传入的仍是懒裁剪子图，必须先渲染成独立
        // 位图：创建导出目标会截断源文件，懒子图的像素可能还没从该文件解码出来。
        let owned = if source_path.as_deref() == Some(dest.as_path()) {
            crate::platform::imageio::materialize_image(&image.0)
        } else {
            image.0.clone()
        };
        vec![match crate::platform::imageio::export_image(
            &owned,
            &dest,
            &opts,
            source_path.as_deref(),
        ) {
            Ok(()) => Ok(Payload::Exported { path: dest }),
            Err(e) => Err(format!("导出失败：{e}")),
        }]
    });
}

/// 预解码指定图片（幻灯片提前准备下一张，切换时即时显示）。
pub fn prefetch_image(queue: &TaskQueue, path: PathBuf) {
    spawn_batch(queue, move || {
        match crate::platform::imageio::load_image(&path) {
            Ok(decoded) => vec![Ok(Payload::Prefetched {
                path,
                decoded: Box::new(SendDecoded(decoded)),
            })],
            Err(_) => Vec::new(),
        }
    });
}
