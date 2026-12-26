//! Picasa —— macOS 原生图片浏览器。
//!
//! 分层：
//! - `domain`：纯 Rust 领域模型与计算，可独立单元测试；
//! - `config` / `i18n`：偏好设置与本地化；
//! - `platform`：AppKit / ImageIO / Vision / Security 原生桥接；
//! - `ui`：窗口、边栏、工具栏、缩略图栏、信息面板、设置面板等视图。

// objc2 生成的部分方法在 define_class! 中已隐式安全，显式 unsafe 块偶尔冗余；
// 保留这些块以便直观标记原生调用的边界。
#![allow(unused_unsafe)]
// extern static 常量（ImageIO / AppKit）需要以 `unsafe { &CONST }` 形式取引用
#![allow(clippy::needless_borrow)]
// 领域层的 next/from_str 与 UI 控件构造属于业务命名，保持接口直观
#![allow(clippy::should_implement_trait)]
#![allow(clippy::too_many_arguments)]
#![allow(clippy::unnecessary_sort_by)]

pub mod config;
pub mod domain;
pub mod error;
pub mod i18n;
pub mod platform;
pub mod ui;
