use crate::{sync::account, launcher::catalog::Payload, clipboard::commands, platform};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::{mpsc, atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering}, Arc, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::DataExchange::{AddClipboardFormatListener, GetClipboardSequenceNumber,
        IsClipboardFormatAvailable, RegisterClipboardFormatW, RemoveClipboardFormatListener},
    UI::{
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{WM_CLIPBOARDUPDATE, WM_NCDESTROY},
    },
};

const ITEMS: usize = 100;
const BYTES: usize = 64 * 1024 * 1024;
const INDEX_BYTES: u64 = 32 * 1024;
const RECORD_BYTES: u64 = BYTES as u64 + 128 * 1024;
const RETENTION_FILE: &str = "retention-days.json";
const DEFAULT_RETENTION_DAYS: u32 = 180;
const MAX_RETENTION_DAYS: u32 = 3650;
const CLEANUP_INTERVAL: Duration = Duration::from_secs(60);
const THUMBNAIL_SIDE: usize = 256;
pub const MAX_RECORDS: usize = ITEMS;
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub(crate) enum Stored {
    Text(Arc<str>),
    Files(Arc<[PathBuf]>),
    Image(Arc<ImageRef>),
}

pub(crate) struct ImageRef {
    pub width: usize,
    pub height: usize,
    path: PathBuf,
    digest: [u8; 32],
}

impl Stored {
    fn from_payload(dir: &Path, id: &str, payload: &Payload) -> Self {
        match payload {
            Payload::Text(text) => Self::Text(text.clone()),
            Payload::Files(paths) => Self::Files(paths.clone()),
            Payload::Image(image) => Self::Image(Arc::new(ImageRef {
                width: image.width, height: image.height,
                path: record_path(dir, id),
                digest: Sha256::digest(&image.bytes).into(),
            })),
        }
    }

    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => a == b,
            (Self::Files(a), Self::Files(b)) => a == b,
            (Self::Image(a), Self::Image(b)) =>
                a.width == b.width && a.height == b.height && a.digest == b.digest,
            _ => false,
        }
    }

    fn storage_bytes(&self) -> usize {
        match self {
            Self::Text(text) => text.len(),
            Self::Files(paths) => paths.iter().map(|p| p.as_os_str().len()).sum(),
            Self::Image(image) => image.width * image.height * 4,
        }
    }

    pub(crate) fn kind(&self) -> &'static str {
        match self { Self::Text(_) => "text", Self::Files(_) => "file", Self::Image(_) => "image" }
    }

    pub(crate) fn label(&self) -> String {
        match self {
            Self::Text(text) => Payload::Text(text.clone()).label(),
            Self::Files(paths) => Payload::Files(paths.clone()).label(),
            Self::Image(image) => format!("图片 · {} × {}", image.width, image.height),
        }
    }

    pub(crate) fn load(&self) -> Result<Payload, String> {
        match self {
            Self::Text(text) => Ok(Payload::Text(text.clone())),
            Self::Files(paths) => Ok(Payload::Files(paths.clone())),
            Self::Image(info) => {
                let Some(Payload::Image(image)) = read_payload(&info.path) else {
                    return Err("无法读取剪贴板图片，请刷新后重试".into());
                };
                if image.width != info.width || image.height != info.height
                    || <[u8; 32]>::from(Sha256::digest(&image.bytes)) != info.digest
                {
                    return Err("剪贴板图片已更改，请重新选择".into());
                }
                Ok(Payload::Image(image))
            }
        }
    }
}

#[derive(Clone)]
pub struct Record {
    pub id: String,
    pub(crate) payload: Stored,
    pub favorite: bool,
    // Snapshots share the thumbnail with the original record.
    thumbnail: Arc<Mutex<Option<String>>>,
    text_len: Arc<OnceLock<usize>>,
    ascii_case_only: Arc<OnceLock<bool>>,
}

impl Record {
    #[cfg(test)]
    pub(crate) fn new(id: String, payload: Payload, favorite: bool) -> Self {
        let stored = Stored::from_payload(Path::new(""), &id, &payload);
        Self::stored(id, stored, favorite)
    }

    fn stored(id: String, payload: Stored, favorite: bool) -> Self {
        Self { id, payload, favorite, thumbnail: Arc::default(), text_len: Arc::default(), ascii_case_only: Arc::default() }
    }

    // Cache only the classification, never a second copy of clipboard text.
    pub(crate) fn ascii_case_only(&self, cancelled: &AtomicBool) -> bool {
        let Stored::Text(text) = &self.payload else { return false };
        if let Some(value) = self.ascii_case_only.get() { return *value; }
        let mut remaining = text.as_ref();
        let mut simple = true;
        while !remaining.is_empty() {
            if cancelled.load(Ordering::Relaxed) { return false; }
            let (block, rest) = remaining.split_at(remaining.floor_char_boundary(8192));
            if !block.is_ascii() && !block.chars().all(|c| c.is_ascii()
                || ('一'..='鿿').contains(&c) || c.to_lowercase().eq([c])) {
                simple = false;
                break;
            }
            remaining = rest;
        }
        *self.ascii_case_only.get_or_init(|| simple)
    }

    pub(crate) fn text_len(&self) -> Option<usize> {
        let Stored::Text(text) = &self.payload else { return None };
        Some(*self.text_len.get_or_init(|| text.chars().count()))
    }

    pub(crate) fn thumbnail(&self) -> Option<String> {
        // Serialize the expensive decode only for concurrent previews of the same record.
        let mut slot = self.thumbnail.lock().unwrap();
        if let Some(url) = slot.as_ref() { return Some(url.clone()); }
        let Payload::Image(image) = self.payload.load().ok()? else { return None };
        let url = commands::thumbnail(&image, THUMBNAIL_SIDE)?;
        drop(image);
        *slot = Some(url.clone());
        drop(slot);
        trim_thumbnails(&self.thumbnail);
        Some(url)
    }

    pub fn created_at_ms(&self) -> u64 {
        self.timestamp().map(|stamp| stamp / 1_000_000)
            .filter(|milliseconds| *milliseconds <= 8_640_000_000_000_000)
            .unwrap_or(0) as u64
    }

    fn timestamp(&self) -> Option<u128> {
        self.id.split_once('-')?.0.parse().ok()
    }
}

#[derive(Deserialize, Serialize)]
#[serde(untagged)]
enum Index {
    Legacy(Vec<String>),
    WithFavorites {
        records: Vec<String>,
        favorites: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pending_delete: Vec<String>,
    },
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Filter {
    #[default]
    All,
    Text,
    Image,
    File,
    Favorites,
}

impl Filter {
    fn matches(self, record: &Record) -> bool {
        matches!((self, &record.payload),
            (Self::All, _) | (Self::Text, Stored::Text(_))
            | (Self::Image, Stored::Image(_)) | (Self::File, Stored::Files(_)))
            || (matches!(self, Self::Favorites) && record.favorite)
    }

    pub fn clear_prompt(self) -> &'static str {
        match self {
            Self::All => "确定清空全部剪贴板历史吗？",
            Self::Text => "确定清空全部文本记录吗？",
            Self::Image => "确定清空全部图片记录吗？",
            Self::File => "确定清空全部文件记录吗？",
            Self::Favorites => "确定删除全部收藏记录吗？",
        }
    }
}

// The monitor initializes the store off the UI thread. Early clipboard operations
// wait for that same store, while ordinary launcher searches never wait for it.
#[derive(Default)]
pub struct History(OnceLock<Store>);

impl std::ops::Deref for History {
    type Target = Store;

    fn deref(&self) -> &Store {
        self.0.get_or_init(Store::load)
    }
}

impl History {
    pub(crate) fn ready(&self) -> Option<&Store> {
        self.0.get()
    }
}

pub struct Store {
    pending_delete: Mutex<Vec<String>>,
    retries: AtomicU32,
    compact_index: AtomicBool,
    records: Mutex<Vec<Record>>,
    writes: Mutex<()>,
    load_error: Option<String>,
    last_warning: Mutex<Option<Instant>>,
    retention_days: AtomicU32,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            pending_delete: Mutex::default(),
            retries: AtomicU32::new(0),
            compact_index: AtomicBool::new(false),
            records: Mutex::new(Vec::new()),
            writes: Mutex::new(()),
            load_error: None,
            last_warning: Mutex::new(None),
            retention_days: AtomicU32::new(DEFAULT_RETENTION_DAYS),
        }
    }
}

fn directory() -> std::io::Result<PathBuf> {
    Ok(platform::config_dir()?.join("clipboard"))
}

fn record_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.dat"))
}

fn read_bounded(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(std::io::Error::other("剪贴板记录超过体积上限"));
    }
    Ok(bytes)
}

fn valid_id(id: &str) -> bool {
    let Some((stamp, sequence)) = id.split_once('-') else { return false };
    stamp.parse::<u128>().is_ok() && sequence.parse::<u64>().is_ok()
}

fn read_optional(path: &Path, limit: u64) -> std::io::Result<Option<Vec<u8>>> {
    match read_bounded(path, limit) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn read_index(dir: &Path) -> std::io::Result<Index> {
    let index = match read_optional(&dir.join("index.json"), INDEX_BYTES)? {
        Some(bytes) => serde_json::from_slice(&bytes)?,
        None => Index::Legacy(Vec::new()),
    };
    let (ids, pending): (&[String], &[String]) = match &index {
        Index::Legacy(ids) => (ids, &[]),
        Index::WithFavorites { records, pending_delete, .. } => (records, pending_delete),
    };
    if pending.iter().any(|id| !valid_id(id) || ids.contains(id)) {
        return Err(std::io::Error::other("待清理记录与当前索引冲突"));
    }
    if !ids.is_empty() {
        return Ok(index);
    }
    // A successful clear leaves no record files. Never infer consent from an empty index.
    if dir.try_exists()? {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "dat")
                && path.file_stem().and_then(|s| s.to_str()).is_some_and(|id| valid_id(id) && !pending.iter().any(|p| p == id))
            {
                return Err(std::io::Error::other("存在历史文件但 index.json 缺失或为空"));
            }
        }
    }
    Ok(index)
}

fn timestamp() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos()
}

fn retention_cutoff(days: u32) -> u128 {
    timestamp().saturating_sub(Duration::from_secs(u64::from(days) * 86_400).as_nanos())
}

fn retained(record: &Record, cutoff: u128) -> bool {
    record.timestamp().is_some_and(|stamp| stamp >= cutoff)
}

fn read_record(dir: &Path, id: String) -> Option<Record> {
    if !valid_id(&id) {
        return None;
    }
    let payload = read_payload(&record_path(dir, &id))?;
    let stored = Stored::from_payload(dir, &id, &payload);
    Some(Record::stored(id, stored, false))
}

fn read_payload(path: &Path) -> Option<Payload> {
    let mut data = read_bounded(path, RECORD_BYTES).ok()?;
    let mut plain = account::transform(&mut data, false).ok()?;
    drop(data);
    let (tag, body) = plain.split_first()?;
    let payload = match *tag {
        b'T' => Payload::Text(std::str::from_utf8(body).ok()?.into()),
        b'F' => Payload::Files(serde_json::from_slice::<Vec<PathBuf>>(body).ok()?.into()),
        b'I' => {
            let width = u32::from_le_bytes(body.get(..4)?.try_into().ok()?) as usize;
            let height = u32::from_le_bytes(body.get(4..8)?.try_into().ok()?) as usize;
            let length = width.checked_mul(height)?.checked_mul(4)?;
            if length == 0 || length > BYTES || body.len() != 8 + length {
                return None;
            }
            // Reuse the decrypted buffer rather than allocating a second RGBA copy.
            plain.drain(..9);
            Payload::Image(Arc::new(arboard::ImageData {
                width,
                height,
                bytes: plain.into(),
            }))
        }
        _ => return None,
    };
    Some(payload)
}

fn write_record(dir: &Path, id: &str, payload: &Payload) -> Result<(), String> {
    let mut plain = Vec::new();
    match payload {
        Payload::Text(text) => {
            plain.push(b'T');
            plain.extend_from_slice(text.as_bytes());
        }
        Payload::Files(paths) => {
            plain.push(b'F');
            serde_json::to_writer(&mut plain, paths.as_ref()).map_err(|error| error.to_string())?;
        }
        Payload::Image(image) => {
            plain.push(b'I');
            plain.extend_from_slice(&(image.width as u32).to_le_bytes());
            plain.extend_from_slice(&(image.height as u32).to_le_bytes());
            plain.extend_from_slice(&image.bytes);
        }
    }
    if plain.len() > BYTES + 9 {
        plain.fill(0);
        return Err("剪贴板记录超过体积上限".into());
    }
    let encrypted = account::transform(&mut plain, true);
    plain.fill(0);
    platform::atomic_write(&record_path(dir, id), &encrypted?)
        .map_err(|error| format!("无法保存剪贴板记录：{error}"))
}

type Thumbnail = Mutex<Option<String>>;

fn trim_thumbnails(current: &Arc<Thumbnail>) {
    // Weak references let deletion and sleep release the encoded image immediately.
    static CACHE: Mutex<Vec<std::sync::Weak<Thumbnail>>> = Mutex::new(Vec::new());
    let mut cache = CACHE.lock().unwrap();
    let key = Arc::downgrade(current);
    cache.retain(|slot| slot.strong_count() > 0 && !slot.ptr_eq(&key));
    cache.push(key);
    let mut remaining = 4 * 1024 * 1024;
    for slot in cache.iter().rev().filter_map(std::sync::Weak::upgrade) {
        let mut data = slot.lock().unwrap();
        let size = data.as_ref().map_or(0, String::len);
        if size > remaining { *data = None; } else { remaining -= size; }
    }
}

impl Store {
    pub(crate) fn release_thumbnails(&self) {
        for record in self.records.lock().unwrap().iter_mut() {
            record.thumbnail = Arc::default();
        }
    }

    fn load() -> Self {
        match directory() {
            Ok(dir) => Self::load_from(&dir),
            Err(error) => Self::protected(error.to_string()),
        }
    }

    fn protected(reason: String) -> Self {
        Self {
            load_error: Some(format!("剪贴板历史已暂停写入和清理，请修复后重启 WTools：{reason}")),
            ..Self::default()
        }
    }

    pub(crate) fn writable(&self) -> Result<(), String> {
        match &self.load_error {
            Some(error) => Err(error.clone()),
            None => Ok(()),
        }
    }

    fn load_from(dir: &Path) -> Self {
        let retention_days = match read_optional(&dir.join(RETENTION_FILE), 64) {
            Ok(None) => DEFAULT_RETENTION_DAYS,
            Ok(Some(bytes)) => match serde_json::from_slice::<u32>(&bytes) {
                Ok(days @ 1..=MAX_RETENTION_DAYS) => days,
                _ => return Self::protected(format!("{RETENTION_FILE} 内容无效")),
            },
            Err(error) => return Self::protected(format!("{RETENTION_FILE}：{error}")),
        };
        let (ids, favorites, pending) = match read_index(dir) {
            Ok(Index::Legacy(records)) => (records, Vec::new(), Vec::new()),
            Ok(Index::WithFavorites { records, favorites, pending_delete }) => (records, favorites, pending_delete),
            Err(error) => return Self::protected(format!("index.json：{error}")),
        };
        if ids.len() > ITEMS || ids.iter().collect::<std::collections::HashSet<_>>().len() != ids.len() {
            return Self::protected("index.json 记录数量异常或重复".into());
        }
        let mut history = Self {
            pending_delete: Mutex::new(pending),
            retries: AtomicU32::new(3),
            retention_days: AtomicU32::new(retention_days),
            ..Self::default()
        };
        let mut remaining = BYTES;
        // Reuse one helper for small DPAPI reads. Join each pair in index order
        // and never run a large image decryption alongside another record.
        std::thread::scope(|scope| {
            let (jobs, input) = mpsc::sync_channel::<String>(0);
            let (output, results) = mpsc::sync_channel(1);
            if ids.len() >= 8 {
                scope.spawn(move || {
                    for id in input {
                        if output.send(read_record(dir, id)).is_err() { break; }
                    }
                });
            }
            let mut ids = ids.into_iter().peekable();
            let mut waiting = false;
            while waiting || ids.peek().is_some() {
                let item = if std::mem::take(&mut waiting) {
                    results.recv().unwrap_or_default()
                } else {
                    let id = ids.next().unwrap();
                    let small = |id: &str| valid_id(id) && fs::metadata(record_path(dir, id)).is_ok_and(|m| m.len() < 512 * 1024);
                    if ids.len() >= 7 && small(&id) && ids.peek().is_some_and(|id| small(id)) {
                        waiting = jobs.send(ids.next().unwrap()).is_ok();
                    }
                    read_record(dir, id)
                };
                let Some(mut record) = item else {
                    history.load_error = Some("部分剪贴板记录无法读取，已暂停写入和清理，请修复后重启 WTools".into());
                    continue;
                };
                let size = record.payload.storage_bytes();
                if size > remaining {
                    return Self::protected("剪贴板历史超过容量上限".into());
                }
                remaining -= size;
                record.favorite = favorites.contains(&record.id);
                history.records.get_mut().unwrap().push(record);
            }
            history
        })
    }

    pub fn snapshot(&self, filter: Filter) -> Vec<Record> {
        let cutoff = retention_cutoff(self.retention_days());
        self.records.lock().unwrap().iter()
            .filter(|record| retained(record, cutoff) && filter.matches(record))
            .cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.records.lock().unwrap().len()
    }

    pub fn contains(&self, id: &str) -> bool {
        let cutoff = retention_cutoff(self.retention_days());
        self.records.lock().unwrap().iter()
            .any(|record| record.id == id && retained(record, cutoff))
    }

    pub fn retention_days(&self) -> u32 {
        self.retention_days.load(Ordering::Relaxed)
    }

    pub fn set_retention_days(&self, days: u32) -> Result<(), String> {
        self.writable()?;
        if !(1..=MAX_RETENTION_DAYS).contains(&days) {
            return Err(format!("请输入 1 到 {MAX_RETENTION_DAYS} 天之间的整数"));
        }
        let _write = self.writes.lock().unwrap();
        if days == self.retention_days() {
            return Ok(());
        }
        let dir = directory().map_err(|error| error.to_string())?;
        fs::create_dir_all(&dir).map_err(|error| format!("无法创建剪贴板历史目录：{error}"))?;
        platform::atomic_write(&dir.join(RETENTION_FILE), days.to_string().as_bytes())
            .map_err(|error| format!("无法保存剪贴板保留天数：{error}"))?;
        self.retention_days.store(days, Ordering::Relaxed);
        Ok(())
    }

    fn save_index(dir: &Path, records: &[Record], pending: &[String]) -> Result<(), String> {
        let ids: Vec<_> = records.iter().map(|item| item.id.as_str()).collect();
        let favorites: Vec<_> = records.iter().filter(|item| item.favorite)
            .map(|item| item.id.clone()).collect();
        let index = if favorites.is_empty() && pending.is_empty() {
            serde_json::to_vec(&ids)
        } else {
            serde_json::to_vec(&Index::WithFavorites {
                records: ids.iter().map(|id| (*id).to_owned()).collect(),
                favorites,
                pending_delete: pending.to_vec(),
            })
        };
        let index = index.map_err(|error| error.to_string())?;
        if index.len() as u64 > INDEX_BYTES {
            return Err("剪贴板索引已满，请检查待删除文件是否被占用".into());
        }
        platform::atomic_write(&dir.join("index.json"), &index)
            .map_err(|error| format!("无法保存剪贴板历史：{error}"))
    }

    fn commit(&self, dir: &Path, records: Vec<Record>) -> Result<(), String> {
        self.writable()?;
        // Commit deletion intent together with the new index before removing any files.
        let ids: std::collections::HashSet<_> = records.iter().map(|item| &item.id).collect();
        let mut pending = self.pending_delete.lock().unwrap().clone();
        pending.extend(self.records.lock().unwrap().iter()
            .filter(|old| !ids.contains(&old.id)).map(|old| old.id.clone()));
        Self::save_index(dir, &records, &pending)?;
        self.compact_index.store(false, Ordering::Relaxed);
        let cleared = records.is_empty();
        *self.records.lock().unwrap() = records;
        *self.pending_delete.lock().unwrap() = pending;
        self.retries.store(3, Ordering::Relaxed);
        self.retry_deletions(dir);
        if cleared {
            // Avoid retaining deletion metadata after a clear.
            if let Err(error) = self.compact(dir) { eprintln!("{error}"); }
        }
        Ok(())
    }

    // Called with writes held. A failed deletion must never roll back a committed index.
    fn retry_deletions(&self, dir: &Path) {
        let mut pending = self.pending_delete.lock().unwrap();
        let count = pending.len();
        pending.retain(|id| {
            matches!(fs::remove_file(record_path(dir, id)), Err(e) if e.kind() != std::io::ErrorKind::NotFound)
        });
        if pending.len() != count {
            // The next ordinary commit already writes the latest pending list.
            // Otherwise fold completed deletions into one maintenance write.
            self.compact_index.store(true, Ordering::Relaxed);
        }
    }

    fn compact(&self, dir: &Path) -> Result<(), String> {
        if self.compact_index.load(Ordering::Relaxed) {
            let records = self.records.lock().unwrap().clone();
            let pending = self.pending_delete.lock().unwrap().clone();
            Self::save_index(dir, &records, &pending)?;
            self.compact_index.store(false, Ordering::Relaxed);
        }
        Ok(())
    }

    pub(crate) fn cleanup_status(&self) -> Result<(), String> {
        let count = self.pending_delete.lock().unwrap().len();
        if count == 0 { return Ok(()); }
        Err(format!("历史列表已更新，仍有 {count} 个文件待清理，请检查文件占用或访问权限。"))
    }

    fn should_warn(&self, now: Instant) -> bool {
        let mut last = self.last_warning.lock().unwrap();
        if last.is_some_and(|time| now.duration_since(time) < Duration::from_secs(60)) {
            return false;
        }
        *last = Some(now);
        true
    }

    fn notify(&self, app: &AppHandle, result: Result<bool, String>) {
        let result = match result {
            Ok(true) => {
                let _ = app.emit("clipboard-history-changed", ());
                self.cleanup_status()
            }
            Ok(false) => return,
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            if self.load_error.is_none() && self.should_warn(Instant::now()) {
                let _ = app.emit_to("main", "clipboard-history-error", error);
            }
        }
    }

    pub fn capture(&self, app: &AppHandle, payload: Payload) {
        self.notify(app, self.record(payload));
    }

    fn record(&self, payload: Payload) -> Result<bool, String> {
        self.writable()?;
        if payload.storage_bytes() > BYTES { return Ok(false); }
        let dir = directory().map_err(|error| error.to_string())?;
        let _write = self.writes.lock().unwrap();
        let id = format!("{}-{}", timestamp(), SEQUENCE.fetch_add(1, Ordering::Relaxed));
        let stored = Stored::from_payload(&dir, &id, &payload);
        let mut records = self.snapshot(Filter::All);
        let existing = records.iter().position(|item| item.payload.same(&stored));
        if existing == Some(0) { return Ok(false); }
        fs::create_dir_all(&dir).map_err(|error| format!("无法创建剪贴板历史目录：{error}"))?;
        let favorite = existing.is_some_and(|index| records.remove(index).favorite);
        let item = Record::stored(id, stored, favorite);
        let mut remaining = BYTES - item.payload.storage_bytes();
        records.truncate(ITEMS - 1);
        records.retain(|old| {
            let size = old.payload.storage_bytes();
            if size > remaining { return false; }
            remaining -= size;
            true
        });
        write_record(&dir, &item.id, &payload)?;
        let written = record_path(&dir, &item.id);
        records.insert(0, item);
        if let Err(error) = self.commit(&dir, records) {
            let _ = fs::remove_file(written);
            return Err(error);
        }
        Ok(true)
    }

    pub fn remove(&self, ids: &[String]) -> Result<(), String> {
        let dir = directory().map_err(|error| error.to_string())?;
        self.remove_matching(&dir, |record| ids.contains(&record.id), false).map(|_| ())
    }

    pub fn set_favorite(&self, ids: &[String], favorite: bool) -> Result<(), String> {
        self.writable()?;
        let _write = self.writes.lock().unwrap();
        let mut records = self.snapshot(Filter::All);
        for record in &mut records {
            if ids.contains(&record.id) {
                record.favorite = favorite;
            }
        }
        let dir = directory().map_err(|error| error.to_string())?;
        self.commit(&dir, records)
    }

    pub fn clear(&self, filter: Filter) -> Result<(), String> {
        let dir = directory().map_err(|error| error.to_string())?;
        self.remove_matching(&dir, |record| filter.matches(record), matches!(filter, Filter::All))
            .map(|_| ())
    }

    fn prune_expired(&self, dir: &Path) -> Result<bool, String> {
        if self.remove_matching(dir, |_| false, false)? {
            return Ok(true);
        }
        let _write = self.writes.lock().unwrap();
        if self.retries.load(Ordering::Relaxed) > 0 && !self.pending_delete.lock().unwrap().is_empty() {
            self.retries.fetch_sub(1, Ordering::Relaxed);
            self.retry_deletions(dir);
            self.compact(dir)?;
            self.cleanup_status()?;
        } else {
            self.compact(dir)?;
        }
        Ok(false)
    }

    fn remove_matching(&self, dir: &Path, matches: impl Fn(&Record) -> bool, clear_all: bool) -> Result<bool, String> {
        self.writable()?;
        let _write = self.writes.lock().unwrap();
        let cutoff = retention_cutoff(self.retention_days());
        let mut records = self.records.lock().unwrap().clone();
        let previous_count = records.len();
        records.retain(|record| retained(record, cutoff) && !matches(record));
        let changed = previous_count != records.len();
        if changed || (clear_all && dir.is_dir()) {
            self.commit(dir, records)?;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_notifications_coalesce_and_disconnect_on_destroy() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, HWND_MESSAGE, SendMessageW,
        };
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        let hwnd = unsafe {
            CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, HWND_MESSAGE,
                std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null())
        };
        assert!(!hwnd.is_null());
        let rx = subscribe(hwnd).unwrap();
        // Exercise the native window callback without modifying the user's clipboard.
        for _ in 0..3 { unsafe { SendMessageW(hwnd, WM_CLIPBOARDUPDATE, 0, 0); } }
        assert_eq!(rx.try_recv(), Ok(()));
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Empty));
        unsafe { DestroyWindow(hwnd); }
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn image_history_reloads_verified_pixels_and_retries_missing_previews() {
        let dir = std::env::temp_dir().join(format!("wtools-image-{}-{}", std::process::id(), timestamp()));
        fs::create_dir(&dir).unwrap();
        let id = format!("{}-0", timestamp());
        let image = |value| Payload::Image(Arc::new(arboard::ImageData {
            width: 2, height: 2, bytes: vec![value; 16].into(),
        }));
        write_record(&dir, &id, &image(41)).unwrap();
        let record = read_record(&dir, id.clone()).unwrap();
        assert_eq!(record.payload.storage_bytes(), 16);
        assert!(record.payload.same(&Stored::from_payload(&dir, &id, &image(41))));
        fs::remove_file(record_path(&dir, &id)).unwrap();
        assert!(record.thumbnail().is_none());
        assert!(record.payload.load().is_err());
        write_record(&dir, &id, &image(42)).unwrap();
        assert!(record.payload.load().is_err());
        write_record(&dir, &id, &image(41)).unwrap();
        assert!(record.thumbnail().unwrap().starts_with("data:image/png"));
        let Payload::Image(loaded) = record.payload.load().unwrap() else { panic!() };
        assert_eq!(loaded.bytes.as_ref(), &[41; 16]);
        fs::remove_file(record_path(&dir, &id)).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn eviction_compaction_is_folded_into_the_next_commit() {
        let dir = std::env::temp_dir().join(format!("wtools-evict-{}-{}", std::process::id(), timestamp()));
        fs::create_dir(&dir).unwrap();
        let store = Store::default();
        let mut records = Vec::new();
        for i in 0..2 {
            let id = format!("{}-{i}", timestamp());
            let payload = Payload::Text(format!("test{i}").into());
            write_record(&dir, &id, &payload).unwrap();
            records.push(Record::new(id, payload, false));
        }
        store.commit(&dir, records.clone()).unwrap();
        let removed = records.pop().unwrap();
        store.commit(&dir, records.clone()).unwrap();
        assert!(!record_path(&dir, &removed.id).exists());
        assert!(matches!(read_index(&dir).unwrap(), Index::WithFavorites { pending_delete, .. }
            if pending_delete == [removed.id]));
        let restored = Store::load_from(&dir);
        restored.prune_expired(&dir).unwrap();
        assert_eq!(restored.len(), 1);
        assert!(matches!(read_index(&dir).unwrap(), Index::Legacy(_)));
        store.commit(&dir, records).unwrap();
        assert!(!store.compact_index.load(Ordering::Relaxed));
        store.commit(&dir, Vec::new()).unwrap();
        fs::remove_file(dir.join("index.json")).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn locked_record_is_retried_after_restart_without_touching_unknown_files() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("wtools-locked-{}-{}", std::process::id(), timestamp()));
        fs::create_dir(&dir).unwrap();
        let id = format!("{}-0", timestamp());
        let record = Record::new(id.clone(), Payload::Text("locked".into()), false);
        write_record(&dir, &record.id, &record.payload.load().unwrap()).unwrap();
        let store = Store::default();
        store.commit(&dir, vec![record]).unwrap();
        let path = record_path(&dir, &id);
        let lock = File::options().read(true).share_mode(1).open(&path).unwrap();
        store.remove_matching(&dir, |_| true, true).unwrap();
        assert!(store.cleanup_status().is_err());
        let restored = Store::load_from(&dir);
        restored.writable().unwrap();
        assert_eq!(restored.len(), 0);
        assert!(restored.prune_expired(&dir).is_err());
        drop(lock);
        let unknown = record_path(&dir, "2-0");
        fs::write(&unknown, b"unrelated").unwrap();
        restored.prune_expired(&dir).unwrap();
        restored.cleanup_status().unwrap();
        assert!(!path.exists());
        assert_eq!(fs::read(dir.join("index.json")).unwrap(), b"[]");
        assert!(Store::load_from(&dir).writable().is_err());
        fs::remove_file(unknown).unwrap();
        Store::load_from(&dir).writable().unwrap();
        fs::remove_file(dir.join("index.json")).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn idle_cleanup_drops_thumbnails_but_keeps_existing_snapshots_valid() {
        let history = History::default();
        assert!(history.ready().is_none());
        let store = Store::default();
        let record = Record::new("1-0".into(), Payload::Text("test".into()), false);
        *record.thumbnail.lock().unwrap() = Some("cached".into());
        store.records.lock().unwrap().push(record.clone());
        assert!(history.0.set(store).is_ok());
        history.release_thumbnails();
        assert!(history.records.lock().unwrap()[0].thumbnail.lock().unwrap().is_none());
        assert_eq!(record.thumbnail.lock().unwrap().as_deref(), Some("cached"));
    }

    #[test]
    fn limits_background_warnings() {
        let history = Store::default();
        let now = Instant::now();
        assert!(history.should_warn(now));
        assert!(!history.should_warn(now + Duration::from_secs(59)));
        assert!(history.should_warn(now + Duration::from_secs(60)));
    }

    #[test]
    fn partial_load_preserves_readable_records_until_repair() {
        let dir = std::env::temp_dir().join(format!("wtools-repair-{}-{}", std::process::id(), timestamp()));
        fs::create_dir(&dir).unwrap();
        let id = format!("{}-0", timestamp());
        let good = Record::new(id.clone(), Payload::Text("test".into()), true);
        write_record(&dir, &good.id, &good.payload.load().unwrap()).unwrap();
        let index = dir.join("index.json");
        let bytes = serde_json::to_vec(&Index::WithFavorites {
            records: vec![id.clone(), "1-0".into()],
            favorites: vec![id.clone()],
            pending_delete: Vec::new(),
        }).unwrap();
        fs::write(&index, &bytes).unwrap();
        let partial = Store::load_from(&dir);
        assert_eq!(partial.snapshot(Filter::Favorites)[0].id, id);
        assert!(partial.remove_matching(&dir, |_| true, true).is_err());
        assert_eq!(fs::read(&index).unwrap(), bytes);

        let expired = Record::new("1-0".into(), Payload::Text("expired".into()), false);
        write_record(&dir, &expired.id, &expired.payload.load().unwrap()).unwrap();
        let restored = Store::load_from(&dir);
        assert!(restored.prune_expired(&dir).unwrap());
        assert!(!record_path(&dir, "1-0").exists());
        assert_eq!(Store::load_from(&dir).snapshot(Filter::Favorites)[0].id, id);
        let orphan = record_path(&dir, "2-0");
        fs::write(&orphan, b"not in index").unwrap();
        assert!(restored.remove_matching(&dir, |_| true, true).unwrap());
        assert!(!record_path(&dir, &id).exists());
        assert_eq!(fs::read(&orphan).unwrap(), b"not in index");
        fs::remove_file(orphan).unwrap();
        Store::load_from(&dir).writable().unwrap();
        fs::remove_file(index).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn incomplete_history_never_replaces_or_prunes_files() {
        let dir = std::env::temp_dir().join(format!("wtools-history-{}-{}", std::process::id(), timestamp()));
        fs::create_dir(&dir).unwrap();
        let empty = Store::load_from(&dir);
        empty.writable().unwrap();
        assert_eq!(empty.retention_days(), DEFAULT_RETENTION_DAYS);
        let data = record_path(&dir, "1-0");
        fs::write(&data, b"unreadable").unwrap();
        let index = dir.join("index.json");
        for bytes in [None, Some("{"), Some("[]"), Some(r#"{"records":[],"favorites":[]}"#), Some(r#"["1-0"]"#), Some(r#"["2-0"]"#)] {
            if let Some(content) = bytes { fs::write(&index, content).unwrap(); }
            let history = Store::load_from(&dir);
            assert!(history.prune_expired(&dir).is_err());
            assert!(history.commit(&dir, Vec::new()).is_err());
            assert_eq!(fs::read_to_string(&index).ok().as_deref(), bytes);
            assert_eq!(fs::read(&data).unwrap(), b"unreadable");
        }
        fs::remove_file(data).unwrap();
        fs::write(&index, "[]").unwrap();
        let config = dir.join(RETENTION_FILE);
        for value in ["", "0", "3651", "invalid"] {
            fs::write(&config, value).unwrap();
            assert!(Store::load_from(&dir).prune_expired(&dir).is_err());
        }
        fs::write(&config, "365").unwrap();
        let restored = Store::load_from(&dir);
        assert_eq!(restored.retention_days(), 365);
        assert!(!restored.prune_expired(&dir).unwrap());
        fs::remove_file(config).unwrap();
        fs::remove_file(index).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}

pub fn excluded() -> bool {
    let name: Vec<u16> = "ExcludeClipboardContentFromMonitorProcessing".encode_utf16().chain([0]).collect();
    let format = unsafe { RegisterClipboardFormatW(name.as_ptr()) };
    format != 0 && (unsafe { IsClipboardFormatAvailable(format) }) != 0
}

pub fn shortcut_sequence() -> Option<u32> {
    let sequence = unsafe { GetClipboardSequenceNumber() };
    (sequence != 0 && !platform::selection_clipboard_busy() && !excluded()).then_some(sequence)
}

pub fn read_for_shortcut(sequence: u32) -> Option<Payload> {
    if unsafe { GetClipboardSequenceNumber() } != sequence || platform::selection_clipboard_busy() || excluded() {
        return None;
    }
    let payload = Payload::read().ok()?;
    (unsafe { GetClipboardSequenceNumber() } == sequence && !platform::selection_clipboard_busy() && !excluded())
        .then_some(payload)
}

// Run on the main window's UI thread. The subclass owns the sender until destruction.
unsafe extern "system" fn clipboard_proc(
    hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, subclass: usize, data: usize,
) -> LRESULT {
    let sender = data as *mut mpsc::SyncSender<()>;
    if message == WM_CLIPBOARDUPDATE {
        // A single queued wakeup covers a burst. Never open the clipboard on this thread.
        let _ = unsafe { &*sender }.try_send(());
    } else if message == WM_NCDESTROY {
        unsafe {
            RemoveClipboardFormatListener(hwnd);
            RemoveWindowSubclass(hwnd, Some(clipboard_proc), subclass);
            drop(Box::from_raw(sender));
        }
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

fn subscribe(hwnd: HWND) -> Option<mpsc::Receiver<()>> {
    let (tx, rx) = mpsc::sync_channel::<()>(1);
    unsafe {
        if AddClipboardFormatListener(hwnd) == 0 { return None; }
        let data = Box::into_raw(Box::new(tx));
        if SetWindowSubclass(hwnd, Some(clipboard_proc), 1, data as usize) == 0 {
            RemoveClipboardFormatListener(hwnd);
            drop(Box::from_raw(data));
            return None;
        }
    }
    Some(rx)
}

pub fn start(window: &tauri::WebviewWindow) {
    let app = window.app_handle().clone();
    let mut observed = unsafe { GetClipboardSequenceNumber() };
    let updates = window.hwnd().ok().and_then(|hwnd| subscribe(hwnd.0));
    let idle = if updates.is_some() { Duration::from_secs(30) } else { Duration::from_millis(500) };
    crate::app::supervise("剪贴板监听", move || {
        let history = app.state::<History>();
        let history: &Store = &history;
        let mut next_cleanup = Instant::now();
        let mut delay = Duration::ZERO;
        let mut retries = 0;
        let mut retry_sequence = observed;
        loop {
            let timeout = delay.min(next_cleanup.saturating_duration_since(Instant::now()));
            if let Some(rx) = &updates {
                if matches!(rx.recv_timeout(timeout), Err(mpsc::RecvTimeoutError::Disconnected)) {
                    break;
                }
            } else {
                std::thread::sleep(timeout);
            }
            if app.get_webview_window("main").is_none() { break; }
            if Instant::now() >= next_cleanup {
                next_cleanup = Instant::now() + CLEANUP_INTERVAL;
                crate::clipboard::commands::clean_drag_images();
                let result = directory().map_err(|error| error.to_string())
                    .and_then(|dir| history.prune_expired(&dir));
                history.notify(&app, result);
            }
            delay = idle;
            let sequence = unsafe { GetClipboardSequenceNumber() };
            if sequence == observed { continue; }
            if sequence != retry_sequence {
                retries = 0;
                retry_sequence = sequence;
            }
            if platform::selection_clipboard_busy() {
                delay = Duration::from_millis(100);
                continue;
            }
            if platform::restored_clipboard_sequence(sequence) || excluded() {
                observed = sequence;
                retries = 0;
                continue;
            }
            let payload = Payload::read();
            if unsafe { GetClipboardSequenceNumber() } != sequence {
                delay = Duration::from_millis(30);
                retries = 0;
                continue;
            }
            // Producers may still hold the clipboard when Windows sends the notification.
            if payload.is_err() && retries < 3 {
                retries += 1;
                delay = Duration::from_millis(50 * retries);
                continue;
            }
            observed = sequence;
            retries = 0;
            if let Ok(payload) = payload {
                if !excluded() { history.capture(&app, payload); }
            }
        }
    });
}
