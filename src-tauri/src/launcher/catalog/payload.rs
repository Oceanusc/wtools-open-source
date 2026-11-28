use super::shorten;
use std::{path::PathBuf, sync::Arc};

pub(super) const TEXT_LIMIT: usize = 2 * 1024 * 1024;

#[derive(Clone)]
pub enum Payload {
    Text(Arc<str>),
    Files(Arc<[PathBuf]>),
    Image(Arc<arboard::ImageData<'static>>),
}

impl Payload {
    pub fn label(&self) -> String {
        match self {
            Self::Text(s) => {
                let preview: String = s
                    .split_whitespace()
                    .flat_map(|word| std::iter::once(' ').chain(word.chars()))
                    .skip(1)
                    .take(97)
                    .collect();
                shorten(&preview, 96)
            }
            Self::Files(paths) => format!("{} 个文件或文件夹", paths.len()),
            Self::Image(image) => format!("图片 · {} × {}", image.width, image.height),
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Text(_) => "text",
            Self::Files(_) => "file",
            Self::Image(_) => "image",
        }
    }

    pub fn read() -> Result<Self, String> {
        let mut clip = arboard::Clipboard::new().map_err(|e| format!("无法读取剪贴板：{e}"))?;
        if let Ok(files) = clip.get().file_list() {
            if !files.is_empty() {
                if files.len() > 1000 {
                    return Err("请一次最多粘贴 1000 个文件".into());
                }
                return Ok(Self::Files(files.into()));
            }
        }
        if let Ok(image) = clip.get_image() {
            if image.bytes.len() > 64 * 1024 * 1024 {
                return Err("图片像素数据超过 64 MiB".into());
            }
            return Ok(Self::Image(Arc::new(image)));
        }
        let text = clip
            .get_text()
            .map_err(|_| "剪贴板中没有可处理的文件、图片或文本")?;
        if text.trim().is_empty() {
            return Err("剪贴板中没有可处理的内容".into());
        }
        if text.len() > TEXT_LIMIT {
            return Err("粘贴的文本超过 2 MiB".into());
        }
        Ok(Self::Text(text.into()))
    }

    pub fn write(&self) -> Result<(), String> {
        let mut clip =
            arboard::Clipboard::new().map_err(|error| format!("无法打开剪贴板：{error}"))?;
        match self {
            Self::Text(text) => clip.set_text(text.as_ref()),
            Self::Files(paths) => clip.set().file_list(paths.as_ref()),
            Self::Image(image) => clip.set_image(image.as_ref().clone()),
        }
        .map_err(|error| format!("无法写入剪贴板：{error}"))
    }

    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => a == b,
            (Self::Files(a), Self::Files(b)) => a == b,
            (Self::Image(a), Self::Image(b)) => {
                a.width == b.width && a.height == b.height && a.bytes == b.bytes
            }
            _ => false,
        }
    }

    pub fn storage_bytes(&self) -> usize {
        match self {
            Self::Text(s) => s.len(),
            Self::Files(paths) => paths.iter().map(|p| p.as_os_str().len()).sum(),
            Self::Image(i) => i.bytes.len(),
        }
    }
}
