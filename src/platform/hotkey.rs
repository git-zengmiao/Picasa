//! 全局热键：Carbon EventHotKey，供「全局贴图快捷键」使用。
//!
//! 回调只置一个原子标志，由主线程的定时检查派发命令，避免在 Carbon 事件回调里
//! 跨线程或重入访问 AppKit 状态。未注册成功时静默降级为「无全局快捷键」。

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::domain::shortcuts::KeyCombo;

#[allow(non_camel_case_types)]
type OSStatus = i32;
#[allow(non_camel_case_types)]
type EventTargetRef = *mut c_void;
#[allow(non_camel_case_types)]
type EventHandlerRef = *mut c_void;
#[allow(non_camel_case_types)]
type EventHotKeyRef = *mut c_void;
#[allow(non_camel_case_types)]
type EventRef = *mut c_void;
#[allow(non_camel_case_types)]
type EventHandlerCallRef = *mut c_void;
#[allow(non_camel_case_types)]
type UInt32 = u32;
#[allow(non_camel_case_types)]
type OptionBits = u32;

/// `kEventClassKeyboard` = 'keyb'，`kEventHotKeyPressed` = 5。
const EVENT_CLASS_KEYBOARD: UInt32 = 0x6b65_7962;
const EVENT_HOT_KEY_PRESSED: UInt32 = 5;
const CMD_KEY: UInt32 = 1 << 8;
const SHIFT_KEY: UInt32 = 1 << 9;
const OPTION_KEY: UInt32 = 1 << 11;
const CONTROL_KEY: UInt32 = 1 << 12;
const HOTKEY_SIGNATURE: UInt32 = 0x5049_4341; // 'PICA'

#[repr(C)]
#[derive(Clone, Copy)]
struct EventTypeSpec {
    event_class: UInt32,
    event_kind: UInt32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct EventHotKeyID {
    signature: UInt32,
    id: UInt32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn InstallEventHandler(
        target: EventTargetRef,
        handler: unsafe extern "C-unwind" fn(
            EventHandlerCallRef,
            EventRef,
            *mut c_void,
        ) -> OSStatus,
        num_types: usize,
        list: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut EventHandlerRef,
    ) -> OSStatus;
    fn RegisterEventHotKey(
        hot_key_code: UInt32,
        hot_key_modifiers: UInt32,
        hot_key_id: EventHotKeyID,
        target: EventTargetRef,
        options: OptionBits,
        out_ref: *mut EventHotKeyRef,
    ) -> OSStatus;
    fn UnregisterEventHotKey(hot_key: EventHotKeyRef) -> OSStatus;
}

/// 全局热键已按下、等待主线程派发。
static PENDING: AtomicBool = AtomicBool::new(false);
/// 已注册热键的引用（以地址形式存放，避免裸指针的 Send/Sync 约束）。
static HOTKEY_REF: AtomicUsize = AtomicUsize::new(0);
static HANDLER_INSTALLED: AtomicBool = AtomicBool::new(false);

unsafe extern "C-unwind" fn on_hotkey(
    _call: EventHandlerCallRef,
    _event: EventRef,
    _user_data: *mut c_void,
) -> OSStatus {
    PENDING.store(true, Ordering::Release);
    0 // noErr
}

/// 取走一次待派发的全局热键事件。
pub fn take_pending() -> bool {
    PENDING.swap(false, Ordering::AcqRel)
}

/// 把 `KeyCombo::parse` 归一化后的按键名映射为 macOS 虚拟键码。
fn key_code(key: &str) -> Option<UInt32> {
    let code = match key {
        "a" => 0x00,
        "s" => 0x01,
        "d" => 0x02,
        "f" => 0x03,
        "h" => 0x04,
        "g" => 0x05,
        "z" => 0x06,
        "x" => 0x07,
        "c" => 0x08,
        "v" => 0x09,
        "b" => 0x0b,
        "q" => 0x0c,
        "w" => 0x0d,
        "e" => 0x0e,
        "r" => 0x0f,
        "y" => 0x10,
        "t" => 0x11,
        "1" => 0x12,
        "2" => 0x13,
        "3" => 0x14,
        "4" => 0x15,
        "6" => 0x16,
        "5" => 0x17,
        "=" => 0x18,
        "9" => 0x19,
        "7" => 0x1a,
        "-" => 0x1b,
        "8" => 0x1c,
        "0" => 0x1d,
        "]" => 0x1e,
        "o" => 0x1f,
        "u" => 0x20,
        "[" => 0x21,
        "i" => 0x22,
        "p" => 0x23,
        "Return" => 0x24,
        "l" => 0x25,
        "j" => 0x26,
        "'" => 0x27,
        "k" => 0x28,
        ";" => 0x29,
        "\\" => 0x2a,
        "," => 0x2b,
        "/" => 0x2c,
        "n" => 0x2d,
        "m" => 0x2e,
        "." => 0x2f,
        "Tab" => 0x30,
        "Space" => 0x31,
        "`" => 0x32,
        "Backspace" => 0x33,
        "Esc" => 0x35,
        "F1" => 0x7a,
        "F2" => 0x78,
        "F3" => 0x63,
        "F4" => 0x76,
        "F5" => 0x60,
        "F6" => 0x61,
        "F7" => 0x62,
        "F8" => 0x64,
        "F9" => 0x65,
        "F10" => 0x6d,
        "F11" => 0x67,
        "F12" => 0x6f,
        "Left" => 0x7b,
        "Right" => 0x7c,
        "Down" => 0x7d,
        "Up" => 0x7e,
        _ => return None,
    };
    Some(code)
}

/// 该组合键能否注册为全局热键：键码受 Carbon 映射支持，且至少带一个修饰键
/// （避免无修饰键的单键全局劫持键盘输入）。供快捷键录制控件提前校验。
pub fn validate_combo(combo: &KeyCombo) -> bool {
    key_code(&combo.key).is_some() && (combo.cmd || combo.shift || combo.alt || combo.ctrl)
}

/// 按快捷键描述注册全局热键；返回是否成功。空字符串表示注销当前热键。
pub fn register(text: &str) -> bool {
    if text.trim().is_empty() {
        unregister();
        return true;
    }
    let combo = KeyCombo::parse(text);
    if !validate_combo(&combo) {
        return false;
    }
    // validate_combo 已保证 key_code 可映射，这里只做一次取值。
    let code = key_code(&combo.key).expect("validated key code");
    let mut mods = 0;
    if combo.cmd {
        mods |= CMD_KEY;
    }
    if combo.shift {
        mods |= SHIFT_KEY;
    }
    if combo.alt {
        mods |= OPTION_KEY;
    }
    if combo.ctrl {
        mods |= CONTROL_KEY;
    }
    if !HANDLER_INSTALLED.swap(true, Ordering::AcqRel) {
        let spec = EventTypeSpec {
            event_class: EVENT_CLASS_KEYBOARD,
            event_kind: EVENT_HOT_KEY_PRESSED,
        };
        let mut handler_ref: EventHandlerRef = null_mut();
        let status = unsafe {
            InstallEventHandler(
                GetApplicationEventTarget(),
                on_hotkey,
                1,
                &spec,
                null_mut(),
                &mut handler_ref,
            )
        };
        if status != 0 {
            HANDLER_INSTALLED.store(false, Ordering::Release);
            return false;
        }
    }
    let id = EventHotKeyID {
        signature: HOTKEY_SIGNATURE,
        id: 1,
    };
    let mut hotkey_ref: EventHotKeyRef = null_mut();
    let status = unsafe {
        RegisterEventHotKey(
            code,
            mods,
            id,
            GetApplicationEventTarget(),
            0,
            &mut hotkey_ref,
        )
    };
    if status != 0 || hotkey_ref.is_null() {
        return false;
    }
    // 新热键注册成功后再注销旧的，保证失败时原快捷键仍可用。
    let old = HOTKEY_REF.swap(hotkey_ref as usize, Ordering::AcqRel);
    if old != 0 {
        unsafe { UnregisterEventHotKey(old as EventHotKeyRef) };
    }
    true
}

fn unregister() {
    let old = HOTKEY_REF.swap(0, Ordering::AcqRel);
    if old != 0 {
        unsafe { UnregisterEventHotKey(old as EventHotKeyRef) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_code_covers_default_combo() {
        let combo = KeyCombo::parse("Option+Command+N");
        assert_eq!(combo.key, "n");
        assert_eq!(key_code(&combo.key), Some(0x2d));
        assert!(combo.alt && combo.cmd && !combo.ctrl && !combo.shift);
    }

    #[test]
    fn legacy_alt_cmd_spelling_still_parses() {
        // 旧 config.json 里保存的 "Alt+Cmd+N" 必须继续可用。
        let legacy = KeyCombo::parse("Alt+Cmd+N");
        assert_eq!(legacy, KeyCombo::parse("Option+Command+N"));
    }

    #[test]
    fn rejects_single_key_and_unknown_key() {
        assert!(key_code("F13").is_none());
        assert!(key_code("").is_none());
        let combo = KeyCombo::parse("N");
        assert_eq!(key_code(&combo.key), Some(0x2d));
        assert!(!combo.cmd && !combo.alt && !combo.ctrl && !combo.shift);
    }

    #[test]
    fn validate_combo_requires_modifier_and_supported_key() {
        assert!(!validate_combo(&KeyCombo::parse("N")));
        assert!(!validate_combo(&KeyCombo::parse("Option+F13")));
        assert!(validate_combo(&KeyCombo::parse("Option+Command+N")));
        assert!(validate_combo(&KeyCombo::parse("Shift+Return")));
    }
}
