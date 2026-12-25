//! What changes on the picture of a video: new scenes, flashes, blank moments, content that jumps
//! and loaders that pulse. It compares small grey copies of the frames, so times are as exact as
//! the frames are close together and places are about right.

use super::clock;
use serde::Serialize;

/// Size of the grey copies of a wide picture; a tall one gets them turned.
pub const GRID: (u32, u32) = (160, 90);
/// A pixel is another one from this many of 256 shades on: compression changes fewer.
const SHADES: u8 = 24;
/// Pixels in a thousand that make a change.
const SEEN: usize = 5;
/// Pixels in a thousand that may still move when the picture is calm.
const CALM: usize = 2;
/// The picture is calm after this many milliseconds.
const REST: f64 = 150.0;
/// What goes back within this many milliseconds was a flash.
const BRIEF: u64 = 1000;
/// Changes this close to each other in one place are one thing that pulses.
const BEAT: u64 = 800;
/// Most changes that are kept.
const MOST: usize = 300;

/// The size of the grey copies for a picture of `size`.
#[must_use]
pub const fn grid(size: (u32, u32)) -> (u32, u32) {
    if size.0 >= size.1 {
        GRID
    } else {
        (GRID.1, GRID.0)
    }
}

/// What kind of change it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChangeKind {
    /// Most of the picture is another one.
    Scene,
    /// Something changes and goes back.
    Flash,
    /// It is nearly empty before something else is there.
    Blank,
    /// Content is at another height.
    Shift {
        /// About how many pixels down; negative is up.
        by: i64,
    },
    /// One place keeps changing and going back.
    Pulse,
    /// It keeps moving.
    Motion,
    /// A part is different.
    Part,
}

/// A change on the picture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    /// The first frame that is different, in milliseconds.
    pub from: u64,
    /// The first frame that stays as it is.
    pub to: u64,
    /// What it is.
    #[serde(flatten)]
    pub what: ChangeKind,
    /// How much of the picture was different at most, in percent.
    pub share: u8,
    /// Where: left, top, right and bottom in pixels of the video.
    pub area: [u32; 4],
}

impl Change {
    /// One line about it.
    #[must_use]
    pub fn said(&self) -> String {
        let (from, share) = (clock(self.from), self.share.max(1));
        let lasts = self.to.saturating_sub(self.from);
        let [left, top, right, bottom] = self.area;
        let place = format!("between {left}, {top} and {right}, {bottom}");
        match self.what {
            ChangeKind::Scene => format!("{from}: a new picture ({share}% of it is different)"),
            ChangeKind::Flash => format!(
                "{from}: a flash for about {lasts} ms: {share}% changes and goes back, {place}"
            ),
            ChangeKind::Blank => {
                format!("{from}: nearly blank for about {lasts} ms, then something else is there")
            }
            ChangeKind::Shift { by } => format!(
                "{from}: content moves {} by about {} pixels (a layout shift, or scrolling), {place}",
                if by > 0 { "down" } else { "up" },
                by.abs()
            ),
            ChangeKind::Pulse => format!(
                "{from} to {}: one place keeps changing and going back (a loader or skeleton, or an animation), {place}",
                clock(self.to)
            ),
            ChangeKind::Motion => format!(
                "{from} to {}: keeps moving, up to {share}% of the picture, {place}",
                clock(self.to)
            ),
            ChangeKind::Part => format!("{from}: {share}% is different, {place}"),
        }
    }
}

/// How two copies differ.
#[derive(Clone, Copy)]
struct Apart {
    count: usize,
    /// Left, top, right, bottom on the grid; the last two are outside.
    area: [usize; 4],
}

/// A change that is still going on.
struct Open {
    first: u64,
    most: Apart,
    blank: bool,
    /// Frames since anything moved.
    calm: u64,
    /// How much differs in the largest step from one frame to the next, and at which frame.
    step: (usize, u64),
}

/// Looks at the frames of a video one after the other.
pub struct Watch {
    size: (u32, u32),
    from: u64,
    rate: f64,
    wide: usize,
    high: usize,
    seen: u64,
    /// The picture before the change that goes on.
    still: Vec<u8>,
    last: Vec<u8>,
    open: Option<Open>,
    /// The picture before the last change that was found.
    earlier: Vec<u8>,
    out: Vec<Change>,
}

impl Watch {
    /// Frames of a video of `size`, `rate` a second, the first at `from` milliseconds.
    #[must_use]
    pub fn new(size: (u32, u32), from: u64, rate: f64) -> Self {
        let (wide, high) = grid(size);
        Self {
            size,
            from,
            rate: rate.max(0.01),
            wide: wide as usize,
            high: high as usize,
            seen: 0,
            still: Vec::new(),
            last: Vec::new(),
            open: None,
            earlier: Vec::new(),
            out: Vec::new(),
        }
    }

    /// Bytes of one frame: one shade for every pixel.
    #[must_use]
    pub const fn frame_bytes(&self) -> usize {
        self.wide * self.high
    }

    /// Milliseconds of the video that went by.
    #[must_use]
    pub fn length(&self) -> u64 {
        self.time(self.seen) - self.from
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn time(&self, frame: u64) -> u64 {
        self.from + (frame as f64 * 1000.0 / self.rate).round() as u64
    }

    /// The next frame. One of another size is left out.
    pub fn push(&mut self, frame: &[u8]) {
        if frame.len() != self.frame_bytes() {
            return;
        }
        let now = self.seen;
        self.seen += 1;
        if now == 0 {
            self.still = frame.to_vec();
            self.last = frame.to_vec();
            return;
        }
        let off = self.apart(&self.still, frame);
        let step = self.apart(&self.last, frame).count;
        let moved = step > self.of(CALM);
        self.last.copy_from_slice(frame);
        let seen = off.count >= self.of(SEEN);
        let blank = seen && blank(frame) && !blank_or_new(&self.still);
        match &mut self.open {
            None if seen => {
                self.open = Some(Open {
                    first: now,
                    most: off,
                    blank,
                    calm: 0,
                    step: (step, now),
                });
            }
            None => {}
            Some(open) => {
                open.blank |= blank;
                if step > open.step.0 {
                    open.step = (step, now);
                }
                if seen {
                    open.most.count = open.most.count.max(off.count);
                    open.most.area = around(open.most.area, off.area);
                }
                open.calm = if moved { 0 } else { open.calm + 1 };
                #[expect(clippy::cast_precision_loss)]
                let rests = open.calm as f64 * 1000.0 / self.rate >= REST;
                if rests {
                    self.close(now);
                }
            }
        }
    }

    /// `now` is the last frame that was seen.
    fn close(&mut self, now: u64) {
        let Some(open) = self.open.take() else { return };
        let (from, to) = (self.time(open.first), self.time(now - open.calm));
        let before = std::mem::replace(&mut self.still, self.last.clone());
        let left = self.apart(&before, &self.last);
        let brief = to.saturating_sub(from) <= BRIEF;
        let back = left.count < self.of(SEEN);
        let what = if back && brief {
            ChangeKind::Flash
        } else if open.blank && !blank(&self.last) {
            ChangeKind::Blank
        } else if !brief {
            ChangeKind::Motion
        } else if let Some(by) = self.shift(&before) {
            ChangeKind::Shift { by }
        } else if left.count >= self.of(400) {
            ChangeKind::Scene
        } else {
            ChangeKind::Part
        };
        // Something small may move just before the picture is replaced.
        let from = if what == ChangeKind::Scene {
            self.time(open.step.1)
        } else {
            from
        };
        let change = self.change(from, to, what, open.most);
        // What came a moment ago is gone again: both together are one flash.
        if let Some(last) = self.out.last_mut()
            && !back
            && to.saturating_sub(last.from) <= BRIEF
            && self.earlier.len() == self.last.len()
            && apart(&self.earlier, &self.last, self.wide).count
                < self.wide * self.high * SEEN / 1000
        {
            last.what = ChangeKind::Flash;
            last.to = to;
            return;
        }
        self.earlier = before;
        self.out.push(change);
        self.join();
    }

    /// Makes one of changes that come and go in one place.
    fn join(&mut self) {
        let beats = |a: &Change, b: &Change| {
            let quiet = |it: &Change| {
                matches!(
                    it.what,
                    ChangeKind::Flash | ChangeKind::Part | ChangeKind::Pulse
                )
            };
            quiet(a)
                && quiet(b)
                && b.from.saturating_sub(a.to) <= BEAT
                && same_place(a.area, b.area)
        };
        let n = self.out.len();
        let three = match self.out.as_slice() {
            [.., a, b] if a.what == ChangeKind::Pulse => beats(a, b).then_some(n - 2),
            [.., a, b, c] => (beats(a, b) && beats(b, c)).then_some(n - 3),
            _ => None,
        };
        let Some(first) = three else { return };
        let parts = self.out.split_off(first);
        let Some(mut whole) = parts.first().cloned() else {
            return;
        };
        for part in &parts {
            whole.to = part.to;
            whole.share = whole.share.max(part.share);
            whole.area = [
                whole.area[0].min(part.area[0]),
                whole.area[1].min(part.area[1]),
                whole.area[2].max(part.area[2]),
                whole.area[3].max(part.area[3]),
            ];
        }
        whole.what = ChangeKind::Pulse;
        self.out.push(whole);
    }

    /// What was found, and whether that is not all of it.
    #[must_use]
    pub fn finish(mut self) -> (Vec<Change>, bool) {
        if let Some(open) = &mut self.open
            && let Some(now) = self.seen.checked_sub(1)
        {
            open.calm = open.calm.min(now);
            self.close(now);
        }
        let cut = self.out.len() > MOST;
        self.out.truncate(MOST);
        (self.out, cut)
    }

    fn of(&self, thousandths: usize) -> usize {
        self.frame_bytes() * thousandths / 1000
    }

    fn apart(&self, a: &[u8], b: &[u8]) -> Apart {
        apart(a, b, self.wide)
    }

    fn change(&self, from: u64, to: u64, what: ChangeKind, most: Apart) -> Change {
        let place = |at: usize, side: u32, cells: usize| {
            let at = u64::try_from(at).unwrap_or(0) * u64::from(side);
            u32::try_from(at / u64::try_from(cells).unwrap_or(1)).unwrap_or(side)
        };
        let [left, top, right, bottom] = most.area;
        Change {
            from,
            to,
            what,
            share: u8::try_from(most.count * 100 / self.frame_bytes()).unwrap_or(100),
            area: [
                place(left, self.size.0, self.wide),
                place(top, self.size.1, self.high),
                place(right, self.size.0, self.wide),
                place(bottom, self.size.1, self.high),
            ],
        }
    }

    /// How far down the content of `before` is now, in pixels of the video, when most rows that
    /// are different are rows from another height.
    fn shift(&self, before: &[u8]) -> Option<i64> {
        fn differ(a: &[u8], b: &[u8]) -> usize {
            a.iter()
                .zip(b)
                .filter(|(a, b)| a.abs_diff(**b) > SHADES)
                .count()
        }
        let old: Vec<&[u8]> = before.chunks_exact(self.wide).collect();
        let changed: Vec<(usize, &[u8], usize)> = self
            .last
            .chunks_exact(self.wide)
            .enumerate()
            .filter_map(|(y, row)| {
                let (low, high) = (row.iter().min()?, row.iter().max()?);
                let apart = differ(old.get(y)?, row);
                // A row of one shade fits anywhere.
                (apart >= 3 && high.abs_diff(*low) > SHADES).then_some((y, row, apart))
            })
            .collect();
        let fits = |by: i64| {
            let from = |y: usize| usize::try_from(i64::try_from(y).ok()? - by).ok();
            changed
                .iter()
                .filter(|(y, row, apart)| {
                    let old = from(*y).and_then(|it| old.get(it));
                    old.is_some_and(|old| differ(old, row) * 3 <= *apart)
                })
                .count()
        };
        let most = i64::try_from(self.high / 2).ok()?;
        let (count, by) = (1..=most)
            .flat_map(|it| [it, -it])
            .map(|by| (fits(by), by))
            .max_by_key(|(count, by)| (*count, -by.abs()))?;
        (count >= 4 && count * 2 >= changed.len())
            .then(|| by * i64::from(self.size.1) / i64::try_from(self.high).unwrap_or(1))
    }
}

fn apart(a: &[u8], b: &[u8], wide: usize) -> Apart {
    let mut out = Apart {
        count: 0,
        area: [usize::MAX, usize::MAX, 0, 0],
    };
    for (at, (a, b)) in a.iter().zip(b).enumerate() {
        if a.abs_diff(*b) > SHADES {
            let (x, y) = (at % wide, at / wide);
            out.count += 1;
            out.area = around(out.area, [x, y, x + 1, y + 1]);
        }
    }
    if out.count == 0 {
        out.area = [0; 4];
    }
    out
}

fn around(a: [usize; 4], b: [usize; 4]) -> [usize; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// Whether two places share more than half of what they cover together.
fn same_place(a: [u32; 4], b: [u32; 4]) -> bool {
    let size = |it: [u32; 4]| {
        u64::from(it[2].saturating_sub(it[0])) * u64::from(it[3].saturating_sub(it[1]))
    };
    let both = size([
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]);
    both * 2 > size(a) + size(b) - both
}

/// Whether nearly all of a frame has one shade.
fn blank(frame: &[u8]) -> bool {
    let mut shades = [0_usize; 256];
    for it in frame {
        shades[usize::from(*it)] += 1;
    }
    let most = (0..256).max_by_key(|it| shades[*it]).unwrap_or(0);
    let near: usize = shades[most.saturating_sub(8)..(most + 9).min(256)]
        .iter()
        .sum();
    near * 100 >= frame.len() * 97
}

fn blank_or_new(frame: &[u8]) -> bool {
    frame.is_empty() || blank(frame)
}
