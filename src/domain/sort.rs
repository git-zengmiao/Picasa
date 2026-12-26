//! 文件夹浏览的排序维度。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortKey {
    #[default]
    Name,
    Extension,
    Created,
    Modified,
    Taken,
    Size,
    Random,
    FinderOrder,
    ColorTag,
}

impl SortKey {
    pub const ALL: [Self; 9] = [
        Self::Name,
        Self::Extension,
        Self::Created,
        Self::Modified,
        Self::Taken,
        Self::Size,
        Self::Random,
        Self::FinderOrder,
        Self::ColorTag,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Name => "名称",
            Self::Extension => "扩展名",
            Self::Created => "创建时间",
            Self::Modified => "修改时间",
            Self::Taken => "拍摄时间",
            Self::Size => "文件大小",
            Self::Random => "随机",
            Self::FinderOrder => "Finder 列表顺序",
            Self::ColorTag => "标签",
        }
    }
}
