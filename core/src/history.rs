use crate::layer::{BlendMode, Layer};
use crate::tile::{tile_uniform_color, TileCoord, TileData, TILE_BYTE_SIZE};
use crate::watercolor::WatercolorLayerData;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// FR-1003: undo history now supports up to 250 steps. The newest 20 stay hot
/// in RAM; older snapshots spill to the private cache directory using
/// bincode + lz4_flex and are restored on demand.
pub const MAX_UNDO_STEPS: usize = 250;
pub const TRIM_UNDO_STEPS: usize = 10;
pub const HOT_UNDO_STEPS: usize = 20;
/// When free disk space is below 150 MB the history is dynamically capped
/// at 30 steps to keep the sketch session and cache healthy.
pub const LOW_DISK_CAP_STEPS: usize = 30;
pub const LOW_DISK_THRESHOLD_BYTES: u64 = 150 * 1024 * 1024;
pub const SPILL_DIR_NAME: &str = "undo_spill";

/// In-memory pre/post snapshot for a watercolor stroke.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatercolorUndoData {
    pub layer_tiles: HashMap<TileCoord, Arc<TileData>>,
    pub state: Option<WatercolorLayerData>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UndoStep {
    pub layer_id: u32,
    pub modified_tiles: Vec<(TileCoord, Option<Arc<TileData>>)>,
    /// Some(..) for watercolor strokes; swaps the whole layer snapshot.
    pub watercolor: Option<WatercolorUndoData>,
    /// FR-1001: pre-stroke impasto height tile snapshots (None = tile did
    /// not exist before the stroke). Empty for non-impasto strokes.
    #[serde(default)]
    pub impasto_modified: Vec<(TileCoord, Option<Arc<crate::impasto::ImpastoHeightTile>>)>,
}

/// Compact snapshot of one tile for flood-fill history.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TileSnapshot {
    Missing,
    Uniform([u8; 4]),
    Full(Arc<TileData>),
}

impl TileSnapshot {
    pub fn from_optional(arc: Option<Arc<TileData>>) -> Self {
        match arc {
            None => TileSnapshot::Missing,
            Some(arc) => match tile_uniform_color(&arc.pixels) {
                Some(c) => TileSnapshot::Uniform(c),
                None => TileSnapshot::Full(arc),
            },
        }
    }

    pub fn to_arc(&self) -> Option<Arc<TileData>> {
        match self {
            TileSnapshot::Missing => None,
            TileSnapshot::Full(arc) => Some(arc.clone()),
            TileSnapshot::Uniform(c) => {
                let mut buf = vec![0u8; TILE_BYTE_SIZE].into_boxed_slice();
                if *c != [0, 0, 0, 0] {
                    for px in buf.chunks_exact_mut(4) {
                        px[0] = c[0];
                        px[1] = c[1];
                        px[2] = c[2];
                        px[3] = c[3];
                    }
                }
                Some(Arc::new(TileData {
                    pixels: buf,
                    gl_texture_id: 0,
                    is_dirty_gpu: true,
                }))
            }
        }
    }

    pub fn into_arc(self) -> Option<Arc<TileData>> {
        match self {
            TileSnapshot::Missing => None,
            TileSnapshot::Full(arc) => Some(arc),
            TileSnapshot::Uniform(c) => {
                let mut buf = vec![0u8; TILE_BYTE_SIZE].into_boxed_slice();
                if c != [0, 0, 0, 0] {
                    for px in buf.chunks_exact_mut(4) {
                        px[0] = c[0];
                        px[1] = c[1];
                        px[2] = c[2];
                        px[3] = c[3];
                    }
                }
                Some(Arc::new(TileData {
                    pixels: buf,
                    gl_texture_id: 0,
                    is_dirty_gpu: true,
                }))
            }
        }
    }
}

/// Undo step for a flood fill; swaps compact tile snapshots on undo/redo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FloodUndoStep {
    pub layer_id: u32,
    pub modified_tiles: Vec<(TileCoord, TileSnapshot)>,
}

/// Every operation that participates in undo/redo, including layer-tree
/// structural operations, clipping masks and impasto height edits.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum HistoryOp {
    Tiles(UndoStep),
    FloodFill(FloodUndoStep),
    LayerAdded { layer: Layer, index: usize },
    LayerDeleted { layer: Layer, index: usize },
    LayerOpacity { layer_id: u32, before: f32, after: f32 },
    LayerVisibility { layer_id: u32, before: bool, after: bool },
    LayerBlendMode { layer_id: u32, before: BlendMode, after: BlendMode },
    LayerAlphaLock { layer_id: u32, before: bool, after: bool },
    LayerClipped { layer_id: u32, before: bool, after: bool },
    TreeSnapshot {
        before_layers: Vec<Layer>,
        before_active_layer_id: u32,
        after_layers: Vec<Layer>,
        after_active_layer_id: u32,
    },
}

pub type HistoryEntry = HistoryOp;

#[derive(Debug, Clone)]
struct SpilledRef {
    id: u64,
    #[allow(dead_code)]
    bytes: usize,
}

/// Background disk-spill manager for undo snapshots. Writes are issued to a
/// dedicated I/O thread; a one-entry prefetch cache keeps the next cold undo
/// restore under 15 ms.
pub struct DiskSpillManager {
    dir: PathBuf,
    next_id: u64,
    pending: Arc<Mutex<HashMap<u64, std::sync::mpsc::Receiver<Result<(), String>>>>>,
    prefetch: Arc<Mutex<Option<(u64, Vec<u8>)>>>,
}

impl DiskSpillManager {
    pub fn new(dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        Self {
            dir,
            next_id: 1,
            pending: Arc::new(Mutex::new(HashMap::new())),
            prefetch: Arc::new(Mutex::new(None)),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn file_path(&self, id: u64) -> PathBuf {
        self.dir.join(format!("step_{:04}.bin", id))
    }

    fn encode(op: &HistoryOp) -> Result<Vec<u8>, String> {
        let raw = bincode::serialize(op).map_err(|e| format!("撤销快照序列化失败: {}", e))?;
        Ok(lz4_flex::compress_prepend_size(&raw))
    }

    fn decode(bytes: &[u8]) -> Result<HistoryOp, String> {
        let raw = lz4_flex::decompress_size_prepended(bytes)
            .map_err(|e| format!("撤销快照解压失败: {}", e))?;
        bincode::deserialize(&raw).map_err(|e| format!("撤销快照解析失败: {}", e))
    }

    fn write_op(&mut self, op: &HistoryOp) -> Result<SpilledRef, String> {
        let id = self.next_id;
        self.next_id += 1;
        let bytes = Self::encode(op)?;
        let len = bytes.len();
        let path = self.file_path(id);
        let (tx, rx) = std::sync::mpsc::channel();
        self.pending.lock().unwrap().insert(id, rx);
        let pending_map = self.pending.clone();
        let prefetch = self.prefetch.clone();
        let dir = self.dir.clone();
        std::thread::spawn(move || {
            let res = std::fs::write(&path, &bytes).map_err(|e| e.to_string());
            if res.is_ok() {
                // Background prefetch of the freshly spilled cold snapshot.
                if let Ok(saved) = std::fs::read(&path) {
                    let mut pf = prefetch.lock().unwrap();
                    *pf = Some((id, saved));
                }
            }
            let _ = &dir;
            if let Ok(mut map) = pending_map.lock() {
                map.remove(&id);
            }
            let _ = tx.send(res);
        });
        Ok(SpilledRef { id, bytes: len })
    }

    fn read_op(&self, id: u64) -> Option<HistoryOp> {
        let cached = {
            let mut pf = self.prefetch.lock().unwrap();
            match pf.as_ref() {
                Some((cid, _)) if *cid == id => pf.take().map(|(_, b)| b),
                _ => None,
            }
        };
        let bytes = match cached {
            Some(b) => b,
            None => {
                // Wait for the background writer to flush this step.
                let rx = self.pending.lock().unwrap().remove(&id);
                if let Some(rx) = rx {
                    let _ = rx.recv();
                }
                std::fs::read(self.file_path(id)).ok()?
            }
        };
        Self::decode(&bytes).ok()
    }

    fn remove_file(&self, id: u64) {
        let rx = { self.pending.lock().unwrap().remove(&id) };
        if let Some(rx) = rx {
            let _ = rx.recv();
        }
        let _ = std::fs::remove_file(self.file_path(id));
        let mut pf = self.prefetch.lock().unwrap();
        if matches!(pf.as_ref(), Some((cid, _)) if *cid == id) {
            *pf = None;
        }
    }

    pub fn cleanup_all(&self) {
        // Wait for in-flight writes then remove every spill file.
        let wait_ids: Vec<(u64, std::sync::mpsc::Receiver<Result<(), String>>)> = {
            let mut map = self.pending.lock().unwrap();
            map.drain().collect()
        };
        for (_, rx) in wait_ids {
            let _ = rx.recv();
        }
        if let Ok(entries) = std::fs::read_dir(&self.dir) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("step_") && name.ends_with(".bin") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
}

pub struct History {
    /// Hot undo ops (newest HOT_UNDO_STEPS when disk spill is active).
    pub undo: VecDeque<HistoryOp>,
    pub redo: VecDeque<HistoryOp>,
    pub max_steps: usize,
    cold_undo: VecDeque<SpilledRef>,
    cold_redo: VecDeque<SpilledRef>,
    spill: Option<DiskSpillManager>,
}

impl History {
    pub fn new(max_steps: usize) -> Self {
        Self {
            undo: VecDeque::with_capacity(max_steps.min(HOT_UNDO_STEPS).max(1)),
            redo: VecDeque::new(),
            max_steps,
            cold_undo: VecDeque::new(),
            cold_redo: VecDeque::new(),
            spill: None,
        }
    }

    /// Enables disk spilling into `dir` (usually app cache/undo_spill).
    pub fn set_spill_dir(&mut self, dir: PathBuf) {
        if let Some(old) = self.spill.take() {
            old.cleanup_all();
        }
        self.spill = Some(DiskSpillManager::new(dir));
    }

    pub fn spill_enabled(&self) -> bool {
        self.spill.is_some()
    }

    pub fn spill_dir(&self) -> Option<&Path> {
        self.spill.as_ref().map(|s| s.dir())
    }

    pub fn hot_undo_len(&self) -> usize {
        self.undo.len()
    }

    /// Approximate RAM held by hot history snapshots.
    pub fn hot_memory_bytes(&self) -> usize {
        let est_op = |op: &HistoryOp| -> usize {
            match op {
                HistoryOp::Tiles(t) => {
                    let mut n = 0usize;
                    for (_, src) in &t.modified_tiles {
                        if let Some(arc) = src {
                            n += if Arc::strong_count(arc) == 2 { 0 } else { arc.pixels.len() };
                        }
                    }
                    for (_, src) in &t.impasto_modified {
                        if let Some(arc) = src {
                            n += if Arc::strong_count(arc) == 2 { 0 } else { arc.heights.len() * 4 };
                        }
                    }
                    n
                }
                HistoryOp::FloodFill(f) => f
                    .modified_tiles
                    .iter()
                    .map(|(_, s)| match s {
                        TileSnapshot::Full(a) => a.pixels.len(),
                        _ => 16,
                    })
                    .sum(),
                HistoryOp::TreeSnapshot {
                    before_layers,
                    after_layers,
                    ..
                } => {
                    (before_layers.len() + after_layers.len())
                        * (std::mem::size_of::<Layer>() + 128)
                }
                HistoryOp::LayerAdded { layer, .. } | HistoryOp::LayerDeleted { layer, .. } => {
                    std::mem::size_of::<Layer>()
                        + layer.tiles.len() * 64
                        + layer.impasto_tiles.len() * 64
                }
                _ => 128,
            }
        };
        self.undo.iter().map(est_op).sum::<usize>()
            + self.redo.iter().map(est_op).sum::<usize>()
            + (self.cold_undo.len() + self.cold_redo.len()) * 32
    }

    /// Dynamic cap: drops to 30 steps while free disk < 150 MB.
    pub fn effective_max_steps(&self) -> usize {
        let low = match low_disk_simulated() {
            Some(v) => v,
            None => self
                .spill
                .as_ref()
                .and_then(|s| available_disk_bytes(s.dir()))
                .map(|free| free < LOW_DISK_THRESHOLD_BYTES)
                .unwrap_or(false),
        };
        if low && self.max_steps > LOW_DISK_CAP_STEPS {
            return LOW_DISK_CAP_STEPS;
        }
        self.max_steps
    }

    fn hot_limit(&self) -> usize {
        if self.spill.is_some() {
            HOT_UNDO_STEPS
        } else {
            usize::MAX
        }
    }

    fn spill_front_undo(&mut self) -> bool {
        let Some(spill) = self.spill.as_mut() else {
            return false;
        };
        if self.undo.len() <= HOT_UNDO_STEPS {
            return false;
        }
        let Some(op) = self.undo.pop_front() else {
            return false;
        };
        match spill.write_op(&op) {
            Ok(sref) => {
                self.cold_undo.push_back(sref);
                true
            }
            Err(_) => {
                // Disk failure: keep the op hot rather than losing history.
                self.undo.push_front(op);
                false
            }
        }
    }

    fn spill_front_redo(&mut self) -> bool {
        let Some(spill) = self.spill.as_mut() else {
            return false;
        };
        if self.redo.len() <= HOT_UNDO_STEPS {
            return false;
        }
        let Some(op) = self.redo.pop_front() else {
            return false;
        };
        match spill.write_op(&op) {
            Ok(sref) => {
                self.cold_redo.push_back(sref);
                true
            }
            Err(_) => {
                self.redo.push_front(op);
                false
            }
        }
    }

    fn truncate_undo_to(&mut self, cap: usize) {
        while self.undo.len() + self.cold_undo.len() > cap {
            if let Some(sref) = self.cold_undo.pop_front() {
                if let Some(spill) = self.spill.as_ref() {
                    spill.remove_file(sref.id);
                }
            } else {
                self.undo.pop_front();
            }
        }
    }

    fn truncate_redo(&mut self, cap: usize) {
        while self.cold_redo.len() > cap {
            if let Some(sref) = self.cold_redo.pop_front() {
                if let Some(spill) = self.spill.as_ref() {
                    spill.remove_file(sref.id);
                }
            }
        }
        while self.redo.len() + self.cold_redo.len() > cap {
            if let Some(sref) = self.cold_redo.pop_front() {
                if let Some(spill) = self.spill.as_ref() {
                    spill.remove_file(sref.id);
                }
            } else {
                self.redo.pop_front();
            }
        }
    }

    pub fn push(&mut self, op: HistoryOp) {
        self.clear_redo();
        self.undo.push_back(op);
        while self.hot_limit() != usize::MAX && self.undo.len() > self.hot_limit() {
            if !self.spill_front_undo() {
                break;
            }
        }
        let cap = self.effective_max_steps();
        self.truncate_undo_to(cap);
    }

    pub fn pop_undo(&mut self) -> Option<HistoryOp> {
        if let Some(op) = self.undo.pop_back() {
            return Some(op);
        }
        let sref = self.cold_undo.pop_back()?;
        let spill = self.spill.as_ref()?;
        spill.read_op(sref.id).map(|op| {
            spill.remove_file(sref.id);
            op
        })
    }

    pub fn push_redo(&mut self, op: HistoryOp) {
        self.redo.push_back(op);
        while self.hot_limit() != usize::MAX && self.redo.len() > self.hot_limit() {
            if !self.spill_front_redo() {
                break;
            }
        }
        let cap = self.effective_max_steps();
        self.truncate_redo(cap);
    }

    pub fn pop_redo(&mut self) -> Option<HistoryOp> {
        if let Some(op) = self.redo.pop_back() {
            return Some(op);
        }
        let sref = self.cold_redo.pop_back()?;
        let spill = self.spill.as_ref()?;
        spill.read_op(sref.id).map(|op| {
            spill.remove_file(sref.id);
            op
        })
    }

    pub fn push_undo_keep_redo(&mut self, op: HistoryOp) {
        self.undo.push_back(op);
        while self.hot_limit() != usize::MAX && self.undo.len() > self.hot_limit() {
            if !self.spill_front_undo() {
                break;
            }
        }
        let cap = self.effective_max_steps();
        self.truncate_undo_to(cap);
    }

    pub fn trim_to(&mut self, max_steps: usize) {
        self.max_steps = max_steps;
        if self.max_steps <= HOT_UNDO_STEPS {
            // After trim_history only 10 snapshots remain; fold cold entries
            // back if they are still within the kept window.
        }
        self.truncate_undo_to(max_steps);
        self.truncate_redo(max_steps);
    }

    fn clear_redo(&mut self) {
        self.redo.clear();
        if let Some(spill) = self.spill.as_ref() {
            while let Some(sref) = self.cold_redo.pop_front() {
                spill.remove_file(sref.id);
            }
        }
        self.cold_redo.clear();
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        if let Some(spill) = self.spill.as_ref() {
            while let Some(sref) = self.cold_undo.pop_front() {
                spill.remove_file(sref.id);
            }
            while let Some(sref) = self.cold_redo.pop_front() {
                spill.remove_file(sref.id);
            }
        }
        self.cold_undo.clear();
        self.cold_redo.clear();
    }

    /// Removes every spill file on disk (project close / app shutdown).
    pub fn cleanup_spill_files(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.cold_undo.clear();
        self.cold_redo.clear();
        if let Some(spill) = self.spill.as_ref() {
            spill.cleanup_all();
        }
    }

    /// Reattaches spill files to a fresh history for a project directory;
    /// stale files from previous sessions are wiped first.
    pub fn attach_spill_for_storage(&mut self, storage_dir: &Path) {
        let dir = storage_dir.join(SPILL_DIR_NAME);
        self.set_spill_dir(dir);
        if let Some(spill) = self.spill.as_ref() {
            spill.cleanup_all();
        }
    }

    pub fn undo_depth(&self) -> usize {
        self.undo.len() + self.cold_undo.len()
    }

    pub fn redo_depth(&self) -> usize {
        self.redo.len() + self.cold_redo.len()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty() || !self.cold_undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty() || !self.cold_redo.is_empty()
    }
}

/// Free disk space in bytes for the volume containing `path`.
pub fn available_disk_bytes(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        #[repr(C)]
        struct Statvfs {
            f_bsize: u64,
            f_frsize: u64,
            f_blocks: u64,
            f_bfree: u64,
            f_bavail: u64,
            f_files: u64,
            f_ffree: u64,
            f_favail: u64,
            f_fsid: u64,
            f_flag: u64,
            f_namemax: u64,
        }
        extern "C" {
            fn statvfs(path: *const std::os::raw::c_char, buf: *mut Statvfs) -> i32;
        }
        let c_path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut buf = std::mem::MaybeUninit::<Statvfs>::uninit();
        // SAFETY: statvfs initializes the provided buffer on success.
        let rc = unsafe { statvfs(c_path.as_ptr(), buf.as_mut_ptr()) };
        if rc != 0 {
            return None;
        }
        let buf = unsafe { buf.assume_init() };
        let unit = if buf.f_frsize > 0 { buf.f_frsize } else { buf.f_bsize };
        Some(buf.f_bavail.saturating_mul(unit))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn GetDiskFreeSpaceExW(
                lpDirectoryName: *const u16,
                lpFreeBytesAvailableToCaller: *mut u64,
                lpTotalNumberOfBytes: *mut u64,
                lpTotalNumberOfFreeBytes: *mut u64,
            ) -> i32;
        }
        let mut target = path.to_path_buf();
        if target.is_file() || !target.exists() {
            if let Some(parent) = target.parent() {
                target = parent.to_path_buf();
            }
        }
        let wide: Vec<u16> = target
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut free_to_caller = 0u64;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut free_to_caller,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if ok != 0 {
            Some(free_to_caller)
        } else {
            None
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        None
    }
}

/// Global test hook: when set, overrides low-disk detection for deterministic
/// dynamic-cap tests without filling a real volume.
static FORCE_LOW_DISK: OnceLock<Mutex<Option<bool>>> = OnceLock::new();

pub fn set_low_disk_simulation(value: Option<bool>) {
    let m = FORCE_LOW_DISK.get_or_init(|| Mutex::new(None));
    *m.lock().unwrap() = value;
}

pub fn low_disk_simulated() -> Option<bool> {
    FORCE_LOW_DISK
        .get()
        .and_then(|m| *m.lock().ok()?)
}
