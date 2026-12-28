<div align="center">
  <img src="assets/AppIcon.png" width="140" alt="Picasa app icon" />
  <h1>Picasa</h1>
  <p><strong>A native, fast, and refined image viewer and browser for macOS — written in pure Rust.</strong></p>
  <p>
    <a href="README.zh-CN.md">简体中文</a>
  </p>
  <p>
    <img alt="Platform" src="https://img.shields.io/badge/platform-macOS%2013%2B-111111" />
    <img alt="Language" src="https://img.shields.io/badge/language-Rust-orange" />
    <img alt="UI" src="https://img.shields.io/badge/UI-AppKit%20%2F%20ImageIO%20%2F%20Vision-2f6fed" />
    <img alt="License" src="https://img.shields.io/badge/license-MIT-green" />
  </p>
</div>

## Overview

**Picasa** is an independent, macOS-first image viewer built directly on Apple's native frameworks. There is no Electron, no WebView, and no bundled browser engine — just Rust driving AppKit, ImageIO, CoreGraphics, CoreText, Vision, and Security through `objc2`.

The interface is designed as a calm, professional workspace: a VS Code-style sidebar on the left, a floating Liquid Glass toolbar at the top, a dedicated EXIF panel on the right, a thumbnail strip along the bottom, and an unobtrusive gesture-hint card that appears only when you interact with the canvas. The image itself always stays at the center of attention.

## Screenshot

![Picasa main window in English](Snapshot_EN.png)

The main workspace in English: recent files, folders and a browsable folder tree on the left; a floating Liquid Glass toolbar on top; a detailed EXIF/IPTC inspector on the right; and a thumbnail strip along the bottom. Switch between English, Simplified Chinese, and Traditional Chinese in Settings — see the [Chinese README](README.zh-CN.md) for the Simplified Chinese interface.

## Highlights

- **Native by design** — macOS 13+, Apple Silicon and Intel, Retina-aware, dark-first interface with Liquid Glass toolbar pills.
- **Built for large images** — background display proxies, detail tiers, full-resolution decoding, and viewport-matched high-resolution patches keep huge photographs crisp without blocking the UI.
- **Complete viewing workflow** — sidebar browsing, folder trees, recent history, thumbnail strip, EXIF inspection, editing, export, OCR, subject lift, tags, slideshow, and always-on-top desktop pins.
- **Thoughtful state handling** — window geometry, sidebar/info-panel visibility, thumbnail strip, and preferences are all persisted between launches.

## Features

### Workspace & navigation

- **Sidebar** — open an image or folder, browse the 10 most recent files and folders, explore a workspace folder tree, and clear history with one click.
- **Honest file states** — files that exist but cannot be previewed (PDF, office documents, etc.) and missing history entries are dimmed with an explanatory icon and cannot be clicked.
- **Folder tree** — expandable folders, current-folder/current-image highlighting, and a row limit that keeps giant directories responsive.
- **Bottom thumbnail strip** — horizontally scrollable, lazily generated for the visible area plus a prefetch margin, aspect-ratio preserved, with a clear selection frame. Arrow keys switch images directly while the strip is visible.
- **Image info panel** — a professional, scrollable EXIF/IPTC/GPS inspector showing file facts, dimensions, aspect ratio, print size, camera/lens/exposure data, tags, GPS coordinates, and HDR status.
- **Floating toolbar** — grouped into left (sidebar, open), center (zoom, rotate, flip, crop, export), and right (slideshow, pin, OCR, tags, thumbnails, info, settings) sections with active-state highlighting. Layout degrades gracefully in narrow windows.
- **Gesture hints** — a compact glass card appears only when you click, drag, scroll, or use the keyboard on the canvas, then fades out so it never covers the image at rest.
- **Empty state** — a clear prompt guides you to open an image or folder when nothing is loaded.

### Image viewing engine

- **Formats** — anything ImageIO can decode: JPEG, PNG, HEIC/HEIF, TIFF, GIF, BMP, WebP, AVIF, ICO, and major camera RAW formats (Canon CR2/CR3, Nikon, Sony, and more, depending on macOS).
- **Automatic orientation** — EXIF orientation is applied on decode, including HEIC top-level orientation, so rotated photos appear upright and report the correct pixel dimensions.
- **Six zoom modes** — Fit to Window, Stretch to Window, Fit Width, Fit Height, Actual Size (1 image pixel = 1 physical pixel), and Free Zoom.
- **Smooth zoom & pan** — zoom around the pointer with the wheel or trackpad pinch, pan by dragging with natural macOS direction, double-click to toggle zoom, and never lose the image off-screen. Zoom bounds preserve aspect ratio.
- **HDR handling** — Auto / Always / Never modes, linear or nearest-neighbor scaling quality, selectable display units, and checkerboard / dark / white backgrounds for transparent images.
- **Huge-image pipeline** — a lightweight display proxy renders instantly; background detail proxies and full-resolution layers are requested only when needed, and viewport patches render the visible region at exact screen pixel density.
- **Slide show** — configurable interval, full-screen friendly, and controllable from the toolbar, menu, or Return key.

### Editing & export

- Rotate left / right, flip horizontally / vertically, and crop in a modal editor: drag the corner or edge handles (with matching resize cursors on hover), scroll/pinch to zoom or drag to pan while the selection stays locked to the image, then confirm with the floating Cancel / Done buttons (Esc / Return).
- Crop and overwrite the current file, or export as PNG, JPEG, or the original format.
- Export with metadata preserved (default) or stripped (`Export without EXIF`).
- Non-destructive editing state per image; the edited result is shown immediately and used by desktop pins.

### Organization & metadata

- **Tags** — share the same tag data as the system: built-in Red, Orange, Yellow, Green, Blue, Purple, and Gray color markers with freely editable tag text; filter by tag or untagged items, sort by tag, and clear all tags in a folder from the menu.
- **Sorting & filtering** — sort by name, capture/creation date, or file size; filter by file format, excluded extensions, tag, and untagged-only mode.
- **Recent history** — up to 10 recent files and 10 recent folders, newest first, with missing entries clearly disabled.

### AI & desktop pins

- **Live Text OCR** — recognizes text in the current image using Vision and opens an editable, selectable result window.
- **Lift subject** — extracts the subject from the current image onto the clipboard using Vision.
- **Pin the current image to the desktop** — the pin button, menu item, and `⌘D` pin the image you are currently viewing into a borderless always-on-top panel. It does not open a new file.
- **Paste as pin** — paste clipboard images, text (rendered to an image with configurable font, size, margin, and max width), or files as new pins.
- **Pin appearance** — adjustable pin opacity, window shadow toggle, and text-to-pin typography settings.

### Personalization & persistence

- **Languages** — Simplified Chinese, Traditional Chinese, and English.
- **Themes** — Light, Dark, and Glass.
- **Preferences** — zoom mode, wheel/drag/double-click behavior, HDR mode, zoom quality, display units, thumbnail size, slideshow interval, pin options, AI toggles, launch guide, and default-viewer integration.
- **Custom shortcuts** — every action has an editable key binding, with a built-in shortcut sheet (`K`).
- **Persistent state** — window position/size, sidebar and info-panel visibility, thumbnail strip state, recent lists, and all preferences are saved to `~/Library/Application Support/picasa/config.json`.

## Keyboard shortcuts

Most actions are available from the menu bar, the toolbar, or the right-click menu. Default bindings (all customizable in **Settings → Shortcuts**) include:

| Action | Default |
| --- | --- |
| Next / Previous image | `→` / `←` |
| First / Last image | `Home` / `End` |
| Zoom in / out | `=` / `-` |
| Actual size / Fit window | `1` / `0` |
| Pin current image to desktop | `⌘D` |
| Rotate left / right | `⌘L` / `⌘R` |
| Flip vertical / horizontal | `⌘T` / `⇧⌘T` |
| Crop | `C` |
| Slideshow | `Return` |
| Toggle sidebar | `⇧G` |
| Toggle thumbnail strip | `T` |
| Copy image / paste as pin | `⌘C` / `⌘V` |
| Open image / folder | `⌘O` / `⇧⌘O` |
| Preferences | `⌘,` |
| Shortcut sheet | `K` |

## Build & run

### Requirements

- macOS 13.0 or later
- Rust stable toolchain (see `rust-toolchain.toml`; `rustfmt` and `clippy` components)

### Commands

```bash
# Debug build
cargo build

# Release build
cargo build --release

# Build the ready-to-run app bundle at target/release/Picasa.app
./scripts/package_app.sh

# Run tests
cargo test

# Lint
cargo clippy --all-targets
```

Open the packaged app with:

```bash
open target/release/Picasa.app
```

### Run directly from Cargo

```bash
cargo run --release
cargo run --release -- /path/to/photo.jpg
cargo run --release -- /path/to/folder
```

### Command line

The binary is also available as `target/release/picasa` (and inside the app bundle at `Contents/MacOS/picasa`):

```text
picasa [PATHS]...
       -p, --pin            Open the first path as a pinned desktop image
           --reset-config   Reset all preferences to defaults
           --config-path    Print the configuration file path
```

## Permissions

- **Full Disk Access** (optional) — lets Picasa browse protected folders such as Desktop, Documents, Downloads, and external volumes. Grant it from the launch guide or System Settings.
- **Authorized folders** (optional) — security-scoped bookmarks for folders you explicitly add.
- **Set as default viewer** — registers Picasa for supported image document types.

## Configuration

Preferences are stored at:

```text
~/Library/Application Support/picasa/config.json
```

Use `--config-path` to print the exact path or `--reset-config` to restore defaults. If `sidebar_visible`, `info_visible`, or `window_geometry` is absent from an older config file, Picasa falls back to sensible defaults (sidebar and info panel visible, default centered window).

## Project structure

```text
src/
  main.rs              CLI entry point
  lib.rs               Library root and module layout
  config.rs            Preferences model, persistence, recent history
  error.rs             Unified error types
  i18n.rs              Simplified Chinese / Traditional Chinese / English strings
  domain/              Pure Rust models with unit tests
    collection.rs      Browsable image collection, sorting & filtering
    zoom.rs            Six zoom modes, layout math, anchored zoom
    edit.rs            Rotation/flip/crop/export state
    image_info.rs      EXIF metadata model and formatting
    cache.rs           Image cache
    sort.rs            Sort keys
    shortcuts.rs       Action list, key combos, defaults
  platform/            Native macOS bridges
    runtime.rs         App lifecycle, windows, events, command dispatch
    state.rs           Runtime state and core business logic
    menu.rs            Main menu, context menu, command tags
    imageio.rs         ImageIO decoding, metadata, export, HD rendering
    async_tasks.rs     Background decode / thumbnail / HD / Vision queue
    clipboard.rs       Image, text, and file clipboard support
    dialog.rs          Native open/save/confirm/error dialogs
    fs.rs              Folder watcher and Trash helpers
    security.rs        Full Disk Access, bookmarks, default viewer
    vision.rs          OCR and subject lifting
  ui/                  Native AppKit views
    toolbar.rs         Liquid Glass floating toolbar
    sidebar.rs         VS Code-style explorer sidebar
    thumbnail_bar.rs   Bottom thumbnail strip
    info_panel.rs      EXIF / IPTC / GPS inspector
    about.rs           About window, launch guide, shortcut sheet
    settings.rs        Tabbed preferences window
    hints.rs           Gesture hint card and image info panel
    scroll.rs          Flipped document views and scroll helpers
    ocr.rs             OCR result window
    slideshow.rs       Slide-show timer
    glass.rs           Liquid Glass / visual-effect helpers
assets/
  AppIcon.icns         Full-size macOS app icon
  AppIcon.png          1024px master icon
  AppIcon_256.png      Embedded icon for direct binary / Dock use
  Info.plist           App bundle metadata
  icon_src/            Original icon artwork
scripts/
  package_app.sh       Builds target/release/Picasa.app
```

## Quality

- `cargo fmt --check` — formatting
- `cargo clippy --all-targets` — zero-warning lint policy
- `cargo test` — unit tests covering zoom math, editing, metadata formatting, collection filtering, config compatibility, sidebar file states, and more

## License

MIT
