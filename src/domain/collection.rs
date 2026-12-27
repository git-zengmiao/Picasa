//! 文件夹图片集合：排序、筛选、循环导航、随机翻页。

use std::path::{Path, PathBuf};

use crate::domain::image_info::ColorTag;
use crate::domain::sort::SortKey;

#[derive(Debug, Clone)]
pub struct ImageEntry {
    pub path: PathBuf,
    pub extension: String,
    pub file_size: u64,
    pub created: Option<f64>,
    pub modified: Option<f64>,
    pub taken: Option<f64>,
    pub color_tag: ColorTag,
    pub finder_order: u32,
    pub pixel_size: Option<(u32, u32)>,
}

impl ImageEntry {
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    pub fn extension_lower(&self) -> String {
        self.extension.to_ascii_lowercase()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub extensions: Vec<String>,
    pub excluded_extensions: Vec<String>,
    pub color_tag: Option<ColorTag>,
    /// 仅显示未打标签的图片
    pub untagged_only: bool,
}

impl Filter {
    pub fn matches(&self, entry: &ImageEntry) -> bool {
        let ext = entry.extension_lower();
        if !self.extensions.is_empty()
            && !self
                .extensions
                .iter()
                .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(&ext))
        {
            return false;
        }
        if self
            .excluded_extensions
            .iter()
            .any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(&ext))
        {
            return false;
        }
        if self.untagged_only && entry.color_tag != ColorTag::None {
            return false;
        }
        if let Some(tag) = self.color_tag {
            if entry.color_tag != tag {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Clone, Default)]
pub struct Collection {
    pub folder: Option<PathBuf>,
    pub entries: Vec<ImageEntry>,
    pub index: usize,
    pub loop_enabled: bool,
    pub sort_key: SortKey,
    pub ascending: bool,
    pub filter: Filter,
}

impl Collection {
    pub fn from_entries(
        folder: Option<PathBuf>,
        entries: Vec<ImageEntry>,
        sort_key: SortKey,
        ascending: bool,
        loop_enabled: bool,
        filter: Filter,
    ) -> Self {
        let mut c = Self {
            folder,
            entries,
            index: 0,
            loop_enabled,
            sort_key,
            ascending,
            filter,
        };
        c.apply_sort_and_filter();
        c
    }

    pub fn apply_sort_and_filter(&mut self) {
        let current = self.current_path();
        self.entries.retain(|e| self.filter.matches(e));
        match self.sort_key {
            SortKey::Random => {
                // 使用稳定伪随机顺序（由路径哈希决定），避免每次排序都乱跳
                let mut seed: u64 = 0xcbf29ce484222325;
                for b in self
                    .folder
                    .as_ref()
                    .map(|p| p.to_string_lossy())
                    .unwrap_or_default()
                    .bytes()
                {
                    seed = (seed ^ b as u64).wrapping_mul(0x100000001b3);
                }
                // 排序键只算一次，避免 O(n log n) 次路径哈希/字符串分配。
                self.entries.sort_by_cached_key(|e| {
                    let mut h = seed;
                    for b in e.path.to_string_lossy().bytes() {
                        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
                    }
                    h
                });
            }
            SortKey::FinderOrder => self.entries.sort_by_key(|e| e.finder_order),
            SortKey::Name => self.entries.sort_by_cached_key(|e| e.file_name()),
            SortKey::Extension => self
                .entries
                .sort_by_cached_key(|e| (e.extension_lower(), e.file_name())),
            SortKey::Created => self
                .entries
                .sort_by_key(|e| e.created.unwrap_or(0.0).to_bits()),
            SortKey::Modified => self
                .entries
                .sort_by_key(|e| e.modified.unwrap_or(0.0).to_bits()),
            SortKey::Taken => self
                .entries
                .sort_by_key(|e| e.taken.unwrap_or(0.0).to_bits()),
            SortKey::Size => self.entries.sort_by_key(|e| e.file_size),
            SortKey::ColorTag => self
                .entries
                .sort_by_key(|e| (e.color_tag.code(), e.file_name())),
        }
        if !self.ascending && self.sort_key != SortKey::Random {
            self.entries.reverse();
        }
        self.index = current
            .and_then(|p| self.entries.iter().position(|e| e.path == p))
            .unwrap_or(0)
            .min(self.entries.len().saturating_sub(1));
    }

    pub fn current(&self) -> Option<&ImageEntry> {
        self.entries.get(self.index)
    }

    pub fn current_path(&self) -> Option<PathBuf> {
        self.current().map(|e| e.path.clone())
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn next(&mut self) -> Option<&ImageEntry> {
        if self.entries.is_empty() {
            return None;
        }
        if self.index + 1 < self.entries.len() {
            self.index += 1;
        } else if self.loop_enabled {
            self.index = 0;
        } else {
            return self.current();
        }
        self.current()
    }

    pub fn previous(&mut self) -> Option<&ImageEntry> {
        if self.entries.is_empty() {
            return None;
        }
        if self.index > 0 {
            self.index -= 1;
        } else if self.loop_enabled {
            self.index = self.entries.len() - 1;
        } else {
            return self.current();
        }
        self.current()
    }

    pub fn first(&mut self) -> Option<&ImageEntry> {
        self.index = 0;
        self.current()
    }

    pub fn last(&mut self) -> Option<&ImageEntry> {
        self.index = self.entries.len().saturating_sub(1);
        self.current()
    }

    pub fn jump_to(&mut self, path: &Path) -> bool {
        if let Some(idx) = self.entries.iter().position(|e| e.path == path) {
            self.index = idx;
            true
        } else {
            false
        }
    }

    pub fn random_page(&mut self) -> Option<&ImageEntry> {
        if self.entries.is_empty() {
            return None;
        }
        if self.entries.len() == 1 {
            return self.current();
        }
        let mut next = self.index;
        // 使用系统时间纳秒作为随机源，避免重复依赖 rand crate
        let salt = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos() as usize)
            .unwrap_or(1);
        while next == self.index {
            next = salt % self.entries.len();
        }
        self.index = next;
        self.current()
    }

    /// 从集合中移除当前文件（删除后保持在相同索引位置）。
    pub fn remove_current(&mut self) -> Option<ImageEntry> {
        if self.entries.is_empty() {
            return None;
        }
        let removed = self.entries.remove(self.index);
        if self.index >= self.entries.len() {
            self.index = self.entries.len().saturating_sub(1);
        }
        Some(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, size: u64) -> ImageEntry {
        ImageEntry {
            path: PathBuf::from(name),
            extension: "jpg".into(),
            file_size: size,
            created: None,
            modified: None,
            taken: None,
            color_tag: ColorTag::None,
            finder_order: 0,
            pixel_size: None,
        }
    }

    #[test]
    fn navigation_respects_loop() {
        let mut c = Collection::from_entries(
            None,
            vec![entry("a.jpg", 1), entry("b.jpg", 2)],
            SortKey::Name,
            true,
            true,
            Filter::default(),
        );
        assert_eq!(c.current_path().unwrap(), PathBuf::from("a.jpg"));
        assert_eq!(c.previous().unwrap().file_name(), "b.jpg");
        assert_eq!(c.next().unwrap().file_name(), "a.jpg");
    }

    #[test]
    fn name_sort_is_stable_for_duplicate_names_in_subfolders() {
        // 穿透子文件夹后不同目录常有同名文件；缓存键排序必须保持扫描顺序。
        let mk = |p: &str, order: u32| ImageEntry {
            path: PathBuf::from(p),
            finder_order: order,
            ..entry("x.jpg", 1)
        };
        let mut c = Collection::from_entries(
            None,
            vec![mk("b/IMG.jpg", 1), mk("a/IMG.jpg", 2), mk("c/AAA.jpg", 3)],
            SortKey::Name,
            true,
            true,
            Filter::default(),
        );
        assert_eq!(
            c.entries.iter().map(|e| e.finder_order).collect::<Vec<_>>(),
            vec![3, 1, 2]
        );
        c.apply_sort_and_filter();
        assert_eq!(
            c.entries.iter().map(|e| e.finder_order).collect::<Vec<_>>(),
            vec![3, 1, 2]
        );
    }

    #[test]
    fn filter_excludes_and_untagged() {
        let mut e = entry("a.jpg", 1);
        e.color_tag = ColorTag::Red;
        let filter = Filter {
            color_tag: Some(ColorTag::Red),
            ..Default::default()
        };
        assert!(filter.matches(&e));
        assert!(
            !Filter {
                untagged_only: true,
                ..Default::default()
            }
            .matches(&e)
        );
    }
}
