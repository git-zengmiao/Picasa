//! 文件系统集成：FSEvents 变动检测、废纸篓、Finder 定位与外部程序打开。

use std::ffi::c_void;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dispatch2::DispatchQueue;
use objc2_app_kit::NSWorkspace;
use objc2_core_foundation::{CFArray, CFString, CFType, kCFAllocatorDefault};
use objc2_core_services::{
    FSEventStreamContext, FSEventStreamCreate, FSEventStreamInvalidate, FSEventStreamRef,
    FSEventStreamRelease, FSEventStreamSetDispatchQueue, FSEventStreamStart, FSEventStreamStop,
    kFSEventStreamCreateFlagFileEvents, kFSEventStreamCreateFlagNoDefer,
    kFSEventStreamEventIdSinceNow,
};
use objc2_foundation::{NSFileManager, NSString, NSURL};

use crate::error::{PicasaError, Result};

/// 监听目录变动；回调仅设置一个原子标志，由主线程定时检查并刷新，避免跨线程访问 UI 状态。
pub struct FolderWatcher {
    stream: FSEventStreamRef,
    flag: Arc<AtomicBool>,
    _context: Box<FSEventStreamContext>,
}

unsafe extern "C-unwind" fn on_fs_event<T>(
    _stream: *const T,
    info: *mut c_void,
    _num_events: usize,
    _paths: NonNull<c_void>,
    _flags: NonNull<objc2_core_services::FSEventStreamEventFlags>,
    _ids: NonNull<objc2_core_services::FSEventStreamEventId>,
) {
    if !info.is_null() {
        let flag = unsafe { &*(info as *const AtomicBool) };
        flag.store(true, Ordering::Release);
    }
}

impl FolderWatcher {
    pub fn new(folder: &Path, flag: Arc<AtomicBool>) -> Option<Self> {
        let path = CFString::from_str(&folder.to_string_lossy());
        let paths = CFArray::<CFType>::from_objects(&[&*path as &CFType]);
        let mut context = Box::new(FSEventStreamContext {
            version: 0,
            info: Arc::as_ptr(&flag) as *mut c_void,
            retain: None,
            release: None,
            copyDescription: None,
        });
        let stream = unsafe {
            FSEventStreamCreate(
                kCFAllocatorDefault,
                Some(on_fs_event),
                &mut *context,
                paths.as_ref(),
                kFSEventStreamEventIdSinceNow,
                0.25,
                kFSEventStreamCreateFlagFileEvents | kFSEventStreamCreateFlagNoDefer,
            )
        };
        if stream.is_null() {
            return None;
        }
        unsafe { FSEventStreamSetDispatchQueue(stream, Some(DispatchQueue::main())) };
        if !unsafe { FSEventStreamStart(stream) } {
            unsafe { FSEventStreamInvalidate(stream) };
            return None;
        }
        Some(Self {
            stream,
            flag,
            _context: context,
        })
    }

    pub fn take_change(&self) -> bool {
        self.flag.swap(false, Ordering::AcqRel)
    }
}

impl Drop for FolderWatcher {
    fn drop(&mut self) {
        unsafe {
            FSEventStreamStop(self.stream);
            FSEventStreamInvalidate(self.stream);
        }
        unsafe { FSEventStreamRelease(self.stream) };
    }
}

/// 将文件移至废纸篓（对应 v1.4.6 删除优化与失败提示）。
pub fn trash_file(path: &Path) -> Result<()> {
    let url =
        NSURL::fileURLWithPath_relativeToURL(&NSString::from_str(&path.to_string_lossy()), None);
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|e| PicasaError::Io(std::io::Error::other(format!("删除失败：{e}"))))
}

/// 在 Finder 中选中文件。
pub fn reveal_in_finder(path: &Path) -> bool {
    let workspace = NSWorkspace::sharedWorkspace();
    workspace.selectFile_inFileViewerRootedAtPath(
        Some(&NSString::from_str(&path.to_string_lossy())),
        &NSString::from_str(""),
    )
}

/// 使用系统默认程序打开文件或目录。
pub fn open_in_default_app(path: &Path) -> bool {
    let url =
        NSURL::fileURLWithPath_relativeToURL(&NSString::from_str(&path.to_string_lossy()), None);
    NSWorkspace::sharedWorkspace().openURL(&url)
}
