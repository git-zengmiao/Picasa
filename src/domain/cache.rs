//! LRU 缓存：图像与缩略图，支持容量上限与预加载窗口。

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct CachedImage {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
    pub inserted: Instant,
}

#[derive(Debug)]
pub struct ImageCache {
    capacity: usize,
    entries: HashMap<PathBuf, CachedImage>,
    order: Vec<PathBuf>,
    ttl: Duration,
}

impl ImageCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: HashMap::new(),
            order: Vec::new(),
            ttl: Duration::from_secs(600),
        }
    }

    pub fn get(&mut self, path: &PathBuf) -> Option<&CachedImage> {
        let fresh = self
            .entries
            .get(path)
            .is_some_and(|e| e.inserted.elapsed() <= self.ttl);
        if !fresh {
            self.entries.remove(path);
            self.order.retain(|p| p != path);
            return None;
        }
        if let Some(pos) = self.order.iter().position(|p| p == path) {
            let key = self.order.remove(pos);
            self.order.push(key);
        }
        self.entries.get(path)
    }

    pub fn insert(&mut self, path: PathBuf, image: CachedImage) {
        self.order.retain(|p| p != &path);
        self.entries.insert(path.clone(), image);
        self.order.push(path);
        while self.order.len() > self.capacity {
            if let Some(oldest) = self.order.first().cloned() {
                self.order.remove(0);
                self.entries.remove(&oldest);
            }
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 返回当前索引前后 `radius` 范围内尚未缓存的路径，用于预加载。
    pub fn preload_targets(&self, paths: &[PathBuf], index: usize, radius: usize) -> Vec<PathBuf> {
        let start = index.saturating_sub(radius);
        let end = (index + radius + 1).min(paths.len());
        paths[start..end]
            .iter()
            .filter(|p| !self.entries.contains_key(*p))
            .cloned()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_evicts_oldest() {
        let mut c = ImageCache::new(2);
        for name in ["a", "b", "c"] {
            c.insert(
                PathBuf::from(name),
                CachedImage {
                    width: 1,
                    height: 1,
                    data: vec![0],
                    inserted: Instant::now(),
                },
            );
        }
        assert_eq!(c.len(), 2);
        assert!(c.get(&PathBuf::from("a")).is_none());
        assert!(c.get(&PathBuf::from("c")).is_some());
    }
}
