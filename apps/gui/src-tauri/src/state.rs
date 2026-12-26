use psx_disc::DiscImage;
use psx_index::DiscIndex;
use psx_mdec::DecodedMdecFrame;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub const MAX_CACHED_FRAMES: usize = 8;

pub struct CachedFrame {
    pub video_id: usize,
    pub frame_idx: usize,
    pub mdec: Arc<DecodedMdecFrame>,
}

#[derive(Default)]
pub struct LoadedDiscState {
    pub disc: Option<Arc<DiscImage>>,
    pub index: Option<Arc<DiscIndex>>,
    pub cached_frames: VecDeque<CachedFrame>,
}

impl LoadedDiscState {
    pub fn get_cached_frame(
        &mut self,
        video_id: usize,
        frame_idx: usize,
    ) -> Option<Arc<DecodedMdecFrame>> {
        let pos = self
            .cached_frames
            .iter()
            .position(|c| c.video_id == video_id && c.frame_idx == frame_idx)?;
        let entry = self.cached_frames.remove(pos)?;
        let mdec = entry.mdec.clone();
        self.cached_frames.push_back(entry);
        Some(mdec)
    }

    pub fn put_cached_frame(&mut self, frame: CachedFrame) {
        if let Some(pos) = self
            .cached_frames
            .iter()
            .position(|c| c.video_id == frame.video_id && c.frame_idx == frame.frame_idx)
        {
            self.cached_frames.remove(pos);
        }
        while self.cached_frames.len() >= MAX_CACHED_FRAMES {
            self.cached_frames.pop_front();
        }
        self.cached_frames.push_back(frame);
    }
}

pub struct AppState {
    pub loaded: Arc<Mutex<LoadedDiscState>>,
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
            loaded: Arc::new(Mutex::new(LoadedDiscState::default())),
            next_job_id: AtomicU64::new(1),
        }
    }

    pub fn alloc_job_id(&self) -> u64 {
        self.next_job_id.fetch_add(1, Ordering::Relaxed)
    }
}
