use psx_disc::DiscImage;
use psx_index::DiscIndex;
use psx_mdec::DecodedMdecFrame;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub struct CachedFrame {
    pub video_id: usize,
    pub frame_idx: usize,
    pub mdec: Arc<DecodedMdecFrame>,
}

#[derive(Default)]
pub struct LoadedDiscState {
    pub disc: Option<Arc<DiscImage>>,
    pub index: Option<Arc<DiscIndex>>,
    pub cached_frame: Option<CachedFrame>,
}

pub struct AppState {
    pub loaded: Mutex<LoadedDiscState>,
    next_job_id: AtomicU64,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    pub fn new() -> Self {
        Self {
            loaded: Mutex::new(LoadedDiscState::default()),
            next_job_id: AtomicU64::new(1),
        }
    }

    pub fn alloc_job_id(&self) -> u64 {
        self.next_job_id.fetch_add(1, Ordering::Relaxed)
    }
}
