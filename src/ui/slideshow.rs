//! 幻灯片播放控制器（自定义间隔、随机、循环）。

use objc2::MainThreadOnly;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSButton, NSCellImagePosition, NSColor, NSFont, NSFontWeightMedium, NSFontWeightSemibold,
    NSImage, NSImageSymbolConfiguration, NSTextField, NSView,
};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString, NSTimer};

use crate::config::{Language, Preferences};
use crate::platform::menu::Command;
use crate::ui::glass::glass_pill;

/// 启动/停止幻灯片定时器；触发 AppDelegate 的 `slideshowTick:`。
pub struct SlideshowTimer {
    timer: Option<Retained<NSTimer>>,
}

impl SlideshowTimer {
    pub fn new() -> Self {
        Self { timer: None }
    }

    pub fn start(&mut self, interval: f64, target: &AnyObject) {
        self.stop();
        let interval = interval.clamp(0.2, 3600.0);
        let sel = objc2::sel!(slideshowTick:);
        self.timer = Some(unsafe {
            NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
                interval, target, sel, None, true,
            )
        });
    }

    pub fn stop(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.invalidate();
        }
    }

    pub fn is_active(&self) -> bool {
        self.timer.is_some()
    }
}

impl Default for SlideshowTimer {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SlideshowTimer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 幻灯片底部控制条高度。
pub const SLIDESHOW_HUD_HEIGHT: f64 = 40.0;

fn rgba(r: f64, g: f64, b: f64, a: f64) -> Retained<NSColor> {
    NSColor::colorWithRed_green_blue_alpha(r, g, b, a)
}

fn hud_icon_button(
    symbol: &str,
    tip: &str,
    cmd: Command,
    target: &AnyObject,
) -> Retained<NSButton> {
    let mtm = MainThreadMarker::new().unwrap();
    let btn = NSButton::initWithFrame(
        NSButton::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(30.0, 28.0)),
    );
    btn.setBordered(false);
    btn.setRefusesFirstResponder(true);
    btn.setTitle(&NSString::from_str(""));
    btn.setToolTip(Some(&NSString::from_str(tip)));
    btn.setTag(cmd.tag());
    if let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(symbol),
        Some(&NSString::from_str(tip)),
    ) {
        btn.setImage(Some(&image));
        btn.setImagePosition(NSCellImagePosition::ImageOnly);
        let medium = unsafe { NSFontWeightMedium };
        let cfg = NSImageSymbolConfiguration::configurationWithPointSize_weight(14.0, medium);
        btn.setSymbolConfiguration(Some(&cfg));
    }
    btn.setContentTintColor(Some(&rgba(1.0, 1.0, 1.0, 0.95)));
    unsafe {
        btn.setTarget(Some(target));
        btn.setAction(Some(objc2::sel!(menuAction:)));
    }
    btn
}

/// 构建幻灯片底部的控制条：显示当前进度/文件名、上一张/暂停继续/下一张，
/// 以及醒目的红色「结束播放（Esc）」按钮。
pub fn build_slideshow_hud(
    prefs: &Preferences,
    file_name: &str,
    index: usize,
    total: usize,
    paused: bool,
    target: &AnyObject,
) -> (Retained<NSView>, f64) {
    let mtm = MainThreadMarker::new().unwrap();
    let lang = prefs.language;
    let tr = |zh: &'static str, tw: &'static str, en: &'static str| match lang {
        Language::SimplifiedChinese => zh,
        Language::TraditionalChinese => tw,
        Language::English => en,
    };
    // 文件名过长时中间截断，避免控制条过宽。
    let short_name: String = {
        let chars: Vec<char> = file_name.chars().collect();
        if chars.len() <= 24 {
            file_name.to_string()
        } else {
            let head: String = chars[..12].iter().collect();
            let tail: String = chars[chars.len() - 8..].iter().collect();
            format!("{head}…{tail}")
        }
    };
    let status = if paused {
        format!(
            "{} · {} / {} · {}",
            tr("已暂停", "已暫停", "Paused"),
            index + 1,
            total,
            short_name
        )
    } else {
        format!("{} / {} · {}", index + 1, total, short_name)
    };
    let approx_w: f64 = status
        .chars()
        .map(|c| if c.is_ascii() { 7.0 } else { 12.6 })
        .sum();
    let label_w = approx_w.clamp(110.0, 230.0);
    let exit_title = tr("结束播放  Esc", "結束播放  Esc", "Exit  Esc");
    let exit_w = if lang == Language::English {
        78.0
    } else {
        92.0
    };
    let pad = 8.0;
    let gap = 8.0;
    let btn_w = 30.0;
    let total_w = pad + label_w + gap + btn_w * 3.0 + 4.0 + gap + exit_w + pad;

    let content = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(total_w, SLIDESHOW_HUD_HEIGHT),
        ),
    );
    let mut x = pad;

    // 进度与文件名
    let label = unsafe { NSTextField::labelWithString(&NSString::from_str(&status), mtm) };
    label.setFrame(NSRect::new(
        NSPoint::new(x, 11.0),
        NSSize::new(label_w, 18.0),
    ));
    let medium = unsafe { NSFontWeightMedium };
    label.setFont(Some(&NSFont::systemFontOfSize_weight(12.5, medium)));
    label.setTextColor(Some(&rgba(1.0, 1.0, 1.0, 0.92)));
    label.setDrawsBackground(false);
    label.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
    label.setToolTip(Some(&NSString::from_str(&format!(
        "{index}/{total} {file_name}"
    ))));
    unsafe { content.addSubview(&label) };
    x += label_w + gap;

    // 上一张 / 暂停继续 / 下一张
    let prev_tip = tr("上一张 (←)", "上一張 (←)", "Previous (←)");
    let next_tip = tr("下一张 (→)", "下一張 (→)", "Next (→)");
    let pause_tip = if paused {
        tr("继续播放 (空格)", "繼續播放 (空格)", "Resume (Space)")
    } else {
        tr("暂停 (空格)", "暫停 (空格)", "Pause (Space)")
    };
    let prev = hud_icon_button(
        "backward.end.fill",
        prev_tip,
        Command::SlideshowPrev,
        target,
    );
    let pause = hud_icon_button(
        if paused { "play.fill" } else { "pause.fill" },
        pause_tip,
        Command::SlideshowPause,
        target,
    );
    let next = hud_icon_button("forward.end.fill", next_tip, Command::SlideshowNext, target);
    for btn in [&prev, &pause, &next] {
        btn.setFrame(NSRect::new(NSPoint::new(x, 6.0), NSSize::new(btn_w, 28.0)));
        unsafe { content.addSubview(btn) };
        x += btn_w + 2.0;
    }
    x += gap - 2.0;

    // 醒目的结束播放按钮（红色胶囊）
    let exit = NSButton::initWithFrame(
        NSButton::alloc(mtm),
        NSRect::new(NSPoint::new(x, 6.0), NSSize::new(exit_w, 28.0)),
    );
    exit.setBordered(false);
    exit.setRefusesFirstResponder(true);
    exit.setTitle(&NSString::from_str(exit_title));
    let semibold = unsafe { NSFontWeightSemibold };
    exit.setFont(Some(&NSFont::systemFontOfSize_weight(11.5, semibold)));
    exit.setContentTintColor(Some(&rgba(1.0, 1.0, 1.0, 0.98)));
    exit.setToolTip(Some(&NSString::from_str(tr(
        "结束播放（Esc）",
        "結束播放（Esc）",
        "Exit Slideshow (Esc)",
    ))));
    exit.setTag(Command::SlideshowStop.tag());
    exit.setWantsLayer(true);
    if let Some(layer) = exit.layer() {
        let bg = rgba(1.0, 0.30, 0.26, 0.95);
        layer.setBackgroundColor(Some(&bg.CGColor()));
        layer.setCornerRadius(14.0);
        layer.setMasksToBounds(true);
    }
    unsafe {
        exit.setTarget(Some(target));
        exit.setAction(Some(objc2::sel!(menuAction:)));
    }
    unsafe { content.addSubview(&exit) };

    let view = glass_pill(
        NSRect::new(
            NSPoint::new(0.0, 0.0),
            NSSize::new(total_w, SLIDESHOW_HUD_HEIGHT),
        ),
        &content,
    );
    (view, total_w)
}
