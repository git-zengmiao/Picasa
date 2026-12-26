//! 滚动容器辅助：翻转坐标文档视图与横向滚轮映射的滚动视图。

use objc2::rc::{Allocated, Retained};
use objc2::{MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSEvent, NSScrollView, NSView};
use objc2_foundation::{MainThreadMarker, NSObjectProtocol, NSPoint, NSRect, NSSize};

define_class!(
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[name = "PicasaFlippedView"]
    #[ivars = ()]
    struct PicasaFlippedView;

    unsafe impl NSObjectProtocol for PicasaFlippedView {}

    impl PicasaFlippedView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl PicasaFlippedView {
    #[allow(non_snake_case)]
    fn initWithFrame(this: Allocated<Self>, frame: NSRect) -> Retained<Self> {
        let this = this.set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

/// 创建左上原点（y 向下）的文档视图，侧栏树与 EXIF 面板内滚动内容使用。
pub fn make_flipped_view(frame: NSRect, mtm: MainThreadMarker) -> Retained<NSView> {
    PicasaFlippedView::initWithFrame(PicasaFlippedView::alloc(mtm), frame).into_super()
}

define_class!(
    #[unsafe(super = NSScrollView)]
    #[thread_kind = MainThreadOnly]
    #[name = "PicasaStripScrollView"]
    #[ivars = ()]
    struct PicasaStripScrollView;

    unsafe impl NSObjectProtocol for PicasaStripScrollView {}

    impl PicasaStripScrollView {
        /// 横向缩略图条：横向手势交给系统原生处理；普通鼠标滚轮（仅纵向增量）
        /// 映射为横向滚动，保证只有一行的缩略图条也能用滚轮左右浏览。
        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, event: &NSEvent) {
            let dx = event.scrollingDeltaX();
            let dy = event.scrollingDeltaY();
            if dx.abs() > dy.abs() && dx.abs() > 0.0 {
                let _: () = unsafe { msg_send![super(self), scrollWheel: event] };
                return;
            }
            let scale = if event.hasPreciseScrollingDeltas() {
                1.0
            } else {
                32.0
            };
            let delta = dy * scale;
            if delta == 0.0 {
                return;
            }
            let clip = self.contentView();
            let doc_w = self
                .documentView()
                .map(|d| d.frame().size.width)
                .unwrap_or(0.0);
            let max_x = (doc_w - self.contentSize().width).max(0.0);
            let mut origin = clip.bounds().origin;
            origin.x = (origin.x - delta).clamp(0.0, max_x);
            clip.setBoundsOrigin(origin);
            self.reflectScrolledClipView(&clip);
        }
    }
);

impl PicasaStripScrollView {
    #[allow(non_snake_case)]
    fn initWithFrame(this: Allocated<Self>, frame: NSRect) -> Retained<Self> {
        let this = this.set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

/// 创建横向缩略图条使用的滚动视图。
pub fn make_strip_scroll_view(frame: NSRect, mtm: MainThreadMarker) -> Retained<NSScrollView> {
    PicasaStripScrollView::initWithFrame(PicasaStripScrollView::alloc(mtm), frame).into_super()
}

/// 把滚动视图滚动到指定文档坐标（左上原点，仅纵向或横向）。
pub fn scroll_to(scroll: &NSScrollView, x: f64, y: f64) {
    let clip = scroll.contentView();
    let doc = clip.documentView();
    let doc_size = doc.map(|d| d.frame().size).unwrap_or(NSSize::new(0.0, 0.0));
    let view_size = clip.bounds().size;
    let max_x = (doc_size.width - view_size.width).max(0.0);
    let max_y = (doc_size.height - view_size.height).max(0.0);
    let origin = NSPoint::new(x.clamp(0.0, max_x), y.clamp(0.0, max_y));
    clip.setBoundsOrigin(origin);
    scroll.reflectScrolledClipView(&clip);
}
