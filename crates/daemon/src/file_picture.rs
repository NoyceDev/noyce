//! A picture of the files of a Git checkout, kept as Git objects under refs of Noyce's own.
//!
//! The picture is built in a copy of the index, so the person's index, branches and files are
//! never touched, no hook runs and nothing is committed or pushed. A ref under `refs/noyce/`
//! points straight at a tree with up to three entries:
//!
//! - `files`: the checkout as Git would store it. New files are in it, ignored ones are not.
//! - `exact`: the bytes on disk of changed files. Git may store them in another form (line
//!   endings, filters), or write them back in one.
//! - `ignored`: the names Git ignored, so putting files back never takes one away.
//!
//! Work inside submodules and other repositories inside the checkout is not part of a picture.

use noyce_platform::executables::{path_in_workspace, workspace_command};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

/// A picture not complete by then is given up.
const TIME: Duration = Duration::from_secs(20);
/// Changed and new files are stored up to this much together. Git reads and packs them for each
/// picture (a second of processor time for 15 MB), and a file that changes in every turn is
/// stored every time.
const MAX_BYTES: u64 = 10 * 1024 * 1024;
/// More changed and new files than this are not stored: usually a folder Git should ignore.
const MAX_FILES: usize = 20_000;
/// More than any list Noyce asks Git for.
const MAX_OUTPUT: u64 = 64 * 1024 * 1024;
/// Where the refs of pictures are, outside every branch and tag.
pub(crate) const REFS: &str = "refs/noyce/turns/";
/// The largest text of a diff sent to a screen, as in the Changes pane.
pub(crate) const MAX_DIFF: u64 = 1024 * 1024;

/// Kept off for every command here: hooks, helpers that stay behind, and settings that would
/// change what is stored or make a warning an error.
const QUIET: &[&str] = &[
    "--no-pager",
    "--literal-pathspecs",
    "--no-optional-locks",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.splitIndex=false",
    "-c",
    "core.safecrlf=false",
    "-c",
    "gc.auto=0",
];

/// Why there is no picture, in words for the person.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Problem {
    #[error("This folder is not in a Git repository.")]
    NotGit,
    #[error("Noyce could not store the files within {} seconds.", TIME.as_secs())]
    TooSlow,
    #[error("More than {} MB of new and changed files.", MAX_BYTES / (1024 * 1024))]
    TooBig,
    #[error("More than {MAX_FILES} new and changed files.")]
    TooMany,
    #[error("The files changed in the meantime, so nothing was put back. Look at the list again.")]
    Moved,
    #[error("Only some files were put back. Git: {0}")]
    Partly(String),
    #[error("Git: {0}")]
    Git(String),
}

type Result<T> = std::result::Result<T, Problem>;

/// A checkout and where its repository is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    /// Top folder of the checkout.
    pub(crate) top: PathBuf,
    /// The checkout's own part of the repository, as Git spells it.
    git_dir: String,
    /// The repository, shared by its worktrees, as this computer spells it.
    pub(crate) common: PathBuf,
    /// The chat's folder under `top` (`pkg/`), empty at the top. Only files in it are looked at.
    pub(crate) scope: String,
}

/// A finished picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Picture {
    /// The tree the ref points at.
    pub(crate) id: String,
    /// The checkout as Git would store it.
    pub(crate) files: String,
    pub(crate) head: String,
    pub(crate) branch: String,
    /// Some files wait for a merge conflict to be solved.
    pub(crate) unmerged: bool,
}

/// How one file differs between two pictures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Difference {
    pub(crate) path: Vec<u8>,
    /// Mode and object in the first picture; `None` when the file is not in it.
    pub(crate) from: Option<(String, String)>,
    /// The same for the second picture.
    pub(crate) to: Option<(String, String)>,
}

/// The program and words that run Git in `dir`, with `index` in place of the checkout's own. In
/// a WSL folder on Windows variables do not reach Git, so `env` sets it there.
fn command_line(dir: &Path, index: Option<&str>, args: &[&str]) -> (&'static str, Vec<String>) {
    let in_wsl = noyce_core::wsl::distro_of(&dir.to_string_lossy()).is_some();
    let mut words = Vec::new();
    let program = match index {
        Some(index) if in_wsl => {
            words.push(format!("GIT_INDEX_FILE={index}"));
            words.push("git".into());
            "env"
        }
        _ => "git",
    };
    words.extend(QUIET.iter().chain(args).map(|word| (*word).to_owned()));
    (program, words)
}

/// Runs Git in `dir` and gives what it printed, up to `cap` bytes, and whether that was all.
async fn git_capped(
    dir: &Path,
    index: Option<&str>,
    args: &[&str],
    input: Option<Vec<u8>>,
    cap: u64,
) -> Result<(Vec<u8>, bool)> {
    let (program, words) = command_line(dir, index, args);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let failed = |error: std::io::Error| Problem::Git(error.to_string());
    let mut command =
        tokio::process::Command::from(workspace_command(program, dir, &words).map_err(failed)?);
    if let (Some(index), "git") = (index, program) {
        command.env("GIT_INDEX_FILE", index);
    }
    let mut child = command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdin(if input.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(failed)?;
    let (stdin, stdout, stderr) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
    // All three at once: Git may stop reading until its output is taken.
    let feed = async {
        if let (Some(mut stdin), Some(input)) = (stdin, input) {
            let _ = stdin.write_all(&input).await;
            let _ = stdin.shutdown().await;
        }
    };
    let read = async {
        let mut out = Vec::new();
        if let Some(stdout) = stdout {
            stdout.take(cap + 1).read_to_end(&mut out).await?;
        }
        std::io::Result::Ok(out)
    };
    let complain = async {
        let mut text = Vec::new();
        if let Some(stderr) = stderr {
            let _ = stderr.take(64 * 1024).read_to_end(&mut text).await;
        }
        text
    };
    let ((), out, complaint) = tokio::join!(feed, read, complain);
    let mut out = out.map_err(failed)?;
    if out.len() as u64 > cap {
        out.truncate(usize::try_from(cap).unwrap_or(usize::MAX));
        return Ok((out, false));
    }
    if child.wait().await.map_err(failed)?.success() {
        return Ok((out, true));
    }
    let complaint = String::from_utf8_lossy(&complaint);
    if complaint.contains("not a git repository")
        || complaint.contains("must be run in a work tree")
    {
        return Err(Problem::NotGit);
    }
    let line = complaint.lines().rev().find(|line| !line.trim().is_empty());
    Err(Problem::Git(
        line.unwrap_or("it failed without saying why")
            .trim()
            .chars()
            .take(300)
            .collect(),
    ))
}

async fn git(
    dir: &Path,
    index: Option<&str>,
    args: &[&str],
    input: Option<Vec<u8>>,
) -> Result<Vec<u8>> {
    match git_capped(dir, index, args, input, MAX_OUTPUT).await? {
        (out, true) => Ok(out),
        (_, false) => Err(Problem::TooMany),
    }
}

/// Git's one-line answer, such as an object's name.
async fn line(
    dir: &Path,
    index: Option<&str>,
    args: &[&str],
    input: Option<Vec<u8>>,
) -> Result<String> {
    let out = git(dir, index, args, input).await?;
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}

/// The checkout `folder` is in.
pub(crate) async fn place(folder: &Path) -> Result<Place> {
    let asked = [
        "rev-parse",
        "--path-format=absolute",
        "--show-toplevel",
        "--git-dir",
        "--git-common-dir",
        "--show-prefix",
    ];
    let out = git(folder, None, &asked, None).await?;
    let text = String::from_utf8_lossy(&out).into_owned();
    let lines: Vec<&str> = text
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .collect();
    // An older Git repeats the option it does not know as a line of its own.
    let [top, git_dir, common, scope] = lines[..] else {
        return Err(Problem::Git(
            "version 2.31 or newer is needed for this.".into(),
        ));
    };
    Ok(Place {
        top: path_in_workspace(folder, top),
        git_dir: git_dir.to_owned(),
        common: path_in_workspace(folder, common),
        scope: scope.to_owned(),
    })
}

/// What `git status` says about a checkout.
#[derive(Debug, Default, PartialEq, Eq)]
struct Status {
    head: String,
    branch: String,
    unmerged: bool,
    /// Files whose content on disk is not the one in the index.
    changed: Vec<Vec<u8>>,
    ignored: Vec<Vec<u8>>,
}

fn read_status(raw: &[u8]) -> Status {
    let mut status = Status::default();
    for entry in raw.split(|byte| *byte == 0) {
        // Fields before the path, counting the kind itself.
        let fields = match entry.first() {
            Some(b'1') => 8,
            Some(b'u') => 10,
            Some(b'?' | b'!') => 1,
            Some(b'#') => {
                let text = String::from_utf8_lossy(entry);
                if let Some(oid) = text.strip_prefix("# branch.oid ") {
                    oid.clone_into(&mut status.head);
                } else if let Some(name) = text.strip_prefix("# branch.head ") {
                    name.clone_into(&mut status.branch);
                }
                continue;
            }
            _ => continue,
        };
        let Some(path) = entry.splitn(fields + 1, |byte| *byte == b' ').nth(fields) else {
            continue;
        };
        match entry[0] {
            b'!' => status.ignored.push(path.to_vec()),
            // Staged only: the copied index already has it.
            b'1' if entry.get(3) == Some(&b'.') => {}
            // A folder here is a repository of its own.
            b'?' if path.ends_with(b"/") => {}
            kind => {
                status.unmerged |= kind == b'u';
                status.changed.push(path.to_vec());
            }
        }
    }
    if status.head == "(initial)" {
        status.head.clear();
    }
    if status.branch == "(detached)" {
        status.branch.clear();
    }
    status
}

/// Where a file of the checkout is on this computer.
fn on_disk(place: &Place, path: &[u8]) -> PathBuf {
    place.top.join(String::from_utf8_lossy(path).as_ref())
}

fn each_ended(paths: &[Vec<u8>], end: u8) -> Vec<u8> {
    let mut list = Vec::new();
    for path in paths {
        list.extend_from_slice(path);
        list.push(end);
    }
    list
}

/// A copy of the checkout's index, brought up to date with its files; gone when dropped.
struct Shot {
    place: Place,
    index: String,
    picture: Picture,
}

impl Drop for Shot {
    fn drop(&mut self) {
        forget(&self.place, &self.index);
    }
}

fn forget(place: &Place, index: &str) {
    for name in ["", ".lock", "-exact", "-exact.lock", "-goal", "-goal.lock"] {
        let _ = std::fs::remove_file(path_in_workspace(&place.top, &format!("{index}{name}")));
    }
}

/// Stores the files of `folder` under `reference`. Two tries: a file may go while Git reads it.
pub(crate) async fn take(place: &Place, reference: &str) -> Result<Picture> {
    let shot = shoot(place).await?;
    let picture = shot.picture.clone();
    keep(&place.top, reference, &picture.id).await?;
    Ok(picture)
}

/// The files a worktree was made with, stored under `reference`; `None` when it is older than
/// `since`. Git's own log of the worktree begins with the commit it was made from.
pub(crate) async fn made_since(
    place: &Place,
    since: chrono::DateTime<chrono::Utc>,
    reference: &str,
) -> Result<Option<Picture>> {
    let top = place.top.as_path();
    let asked = ["log", "-g", "--no-show-signature", "--date=unix"];
    let asked = [&asked[..], &["--format=%H %gd", "HEAD"]].concat();
    let log = line(top, None, &asked, None).await?;
    let made = log.lines().last().and_then(|first| {
        let (commit, at) = first.trim().split_once(" HEAD@{")?;
        // Whole seconds, so one that began in the same second counts.
        (at.strip_suffix('}')?.parse::<i64>().ok()? >= since.timestamp()).then_some(commit)
    });
    let Some(commit) = made else {
        return Ok(None);
    };
    let tree = format!("{commit}^{{tree}}");
    let files = line(top, None, &["rev-parse", "--verify", &tree], None).await?;
    let entry = format!("040000 tree {files}\tfiles\0").into_bytes();
    let id = line(top, None, &["mktree", "-z"], Some(entry)).await?;
    keep(top, reference, &id).await?;
    Ok(Some(Picture {
        id,
        files,
        head: commit.to_owned(),
        branch: line(top, None, &["branch", "--show-current"], None).await?,
        unmerged: false,
    }))
}

/// The files of a checkout as they are now, to compare with: no ref holds this picture.
pub(crate) async fn now(place: &Place) -> Result<Picture> {
    shoot(place).await.map(|shot| shot.picture.clone())
}

/// Whether `picture` is still in the repository.
pub(crate) async fn exists(place: &Place, picture: &str) -> bool {
    let tree = format!("{picture}:files");
    let asked = ["rev-parse", "--verify", "--quiet", &tree];
    line(&place.top, None, &asked, None).await.is_ok()
}

/// Points `reference` at a picture that exists.
pub(crate) async fn keep(dir: &Path, reference: &str, picture: &str) -> Result<()> {
    git(dir, None, &["update-ref", reference, picture], None)
        .await
        .map(|_| ())
}

async fn shoot(place: &Place) -> Result<Shot> {
    // A few at a time: many chats may begin or end a turn in the same second.
    static AT_ONCE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let _turn = AT_ONCE.acquire().await;
    let index = format!(
        "{}/noyce-files-{}-{}",
        place.git_dir,
        std::process::id(),
        crate::unique_id::unique_nanos()
    );
    let work = async {
        match draw(place, &index).await {
            Err(Problem::Git(_)) => draw(place, &index).await,
            done => done,
        }
    };
    match tokio::time::timeout(TIME, work).await {
        Ok(Ok(picture)) => Ok(Shot {
            place: place.clone(),
            index,
            picture,
        }),
        failed => {
            forget(place, &index);
            Err(failed.map_or(Problem::TooSlow, |made| {
                made.err().unwrap_or(Problem::TooSlow)
            }))
        }
    }
}

async fn draw(place: &Place, index: &str) -> Result<Picture> {
    let top = place.top.as_path();
    let mut asked = vec![
        "status",
        "--porcelain=v2",
        "--branch",
        "-z",
        "--untracked-files=all",
        "--ignored=matching",
        "--ignore-submodules=dirty",
        "--no-renames",
        "--",
    ];
    asked.extend(Some(place.scope.as_str()).filter(|scope| !scope.is_empty()));
    let status = read_status(&git(top, None, &asked, None).await?);
    if status.changed.len() > MAX_FILES {
        return Err(Problem::TooMany);
    }
    let regular = {
        let (place, index, changed) = (place.clone(), index.to_owned(), status.changed.clone());
        tokio::task::spawn_blocking(move || prepare(&place, &index, changed))
            .await
            .map_err(|_| Problem::Git("the storage worker stopped.".into()))??
    };
    if !status.changed.is_empty() {
        let update = [
            "update-index",
            "-z",
            "--add",
            "--remove",
            "--replace",
            "--stdin",
        ];
        git(
            top,
            Some(index),
            &update,
            Some(each_ended(&status.changed, 0)),
        )
        .await?;
    }
    let files = line(top, Some(index), &["write-tree"], None).await?;
    let mut entries = format!("040000 tree {files}\tfiles\0");
    if let Some(exact) = exact(top, index, &regular).await? {
        entries.push_str(&format!("040000 tree {exact}\texact\0"));
    }
    if !status.ignored.is_empty() {
        let store = ["hash-object", "-w", "--stdin"];
        let names = line(top, None, &store, Some(each_ended(&status.ignored, 0))).await?;
        entries.push_str(&format!("100644 blob {names}\tignored\0"));
    }
    Ok(Picture {
        id: line(top, None, &["mktree", "-z"], Some(entries.into_bytes())).await?,
        files,
        head: status.head,
        branch: status.branch,
        unmerged: status.unmerged,
    })
}

/// Copies the index and gives the ordinary files among `changed`, when they are not too much.
fn prepare(place: &Place, index: &str, changed: Vec<Vec<u8>>) -> Result<Vec<Vec<u8>>> {
    let real = path_in_workspace(&place.top, &format!("{}/index", place.git_dir));
    // A new repository has no index yet, and the picture starts with an empty one.
    if real.exists() {
        crate::conflicts::copy_index(&real, &path_in_workspace(&place.top, index))
            .map_err(|error| Problem::Git(error.to_string()))?;
    }
    let mut total = 0;
    let mut regular = Vec::new();
    for path in changed {
        if let Ok(about) = std::fs::symlink_metadata(on_disk(place, &path))
            && about.is_file()
        {
            total += about.len();
            regular.push(path);
        }
        if total > MAX_BYTES {
            return Err(Problem::TooBig);
        }
    }
    Ok(regular)
}

/// Stores the bytes on disk of the changed `files`, as a tree of their own.
async fn exact(top: &Path, index: &str, files: &[Vec<u8>]) -> Result<Option<String>> {
    // Git reads this list by lines, so a name with a line break cannot be in it.
    let files: Vec<Vec<u8>> = files
        .iter()
        .filter(|path| !path.contains(&b'\n'))
        .cloned()
        .collect();
    if files.is_empty() {
        return Ok(None);
    }
    let store = ["hash-object", "-w", "--no-filters", "--stdin-paths"];
    let bytes = line(top, None, &store, Some(each_ended(&files, b'\n'))).await?;
    let mut entries = Vec::new();
    for (path, bytes) in files.iter().zip(bytes.lines()) {
        entries.extend_from_slice(format!("100644 {bytes}\t").as_bytes());
        entries.extend_from_slice(path);
        entries.push(0);
    }
    let index = format!("{index}-exact");
    // A second try starts from nothing.
    let _ = std::fs::remove_file(path_in_workspace(top, &index));
    let add = ["update-index", "-z", "--add", "--index-info"];
    git(top, Some(&index), &add, Some(entries)).await?;
    line(top, Some(&index), &["write-tree"], None)
        .await
        .map(Some)
}

/// The files that differ between two pictures of `place`, submodules left out.
pub(crate) async fn differences(place: &Place, from: &str, to: &str) -> Result<Vec<Difference>> {
    let (from, to) = (format!("{from}:files"), format!("{to}:files"));
    let mut asked = vec![
        "diff-tree",
        "-r",
        "-z",
        "--raw",
        "--full-index",
        "--no-abbrev",
        "--no-renames",
        &from,
        &to,
        "--",
    ];
    asked.extend(Some(place.scope.as_str()).filter(|scope| !scope.is_empty()));
    Ok(read_differences(
        &git(&place.top, None, &asked, None).await?,
    ))
}

fn read_differences(raw: &[u8]) -> Vec<Difference> {
    let mut parts = raw.split(|byte| *byte == 0);
    let mut found = Vec::new();
    while let (Some(about), Some(path)) = (parts.next(), parts.next()) {
        let about = String::from_utf8_lossy(about);
        let words: Vec<&str> = about.trim_start_matches(':').split(' ').collect();
        let [from_mode, to_mode, from, to, _] = words[..] else {
            break;
        };
        if [from_mode, to_mode].contains(&"160000") {
            continue;
        }
        let side =
            |mode: &str, id: &str| (mode != "000000").then(|| (mode.to_owned(), id.to_owned()));
        found.push(Difference {
            path: path.to_vec(),
            from: side(from_mode, from),
            to: side(to_mode, to),
        });
    }
    found
}

/// Files changed and lines added and removed between two pictures.
pub(crate) async fn counts(place: &Place, from: &str, to: &str) -> Result<(u32, u32, u32)> {
    let out = compare(place, from, to, &["--numstat"], None, MAX_OUTPUT)
        .await?
        .0;
    let mut sum = (0, 0, 0);
    for line in String::from_utf8_lossy(&out).lines() {
        let mut words = line.split('\t');
        // "-" for a file that is not text.
        let mut number = || words.next().and_then(|word| word.parse().ok()).unwrap_or(0);
        sum = (sum.0 + 1, sum.1 + number(), sum.2 + number());
    }
    Ok(sum)
}

/// The difference between two pictures as text, of one file or of all, with `context` unchanged
/// lines around each change, and whether it is whole.
pub(crate) async fn text(
    place: &Place,
    from: &str,
    to: &str,
    path: Option<&str>,
    context: Option<u32>,
) -> Result<(String, bool)> {
    let around = format!("--unified={}", context.unwrap_or(3));
    let how = ["--patch", around.as_str()];
    let (out, whole) = compare(place, from, to, &how, path, MAX_DIFF).await?;
    Ok((String::from_utf8_lossy(&out).into_owned(), whole))
}

async fn compare(
    place: &Place,
    from: &str,
    to: &str,
    how: &[&str],
    path: Option<&str>,
    cap: u64,
) -> Result<(Vec<u8>, bool)> {
    let (from, to) = (format!("{from}:files"), format!("{to}:files"));
    let mut asked = vec![
        "-c",
        "core.quotePath=false",
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--no-color",
        "--ignore-submodules=all",
        "--src-prefix=a/",
        "--dst-prefix=b/",
    ];
    asked.extend(how);
    asked.extend([from.as_str(), to.as_str(), "--"]);
    let only = path.unwrap_or(&place.scope);
    asked.extend(Some(only).filter(|only| !only.is_empty()));
    git_capped(&place.top, None, &asked, None, cap).await
}

/// The bytes on disk of the files that were changed when `picture` was taken.
async fn exact_files(top: &Path, picture: &str) -> Result<BTreeMap<Vec<u8>, String>> {
    let tree = format!("{picture}:exact");
    if line(
        top,
        None,
        &["rev-parse", "--verify", "--quiet", &tree],
        None,
    )
    .await
    .is_err()
    {
        return Ok(BTreeMap::new());
    }
    let out = git(
        top,
        None,
        &["ls-tree", "-r", "-z", "--full-tree", &tree],
        None,
    )
    .await?;
    Ok(out
        .split(|byte| *byte == 0)
        .filter_map(|entry| {
            let tab = entry.iter().position(|byte| *byte == b'\t')?;
            let about = String::from_utf8_lossy(&entry[..tab]);
            Some((
                entry[tab + 1..].to_vec(),
                about.split(' ').nth(2)?.to_owned(),
            ))
        })
        .collect())
}

/// The names Git ignored when `picture` was taken; folders end with `/`.
async fn ignored_names(top: &Path, picture: &str) -> Result<HashSet<Vec<u8>>> {
    let blob = format!("{picture}:ignored");
    if line(
        top,
        None,
        &["rev-parse", "--verify", "--quiet", &blob],
        None,
    )
    .await
    .is_err()
    {
        return Ok(HashSet::new());
    }
    let out = git(top, None, &["cat-file", "blob", &blob], None).await?;
    Ok(out
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(<[u8]>::to_vec)
        .collect())
}

/// Every folder `path` is in, from the top, each ending with `/`.
fn folders(path: &[u8]) -> impl Iterator<Item = &[u8]> {
    path.iter()
        .enumerate()
        .filter(|(_, byte)| **byte == b'/')
        .map(|(at, _)| &path[..=at])
}

/// Splits `wanted`, the way from a picture of now to `goal`, into what can be done and what has
/// to stay as it is because a file no picture holds would be lost.
pub(crate) async fn safe(
    place: &Place,
    goal: &str,
    wanted: Vec<Difference>,
) -> Result<(Vec<Difference>, Vec<Difference>)> {
    let ignored = ignored_names(&place.top, goal).await?;
    let place = place.clone();
    tokio::task::spawn_blocking(move || split_safe(&place, &ignored, wanted))
        .await
        .map_err(|_| Problem::Git("the storage worker stopped.".into()))
}

fn split_safe(
    place: &Place,
    ignored: &HashSet<Vec<u8>>,
    wanted: Vec<Difference>,
) -> (Vec<Difference>, Vec<Difference>) {
    let removed: HashSet<Vec<u8>> = wanted
        .iter()
        .filter(|file| file.to.is_none())
        .map(|file| file.path.clone())
        .collect();
    let in_the_way = |path: &[u8]| {
        for folder in folders(path) {
            let folder = &folder[..folder.len() - 1];
            match std::fs::symlink_metadata(on_disk(place, folder)) {
                Ok(about) if about.is_dir() => {}
                // A file where the folder was: it goes back first when the picture of now has it.
                Ok(_) => return !removed.contains(folder),
                Err(_) => return false,
            }
        }
        std::fs::symlink_metadata(on_disk(place, path)).is_ok()
    };
    let (mut can, mut stay): (Vec<_>, Vec<_>) = wanted.into_iter().partition(|file| {
        match (&file.from, &file.to) {
            // Not in the picture of now, yet something is there: Git ignores it today.
            (None, _) => !in_the_way(&file.path),
            // Ignored then and so not in that picture: it may be older than the turn.
            (_, None) => {
                !ignored.contains(&file.path)
                    && !folders(&file.path).any(|folder| ignored.contains(folder))
            }
            _ => true,
        }
    });
    // On a disk that ignores case, a file renamed only in case is its own obstacle.
    let same: HashSet<String> = stay.iter().map(lower).collect();
    let (twins, rest) = can.drain(..).partition(|file| same.contains(&lower(file)));
    stay.extend::<Vec<Difference>>(twins);
    (rest, stay)
}

fn lower(file: &Difference) -> String {
    String::from_utf8_lossy(&file.path).to_lowercase()
}

/// Brings `files` to where `goal` has them, all or none. `now` is the picture the person was
/// shown: when the checkout is not like that any more, nothing is done. A picture of the moment
/// before stays under `reference`.
pub(crate) async fn put_back(
    place: &Place,
    now: &str,
    goal: &str,
    files: &[Difference],
    reference: &str,
) -> Result<Picture> {
    let shot = shoot(place).await?;
    let top = place.top.as_path();
    if shot.picture.files != line(top, None, &["rev-parse", &format!("{now}:files")], None).await? {
        return Err(Problem::Moved);
    }
    if !holds(place, &shot.picture.id, files).await? {
        return Err(Problem::Moved);
    }
    keep(top, reference, &shot.picture.id).await?;
    let mut changes = Vec::new();
    for file in files {
        // An object of only zeros takes the file out, whatever the length of names here.
        let (mode, id) = match (&file.to, &file.from) {
            (Some((mode, id)), _) => (mode.as_str(), id.clone()),
            (None, Some((_, id))) => ("0", "0".repeat(id.len())),
            (None, None) => continue,
        };
        changes.extend_from_slice(format!("{mode} {id}\t").as_bytes());
        changes.extend_from_slice(&file.path);
        changes.push(0);
    }
    let goal_index = format!("{}-goal", shot.index);
    let copied = std::fs::copy(
        path_in_workspace(top, &shot.index),
        path_in_workspace(top, &goal_index),
    );
    copied.map_err(|error| Problem::Git(error.to_string()))?;
    let update = ["update-index", "-z", "--add", "--replace", "--index-info"];
    git(top, Some(&goal_index), &update, Some(changes)).await?;
    let target = line(top, Some(&goal_index), &["write-tree"], None).await?;
    // The person's index may know a file by an older time, as after files went back once. The
    // switch would take it for changed; this compares what is in it.
    let refresh = ["update-index", "-q", "--refresh"];
    git(top, Some(&shot.index), &refresh, None).await?;
    // Git's own switch between two trees: it looks at every file first and changes none when one
    // is not as the picture of now has it.
    let switch = ["read-tree", "-m", "-u", &shot.picture.files, &target];
    let done = match git(top, Some(&shot.index), &switch, None).await {
        Ok(_) => write_exact(place, goal, files).await,
        failed => failed.map(|_| ()),
    };
    if let Err(problem) = done {
        // A full disk, or a file another program holds open on Windows.
        let untouched = shoot(place)
            .await
            .is_ok_and(|after| after.picture.files == shot.picture.files);
        return Err(match problem {
            Problem::Git(why) if !untouched => Problem::Partly(why),
            other => other,
        });
    }
    Ok(shot.picture.clone())
}

/// Whether `picture` really has what is on disk of every file that is about to be written over.
/// Git does not look at files it was told to assume unchanged.
async fn holds(place: &Place, picture: &str, files: &[Difference]) -> Result<bool> {
    let top = place.top.as_path();
    let there: Vec<(&Vec<u8>, &String)> = files
        .iter()
        .filter_map(|file| Some((&file.path, file.from.as_ref()?)))
        // A link has no content of its own to compare.
        .filter(|(path, (mode, _))| mode != "120000" && !path.contains(&b'\n'))
        .map(|(path, (_, id))| (path, id))
        .collect();
    if there.is_empty() {
        return Ok(true);
    }
    let paths: Vec<Vec<u8>> = there.iter().map(|(path, _)| (*path).clone()).collect();
    let list = each_ended(&paths, b'\n');
    let bytes = ["hash-object", "--no-filters", "--stdin-paths"];
    let stored = ["hash-object", "--stdin-paths"];
    let (exact, bytes, stored) = tokio::try_join!(
        exact_files(top, picture),
        line(top, None, &bytes, Some(list.clone())),
        line(top, None, &stored, Some(list)),
    )?;
    Ok(there
        .into_iter()
        .zip(bytes.lines().zip(stored.lines()))
        .all(|((path, id), (bytes, stored))| {
            id == bytes || id == stored || exact.get(path).is_some_and(|exact| exact == bytes)
        }))
}

/// Gives files Git wrote in its own form (line endings, filters) the bytes the picture has.
async fn write_exact(place: &Place, goal: &str, files: &[Difference]) -> Result<()> {
    let top = place.top.as_path();
    let exact = exact_files(top, goal).await?;
    let wanted: Vec<(&Vec<u8>, &String)> = files
        .iter()
        .filter(|file| file.to.is_some())
        .filter_map(|file| exact.get_key_value(&file.path))
        .collect();
    if wanted.is_empty() {
        return Ok(());
    }
    let paths: Vec<Vec<u8>> = wanted.iter().map(|(path, _)| (*path).clone()).collect();
    let ask = ["hash-object", "--no-filters", "--stdin-paths"];
    let written = line(top, None, &ask, Some(each_ended(&paths, b'\n'))).await?;
    for ((path, id), written) in wanted.into_iter().zip(written.lines()) {
        if id != written {
            let bytes = git(top, None, &["cat-file", "blob", id], None).await?;
            tokio::fs::write(on_disk(place, path), bytes)
                .await
                .map_err(|error| Problem::Git(error.to_string()))?;
        }
    }
    Ok(())
}

/// What makes this a bad moment to put files back: a merge, a rebase or the like is going on.
pub(crate) fn unfinished(place: &Place) -> Option<&'static str> {
    [
        ("MERGE_HEAD", "A merge"),
        ("rebase-merge", "A rebase"),
        ("rebase-apply", "A rebase"),
        ("CHERRY_PICK_HEAD", "A cherry-pick"),
        ("REVERT_HEAD", "A revert"),
        ("BISECT_LOG", "A bisect"),
    ]
    .into_iter()
    .find(|(name, _)| path_in_workspace(&place.top, &format!("{}/{name}", place.git_dir)).exists())
    .map(|(_, what)| what)
}

/// Every ref of Noyce's in the repository at `common`.
pub(crate) async fn refs(common: &Path) -> Result<Vec<String>> {
    if !common.is_dir() {
        return Ok(Vec::new());
    }
    let list = ["--git-dir=.", "for-each-ref", "--format=%(refname)", REFS];
    let out = git(common, None, &list, None).await?;
    Ok(String::from_utf8_lossy(&out)
        .lines()
        .map(str::to_owned)
        .collect())
}

/// Takes refs out of the repository at `common`; Git clears what nothing else needs in its own
/// time. A repository that is gone took its pictures with it.
pub(crate) async fn drop_refs(common: &Path, references: &[String]) -> Result<()> {
    if !common.is_dir() {
        return Ok(());
    }
    let list: String = references
        .iter()
        .map(|reference| format!("delete {reference}\n"))
        .collect();
    let update = ["--git-dir=.", "update-ref", "--stdin"];
    git(common, None, &update, Some(list.into_bytes()))
        .await
        .map(|_| ())
}

#[cfg(test)]
#[path = "file_picture_tests.rs"]
mod tests;
