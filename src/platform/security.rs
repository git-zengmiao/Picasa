//! macOS 权限：完全磁盘访问检测、授权文件夹 security-scoped bookmarks、默认看图程序。

use std::path::{Path, PathBuf};

use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{NSModalResponseOK, NSOpenPanel, NSWorkspace};
use objc2_foundation::{
    MainThreadMarker, NSData, NSError, NSString, NSURL, NSURLBookmarkCreationOptions,
    NSURLBookmarkResolutionOptions,
};

use crate::error::{PicasaError, Result};

/// 检查是否已获得完全磁盘访问：读取受 TCC 保护的 `~/Desktop` 目录内容。
pub fn has_full_disk_access() -> bool {
    let Some(home) = std::env::var_os("HOME") else {
        return false;
    };
    let desktop = PathBuf::from(home).join("Desktop");
    std::fs::read_dir(desktop).is_ok()
}

/// 为文件夹创建 security-scoped bookmark（base64 字符串），持久化到偏好设置。
pub fn bookmark_for_folder(path: &Path) -> Result<String> {
    let url =
        NSURL::fileURLWithPath_relativeToURL(&NSString::from_str(&path.to_string_lossy()), None);
    let data = url
        .bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            NSURLBookmarkCreationOptions::WithSecurityScope,
            None,
            None,
        )
        .map_err(|e| PicasaError::Permission(format!("创建授权书签失败：{e}")))?;
    Ok(base64_encode(&data.to_vec()))
}

/// 解析持久化书签并启动安全作用域访问。
pub fn resolve_and_access_bookmark(encoded: &str) -> Result<Retained<NSURL>> {
    let bytes =
        base64_decode(encoded).ok_or_else(|| PicasaError::Permission("授权书签损坏".into()))?;
    let data = unsafe {
        NSData::initWithBytes_length(NSData::alloc(), bytes.as_ptr().cast(), bytes.len())
    };
    let url = unsafe {
        NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
            &data,
            NSURLBookmarkResolutionOptions::WithSecurityScope
                | NSURLBookmarkResolutionOptions::WithoutUI,
            None,
            std::ptr::null_mut(),
        )
    }
    .map_err(|e| PicasaError::Permission(format!("解析授权书签失败：{e}")))?;
    unsafe { url.startAccessingSecurityScopedResource() };
    Ok(url)
}

/// 弹出授权文件夹选择面板，返回新添加的 security-scoped bookmarks。
pub fn choose_authorized_folders() -> Result<Vec<String>> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| PicasaError::Permission("必须在主线程选择授权文件夹".into()))?;
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseDirectories(true);
    panel.setCanChooseFiles(false);
    panel.setAllowsMultipleSelection(true);
    panel.setPrompt(Some(&NSString::from_str("授权")));
    let status = panel.runModal();
    if status != NSModalResponseOK {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for url in panel.URLs().iter() {
        let path = url.path().map(|p| p.to_string()).unwrap_or_default();
        if let Ok(bookmark) = bookmark_for_folder(Path::new(&path)) {
            out.push(bookmark);
        }
    }
    Ok(out)
}

/// 将当前应用设为默认看图程序（针对 public.image 内容类型）。
pub fn set_as_default_viewer() -> Result<()> {
    let bundle = objc2_foundation::NSBundle::mainBundle();
    let app_url = bundle.bundleURL();
    let sample = NSURL::fileURLWithPath_relativeToURL(
        &NSString::from_str("/tmp/picasa-default-check.jpg"),
        None,
    );
    let workspace = NSWorkspace::sharedWorkspace();
    let block = block2::RcBlock::new(|_err: *mut NSError| {});
    workspace.setDefaultApplicationAtURL_toOpenContentTypeOfFileAtURL_completionHandler(
        &app_url,
        &sample,
        Some(&block),
    );
    Ok(())
}

/// 打开系统设置中的「完全磁盘访问」面板。
pub fn open_full_disk_access_settings() {
    let workspace = NSWorkspace::sharedWorkspace();
    let url = NSURL::URLWithString(&NSString::from_str(
        "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles",
    ));
    if let Some(url) = url {
        workspace.openURL(&url);
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (chunk.get(1).copied().unwrap_or(0) as u32) << 8
            | chunk.get(2).copied().unwrap_or(0) as u32;
        out.push(ALPHABET[((n >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn base64_decode(input: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    if clean.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let mut n = 0u32;
        for (i, b) in chunk.iter().enumerate() {
            let v = ALPHABET.iter().position(|&c| c == *b)? as u32;
            n |= v << (18 - i * 6);
        }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_roundtrip() {
        for data in [b"".as_slice(), b"a", b"ab", b"abc", b"picasa bookmarks!"] {
            let encoded = base64_encode(data);
            assert_eq!(base64_decode(&encoded).unwrap(), data);
        }
    }
}
