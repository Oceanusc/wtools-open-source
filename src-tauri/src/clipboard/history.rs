use crate::{sync::account, launcher::catalog::Payload, clipboard::commands, platform};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::{atomic::{AtomicU32, AtomicU64, Ordering}, Arc, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager};
use windows_sys::Win32::System::DataExchange::{
    GetClipboardSequenceNumber, IsClipboardFormatAvailable, RegisterClipboardFormatW,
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
pub struct Record {
    pub id: String,
    pub payload: Payload,
    pub favorite: bool,
    // Snapshots share the thumbnail with the original record.
    thumbnail: Arc<OnceLock<Option<String>>>,
}

impl Record {
    pub(crate) fn new(id: String, payload: Payload, favorite: bool) -> Self {
        Self { id, payload, favorite, thumbnail: Arc::default() }
    }

    pub(crate) fn thumbnail(&self) -> Option<&str> {
        let Payload::Image(image) = &self.payload else { return None };
        self.thumbnail
            .get_or_init(|| commands::thumbnail(image, THUMBNAIL_SIDE))
            .as_deref()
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
    WithFavorites { records: Vec<String>, favorites: Vec<String> },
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
            (Self::All, _) | (Self::Text, Payload::Text(_))
            | (Self::Image, Payload::Image(_)) | (Self::File, Payload::Files(_)))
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

pub struct History {
    records: Mutex<Vec<Record>>,
    writes: Mutex<()>,
    retention_days: AtomicU32,
}

impl Default for History {
    fn default() -> Self {
        Self {
            records: Mutex::new(Vec::new()),
            writes: Mutex::new(()),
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

fn read_index(dir: &Path) -> Option<Index> {
    let bytes = read_bounded(&dir.join("index.json"), INDEX_BYTES).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn remove_unindexed_records(dir: &Path, ids: &[&str]) {
    if let Ok(files) = fs::read_dir(dir) {
        for file in files.flatten() {
            let path = file.path();
            if path.extension().is_some_and(|ext| ext == "dat")
                && path.file_stem().and_then(|stem| stem.to_str())
                    .is_some_and(|id| valid_id(id) && !ids.contains(&id))
            {
                let _ = fs::remove_file(path);
            }
        }
    }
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
    let mut data = read_bounded(&record_path(dir, &id), RECORD_BYTES).ok()?;
    let plain = account::transform(&mut data, false).ok()?;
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
            Payload::Image(Arc::new(arboard::ImageData {
                width,
                height,
                bytes: body[8..].to_vec().into(),
            }))
        }
        _ => return None,
    };
    Some(Record::new(id, payload, false))
}

fn write_record(dir: &Path, record: &Record) -> Result<(), String> {
    let mut plain = Vec::new();
    match &record.payload {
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
    platform::atomic_write(&record_path(dir, &record.id), &encrypted?)
        .map_err(|error| format!("无法保存剪贴板记录：{error}"))
}

impl History {
    pub fn load() -> Self {
        let Ok(dir) = directory() else { return Self::default() };
        Self::load_from(&dir)
    }

    fn load_from(dir: &Path) -> Self {
        let retention_days = read_bounded(&dir.join(RETENTION_FILE), 64).ok()
            .and_then(|bytes| serde_json::from_slice::<u32>(&bytes).ok())
            .filter(|days| (1..=MAX_RETENTION_DAYS).contains(days))
            .unwrap_or(DEFAULT_RETENTION_DAYS);
        let (records, favorites) = match read_index(dir) {
            Some(Index::Legacy(records)) => (records, Vec::new()),
            Some(Index::WithFavorites { records, favorites }) => (records, favorites),
            None => (Vec::new(), Vec::new()),
        };
        let mut bytes = 0usize;
        let records = records.into_iter().take(ITEMS)
            .filter_map(|id| read_record(dir, id))
            .map(|mut record| {
                record.favorite = favorites.contains(&record.id);
                record
            })
            .take_while(|item| {
                bytes = bytes.saturating_add(item.payload.storage_bytes());
                bytes <= BYTES
            }).collect();
        Self {
            records: Mutex::new(records),
            writes: Mutex::new(()),
            retention_days: AtomicU32::new(retention_days),
        }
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

    fn commit(&self, dir: &Path, records: Vec<Record>) -> Result<(), String> {
        let ids: Vec<_> = records.iter().map(|item| item.id.as_str()).collect();
        let favorites: Vec<_> = records.iter().filter(|item| item.favorite)
            .map(|item| item.id.clone()).collect();
        let index = if favorites.is_empty() {
            serde_json::to_vec(&ids)
        } else {
            serde_json::to_vec(&Index::WithFavorites {
                records: ids.iter().map(|id| (*id).to_owned()).collect(),
                favorites,
            })
        };
        let index = index.map_err(|error| error.to_string())?;
        platform::atomic_write(&dir.join("index.json"), &index)
            .map_err(|error| format!("无法保存剪贴板历史：{error}"))?;
        remove_unindexed_records(dir, &ids);
        *self.records.lock().unwrap() = records;
        Ok(())
    }

    pub fn record(&self, payload: Payload) -> Result<bool, String> {
        let _write = self.writes.lock().unwrap();
        let mut records = self.snapshot(Filter::All);
        let existing = records.iter().position(|item| item.payload.same(&payload));
        if existing == Some(0) || payload.storage_bytes() > BYTES {
            return Ok(false);
        }
        let dir = directory().map_err(|error| error.to_string())?;
        fs::create_dir_all(&dir).map_err(|error| format!("无法创建剪贴板历史目录：{error}"))?;
        let favorite = existing.is_some_and(|index| records.remove(index).favorite);
        let stamp = timestamp();
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let item = Record::new(format!("{stamp}-{sequence}"), payload, favorite);
        let mut remaining = BYTES - item.payload.storage_bytes();
        records.truncate(ITEMS - 1);
        records.retain(|old| {
            let size = old.payload.storage_bytes();
            if size > remaining { return false; }
            remaining -= size;
            true
        });
        write_record(&dir, &item)?;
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
        // Keep files referenced on disk even if their contents could not be loaded.
        if let Some(Index::Legacy(records) | Index::WithFavorites { records, .. }) = read_index(dir) {
            let ids: Vec<_> = records.iter().map(String::as_str).collect();
            remove_unindexed_records(dir, &ids);
        }
        Ok(false)
    }

    fn remove_matching(&self, dir: &Path, matches: impl Fn(&Record) -> bool, clear_all: bool) -> Result<bool, String> {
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

pub fn start(app: AppHandle) {
    let mut observed = unsafe { GetClipboardSequenceNumber() };
    let mut next_cleanup = Instant::now();
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(500));
        if app.get_webview_window("main").is_none() {
            break;
        }
        let history = app.state::<History>();
        if Instant::now() >= next_cleanup {
            next_cleanup = Instant::now() + CLEANUP_INTERVAL;
            crate::clipboard::commands::clean_drag_images();
            if directory().ok().is_some_and(|dir| history.prune_expired(&dir).unwrap_or(false)) {
                let _ = app.emit("clipboard-history-changed", ());
            }
        }
        let sequence = unsafe { GetClipboardSequenceNumber() };
        if sequence == observed {
            continue;
        }
        if platform::selection_clipboard_busy() {
            continue;
        }
        if platform::restored_clipboard_sequence(sequence) {
            observed = sequence;
            continue;
        }
        let payload = (!excluded()).then(Payload::read).and_then(Result::ok);
        if unsafe { GetClipboardSequenceNumber() } != sequence {
            continue;
        }
        observed = sequence;
        if let Some(payload) = payload {
            if history.record(payload).unwrap_or(false) {
                let _ = app.emit("clipboard-history-changed", ());
            }
        }
    });
}
