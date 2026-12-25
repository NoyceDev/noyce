//! Runs `ffmpeg` and `ffprobe` on one file from a stranger: no shell, no other file, no network,
//! a list of formats, and limits on time, memory and what comes out.

use super::Seen;
use noyce_core::media::{Info, Plan, Watch, grid};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::{Child, Command};

/// Longest one look into the file takes.
const QUICK: Duration = Duration::from_secs(30);
/// Longest all frames take.
const PATIENCE: Duration = Duration::from_secs(10 * 60);
/// Most bytes of an answer: a frame at full size is the largest.
const MAX_ANSWER: u64 = 64 * 1024 * 1024;
/// Longest side of a picture that is decoded.
const MAX_SIDE: u32 = 8192;
/// The formats that are opened. Playlists are not among them: they name other files.
const FORMATS: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,avi,mp3,wav,ogg,flac";

/// Why a file cannot be read, in words for the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Why {
    /// `ffmpeg` or `ffprobe` is not here.
    #[error(
        "ffmpeg is not installed on this computer, so Noyce cannot see the frames or hear the sound of this file. Install it with the command below, then try again."
    )]
    Missing,
    /// Broken, cut short or not what its name says.
    #[error(
        "It is damaged or incomplete, or it is not a video or a recording. Get the file again, or export it as mp4."
    )]
    Damaged,
    /// A limit was reached.
    #[error("It is larger than what Noyce reads. Export a smaller or shorter copy.")]
    TooLarge,
    /// It took too long.
    #[error("Reading it took too long, so Noyce stopped. Export a shorter or smaller copy.")]
    Slow,
    /// Only sound.
    #[error("There is only sound in this file, no picture.")]
    NoPicture,
}

/// A program that is stopped when nobody waits for it, and gives way to other work.
pub(crate) fn command(program: &Path) -> Command {
    let mut command = Command::from(noyce_platform::executables::background_command(program));
    command.stdin(Stdio::null()).stdout(Stdio::null());
    command.stderr(Stdio::null()).kill_on_drop(true);
    command
}

/// Starts it, behind what the person does.
fn started(command: &mut Command) -> Result<Child, Why> {
    let child = command.spawn().map_err(|_| Why::Missing)?;
    if let Some(pid) = child.id() {
        let _ = noyce_platform::priority::lower_priority(pid);
    }
    Ok(child)
}

fn tool(name: &str) -> Result<Command, Why> {
    let program = noyce_platform::media_tools::ffmpeg(name).ok_or(Why::Missing)?;
    let mut command = command(&program);
    command.args(["-v", "error", "-max_alloc", "536870912"]);
    if name == "ffmpeg" {
        command.args(["-nostdin", "-y"]);
    }
    Ok(command)
}

/// Opens `file` and nothing it names.
fn input(command: &mut Command, file: &Path) {
    let mut path = std::ffi::OsString::from("file:");
    // ffmpeg does not know the long form Windows gives a path.
    match file.to_str().and_then(|it| it.strip_prefix(r"\\?\")) {
        Some(plain) => match plain.strip_prefix(r"UNC\") {
            Some(share) => path.push(format!(r"\\{share}")),
            None => path.push(plain),
        },
        None => path.push(file),
    }
    command.args(["-protocol_whitelist", "file", "-format_whitelist", FORMATS]);
    command.arg("-i").arg(path);
}

fn seconds(at: u64) -> String {
    format!("{}.{:03}", at / 1000, at % 1000)
}

/// What a command prints, when it goes well.
async fn answer(command: &mut Command, patience: Duration) -> Result<Vec<u8>, Why> {
    command.stdout(Stdio::piped());
    let mut child = started(command)?;
    let stdout = child.stdout.take().ok_or(Why::Damaged)?;
    let read = async {
        let mut out = Vec::new();
        let read = stdout.take(MAX_ANSWER + 1).read_to_end(&mut out).await;
        read.map_err(|_| Why::Damaged)?;
        if out.len() as u64 > MAX_ANSWER {
            return Err(Why::TooLarge);
        }
        let status = child.wait().await.map_err(|_| Why::Damaged)?;
        if status.success() {
            Ok(out)
        } else {
            Err(Why::Damaged)
        }
    };
    let read = tokio::time::timeout(patience, read).await;
    read.map_err(|_| Why::Slow)?
}

/// What the file is.
pub(crate) async fn probe(file: &Path) -> Result<Info, Why> {
    // Both are needed later: say so before anything is read.
    tool("ffmpeg")?;
    let mut ask = tool("ffprobe")?;
    ask.args(["-of", "json", "-show_format", "-show_streams"]);
    input(&mut ask, file);
    let mut info = noyce_core::media::probe(&answer(&mut ask, QUICK).await?).ok_or(Why::Damaged)?;
    if let Some(it) = &info.picture
        && it.width.max(it.height) > MAX_SIDE
    {
        return Err(Why::TooLarge);
    }
    // A browser that records the screen writes no length: go through the file once.
    if info.duration == 0 {
        let mut run = tool("ffmpeg")?;
        input(&mut run, file);
        run.args(["-map", "0:V?", "-map", "0:a?", "-c", "copy"]);
        run.args(["-progress", "pipe:1", "-f", "null", "-"]);
        let said = answer(&mut run, QUICK).await?;
        let last = String::from_utf8_lossy(&said)
            .lines()
            .filter_map(|it| it.strip_prefix("out_time_us=")?.parse::<u64>().ok())
            .next_back();
        info.duration = last.unwrap_or(0) / 1000;
    }
    Ok(info)
}

/// When the frame that is shown at `at` was drawn: a screen recording may have one frame for
/// many seconds. Both count from the start of the file.
async fn drawn(file: &Path, info: &Info, at: u64) -> Result<u64, Why> {
    #[expect(clippy::cast_precision_loss)]
    let wanted = info.start + at as f64 / 1000.0;
    let mut ask = tool("ffprobe")?;
    ask.args(["-select_streams", "V:0", "-show_entries", "packet=pts_time"]);
    ask.args(["-of", "csv=p=0", "-read_intervals"]);
    // From the last whole frame before it; frames may be stored out of order.
    ask.arg(format!("{wanted:.3}%{:.3}", wanted + 1.0));
    input(&mut ask, file);
    let times = answer(&mut ask, QUICK).await?;
    let last = String::from_utf8_lossy(&times)
        .lines()
        .filter_map(|it| it.trim_end_matches(',').parse::<f64>().ok())
        .filter(|it| *it <= wanted + 0.0005)
        .fold(info.start, f64::max);
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(((last - info.start) * 1000.0).floor() as u64)
}

/// The frame shown at `at` milliseconds at full size, as PNG or JPEG, and when it was drawn.
pub(crate) async fn frame(file: &Path, at: u64, png: bool) -> Result<(Vec<u8>, u64), Why> {
    let info = probe(file).await?;
    if info.picture.is_none() {
        return Err(Why::NoPicture);
    }
    let at = at.min(info.duration);
    let from = drawn(file, &info, at).await?;
    let mut run = tool("ffmpeg")?;
    // The first frame from here on; the moment is rounded down, so it is this one.
    run.args(["-ss", &seconds(from)]);
    input(&mut run, file);
    run.args(["-map", "0:V:0", "-frames:v", "1", "-c:v"]);
    if png {
        run.arg("png");
    } else {
        run.args(["mjpeg", "-pix_fmt", "yuvj420p", "-q:v", "2"]);
    }
    run.args(["-f", "image2pipe", "pipe:1"]);
    let bytes = answer(&mut run, QUICK).await?;
    if bytes.is_empty() {
        return Err(Why::Damaged);
    }
    Ok((bytes, from))
}

/// Goes through `length` milliseconds from `from` once: small grey frames to compare, and the
/// frames of the sheets.
pub(crate) async fn frames(
    file: &Path,
    info: &Info,
    from: u64,
    length: u64,
    every: Option<u64>,
    report: &(dyn Fn(u8) + Send + Sync),
) -> Result<Seen, Why> {
    let picture = info.picture.as_ref().ok_or(Why::NoPicture)?;
    let size = (picture.width, picture.height);
    let length = length.max(1);
    let plan = Plan::new(size, from, length, every);
    let rate = info.watch_rate(length);
    let (wide, high) = grid(size);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let count = ((length as f64 * rate / 1000.0).ceil() as u64).max(1);
    let start = if from == 0 {
        0
    } else {
        drawn(file, info, from).await?
    };
    let skipped = seconds(from - start);
    // A sheet has the frame that is shown at each step. What is compared has every frame, and the
    // nearest step says best when it came. The last frame stays until the end.
    let steps = |rate: &str, round: &str| {
        format!(
            "fps={rate}:round={round}:start_time={skipped},tpad=stop=-1:stop_mode=clone,setpts=N"
        )
    };
    let graph = format!(
        "[0:V:0]split[a][b];[a]{},scale={wide}:{high}:flags=area,format=gray[x];[b]{},scale={}:{}:flags=area,format=rgb24[y]",
        steps(&format!("{rate:.6}"), "near"),
        steps(&format!("1000/{}", plan.every), "up"),
        plan.width,
        plan.height,
    );
    let work = tempfile::tempdir().map_err(|_| Why::Damaged)?;
    let kept = work.path().join("frames");
    let mut run = tool("ffmpeg")?;
    run.args([
        "-ss",
        &seconds(start),
        "-t",
        &seconds(length + from - start),
    ]);
    input(&mut run, file);
    run.args(["-filter_complex", &graph]);
    run.args(["-map", "[x]", "-frames:v", &count.to_string()]);
    run.args(["-f", "rawvideo", "pipe:1"]);
    run.args(["-map", "[y]", "-frames:v", &plan.frames.to_string()]);
    run.args(["-f", "rawvideo"]).arg(&kept);
    run.stdout(Stdio::piped());
    let mut child = started(&mut run)?;
    let mut stdout = child.stdout.take().ok_or(Why::Damaged)?;
    let mut watch = Watch::new(size, from, rate);
    let go = async {
        let mut frame = vec![0; watch.frame_bytes()];
        let mut seen = 0;
        while filled(&mut stdout, &mut frame).await {
            watch.push(&frame);
            seen += 1;
            report(u8::try_from(seen * 100 / count).unwrap_or(100));
        }
        drop(stdout);
        (seen, child.wait().await.is_ok_and(|it| it.success()))
    };
    let (seen, whole) = tokio::time::timeout(PATIENCE, go)
        .await
        .map_err(|_| Why::Slow)?;
    if seen == 0 {
        return Err(Why::Damaged);
    }
    let (changes, cut) = watch.finish();
    let sheets = sheets(&plan, &kept).await?;
    let mut notes = Vec::new();
    if !whole {
        notes.push("A part of this video is damaged, so some of it may be missing.".to_owned());
    }
    if cut {
        notes.push("More changes on the picture than are listed: the list ends early.".to_owned());
    }
    Ok(Seen {
        plan,
        sheets,
        changes,
        notes,
    })
}

/// Reads the next whole frame. False at the end.
async fn filled(from: &mut (impl AsyncRead + Unpin), frame: &mut [u8]) -> bool {
    from.read_exact(frame).await.is_ok()
}

/// Draws the sheets from the frames in `kept`.
async fn sheets(plan: &Plan, kept: &Path) -> Result<Vec<Vec<u8>>, Why> {
    let mut frames = tokio::fs::File::open(kept)
        .await
        .map_err(|_| Why::Damaged)?;
    let mut out = Vec::new();
    for n in 0..plan.frames.div_ceil(plan.on_sheet()) as usize {
        let mut raw = Vec::new();
        let room = plan.frame_bytes() * plan.on_sheet() as usize;
        let read = (&mut frames).take(room as u64).read_to_end(&mut raw).await;
        if read.map_err(|_| Why::Damaged)? < plan.frame_bytes() {
            break;
        }
        let (wide, high, pixels) = plan.draw(n, &raw);
        out.push(jpeg(wide, high, pixels).await?);
    }
    if out.is_empty() {
        Err(Why::Damaged)
    } else {
        Ok(out)
    }
}

async fn jpeg(wide: u32, high: u32, pixels: Vec<u8>) -> Result<Vec<u8>, Why> {
    let mut run = tool("ffmpeg")?;
    run.args(["-f", "rawvideo", "-pixel_format", "rgb24", "-video_size"]);
    run.arg(format!("{wide}x{high}")).args(["-i", "pipe:0"]);
    run.args(["-frames:v", "1", "-c:v", "mjpeg", "-pix_fmt", "yuvj420p"]);
    run.args(["-q:v", "4", "-f", "image2pipe", "pipe:1"]);
    run.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = started(&mut run)?;
    let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(Why::Damaged);
    };
    let write = async move {
        let _ = stdin.write_all(&pixels).await;
    };
    let mut out = Vec::new();
    let both = async { tokio::join!(write, stdout.read_to_end(&mut out)).1 };
    let read = tokio::time::timeout(QUICK, both).await;
    read.map_err(|_| Why::Slow)?.map_err(|_| Why::Damaged)?;
    if out.is_empty() {
        Err(Why::Damaged)
    } else {
        Ok(out)
    }
}

/// Subtitle track `track` as WebVTT.
pub(crate) async fn subtitles(file: &Path, track: usize) -> Option<String> {
    let mut run = tool("ffmpeg").ok()?;
    input(&mut run, file);
    run.args(["-map", &format!("0:s:{track}"), "-f", "webvtt", "pipe:1"]);
    let out = answer(&mut run, QUICK).await.ok()?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// Saves the first `length` milliseconds of the sound the way speech models want it.
pub(crate) async fn sound(file: &Path, length: u64, to: &Path) -> Result<(), Why> {
    let mut run = tool("ffmpeg")?;
    input(&mut run, file);
    run.args(["-t", &seconds(length), "-map", "0:a:0", "-ac", "1"]);
    run.args(["-ar", "16000", "-c:a", "pcm_s16le", "-f", "wav"])
        .arg(to);
    answer(&mut run, PATIENCE).await.map(drop)
}

/// Runs a program that says how far it is on stderr, a line at a time.
pub(crate) async fn watch_errors(
    run: &mut Command,
    patience: Duration,
    line: &(dyn Fn(&str) + Send + Sync),
) -> Result<bool, Why> {
    use tokio::io::AsyncBufReadExt as _;
    let mut child = started(run.stderr(Stdio::piped()))?;
    let stderr = child.stderr.take().ok_or(Why::Damaged)?;
    let go = async {
        let mut lines = tokio::io::BufReader::new(stderr).split(b'\n');
        while let Ok(Some(it)) = lines.next_segment().await {
            line(&String::from_utf8_lossy(&it));
        }
        child.wait().await.is_ok_and(|it| it.success())
    };
    tokio::time::timeout(patience, go)
        .await
        .map_err(|_| Why::Slow)
}
