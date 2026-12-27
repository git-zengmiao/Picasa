//! 原生文件对话框与提示框。
//!
//! AppKit 的系统级控件不读应用内的 `i18n.rs`：面板按钮、标题与
//! `.localized` 标准目录的显示名由 app bundle 的 `.lproj` /
//! `CFBundleLocalizations` 决定（见 `scripts/package_app.sh`），而这里显式
//! 设置的 title / prompt / 按钮文案则跟随用户在偏好设置里选的界面语言。
//! 两层补齐后，打开图片、打开文件夹、导出与提示框都不会再出现英文或物理名。

use std::path::{Path, PathBuf};

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSModalResponseOK, NSOpenPanel, NSSavePanel, NSTextField,
};
use objc2_foundation::{MainThreadMarker, NSArray, NSPoint, NSRect, NSSize, NSString, NSURL};

use crate::config::Language;

fn open_panel(choose_dirs: bool, multiple: bool, lang: Language) -> Option<PathBuf> {
    let mtm = MainThreadMarker::new()?;
    let s = lang.strings();
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setCanChooseDirectories(choose_dirs);
    panel.setCanChooseFiles(!choose_dirs);
    panel.setAllowsMultipleSelection(multiple);
    panel.setTitle(Some(&NSString::from_str(if choose_dirs {
        s.dlg_open_folder_title
    } else {
        s.dlg_open_image_title
    })));
    panel.setPrompt(Some(&NSString::from_str(if choose_dirs {
        s.dlg_choose_prompt
    } else {
        s.dlg_open_prompt
    })));
    let status = panel.runModal();
    if status != NSModalResponseOK {
        return None;
    }
    panel
        .URL()
        .and_then(|u| u.path().map(|p| PathBuf::from(p.to_string())))
}

pub fn open_image_panel(lang: Language) -> Option<PathBuf> {
    open_panel(false, false, lang)
}

pub fn open_folder_panel(lang: Language) -> Option<PathBuf> {
    open_panel(true, false, lang)
}

pub fn save_export_panel(default_name: &str, ext: &str, lang: Language) -> Option<PathBuf> {
    let mtm = MainThreadMarker::new()?;
    let s = lang.strings();
    let panel = NSSavePanel::savePanel(mtm);
    panel.setTitle(Some(&NSString::from_str(s.dlg_save_title)));
    panel.setPrompt(Some(&NSString::from_str(s.save)));
    panel.setNameFieldLabel(Some(&NSString::from_str(s.dlg_name_label)));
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

pub fn confirm_delete(file_name: &str, silent: bool, lang: Language) -> bool {
    if silent {
        return true;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let s = lang.strings();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(s.dlg_delete_title));
    alert.setInformativeText(&NSString::from_str(
        &s.dlg_delete_message.replace("{name}", file_name),
    ));
    alert.addButtonWithTitle(&NSString::from_str(s.dlg_delete_ok));
    alert.addButtonWithTitle(&NSString::from_str(s.cancel));
    alert.runModal() == NSAlertFirstButtonReturn
}

/// 目录内容变化时询问是否重新载入（仅 `FileChangePolicy::Ask` 使用）。
pub fn confirm_reload(lang: Language) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let s = lang.strings();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(s.dlg_reload_title));
    alert.setInformativeText(&NSString::from_str(s.dlg_reload_message));
    alert.addButtonWithTitle(&NSString::from_str(s.dlg_reload_ok));
    alert.addButtonWithTitle(&NSString::from_str(s.dlg_reload_ignore));
    alert.runModal() == NSAlertFirstButtonReturn
}

pub fn show_error(message: &str, lang: Language) {
    let mtm = MainThreadMarker::new().unwrap();
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str("Picasa"));
    alert.setInformativeText(&NSString::from_str(message));
    alert.addButtonWithTitle(&NSString::from_str(lang.strings().ok));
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
