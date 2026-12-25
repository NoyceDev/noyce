//! What a video, a recording or subtitles say: the shape agents and the console both get.
//!
//! Pure. `noyce-daemon` runs `ffmpeg` and hands over its output: [`probe`] reads what a file is,
//! [`Plan`] picks the frames of the contact sheets and draws them, [`Watch`] finds what changes on
//! the picture, [`cues`] reads SRT and WebVTT, and [`Media::text`] is what an agent reads.

use serde::Serialize;
use serde_json::Value;
use std::fmt::Write as _;

mod changes;
mod sheet;

pub use changes::{Change, ChangeKind, GRID, Watch, grid};
pub use sheet::{Plan, STEPS};

/// Longest video or recording that is read, in milliseconds; the rest is left out with a note.
pub const LONGEST: u64 = 3 * 60 * 60 * 1000;
/// Up to this length every frame is compared (at most 30 a second).
pub const WATCHED: u64 = 10 * 60 * 1000;
/// Frames compared a second in anything longer.
const SAMPLED: f64 = 2.0;
/// Most lines of a transcript that are kept.
const MAX_CUES: usize = 20_000;

/// What a file is, from `ffprobe`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Info {
    /// Length in milliseconds; 0 when the file does not say.
    pub duration: u64,
    /// Where its clock starts, in seconds: players count from here.
    #[serde(skip)]
    pub start: f64,
    /// Its picture; `None` for sound alone.
    pub picture: Option<Picture>,
    /// Name of the sound's format.
    pub sound: Option<String>,
    /// Which subtitle track holds text, counted among the subtitle tracks.
    #[serde(skip)]
    pub subtitles: Option<usize>,
}

/// The picture of a video.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Picture {
    /// Pixels across as it is shown (a phone's video may be stored on its side).
    pub width: u32,
    /// Pixels down.
    pub height: u32,
    /// Frames a second, on average.
    pub rate: f64,
    /// Name of its format.
    pub codec: String,
}

/// Reads the JSON of `ffprobe -show_format -show_streams`. `None` when there is neither picture
/// nor sound in it.
#[must_use]
pub fn probe(json: &[u8]) -> Option<Info> {
    let read: Value = serde_json::from_slice(json).ok()?;
    let number = |it: &Value| it.as_str()?.parse::<f64>().ok().filter(|it| it.is_finite());
    let mut info = Info {
        start: number(&read["format"]["start_time"]).unwrap_or(0.0),
        duration: millis(number(&read["format"]["duration"]).unwrap_or(0.0)),
        ..Info::default()
    };
    let mut subtitles = 0;
    for stream in read["streams"].as_array()? {
        let codec = stream["codec_name"]
            .as_str()
            .unwrap_or("unknown")
            .to_owned();
        match stream["codec_type"].as_str() {
            // The cover of a song is a picture too.
            Some("video")
                if info.picture.is_none() && stream["disposition"]["attached_pic"] != 1 =>
            {
                let side = |key: &str| u32::try_from(stream[key].as_u64()?).ok();
                let (Some(mut width), Some(mut height)) = (side("width"), side("height")) else {
                    continue;
                };
                let turned = stream["side_data_list"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find_map(|it| it["rotation"].as_i64())
                    .or_else(|| stream["tags"]["rotate"].as_str()?.parse().ok());
                if turned.is_some_and(|it| it % 180 != 0) {
                    std::mem::swap(&mut width, &mut height);
                }
                if width == 0 || height == 0 {
                    continue;
                }
                let rate = ["avg_frame_rate", "r_frame_rate"].iter().find_map(|key| {
                    let (over, under) = stream[*key].as_str()?.split_once('/')?;
                    let rate = over.parse::<f64>().ok()? / under.parse::<f64>().ok()?;
                    (rate.is_finite() && rate > 0.0 && rate <= 1000.0).then_some(rate)
                });
                info.picture = Some(Picture {
                    width,
                    height,
                    rate: rate.unwrap_or(25.0),
                    codec,
                });
            }
            Some("audio") if info.sound.is_none() => info.sound = Some(codec),
            Some("subtitle") => {
                let text = ["subrip", "webvtt", "ass", "ssa", "mov_text", "text"];
                if info.subtitles.is_none() && text.contains(&codec.as_str()) {
                    info.subtitles = Some(subtitles);
                }
                subtitles += 1;
            }
            _ => {}
        }
    }
    (info.picture.is_some() || info.sound.is_some()).then_some(info)
}

impl Info {
    /// The length that is read.
    #[must_use]
    pub fn read(&self) -> u64 {
        self.duration.min(LONGEST)
    }

    /// Frames a second that are compared over `length` milliseconds.
    #[must_use]
    pub fn watch_rate(&self, length: u64) -> f64 {
        let own = self.picture.as_ref().map_or(1.0, |it| it.rate);
        if length <= WATCHED {
            own.clamp(1.0, 30.0)
        } else {
            own.min(SAMPLED)
        }
    }
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn millis(seconds: f64) -> u64 {
    // Casts from a float stop at the ends of the range.
    (seconds * 1000.0).round() as u64
}

/// A moment as people write it: `0:01.25`, `1:02:03.50`; thousandths only when they are needed.
#[must_use]
pub fn clock(at: u64) -> String {
    let (hours, minutes, seconds) = (at / 3_600_000, at / 60_000 % 60, at / 1000 % 60);
    let part = match at % 1000 {
        it if it % 10 == 0 => format!("{:02}", it / 10),
        it => format!("{it:03}"),
    };
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}.{part}")
    } else {
        format!("{minutes}:{seconds:02}.{part}")
    }
}

/// Reads a moment: `1:02:03.5`, `0:01.25`, `01:02,500` or seconds alone (`81.5`).
#[must_use]
pub fn moment(text: &str) -> Option<u64> {
    let text = text.trim().replace(',', ".");
    let plain = |it: &str| !it.is_empty() && it.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let mut parts = text.rsplit(':');
    let last = parts.next().filter(|it| plain(it))?;
    let mut at = last.parse::<f64>().ok()?;
    for unit in [60.0, 3600.0] {
        let Some(part) = parts.next() else { break };
        at += f64::from(part.parse::<u32>().ok()?) * unit;
    }
    (parts.next().is_none() && at < 1e9).then(|| millis(at))
}

/// Something that is said, and when.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cue {
    /// First moment, in milliseconds.
    pub from: u64,
    /// Last moment.
    pub to: u64,
    /// The words.
    pub text: String,
}

/// Reads SRT or WebVTT. What is not a cue is skipped.
#[must_use]
pub fn cues(text: &str) -> Vec<Cue> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut out: Vec<Cue> = Vec::new();
    let mut open: Option<Cue> = None;
    // The empty line at the end closes the last cue.
    for line in text.split(['\n', '\r']).chain([""]) {
        if let Some((from, to)) = line.split_once("-->") {
            // WebVTT may say where the words go after the time.
            let to = to.split_whitespace().next().and_then(moment);
            open = moment(from).zip(to).map(|(from, to)| Cue {
                from,
                to: to.max(from),
                text: String::new(),
            });
        } else if line.trim().is_empty() {
            out.extend(open.take().filter(|it| !it.text.is_empty()));
            if out.len() >= MAX_CUES {
                break;
            }
        } else if let Some(cue) = &mut open {
            let words = untagged(line);
            if !words.is_empty() {
                if !cue.text.is_empty() {
                    cue.text.push(' ');
                }
                cue.text.push_str(&words);
            }
        }
    }
    out
}

/// A line of subtitles without `<i>`, `<v Ana>` and the like.
fn untagged(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some((before, after)) = rest.split_once('<') {
        out.push_str(before);
        match after.split_once('>') {
            Some((tag, after)) if !tag.starts_with([' ', '=']) && !tag.contains('<') => {
                rest = after;
            }
            // Not a tag: "a < b".
            _ => {
                out.push('<');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    let out = out.replace("&lt;", "<").replace("&gt;", ">");
    out.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .trim()
        .to_owned()
}

/// Where a transcript is from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "from", content = "name", rename_all = "snake_case")]
pub enum Words {
    /// A subtitle file of this name beside it.
    File(String),
    /// The file's own subtitle track.
    Track,
    /// Speech recognition on this computer, with this model.
    Model(String),
}

impl Words {
    /// Said above the transcript.
    #[must_use]
    pub fn said(&self) -> String {
        match self {
            Self::File(name) => format!("From the subtitles in {name}."),
            Self::Track => "From the subtitles in this file.".to_owned(),
            Self::Model(name) => format!(
                "Made on this computer by a speech model ({name}). It may contain mistakes, in words, names and times."
            ),
        }
    }
}

/// A program or model that is not on this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Missing {
    /// What does not work without it, and how to get it.
    pub text: String,
    /// The commands that install it, to copy; empty when there is none.
    pub commands: Vec<String>,
}

/// All that was read in a video or a recording.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Media {
    /// What the file is; `None` when that could not be read.
    pub info: Option<Info>,
    /// The contact sheets.
    pub plan: Option<Plan>,
    /// What changes on the picture, in order.
    pub changes: Vec<Change>,
    /// Where the transcript is from; `None` when there is none.
    pub words: Option<Words>,
    /// The transcript.
    pub cues: Vec<Cue>,
    /// Said about all of it in plain sentences, such as that it was cut.
    pub notes: Vec<String>,
    /// What has to be installed for the rest.
    pub missing: Vec<Missing>,
}

impl Media {
    /// What an agent reads: `name` is the file, `sheets` are the paths of the contact sheets and
    /// `tool` is the command line up to `noyce media` when agents there can run it.
    #[must_use]
    pub fn text(&self, name: &str, path: &str, sheets: &[String], tool: Option<&str>) -> String {
        let mut out = format!("# {name}\n\nWhat Noyce read in this file.\n");
        for note in &self.notes {
            let _ = write!(out, "\nNote: {note}\n");
        }
        for it in &self.missing {
            let _ = write!(out, "\nNote: {}\n", it.text);
            for command in &it.commands {
                let _ = write!(out, "\n    {command}\n");
            }
            out.push_str("\nTell the person; do not install it yourself unless they ask.\n");
        }
        let Some(info) = &self.info else { return out };
        out.push('\n');
        if info.duration > 0 {
            let _ = writeln!(out, "- Length: {}", clock(info.duration));
        }
        if let Some(it) = &info.picture {
            let _ = writeln!(out, "- Picture: {} x {} pixels", it.width, it.height);
            let _ = writeln!(out, "- Frames a second: about {:.2}", it.rate);
        }
        let sound = info.sound.as_deref().map_or("none", |_| "yes");
        let _ = writeln!(out, "- Sound: {sound}");
        if let Some(plan) = &self.plan {
            let _ = write!(
                out,
                "\n## Frames\n\n{} frames, one every {} seconds, on {}. Each frame has its time above it. Open the pictures to see the video:\n\n",
                plan.frames,
                Seconds(plan.every),
                if sheets.len() == 1 {
                    "1 sheet".to_owned()
                } else {
                    format!("{} sheets", sheets.len())
                },
            );
            for (n, sheet) in sheets.iter().enumerate() {
                let (from, to) = plan.span(n);
                let _ = writeln!(out, "- {} to {}: {sheet}", clock(from), clock(to));
            }
        }
        if info.picture.is_some() {
            closer(&mut out, path, tool);
            out.push_str("\n## What changes on the picture\n\n");
            if self.changes.is_empty() {
                out.push_str("Nothing that Noyce noticed.\n");
            }
            for change in &self.changes {
                let _ = writeln!(out, "- {}", change.said());
            }
        }
        if let Some(words) = &self.words {
            let _ = write!(out, "\n## Transcript\n\n{}\n\n", words.said());
            for cue in &self.cues {
                let _ = writeln!(
                    out,
                    "- {} to {}: {}",
                    clock(cue.from),
                    clock(cue.to),
                    cue.text
                );
            }
        }
        out
    }
}

/// How to look closer than the sheets do.
fn closer(out: &mut String, path: &str, tool: Option<&str>) {
    let Some(tool) = tool else {
        out.push_str("\nFor one frame at full size, ask the person to open the file in Noyce, choose the time and add the frame to a message.\n");
        return;
    };
    let _ = write!(
        out,
        "\nTo look closer, run these. The first saves one frame at full size; the second makes sheets of a part, here with a frame every 0.1 seconds, and lists what changes in it:\n\n    {tool} frame \"{path}\" 0:01.25\n    {tool} look \"{path}\" --from 0:01 --to 0:03 --every 0.1\n"
    );
}

/// Milliseconds written as seconds without zeros at the end.
struct Seconds(u64);

impl std::fmt::Display for Seconds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = format!("{}.{:03}", self.0 / 1000, self.0 % 1000);
        f.write_str(text.trim_end_matches('0').trim_end_matches('.'))
    }
}

#[cfg(test)]
mod tests;
