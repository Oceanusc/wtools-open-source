use flate2::read::GzDecoder;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, HashSet},
    ffi::OsString,
    fs::{self, File},
    io::{Cursor, Read, Write},
    os::windows::{ffi::OsStringExt, fs::MetadataExt, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::Arc,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetFinalPathNameByHandleW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT,
};

pub const DOWNLOAD_LIMIT: usize = 48 * 1024 * 1024;
const EXPANDED_LIMIT: usize = 128 * 1024 * 1024;
const FILE_LIMIT: usize = 8000;

pub enum Format {
    Zip,
    Asar,
    Zpx,
}

impl Format {
    pub fn detect(bytes: &[u8]) -> Self {
        if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
            Self::Zip
        } else if bytes.starts_with(&[4, 0, 0, 0]) {
            Self::Asar
        } else {
            Self::Zpx
        }
    }

    pub fn extension(&self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Asar => "asar",
            Self::Zpx => "zpx",
        }
    }
}

pub struct Package {
    pub files: BTreeMap<String, Arc<[u8]>>,
    folded_names: HashSet<String>,
    size: usize,
}

pub(super) fn embedded_zip(files: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for &(name, data) in files {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .map_err(|error| error.to_string())?;
        zip.write_all(data).map_err(|error| error.to_string())?;
    }
    zip.finish().map(Cursor::into_inner).map_err(|error| error.to_string())
}

impl Package {
    fn new() -> Self {
        Self {
            files: BTreeMap::new(),
            folded_names: HashSet::new(),
            size: 0,
        }
    }

    fn add(&mut self, name: &str, data: Vec<u8>) -> Result<(), String> {
        let name = safe_path(name).ok_or("包内包含非法路径")?;
        self.size = self.size.checked_add(data.len()).ok_or("插件体积过大")?;
        if self.size > EXPANDED_LIMIT || self.files.len() >= FILE_LIMIT {
            return Err("插件解包后体积或文件数量超过上限".into());
        }
        if !self.folded_names.insert(name.to_lowercase()) {
            return Err("包内包含重复文件名".into());
        }
        self.files.insert(name, data.into());
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&[u8]> {
        self.files.get(name).map(|b| b.as_ref())
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > DOWNLOAD_LIMIT {
            return Err("插件包超过 48 MiB".into());
        }
        match Format::detect(bytes) {
            Format::Zip => return read_zip(bytes),
            Format::Asar => return read_asar(bytes),
            Format::Zpx => {}
        }
        let decoded = if bytes.starts_with(&[0x1f, 0x8b]) {
            limited_read(GzDecoder::new(bytes), EXPANDED_LIMIT)
        } else {
            limited_read(brotli::Decompressor::new(bytes, 32768), EXPANDED_LIMIT)
        }
        .map_err(|err| format!("无法读取 ZPX：{err}"))?;
        read_asar(&decoded)
    }
}

pub fn safe_path(name: &str) -> Option<String> {
    let name = name.strip_prefix("./").unwrap_or(name);
    if name.is_empty()
        || name.len() > 1024
        || name.chars().any(|c| c.is_control() || "\\:?#".contains(c))
    {
        return None;
    }
    let parts: Vec<_> = name.split('/').collect();
    if parts.len() > 32
        || parts
            .iter()
            .any(|p| p.is_empty() || *p == "." || *p == "..")
    {
        return None;
    }
    Some(name.into())
}

pub fn limited_read(source: impl Read, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    source.take((limit as u64) + 1).read_to_end(&mut out)?;
    if out.len() > limit {
        return Err(std::io::Error::other("内容大小超过上限"));
    }
    Ok(out)
}

fn read_zip(bytes: &[u8]) -> Result<Package, String> {
    let mut zip =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("ZIP 无法打开：{e}"))?;
    if zip.len() > FILE_LIMIT {
        return Err("插件包文件过多".into());
    }
    let mut out = Package::new();
    for index in 0..zip.len() {
        let file = zip.by_index(index).map_err(|e| e.to_string())?;
        if file.is_dir() {
            continue;
        }
        if file
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            continue;
        }
        let name = file.name().to_owned();
        let budget = EXPANDED_LIMIT - out.size;
        if file.size() > budget as u64 {
            return Err("插件解包后超过 128 MiB".into());
        }
        let bytes = limited_read(file, budget).map_err(|e| format!("读取 ZIP 失败：{e}"))?;
        out.add(&name, bytes)?;
    }
    Ok(out)
}

fn project_file(root: &Path, path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|error| format!("无法读取开发目录文件：{error}"))?;
    let mut actual = vec![0u16; 32_768];
    let count = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle() as _, actual.as_mut_ptr(), actual.len() as u32, 0)
    } as usize;
    if count == 0 || count >= actual.len() {
        return Err("无法确认开发目录文件的位置".into());
    }
    let actual = PathBuf::from(OsString::from_wide(&actual[..count]));
    if !actual.starts_with(root) {
        return Err("开发目录中的文件指向目录之外".into());
    }
    limited_read(file, limit).map_err(|error| error.to_string())
}

pub fn development_archive(directory: &Path) -> Result<(PathBuf, Vec<u8>), String> {
    let metadata = fs::symlink_metadata(directory.join("plugin.json"))
        .map_err(|_| "请选择根目录包含 plugin.json 的 Web 插件目录")?;
    if !metadata.is_file()
        || metadata.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_REPARSE_POINT) != 0
    {
        return Err("开发目录需要一个普通的 plugin.json 文件".into());
    }
    let root = fs::canonicalize(directory).map_err(|error| format!("无法打开开发目录：{error}"))?;
    let mut package = Package::new();
    let mut directories = vec![root.clone()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory).map_err(|error| error.to_string())? {
            let entry = entry.map_err(|error| error.to_string())?;
            let path = entry.path();
            let file_name = entry.file_name();
            let name = file_name.to_str().ok_or("开发目录包含无法表示的文件名")?;
            if name.starts_with('.') || name.eq_ignore_ascii_case("node_modules") {
                continue;
            }
            let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
            if metadata.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                continue;
            }
            let relative = path.strip_prefix(&root).map_err(|error| error.to_string())?
                .to_string_lossy().replace('\\', "/");
            if safe_path(&relative).is_none() {
                return Err("开发目录的文件层级或路径不受支持".into());
            }
            if metadata.is_dir() {
                directories.push(path);
            } else if metadata.is_file() {
                let bytes = project_file(&root, &path, EXPANDED_LIMIT - package.size)?;
                package.add(&relative, bytes)?;
            }
        }
    }
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in package.files {
        zip.start_file(name, options).map_err(|error| error.to_string())?;
        zip.write_all(&bytes).map_err(|error| error.to_string())?;
    }
    let bytes = zip.finish().map_err(|error| error.to_string())?.into_inner();
    if bytes.len() > DOWNLOAD_LIMIT {
        return Err("开发目录快照超过 48 MiB".into());
    }
    Ok((root, bytes))
}

#[derive(Deserialize)]
struct AsarEntry {
    files: Option<BTreeMap<String, AsarEntry>>,
    size: Option<usize>,
    offset: Option<String>,
    link: Option<String>,
    #[serde(default)]
    unpacked: bool,
}

fn word(bytes: &[u8], offset: usize) -> Result<usize, String> {
    let v: [u8; 4] = bytes
        .get(offset..offset + 4)
        .ok_or("ASAR 文件头不完整")?
        .try_into()
        .unwrap();
    Ok(u32::from_le_bytes(v) as usize)
}

fn read_asar(bytes: &[u8]) -> Result<Package, String> {
    if word(bytes, 0)? != 4 {
        return Err("无效的 ZPX/ASAR 文件头".into());
    }
    let block_len = word(bytes, 4)?;
    let block_end = 8usize.checked_add(block_len).ok_or("ASAR 头过大")?;
    let payload_len = word(bytes, 8)?;
    let json_end = 16usize
        .checked_add(word(bytes, 12)?)
        .ok_or("ASAR 清单过大")?;
    if payload_len.checked_add(4) != Some(block_len)
        || json_end > block_end
        || json_end > 8 * 1024 * 1024
    {
        return Err("无效的 ASAR 清单范围".into());
    }
    let json = bytes.get(16..json_end).ok_or("ASAR 清单不完整")?;
    let body = bytes.get(block_end..).ok_or("ASAR 内容不完整")?;
    let root: AsarEntry =
        serde_json::from_slice(json).map_err(|e| format!("ASAR 清单无效：{e}"))?;
    let mut out = Package::new();
    let mut pending = vec![(String::new(), root.files.ok_or("ASAR 缺少文件索引")?)];
    let mut visited = 0;
    while let Some((dir, items)) = pending.pop() {
        for (name, entry) in items {
            visited += 1;
            if visited > FILE_LIMIT {
                return Err("ASAR 文件过多".into());
            }
            if name.contains('/') {
                return Err("ASAR 文件名无效".into());
            }
            let path = if dir.is_empty() {
                name
            } else {
                format!("{dir}/{name}")
            };
            if safe_path(&path).is_none() {
                return Err("ASAR 路径无效".into());
            }
            if let Some(children) = entry.files {
                pending.push((path, children));
                continue;
            }
            if entry.link.is_some() || entry.unpacked {
                continue;
            }
            let size = entry.size.ok_or("ASAR 文件缺少大小")?;
            if size > EXPANDED_LIMIT - out.size {
                return Err("插件解包后超过 128 MiB".into());
            }
            let offset: usize = entry
                .offset
                .as_deref()
                .ok_or("ASAR 文件缺少偏移")?
                .parse()
                .map_err(|_| "ASAR 文件偏移无效")?;
            let end = offset.checked_add(size).ok_or("ASAR 文件范围无效")?;
            let data = body.get(offset..end).ok_or("ASAR 文件范围越界")?;
            out.add(&path, data.to_vec())?;
        }
    }
    Ok(out)
}
