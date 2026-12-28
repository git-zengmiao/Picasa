<div align="center">
  <img src="assets/AppIcon.png" width="140" alt="Picasa 应用图标" />
  <h1>Picasa</h1>
  <p><strong>一款用纯 Rust 打造的原生 macOS 图片浏览与整理应用。</strong></p>
  <p>
    <a href="README.md">English</a>
  </p>
  <p>
    <img alt="平台" src="https://img.shields.io/badge/%E5%B9%B3%E5%8F%B0-macOS%2013%2B-111111" />
    <img alt="语言" src="https://img.shields.io/badge/%E8%AF%AD%E8%A8%80-Rust-orange" />
    <img alt="界面" src="https://img.shields.io/badge/%E7%95%8C%E9%9D%A2-AppKit%20%2F%20ImageIO%20%2F%20Vision-2f6fed" />
    <img alt="协议" src="https://img.shields.io/badge/%E5%8D%8F%E8%AE%AE-MIT-green" />
  </p>
</div>

## 项目简介

**Picasa** 是一款独立的、为 macOS 而生的原生图片浏览器，直接构建在 Apple 原生框架之上。它不使用 Electron、WebView，也不打包任何浏览器内核——只有 Rust，通过 `objc2` 驱动 AppKit、ImageIO、CoreGraphics、CoreText、Vision 与 Security。

界面是一套克制而专业的桌面工作区：左侧是 VS Code 风格的资源管理器边栏，顶部是浮动的 Liquid Glass 工具栏，右侧是独立的 EXIF 信息面板，底部是缩略图胶片栏，操作提示只在画布交互时淡入、静止时淡出。图片始终是视觉的中心。

## 界面预览

![Picasa 主界面（简体中文）](Snapshot_zh-CN.png)

简体中文下的主工作区：左侧显示最近文件、最近文件夹与可展开的工作区目录树，顶部为浮动 Liquid Glass 工具栏，右侧为 EXIF / IPTC 信息面板，底部为缩略图胶片栏。可在偏好设置中切换简体中文、繁體中文与 English，[英文 README](README.md) 中附有英文界面截图。

## 核心亮点

- **原生体验** — 支持 macOS 13+、Apple Silicon 与 Intel、Retina 屏幕；深色优先的界面搭配 Liquid Glass 工具栏胶囊。
- **超大图也从容** — 显示代理、细节层、全分辨率解码与视口级高清补丁协同工作，浏览数千万像素照片依然清晰、不卡主线程。
- **完整看图工作流** — 侧栏浏览、文件夹树、最近历史、底部缩略图、EXIF 检视、编辑、导出、OCR、主体抠取、标签、幻灯片与桌面钉图一应俱全。
- **细致的状态保持** — 窗口位置与大小、侧栏与信息面板开关、缩略图栏、最近记录以及全部偏好设置都会持久化保存。

## 功能特性

### 工作区与浏览

- **左侧边栏** — 打开图片或文件夹、查看最近打开的 10 个文件与 10 个文件夹、浏览工作区文件夹树，并一键清除历史记录。
- **清晰的文件状态** — 存在但当前无法预览的文件（PDF、办公文档等）以及已移动/删除的历史记录会明显灰显并附带说明图标，且不可点击，让可用项一目了然。
- **文件夹树** — 支持逐级展开、高亮当前文件夹与当前图片，并对超大目录做行数限制以保持流畅。
- **底部缩略图栏** — 横向滚动，只为可见区及预取边距懒生成缩略图，保持原始宽高比并带清晰选中框；底栏可见时可用方向键直接切换图片。
- **右侧专业信息面板** — 可滚动的 EXIF / IPTC / GPS 检视面板，展示文件信息、像素尺寸、宽高比、打印尺寸、相机/镜头/曝光参数、标签、GPS 坐标与 HDR 状态等。
- **浮动工具栏** — 按左（侧栏、打开）、中（缩放、旋转翻转、裁剪、导出）、右（幻灯片、钉图、OCR、标签、缩略图、信息、设置）分区，开关项带激活高亮；窄窗口下自动重排。
- **操作提示** — 仅在点击、拖动、滚轮或键盘操作画布时显示玻璃提示卡片，随后自动淡出，静态浏览时不遮挡图片细节。
- **空状态引导** — 未打开图片时给出明确提示，引导用户打开图片或文件夹。

### 图片查看引擎

- **格式支持** — 覆盖 ImageIO 能解码的全部格式：JPEG、PNG、HEIC/HEIF、TIFF、GIF、BMP、WebP、AVIF、ICO，以及 Canon CR2/CR3、Nikon、Sony 等主流相机 RAW（具体取决于 macOS 版本）。
- **自动方向校正** — 解码时自动应用 EXIF 方向（包含 HEIC 顶层方向键），竖拍照片正确转正并报告正确的像素尺寸。
- **六种缩放模式** — 适应窗口、拉伸铺满、按宽适配、按高适配、实际大小（1 图像像素 = 1 物理像素）与自由缩放。
- **顺滑缩放与平移** — 滚轮/触控板捏合以指针为中心缩放，拖动平移遵循 macOS 自然方向，双击切换缩放；缩放边界始终保持宽高比，图片不会脱离视口。
- **HDR 与画质** — HDR 自动 / 始终 / 关闭；线性或邻近缩放质量；可选显示单位；透明背景支持棋盘格、深色与白色。
- **超大图处理链路** — 轻量显示代理即时呈现；后台按需生成细节代理与全分辨率层；放大到原像素级时只为当前视口渲染 1:1 补丁，保证清晰度同时不阻塞主线程。
- **幻灯片播放** — 可配置播放间隔，支持全屏，可通过工具栏、菜单或 Return 键控制。

### 编辑与导出

- 向左/向右旋转、水平/垂直翻转；裁剪采用模态编辑：拖动四角或四边调节裁剪框（悬停显示对应的缩放光标），滚轮/捏合缩放、拖动平移图片且选区始终锚定在图像内容上，底部浮动「取消 / 完成」按钮（Esc / Return）。
- 支持裁剪并覆盖当前文件，或导出为 PNG、JPEG 及原始格式。
- 导出默认保留元数据，也可通过「导出时去除 EXIF」剥离元数据。
- 每张图片的编辑状态非破坏性保存；编辑结果立即用于显示与桌面钉图。

### 整理与元数据

- **标签** — 与系统访问同一份标签数据：内置红、橙、黄、绿、蓝、紫、灰七种颜色标识，也可以自由编辑标签文本；支持按标签或未打标签筛选、按标签排序，并可在菜单中一键清除文件夹内全部标签。
- **排序与筛选** — 按名称、拍摄/创建时间或文件大小排序；按格式、排除扩展名、标签以及未打标签模式筛选。
- **最近历史** — 最多保留 10 个最近文件和 10 个最近文件夹，新记录优先；失效项明确灰显并禁用。

### AI 能力与桌面钉图

- **文字识别（Live Text OCR）** — 使用 Vision 识别当前图片中的文字，并打开可编辑、可选择、可复制的文本结果窗口。
- **扣取主体对象** — 使用 Vision 将当前图片主体抠取到剪贴板。
- **将当前图片钉在桌面** — 工具栏图钉、菜单项与 `⌘D` 会把**当前正在查看的图片**置顶为无边框浮动面板，不会弹出新的打开文件对话框。
- **粘贴为新贴图** — 可将剪贴板中的图片、文本（按可配置的字体、字号、边距与最大宽度渲染为图片）或文件粘贴为新的桌面贴图。
- **贴图外观** — 支持调整贴图不透明度、开关窗口阴影，以及文本转贴图的排版设置。

### 个性化与持久化

- **多语言** — 简体中文、繁體中文、English。
- **主题** — 浅色、深色、玻璃。
- **偏好设置** — 缩放模式、滚轮/拖拽/双击行为、HDR 处理、缩放质量、显示单位、缩略图尺寸、幻灯片间隔、贴图选项、AI 开关、启动引导与默认看图程序等。
- **自定义快捷键** — 每个动作都可修改键位，并可通过 `K` 打开快捷键总览。
- **状态持久化** — 窗口位置与大小、侧栏与信息面板开关、缩略图栏状态、最近记录及全部偏好设置都保存在 `~/Library/Application Support/picasa/config.json`。

## 快捷键

大多数操作都可以通过菜单栏、工具栏或右键菜单完成。以下为默认键位（全部可在 **偏好设置 → 快捷键** 中自定义）：

| 操作 | 默认键位 |
| --- | --- |
| 下一张 / 上一张 | `→` / `←` |
| 第一张 / 最后一张 | `Home` / `End` |
| 放大 / 缩小 | `=` / `-` |
| 实际大小 / 适应窗口 | `1` / `0` |
| 将当前图片钉在桌面 | `⌘D` |
| 向左旋转 / 向右旋转 | `⌘L` / `⌘R` |
| 垂直翻转 / 水平翻转 | `⌘T` / `⇧⌘T` |
| 裁剪 | `C` |
| 幻灯片播放 | `Return` |
| 显示/隐藏侧边栏 | `⇧G` |
| 显示/隐藏缩略图栏 | `T` |
| 复制图片 / 粘贴为新贴图 | `⌘C` / `⌘V` |
| 打开图片 / 打开文件夹 | `⌘O` / `⇧⌘O` |
| 偏好设置 | `⌘,` |
| 快捷键列表 | `K` |

## 构建与运行

### 环境要求

- macOS 13.0 或更高版本
- Rust 稳定版工具链（见 `rust-toolchain.toml`，包含 `rustfmt` 与 `clippy`）

### 常用命令

```bash
# 调试构建
cargo build

# 发布构建
cargo build --release

# 生成可直接运行的应用包 target/release/Picasa.app
./scripts/package_app.sh

# 运行测试
cargo test

# 代码检查
cargo clippy --all-targets
```

打包完成后打开应用：

```bash
open target/release/Picasa.app
```

### 直接通过 Cargo 运行

```bash
cargo run --release
cargo run --release -- /path/to/photo.jpg
cargo run --release -- /path/to/folder
```

### 命令行参数

二进制文件位于 `target/release/picasa`（应用包内为 `Contents/MacOS/picasa`）：

```text
picasa [PATHS]...
       -p, --pin            以桌面贴图方式打开第一个路径
           --reset-config   重置全部偏好设置为默认值
           --config-path    打印配置文件路径
```

## 权限说明

- **完全磁盘访问**（可选）— 用于浏览桌面、文稿、下载、外置磁盘等受保护目录，可在启动引导或系统设置中授权。
- **授权文件夹**（可选）— 为你主动添加的文件夹保存安全作用域书签。
- **设为默认看图程序** — 将 Picasa 注册为受支持的图片文档类型打开方式。

## 配置文件

偏好设置保存在：

```text
~/Library/Application Support/picasa/config.json
```

可用 `--config-path` 查看完整路径，或用 `--reset-config` 恢复默认。若旧配置缺少 `sidebar_visible`、`info_visible` 或 `window_geometry` 字段，Picasa 会自动使用默认值（侧栏与信息面板默认显示、窗口居中）。

## 项目结构

```text
src/
  main.rs              命令行入口
  lib.rs               库入口与模块声明
  config.rs            偏好设置模型、持久化与最近历史
  error.rs             统一错误类型
  i18n.rs              简/繁/英本地化文案
  domain/              纯 Rust 模型与算法（含单元测试）
    collection.rs      图片集合、排序与筛选
    zoom.rs            六种缩放模式、布局计算与定点缩放
    edit.rs            旋转/翻转/裁剪/导出状态
    image_info.rs      EXIF 元数据模型与格式化
    cache.rs           图片缓存
    sort.rs            排序键
    shortcuts.rs       动作、组合键解析与默认键位
  platform/            原生 macOS 桥接
    runtime.rs         应用生命周期、窗口、事件与命令分发
    state.rs           运行时状态与核心业务逻辑
    menu.rs            主菜单、右键菜单与命令 tag
    imageio.rs         ImageIO 解码、元数据、导出与高清渲染
    async_tasks.rs     后台解码 / 缩略图 / 高清 / Vision 任务队列
    clipboard.rs       图片、文本与文件剪贴板
    dialog.rs          原生打开/保存/确认/错误对话框
    fs.rs              目录监听与废纸篓
    security.rs        完全磁盘访问、书签与默认看图程序
    vision.rs          OCR 与主体抠取
  ui/                  原生 AppKit 视图
    toolbar.rs         Liquid Glass 浮动工具栏
    sidebar.rs         VS Code 风格资源管理器边栏
    thumbnail_bar.rs   底部缩略图栏
    info_panel.rs      EXIF / IPTC / GPS 信息面板
    about.rs           关于窗口、启动引导与快捷键窗口
    settings.rs        分页偏好设置窗口
    hints.rs           操作提示卡片与图片信息面板
    scroll.rs          翻转文档视图与滚动辅助
    ocr.rs             OCR 结果窗口
    slideshow.rs       幻灯片定时器
    glass.rs           Liquid Glass / 视觉特效辅助
assets/
  AppIcon.icns         全尺寸 macOS 应用图标
  AppIcon.png          1024px 图标母版
  AppIcon_256.png      内嵌图标（直接运行二进制 / Dock 显示用）
  Info.plist           应用包元数据
  icon_src/            原始图标素材
scripts/
  package_app.sh       生成 target/release/Picasa.app
```

## 质量保障

- `cargo fmt --check` — 代码格式检查
- `cargo clippy --all-targets` — 零告警检查
- `cargo test` — 覆盖缩放计算、编辑、元数据格式化、集合筛选、配置兼容、侧栏文件状态等单元测试

## 开源协议

MIT
