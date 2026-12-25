//! Contact sheets: many small frames on one picture, each with its time above it.

use super::clock;
use serde::Serialize;

/// Most sheets for one file: an agent looks at every one of them.
const MAX_SHEETS: u32 = 6;
/// Agents make a picture smaller when it is longer than about this.
const SIDE: u32 = 1536;
/// Height of the line a time is written on.
const LABEL: u32 = 22;
/// Times between frames that are picked from, in milliseconds.
pub const STEPS: [u64; 11] = [
    250, 500, 1000, 2000, 5000, 10_000, 15_000, 30_000, 60_000, 120_000, 300_000,
];

/// Which frames are on the sheets, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plan {
    /// Time of the first frame, in milliseconds.
    pub from: u64,
    /// Milliseconds between two frames.
    pub every: u64,
    /// How many frames there are.
    pub frames: u32,
    /// Frames beside each other on a sheet.
    pub columns: u32,
    /// Rows on a full sheet.
    pub rows: u32,
    /// Size of one frame, in pixels.
    pub width: u32,
    /// Its height.
    pub height: u32,
    /// Height of the line with the time above each frame.
    pub label: u32,
}

impl Plan {
    /// Plans sheets for `length` milliseconds from `from`, of a picture of `size`: 4 frames a
    /// second for a short clip, fewer for a longer one, or one every `every` when that fits.
    #[must_use]
    pub fn new(size: (u32, u32), from: u64, length: u64, every: Option<u64>) -> Self {
        let (wide, high) = (u64::from(size.0.max(1)), u64::from(size.1.max(1)));
        let columns = if wide >= high { 4 } else { 6 };
        let most = SIDE / columns;
        let fitted = |width: u32| {
            let height = u64::from(width) * high / wide;
            u32::try_from(height).unwrap_or(u32::MAX).max(2)
        };
        let (mut width, mut height) = (most, fitted(most));
        // A very tall picture (a scrolled page) still fits on the sheet.
        if height > SIDE - LABEL {
            height = SIDE - LABEL;
            let narrow = u64::from(height) * wide / high;
            width = u32::try_from(narrow).unwrap_or(most).clamp(2, most);
        }
        let rows = (SIDE / (height + LABEL)).clamp(1, 12);
        let room = u64::from(MAX_SHEETS * columns * rows);
        // The frame at the start and one after every step before the end.
        let count = |step: u64| length.saturating_sub(1) / step + 1;
        let every = every.filter(|it| *it > 0 && count(*it) <= room);
        let every = every
            .or_else(|| STEPS.into_iter().find(|it| count(*it) <= room))
            .unwrap_or(length / room + 1);
        Self {
            from,
            every,
            frames: u32::try_from(count(every).min(room)).unwrap_or(1),
            columns,
            rows,
            width,
            height,
            label: LABEL,
        }
    }

    /// Frames on a full sheet.
    #[must_use]
    pub const fn on_sheet(&self) -> u32 {
        self.columns * self.rows
    }

    /// Bytes of one frame: red, green and blue of every pixel.
    #[must_use]
    pub const fn frame_bytes(&self) -> usize {
        self.width as usize * self.height as usize * 3
    }

    /// Times of the first and last frame of sheet `n`.
    #[must_use]
    pub fn span(&self, n: usize) -> (u64, u64) {
        let first = u32::try_from(n)
            .unwrap_or(u32::MAX)
            .saturating_mul(self.on_sheet());
        let last = first.saturating_add(self.on_sheet()).min(self.frames);
        (self.time(first), self.time(last.saturating_sub(1)))
    }

    fn time(&self, frame: u32) -> u64 {
        self.from + self.every * u64::from(frame)
    }

    /// Draws sheet `n` from its frames, one after the other. Returns its size and pixels.
    #[must_use]
    pub fn draw(&self, n: usize, frames: &[u8]) -> (u32, u32, Vec<u8>) {
        let count = frames.len() / self.frame_bytes().max(1);
        let count = u32::try_from(count).unwrap_or(0).min(self.on_sheet());
        let (across, down) = (self.columns * self.width, self.height + self.label);
        let tall = count.div_ceil(self.columns).max(1) * down;
        let mut out = vec![24; across as usize * tall as usize * 3];
        let row_bytes = self.width as usize * 3;
        let first = u32::try_from(n).unwrap_or(0) * self.on_sheet();
        for (at, frame) in (0..count).zip(frames.chunks_exact(self.frame_bytes().max(1))) {
            let (x, y) = (at % self.columns * self.width, at / self.columns * down);
            write_time(
                &mut out,
                across,
                (x + 6, y + 4),
                &clock(self.time(first + at)),
            );
            for (row, pixels) in (0_u32..).zip(frame.chunks_exact(row_bytes)) {
                let to = ((y + self.label + row) * across + x) as usize * 3;
                if let Some(line) = out.get_mut(to..to + row_bytes) {
                    line.copy_from_slice(pixels);
                }
            }
        }
        (across, tall, out)
    }
}

/// Digits, colon and point, 5 dots wide and 7 high; a row is 5 bits.
const DOTS: [[u8; 7]; 12] = [
    [14, 17, 19, 21, 25, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
    [14, 17, 1, 2, 4, 8, 31],
    [31, 2, 4, 2, 1, 17, 14],
    [2, 6, 10, 18, 31, 2, 2],
    [31, 16, 30, 1, 1, 17, 14],
    [6, 8, 16, 30, 17, 17, 14],
    [31, 1, 2, 4, 8, 8, 8],
    [14, 17, 17, 14, 17, 17, 14],
    [14, 17, 17, 15, 1, 2, 12],
    [0, 4, 4, 0, 4, 4, 0],
    [0, 0, 0, 0, 0, 12, 12],
];

/// Writes a time with every dot 2 pixels wide.
fn write_time(out: &mut [u8], across: u32, (x, y): (u32, u32), text: &str) {
    for (n, letter) in (0_u32..).zip(text.bytes()) {
        let dots = match letter {
            b'0'..=b'9' => &DOTS[usize::from(letter - b'0')],
            b':' => &DOTS[10],
            _ => &DOTS[11],
        };
        for (row, bits) in (0_u32..).zip(dots) {
            for column in (0..5_u32).filter(|it| bits >> (4 - it) & 1 == 1) {
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let left = x + n * 12 + column * 2 + dx;
                    let at = ((y + row * 2 + dy) * across + left) as usize * 3;
                    if left < across
                        && let Some(pixel) = out.get_mut(at..at + 3)
                    {
                        pixel.fill(240);
                    }
                }
            }
        }
    }
}
