//! Reads video, recordings and subtitles for agents and the console, on this computer.
//!
//! An attached file is read in the background ([`attach`]): contact sheets of its frames, what
//! changes on the picture and what is said go beside it, as the text of a document does. The
//! console asks for the same ([`reply`]), and for one frame or a piece of the file to play.
//!
//! `ffmpeg` does the decoding and whisper.cpp the listening (`crate::dictation`); people install
//! both, and what is missing is said with the command that installs it. Files come from
//! strangers, so `ffmpeg` runs without a shell, reads that one file only, knows only the formats
//! listed here, and is stopped when it takes too long.

mod tools;

use crate::documents::TEXT_SUFFIX;
use crate::ssh::SshTarget;
use noyce_core::file_preview::{classify, encode_base64};
use noyce_core::media::{Media, Missing, Plan, Words, clock, cues};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use tokio::sync::Semaphore;
use tokio::task::AbortHandle;

pub(crate) use tools::{Why, command, sound, watch_errors};

/// Largest file that is read.
const MAX_FILE: u64 = 2 * 1024 * 1024 * 1024;
/// Largest file the console plays: all of it has to be in its memory.
const MAX_PLAYED: u64 = 64 * 1024 * 1024;
/// What is sent at once of a file that is played.
const PIECE: u64 = 512 * 1024;
/// Largest subtitle file that is read.
const MAX_SUBTITLES: u64 = 4 * 1024 * 1024;
/// Files kept ready for the console.
const KEPT: usize = 6;

/// Whether files of this name are video or sound.
pub(crate) fn reads(name: &str) -> bool {
    classify(name, b"").is_media()
}

/// What was read, with its sheets as JPEG pictures.
#[derive(Default)]
struct Found {
    media: Media,
    sheets: Vec<Vec<u8>>,
}

/// Who gets what is read, besides the console.
enum Place {
    /// Nobody: a file in a project.
    Viewed,
    /// An attachment: sheets and text go beside it. The agent knows it by this path.
    Beside(String),
    /// An attachment on another machine, at this path there.
    Host(SshTarget, String),
}

#[derive(Default)]
struct State {
    /// What is being done, and how far it is in percent. `None` when nothing goes on.
    now: Option<(&'static str, u8)>,
    failed: Option<String>,
    stopped: bool,
    found: Option<Arc<Found>>,
    task: Option<AbortHandle>,
}

/// A file that is read or was read a moment ago.
pub(crate) struct Job {
    key: String,
    name: String,
    file: PathBuf,
    /// A copy of a file from another machine lives as long as this.
    _copy: Option<crate::documents::Kept>,
    place: Place,
    /// Subtitles that came with it from another machine: name and text.
    subtitles: Option<(String, String)>,
    state: Mutex<State>,
}

static JOBS: LazyLock<Mutex<Vec<Arc<Job>>>> = LazyLock::new(Mutex::default);
/// One file at a time: each uses most of the processor.
static TURN: Semaphore = Semaphore::const_new(1);

fn locked<T>(it: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    it.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Job {
    fn say(&self, step: &'static str, percent: u8) {
        locked(&self.state).now = Some((step, percent.min(100)));
    }

    /// Subtitle file that came with it: name and text.
    fn subtitles(&self) -> Option<(String, String)> {
        let own = self.subtitles.clone();
        own.or_else(|| subtitles_beside(&self.file))
    }

    fn found(&self) -> Option<Arc<Found>> {
        locked(&self.state).found.clone()
    }

    /// Keeps what was read so far, for the console and the agent.
    async fn keep(&self, media: Media, sheets: Vec<Vec<u8>>) {
        let found = Arc::new(Found { media, sheets });
        locked(&self.state).found = Some(Arc::clone(&found));
        self.save(&found).await;
    }

    /// Writes the sheets and the text where the agent finds them.
    async fn save(&self, found: &Found) {
        let shown = match &self.place {
            Place::Viewed => return,
            Place::Beside(path) | Place::Host(_, path) => path,
        };
        let names: Vec<String> = (1..=found.sheets.len()).map(sheet_name).collect();
        let sheets: Vec<String> = names.iter().map(|it| format!("{shown}{it}")).collect();
        // On another machine there may be no Noyce to run.
        let tool = matches!(self.place, Place::Beside(_)).then(|| tool(shown));
        let text = clean(
            found
                .media
                .text(&self.name, shown, &sheets, tool.as_deref()),
        );
        let texts = [(TEXT_SUFFIX.to_owned(), text.as_bytes())];
        let files = names
            .into_iter()
            .zip(found.sheets.iter().map(Vec::as_slice));
        for (suffix, bytes) in files.chain(texts) {
            let saved = match &self.place {
                Place::Host(target, _) => {
                    let to = format!("{shown}{suffix}");
                    crate::ssh_host::put_file(target, &to, bytes.to_vec()).await
                }
                // Its chat was deleted meanwhile: nothing comes back.
                _ if !self.file.exists() => return,
                _ => replace(beside(&self.file, &suffix), bytes).await,
            };
            if !saved {
                tracing::warn!("what was read in an attachment could not be saved");
            }
        }
    }

    /// What the console draws.
    fn view(&self) -> Value {
        let size = std::fs::metadata(&self.file).map_or(0, |it| it.len());
        let state = locked(&self.state);
        let media = state.found.as_ref().map(|it| &it.media);
        let changes = media
            .map_or(&[][..], |it| &it.changes[..])
            .iter()
            .map(|it| {
                let said = it.said();
                // The console has the time on a button of its own.
                let said = said.split_once(": ").map_or(said.as_str(), |(_, it)| it);
                json!({"at": it.from, "said": said})
            });
        let changes: Vec<Value> = changes.collect();
        json!({
            "type": "media",
            "reading": state.now.map(|(step, percent)| json!({"step": step, "percent": percent})),
            "failed": state.failed,
            "stopped": state.stopped,
            "media": media,
            "changes": changes,
            "words": media.and_then(|it| it.words.as_ref()).map(Words::said),
            "sheets": state.found.as_ref().map_or(0, |it| it.sheets.len()),
            "size": size,
            "plays": size <= MAX_PLAYED,
        })
    }
}

fn sheet_name(n: usize) -> String {
    format!(".sheet-{n}.jpg")
}

fn beside(file: &Path, suffix: &str) -> PathBuf {
    let mut path = file.as_os_str().to_owned();
    path.push(suffix);
    PathBuf::from(path)
}

/// Writes a file that somebody may be reading: they get the old one or the new one.
async fn replace(path: PathBuf, bytes: &[u8]) -> bool {
    let part = beside(&path, ".part");
    tokio::fs::write(&part, bytes).await.is_ok() && tokio::fs::rename(&part, &path).await.is_ok()
}

/// What Noyce keeps holds nothing that looks like a password or key.
fn clean(text: String) -> String {
    let clean = noyce_core::redact::redact_chat_content(&text);
    if clean == text {
        text
    } else {
        format!("{clean}\nNote: what looks like a password or key is <REDACTED> here.\n")
    }
}

/// The command line an agent that knows the file as `shown` runs.
fn tool(shown: &str) -> String {
    let me = noyce_platform::executables::own_program().unwrap_or_else(|_| "noyce".into());
    let me = me.display().to_string();
    let me = if shown.starts_with("/mnt/") {
        noyce_platform::wsl::windows_to_wsl_path(&me).unwrap_or(me)
    } else {
        me
    };
    if me.contains(' ') {
        format!("\"{me}\" media")
    } else {
        format!("{me} media")
    }
}

/// Said to an agent that is faster than Noyce.
const WAIT: &str = "Noyce is still reading this file. Read this text again in a few seconds.";

/// Starts to read an attachment the agent knows as `shown`. True when its text, which says so at
/// first, is beside it.
pub(crate) async fn attach(file: &Path, shown: &str) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    if !reads(&name) {
        return false;
    }
    let text = format!("# {name}\n\n{WAIT}\n");
    if !replace(beside(file, TEXT_SUFFIX), text.as_bytes()).await {
        return false;
    }
    start(key(file), file, None, Place::Beside(shown.to_owned()), None);
    true
}

/// The same for a file that was copied to `path` on another machine.
pub(crate) async fn attach_on_host(
    target: &SshTarget,
    path: &str,
    bytes: Vec<u8>,
) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let text = format!("{path}{TEXT_SUFFIX}");
    let first = format!("# {name}\n\n{WAIT}\n").into_bytes();
    if !crate::ssh_host::put_file(target, &text, first).await {
        return None;
    }
    from_host(target, path, bytes, true).await?;
    Some(text)
}

/// Reads a file that is at `path` on another machine from its `bytes`.
pub(crate) async fn from_host(
    target: &SshTarget,
    path: &str,
    bytes: Vec<u8>,
    attached: bool,
) -> Option<Arc<Job>> {
    let copy = crate::documents::keep(bytes, path).await?;
    let file = copy.path().to_path_buf();
    let subtitles = crate::ssh_host::subtitles(target, path).await;
    let place = if attached {
        Place::Host(target.clone(), path.to_owned())
    } else {
        Place::Viewed
    };
    let key = host_key(target, path);
    Some(start(key, &file, Some(copy), place, subtitles))
}

/// What a file on another machine goes by here.
fn host_key(target: &SshTarget, path: &str) -> String {
    format!("{}\0{path}", target.id)
}

/// The file at `path` on another machine when it was read a moment ago.
pub(crate) fn read_on_host(target: &SshTarget, path: &str) -> Option<Arc<Job>> {
    known(&host_key(target, path))
}

/// A file goes by its path, size and time: a changed one is read again.
fn key(file: &Path) -> String {
    let about = std::fs::metadata(file);
    let time = about.as_ref().ok().and_then(|it| it.modified().ok());
    format!(
        "{}\0{:?}\0{time:?}",
        file.display(),
        about.map(|it| it.len()).ok()
    )
}

fn known(key: &str) -> Option<Arc<Job>> {
    locked(&JOBS).iter().find(|it| it.key == key).cloned()
}

fn start(
    key: String,
    file: &Path,
    copy: Option<crate::documents::Kept>,
    place: Place,
    subtitles: Option<(String, String)>,
) -> Arc<Job> {
    let named = match &place {
        Place::Host(_, path) => path.rsplit('/').next().unwrap_or(path).to_owned(),
        _ => match key.split_once('\0') {
            Some((_, path)) if copy.is_some() => path.rsplit('/').next().unwrap_or(path).to_owned(),
            _ => file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        },
    };
    let job = Arc::new(Job {
        name: named,
        file: file.to_path_buf(),
        _copy: copy,
        place,
        subtitles,
        state: Mutex::new(State {
            now: Some(("Waiting for another file", 0)),
            ..State::default()
        }),
        key,
    });
    let mut jobs = locked(&JOBS);
    // Two windows may ask at once: the first one counts.
    if let Some(there) = jobs.iter().find(|it| it.key == job.key) {
        return Arc::clone(there);
    }
    while jobs.len() >= KEPT {
        let Some(old) = jobs.iter().position(|it| locked(&it.state).now.is_none()) else {
            break;
        };
        jobs.remove(old);
    }
    jobs.push(Arc::clone(&job));
    let reading = Arc::clone(&job);
    let task = tokio::spawn(async move {
        let _turn = TURN.acquire().await;
        if let Err(why) = read_job(&reading).await {
            let mut media = failed(&why);
            // Subtitles beside it can be read all the same.
            if let Some((name, text)) = reading.subtitles() {
                media.cues = cues(&text);
                media.words = (!media.cues.is_empty()).then_some(Words::File(name));
            }
            // What is missing comes with the command that installs it.
            let said = media.missing.is_empty().then(|| why.to_string());
            reading.keep(media, Vec::new()).await;
            locked(&reading.state).failed = said;
        }
        locked(&reading.state).now = None;
    });
    locked(&job.state).task = Some(task.abort_handle());
    job
}

/// What is known of a file that could not be read.
fn failed(why: &Why) -> Media {
    let mut media = Media::default();
    match why {
        Why::Missing => media.missing.push(Missing {
            text: why.to_string(),
            commands: vec![noyce_platform::media_tools::ffmpeg_install()],
        }),
        _ => media
            .notes
            .push(format!("Noyce could not read this file. {why}")),
    }
    media
}

/// Stops reading. What is there already stays, with a note.
async fn stop(job: &Job) {
    let task = locked(&job.state).task.take();
    let was = locked(&job.state).now.take();
    if let Some(task) = task.filter(|_| was.is_some()) {
        task.abort();
        let found = job.found();
        let mut media = found
            .as_ref()
            .map(|it| it.media.clone())
            .unwrap_or_default();
        let sheets = found.map(|it| it.sheets.clone()).unwrap_or_default();
        media.notes.retain(|it| it != LISTENING);
        media
            .notes
            .push("Noyce was stopped before it had read all of this file.".to_owned());
        locked(&job.state).stopped = true;
        if media.info.is_none() {
            locked(&job.state).failed = Some("You stopped it.".to_owned());
        }
        job.keep(media, sheets).await;
    }
}

const LISTENING: &str =
    "Noyce is still writing down what is said. Read this text again in a minute.";

/// Reads all there is in a file and keeps it, the frames before the words.
async fn read_job(job: &Job) -> Result<(), Why> {
    let beside = job.subtitles();
    let step = |step: &'static str, percent: u8| job.say(step, percent);
    let (mut media, sheets) = look(&job.file, &step).await?;
    let silent = media.info.as_ref().is_none_or(|it| it.sound.is_none());
    if !silent || beside.is_some() {
        media.notes.push(LISTENING.to_owned());
        job.keep(media.clone(), sheets.clone()).await;
        media.notes.pop();
        listen(&job.file, beside, &mut media, &step).await;
    }
    job.keep(media, sheets).await;
    Ok(())
}

/// The frames of a file: what it is, its sheets and what changes.
async fn look(
    file: &Path,
    step: &(dyn Fn(&'static str, u8) + Send + Sync),
) -> Result<(Media, Vec<Vec<u8>>), Why> {
    step("Opening the file", 0);
    if std::fs::metadata(file).map_err(|_| Why::Damaged)?.len() > MAX_FILE {
        return Err(Why::TooLarge);
    }
    let info = tools::probe(file).await?;
    let mut media = Media::default();
    let mut sheets = Vec::new();
    if info.duration > info.read() {
        media.notes.push(format!(
            "Only the first {} hours were read.",
            info.read() / 3_600_000
        ));
    }
    if info.picture.is_some() {
        let seen = tools::frames(file, &info, 0, info.read(), None, &|percent| {
            step("Looking at the frames", percent);
        })
        .await?;
        if info.read() > noyce_core::media::WATCHED {
            media.notes.push("It is long, so Noyce compared 2 frames a second: a short flash may be missing in the list of changes.".to_owned());
        }
        media.notes.extend(seen.notes);
        media.changes = seen.changes;
        media.plan = Some(seen.plan);
        sheets = seen.sheets;
    }
    media.info = Some(info);
    Ok((media, sheets))
}

/// The words of a file: from subtitles when there are any, else by listening.
async fn listen(
    file: &Path,
    beside: Option<(String, String)>,
    media: &mut Media,
    step: &(dyn Fn(&'static str, u8) + Send + Sync),
) {
    if let Some((name, text)) = beside {
        media.cues = cues(&text);
        if !media.cues.is_empty() {
            media.words = Some(Words::File(name));
            return;
        }
        media
            .notes
            .push(format!("{name} has no subtitles that can be read."));
    }
    let Some(info) = media.info.clone() else {
        return;
    };
    if let Some(track) = info.subtitles {
        step("Reading the subtitles", 0);
        media.cues = tools::subtitles(file, track)
            .await
            .map(|it| cues(&it))
            .unwrap_or_default();
        if !media.cues.is_empty() {
            media.words = Some(Words::Track);
            return;
        }
    }
    if info.sound.is_none() {
        return;
    }
    match crate::dictation::transcript(file, &info, step).await {
        Ok((model, cues, note)) => {
            media.notes.extend(note);
            if !cues.is_empty() {
                media.words = Some(Words::Model(model));
                media.cues = cues;
            }
        }
        Err(crate::dictation::Silent::Missing(it)) => media.missing.push(it),
        Err(crate::dictation::Silent::Failed(why)) => media.notes.push(why),
    }
}

/// `clip.srt`, `clip.en.vtt` and the like beside `clip.mp4`. Attachments have an id in front.
fn subtitles_beside(file: &Path) -> Option<(String, String)> {
    let plain = |path: &Path| {
        let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
        let own = stem.split_once('-').filter(|(id, rest)| {
            id.len() == 12 && !rest.is_empty() && id.bytes().all(|it| it.is_ascii_hexdigit())
        });
        Some(own.map_or(stem.clone(), |(_, rest)| rest.to_owned()))
    };
    let name = plain(file)?;
    let mut fits: Vec<PathBuf> = std::fs::read_dir(file.parent()?)
        .ok()?
        .flatten()
        .map(|it| it.path())
        .filter(|path| {
            let kind = path
                .extension()
                .and_then(|it| it.to_str())
                .unwrap_or_default();
            let named = plain(path).is_some_and(|it| {
                it == name || it.strip_prefix(&name).is_some_and(|it| it.starts_with('.'))
            });
            let small = std::fs::symlink_metadata(path)
                .is_ok_and(|it| it.is_file() && it.len() <= MAX_SUBTITLES);
            named && small && (kind.eq_ignore_ascii_case("srt") || kind.eq_ignore_ascii_case("vtt"))
        })
        .collect();
    fits.sort();
    let path = fits.into_iter().next()?;
    let text = String::from_utf8_lossy(&std::fs::read(&path).ok()?).into_owned();
    Some((path.file_name()?.to_string_lossy().into_owned(), text))
}

/// Answers `read_media` for a file on this computer that the console names `shown`.
pub(crate) async fn reply(file: &Path, shown: &str, request: &Value) -> Value {
    if !reads(&file.to_string_lossy()) {
        return fail("That is not a video or a recording Noyce can read.");
    }
    let key = key(file);
    let there = known(&key).filter(|_| request["again"] != true);
    let job = if let Some(job) = there {
        job
    } else {
        forget(&key).await;
        let attachments = noyce_platform::attachments_root().canonicalize();
        let place = match attachments {
            Ok(root) if file.starts_with(&root) => Place::Beside(shown.to_owned()),
            _ => Place::Viewed,
        };
        start(key, file, None, place, None)
    };
    answer(&job, request).await
}

/// Lets go of what is known about a file, to read it again.
pub(crate) async fn forget_on_host(target: &SshTarget, path: &str) {
    forget(&host_key(target, path)).await;
}

async fn forget(key: &str) {
    if let Some(job) = known(key) {
        stop(&job).await;
        locked(&JOBS).retain(|it| it.key != key);
    }
}

fn fail(why: &str) -> Value {
    json!({"type": "error", "message": why})
}

/// One frame, a sheet, a piece of the file, all as text, or how far it is.
pub(crate) async fn answer(job: &Job, request: &Value) -> Value {
    let picture =
        |kind: &str, bytes: &[u8]| format!("data:image/{kind};base64,{}", encode_base64(bytes));
    if request["stop"] == true {
        stop(job).await;
    } else if let Some(at) = request["frame"].as_u64() {
        return match tools::frame(&job.file, at, false).await {
            Ok((bytes, at)) => {
                json!({"type": "media", "picture": picture("jpeg", &bytes), "at": at})
            }
            Err(why) => fail(&why.to_string()),
        };
    } else if let Some(n) = request["sheet"].as_u64() {
        let found = job.found();
        let sheet = found
            .as_ref()
            .and_then(|it| it.sheets.get(usize::try_from(n).ok()?));
        return match sheet {
            Some(bytes) => json!({"type": "media", "picture": picture("jpeg", bytes)}),
            None => fail("That sheet is not there. Open the file again."),
        };
    } else if let Some(from) = request["from"].as_u64() {
        return match piece(&job.file, from).await {
            Ok(bytes) => json!({"type": "media", "data": encode_base64(&bytes)}),
            Err(_) => fail("Noyce could not read the file. It may have been moved or deleted."),
        };
    } else if request["text"] == true {
        let found = job.found().unwrap_or_default();
        let sheets: Vec<String> = (1..=found.sheets.len())
            .map(|n| format!("{}{}", job.name, sheet_name(n)))
            .collect();
        let text = found.media.text(&job.name, &job.name, &sheets, None);
        return json!({"type": "media", "text": clean(text)});
    }
    job.view()
}

async fn piece(file: &Path, from: u64) -> std::io::Result<Vec<u8>> {
    use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};
    if tokio::fs::metadata(file).await?.len() > MAX_PLAYED {
        return Err(std::io::ErrorKind::FileTooLarge.into());
    }
    let mut open = tokio::fs::File::open(file).await?;
    open.seek(std::io::SeekFrom::Start(from)).await?;
    let mut out = Vec::new();
    open.take(PIECE).read_to_end(&mut out).await?;
    Ok(out)
}

/// The file an agent names on the command line: on Windows an agent in WSL says `/mnt/c/...`.
///
/// # Errors
/// Says that there is no such file.
pub fn named(file: &str) -> Result<PathBuf, String> {
    let path = crate::attachments::from_agent_path(file).canonicalize();
    path.ok()
        .filter(|it| it.is_file())
        .map(|it| PathBuf::from(noyce_platform::workspaces::display_path(&it)))
        .ok_or_else(|| format!("There is no file {file}. Check the path."))
}

/// `noyce media frame`: saves the frame shown at `at` milliseconds as `out`, or where
/// [`folder`] says. Returns the path and the moment the frame was drawn.
///
/// # Errors
/// Says why there is no frame, and what to do.
pub async fn save_frame(
    file: &Path,
    at: u64,
    out: Option<&Path>,
) -> Result<(PathBuf, u64), String> {
    let (bytes, drawn) = tools::frame(file, at, true).await.map_err(|it| told(&it))?;
    let path = match out {
        Some(out) => out.to_path_buf(),
        None => folder(file, None)?.join(format!("{}.frame-{at}.png", plain_name(file))),
    };
    save(&path, &bytes).await?;
    Ok((path, drawn))
}

/// `noyce media look`: sheets of a part of a video and what changes in it.
///
/// # Errors
/// Says why it cannot be read, and what to do.
pub async fn save_look(
    file: &Path,
    (from, to): (u64, Option<u64>),
    every: Option<u64>,
    out: Option<&Path>,
) -> Result<String, String> {
    let info = tools::probe(file).await.map_err(|it| told(&it))?;
    let end = to.unwrap_or(info.duration).min(info.duration);
    if info.picture.is_none() {
        return Err("There is only sound in this file, no picture.".to_owned());
    }
    if end <= from {
        let whole = clock(info.duration);
        return Err(format!(
            "That part is empty. The video is {whole} long; choose --from and --to inside it, the first before the second."
        ));
    }
    let length = (end - from).min(noyce_core::media::LONGEST);
    let seen = tools::frames(file, &info, from, length, every, &|_| {}).await;
    let seen = seen.map_err(|it| told(&it))?;
    let mut said = String::new();
    for note in &seen.notes {
        let _ = writeln!(said, "Note: {note}");
    }
    if every.is_some_and(|it| it != seen.plan.every) {
        said.push_str("Note: that many frames do not fit on 6 sheets, so there are fewer. Choose a shorter part to see more.\n");
    }
    let folder = folder(file, out)?;
    let name = plain_name(file);
    for (n, sheet) in seen.sheets.iter().enumerate() {
        let path = folder.join(format!("{name}.part-{from}-{end}{}", sheet_name(n + 1)));
        save(&path, sheet).await?;
        let (first, last) = seen.plan.span(n);
        let _ = writeln!(
            said,
            "{} to {}: {}",
            clock(first),
            clock(last),
            path.display()
        );
    }
    said.push_str(if seen.changes.is_empty() {
        "Nothing changes in this part.\n"
    } else {
        "What changes:\n"
    });
    for change in &seen.changes {
        let _ = writeln!(said, "- {}", change.said());
    }
    Ok(said)
}

/// `noyce media read`: all of a file, as an attachment gets it. Returns the path of its text.
///
/// # Errors
/// Says why it cannot be read, and what to do.
pub async fn save_all(file: &Path, out: Option<&Path>) -> Result<PathBuf, String> {
    let step = |_: &'static str, _: u8| {};
    let (mut media, sheets) = look(file, &step).await.map_err(|it| told(&it))?;
    listen(file, subtitles_beside(file), &mut media, &step).await;
    let folder = folder(file, out)?;
    let name = plain_name(file);
    let mut paths = Vec::new();
    for (n, sheet) in sheets.iter().enumerate() {
        let path = folder.join(format!("{name}{}", sheet_name(n + 1)));
        save(&path, sheet).await?;
        paths.push(path.display().to_string());
    }
    let shown = file.display().to_string();
    let text = clean(media.text(&name, &shown, &paths, Some(&tool(&shown))));
    let path = folder.join(format!("{name}{TEXT_SUFFIX}"));
    save(&path, text.as_bytes()).await?;
    Ok(path)
}

fn plain_name(file: &Path) -> String {
    let name = file.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Why something failed, with the command that helps.
fn told(why: &Why) -> String {
    match why {
        Why::Missing => {
            let command = noyce_platform::media_tools::ffmpeg_install();
            format!("{why}\n\n    {command}\n")
        }
        _ => why.to_string(),
    }
}

/// Where pictures of `file` go: `out`, or beside an attachment, which the agent may open already,
/// or else a new temp folder. Nothing appears in a project that nobody asked for.
fn folder(file: &Path, out: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(out) = out {
        return match std::fs::create_dir_all(out) {
            Ok(()) => Ok(std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf())),
            Err(why) => Err(unsaved(out, &why)),
        };
    }
    let whole = [noyce_platform::attachments_root(), file.to_path_buf()];
    let [root, inside] = whole.map(|it| it.canonicalize());
    if root.is_ok_and(|root| inside.is_ok_and(|it| it.starts_with(root)))
        && let Some(folder) = file.parent()
        // The agent may be in a sandbox that only reads there.
        && tempfile::tempfile_in(folder).is_ok()
    {
        return Ok(folder.to_path_buf());
    }
    let made = tempfile::Builder::new().prefix("noyce-media-").tempdir();
    made.map(tempfile::TempDir::keep)
        .map_err(|why| unsaved(&std::env::temp_dir(), &why))
}

async fn save(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let saved = tokio::fs::write(path, bytes).await;
    saved.map_err(|why| unsaved(path, &why))
}

fn unsaved(path: &Path, why: &std::io::Error) -> String {
    let path = path.display();
    format!("Noyce could not save {path} ({why}). Choose another place with --out.")
}

/// Sheets of a part of a video and what changes there.
struct Seen {
    plan: Plan,
    sheets: Vec<Vec<u8>>,
    changes: Vec<noyce_core::media::Change>,
    notes: Vec<String>,
}

#[cfg(test)]
mod tests;
