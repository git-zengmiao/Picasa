//! 原生文件对话框与提示框。

use std::path::{Path, PathBuf};

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSModalResponseOK, NSOpenPanel, NSSavePanel, NSTextField,
};
use objc2_foundation::{MainThreadMarker, NSArray, NSPoint, NSRect, NSSize, NSString, NSURL};

fn open_panel(choose_dirs: bool, multiple: bool) -> Option<PathBuf> {
    let mtm = MainThreadMarker::new()?;
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseDirectories(choose_dirs);
    panel.setCanChooseFiles(!choose_dirs);
    panel.setAllowsMultipleSelection(multiple);
    let status = panel.runModal();
    if status != NSModalResponseOK {
        return None;
    }
    panel
        .URL()
        .and_then(|u| u.path().map(|p| PathBuf::from(p.to_string())))
}

pub fn open_image_panel() -> Option<PathBuf> {
    open_panel(false, false)
}

pub fn open_folder_panel() -> Option<PathBuf> {
    open_panel(true, false)
}

pub fn save_export_panel(default_name: &str, ext: &str) -> Option<PathBuf> {
    let mtm = MainThreadMarker::new()?;
    let panel = NSSavePanel::savePanel(mtm);
    panel.setNameFieldStringValue(&NSString::from_str(default_name));
    let ext = NSString::from_str(ext);
    let types = NSArray::from_slice(&[&*ext]);
    #[allow(deprecated)]
    panel.setAllowedFileTypes(Some(&types));
    if panel.runModal() != NSModalResponseOK {
        return None;
    }
    panel
        .URL()
        .and_then(|u| u.path().map(|p| PathBuf::from(p.to_string())))
}

pub fn confirm_delete(file_name: &str, silent: bool) -> bool {
    if silent {
        return true;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str("删除图片"));
    alert.setInformativeText(&NSString::from_str(&format!(
        "确定要将「{file_name}」移到废纸篓吗？"
    )));
    alert.addButtonWithTitle(&NSString::from_str("删除"));
    alert.addButtonWithTitle(&NSString::from_str("取消"));
    alert.runModal() == NSAlertFirstButtonReturn
}

/// 目录内容变化时询问是否重新载入（仅 `FileChangePolicy::Ask` 使用）。
pub fn confirm_reload() -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str("文件夹内容已变化"));
    alert.setInformativeText(&NSString::from_str("是否重新载入当前文件夹？"));
    alert.addButtonWithTitle(&NSString::from_str("重新载入"));
    alert.addButtonWithTitle(&NSString::from_str("忽略"));
    alert.runModal() == NSAlertFirstButtonReturn
}

pub fn show_error(message: &str) {
    let mtm = MainThreadMarker::new().unwrap();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str("Picasa"));
    alert.setInformativeText(&NSString::from_str(message));
    alert.addButtonWithTitle(&NSString::from_str("好"));
    alert.runModal();
}

/// 单行文本输入对话框：返回用户输入（取消返回 `None`）。
pub fn prompt_text(
    title: &str,
    message: &str,
    initial: &str,
    ok: &str,
    cancel: &str,
) -> Option<String> {
    let mtm = MainThreadMarker::new()?;
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(message));
    alert.addButtonWithTitle(&NSString::from_str(ok));
    alert.addButtonWithTitle(&NSString::from_str(cancel));
    let field = NSTextField::initWithFrame(
        NSTextField::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(320.0, 24.0)),
    );
    field.setStringValue(&NSString::from_str(initial));
    alert.setAccessoryView(Some(&field));
    alert.window().setInitialFirstResponder(Some(&field));
    if alert.runModal() == NSAlertFirstButtonReturn {
        Some(field.stringValue().to_string())
    } else {
        None
    }
}

pub fn folder_url(path: &Path) -> Option<Retained<NSURL>> {
    Some(NSURL::fileURLWithPath_relativeToURL(
        &NSString::from_str(&path.to_string_lossy()),
        None,
    ))
}
