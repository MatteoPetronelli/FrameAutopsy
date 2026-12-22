//! The frametimes of a whole session, recorded in pre-sized blocks (lot 9). Recording a frame never allocates: a full
//! block is swapped with a spare one and handed to the storage worker, which gives it back.

use crate::window::FrameRec;

/// Frames of one block: about 15 minutes at 144 FPS, 1 MiB.
pub const BLOCK_FRAMES: usize = 131_072;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    /// Time since the start of the block.
    pub at_us: u32,
    /// Saturated at `u32::MAX` (4.29 s).
    pub frametime_ns: u32,
}

#[derive(Debug, Default)]
pub struct Block {
    /// Tick of the first frame.
    pub start_ts: u64,
    pub frames: Vec<Point>,
}

impl Block {
    fn sized(cap: usize) -> Box<Self> {
        Box::new(Self {
            start_ts: 0,
            frames: Vec::with_capacity(cap),
        })
    }
}

pub struct Recorder {
    hz: u64,
    current: Box<Block>,
    spare: Option<Box<Block>>,
    /// Frames not recorded because the worker still held the spare block.
    pub lost: u64,
}

impl Recorder {
    pub fn new(tick_hz: u64) -> Self {
        Self::with_block(tick_hz, BLOCK_FRAMES)
    }

    pub fn with_block(tick_hz: u64, cap: usize) -> Self {
        Self {
            hz: tick_hz.max(1),
            current: Block::sized(cap),
            spare: Some(Block::sized(cap)),
            lost: 0,
        }
    }

    /// Records a frame; the block it filled up, if any, is returned.
    pub fn push(&mut self, f: FrameRec) -> Option<Box<Block>> {
        let mut out = None;
        if self.current.frames.len() == self.current.frames.capacity() {
            out = self.rotate();
            if out.is_none() {
                self.lost += 1;
                return None;
            }
        }
        if self.current.frames.is_empty() {
            self.current.start_ts = f.ts;
        }
        let scale = |ticks: u64, per_s: u64| {
            (u128::from(ticks) * u128::from(per_s) / u128::from(self.hz)).min(u128::from(u32::MAX))
                as u32
        };
        let point = Point {
            at_us: scale(f.ts.saturating_sub(self.current.start_ts), 1_000_000),
            frametime_ns: scale(f.frametime, 1_000_000_000),
        };
        self.current.frames.push(point);
        out
    }

    /// Hands the current block over if it holds frames and a spare is there. Otherwise recording goes on in it.
    pub fn rotate(&mut self) -> Option<Box<Block>> {
        if self.current.frames.is_empty() {
            return None;
        }
        let spare = self.spare.take()?;
        Some(std::mem::replace(&mut self.current, spare))
    }

    /// The last block of a session that ended. Nothing can be recorded afterwards.
    pub fn finish(&mut self) -> Option<Box<Block>> {
        let last = std::mem::take(&mut self.current);
        (!last.frames.is_empty()).then_some(last)
    }

    pub fn needs_spare(&self) -> bool {
        self.spare.is_none()
    }

    pub fn recycle(&mut self, mut b: Box<Block>) {
        b.frames.clear();
        self.spare = Some(b);
    }
}
