use super::*;

fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// The folder by its real path, in the form Git reads and writes on Windows too.
fn real(home: &tempfile::TempDir) -> PathBuf {
    crate::update::plain(home.path().canonicalize().expect("path"))
}

/// A repository with one commit: `kept.txt`, `edited.txt`, `gone.txt` and a rule for `*.log`.
fn repo() -> (tempfile::TempDir, PathBuf) {
    let home = tempfile::tempdir().expect("dir");
    let top = real(&home).join("app");
    std::fs::create_dir(&top).expect("top");
    git_in(&top, &["init", "-q", "-b", "main"]);
    // Whatever this computer is set to, these repositories store what is on disk.
    git_in(&top, &["config", "core.autocrlf", "false"]);
    write(&top, ".gitignore", "*.log\n");
    for name in ["kept.txt", "edited.txt", "gone.txt"] {
        write(&top, name, "one\n");
    }
    git_in(&top, &["add", "."]);
    git_in(&top, &["commit", "-qm", "first"]);
    (home, top)
}

fn write(top: &Path, name: &str, text: &str) {
    let path = top.join(name);
    std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
    std::fs::write(path, text).expect("write");
}

fn read(top: &Path, name: &str) -> Option<String> {
    std::fs::read(top.join(name))
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

async fn shot(top: &Path, name: &str) -> (Place, Picture) {
    let place = place(top).await.expect("place");
    let picture = take(&place, &format!("refs/noyce/test/{name}"))
        .await
        .expect("picture");
    (place, picture)
}

fn names(files: &[Difference]) -> Vec<String> {
    files
        .iter()
        .map(|file| String::from_utf8_lossy(&file.path).into_owned())
        .collect()
}

/// Goes back to `goal` the way the app does; gives the picture of just before and what stayed.
async fn go_back(top: &Path, goal: &Picture) -> (Picture, Vec<String>) {
    let (place, now) = shot(top, "now").await;
    let all = differences(&place, &now.id, &goal.id).await.expect("list");
    let (can, stay) = safe(&place, &goal.id, all).await.expect("safe");
    let before = put_back(&place, &now.id, &goal.id, &can, "refs/noyce/test/undo")
        .await
        .expect("put back");
    (before, names(&stay))
}

#[tokio::test]
async fn a_picture_leaves_index_history_and_files_alone_and_runs_no_hook() {
    let (_home, top) = repo();
    let marker = top.parent().expect("home").join("hook-ran");
    for hook in ["post-index-change", "reference-transaction", "pre-commit"] {
        let path = top.join(".git/hooks").join(hook);
        write(
            &top,
            &format!(".git/hooks/{hook}"),
            &format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("mode");
        }
        assert!(path.exists());
    }
    write(&top, "edited.txt", "staged\n");
    git_in(
        &top,
        &["-c", "core.hooksPath=/dev/null", "add", "edited.txt"],
    );
    write(&top, "edited.txt", "on disk\n");
    write(&top, "new dir/new.txt", "new\n");
    write(&top, "secret.log", "ignored\n");
    let _ = std::fs::remove_file(&marker);
    let state = |top: &Path| {
        (
            std::fs::read(top.join(".git/index")).expect("index"),
            git_in(top, &["--no-optional-locks", "status", "--porcelain"]),
            git_in(top, &["log", "--all", "--format=%H"]),
            git_in(top, &["branch", "--list"]),
        )
    };
    let before = state(&top);

    let (_, picture) = shot(&top, "one").await;

    assert_eq!(state(&top), before);
    assert!(!marker.exists(), "a hook ran");
    let show = |path: &str| git_in(&top, &["show", &format!("{}:files/{path}", picture.id)]);
    assert_eq!(show("edited.txt"), "on disk");
    assert_eq!(show("new dir/new.txt"), "new");
    let all = git_in(&top, &["ls-tree", "-r", "--name-only", &picture.files]);
    assert!(!all.contains("secret.log"), "{all}");
    assert_eq!(picture.branch, "main");
    assert_eq!(picture.head, git_in(&top, &["rev-parse", "HEAD"]));
    let left: Vec<_> = std::fs::read_dir(top.join(".git"))
        .expect("git dir")
        .filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()))
        .filter(|name| name.starts_with("noyce-files"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[tokio::test]
async fn a_picture_outlives_a_clean_up_of_the_repository_until_its_ref_goes() {
    let (_home, top) = repo();
    write(&top, "new.txt", "only here\n");
    let (place, picture) = shot(&top, "one").await;
    std::fs::remove_file(top.join("new.txt")).expect("remove");
    git_in(&top, &["gc", "-q", "--prune=now"]);
    let file = format!("{}:files/new.txt", picture.id);
    assert_eq!(git_in(&top, &["show", &file]), "only here");

    // One that is already gone does not keep the others.
    let refs = ["refs/noyce/test/none".into(), "refs/noyce/test/one".into()];
    drop_refs(&place.common, &refs).await.expect("dropped");
    assert_eq!(git_in(&top, &["for-each-ref", "refs/noyce"]), "");
    drop_refs(Path::new("/no/such/repository"), &refs)
        .await
        .expect("a repository that is gone needs nothing");
}

#[tokio::test]
async fn a_worktree_has_its_own_files_and_its_pictures_stay_when_it_is_removed() {
    let (home, top) = repo();
    let tree = real(&home).join("tree");
    let spelled = tree.to_string_lossy().into_owned();
    git_in(&top, &["worktree", "add", "-q", "-b", "side", &spelled]);
    write(&tree, "edited.txt", "in the worktree\n");
    write(&top, "edited.txt", "in the first checkout\n");
    let (place, before) = shot(&tree, "tree").await;
    assert_eq!(place.top, tree);
    assert_eq!(before.branch, "side");
    write(&tree, "edited.txt", "later\n");
    go_back(&tree, &before).await;
    assert_eq!(
        read(&tree, "edited.txt").as_deref(),
        Some("in the worktree\n")
    );
    assert_eq!(
        read(&top, "edited.txt").as_deref(),
        Some("in the first checkout\n")
    );
    git_in(&top, &["worktree", "remove", "--force", &spelled]);
    assert!(git_in(&top, &["for-each-ref", "refs/noyce"]).contains("refs/noyce/test/tree"));
    drop_refs(&place.common, &["refs/noyce/test/tree".into()])
        .await
        .expect("the repository is still there");
}

#[tokio::test]
async fn a_chat_in_a_subfolder_sees_and_changes_only_that_folder() {
    let (_home, top) = repo();
    write(&top, "pkg/[a].txt", "one\n");
    let pkg = top.join("pkg");
    let (place, before) = shot(&pkg, "before").await;
    assert_eq!(
        (place.top.as_path(), place.scope.as_str()),
        (top.as_path(), "pkg/")
    );
    write(&top, "pkg/[a].txt", "two\n");
    write(&top, "edited.txt", "elsewhere\n");
    git_in(&top, &["add", "edited.txt"]);
    let (place, after) = shot(&pkg, "after").await;
    let found = differences(&place, &before.id, &after.id)
        .await
        .expect("list");
    assert_eq!(names(&found), ["pkg/[a].txt"]);
    assert_eq!(
        counts(&place, &before.id, &after.id).await.expect("counts"),
        (1, 1, 1)
    );
    go_back(&pkg, &before).await;
    assert_eq!(read(&top, "pkg/[a].txt").as_deref(), Some("one\n"));
    assert_eq!(read(&top, "edited.txt").as_deref(), Some("elsewhere\n"));
}

#[tokio::test]
async fn files_go_back_and_forth_and_nothing_else_moves() {
    let (_home, top) = repo();
    write(&top, "edited.txt", "mine, not committed\n");
    write(&top, "-new & \u{e9}.txt", "new before\n");
    let (_, before) = shot(&top, "before").await;

    write(&top, "edited.txt", "the agent's\n");
    std::fs::remove_file(top.join("gone.txt")).expect("remove");
    std::fs::remove_file(top.join("-new & \u{e9}.txt")).expect("remove");
    write(&top, "made/by agent.txt", "made\n");
    // A file where a folder goes, and the other way round.
    write(&top, "kept.txt.d/inner.txt", "inner\n");
    git_in(&top, &["add", "made"]);
    let index = std::fs::read(top.join(".git/index")).expect("index");
    let head = git_in(&top, &["rev-parse", "HEAD"]);

    let (undo, stay) = go_back(&top, &before).await;
    assert!(stay.is_empty(), "{stay:?}");
    assert_eq!(
        read(&top, "edited.txt").as_deref(),
        Some("mine, not committed\n")
    );
    assert_eq!(read(&top, "gone.txt").as_deref(), Some("one\n"));
    assert_eq!(
        read(&top, "-new & \u{e9}.txt").as_deref(),
        Some("new before\n")
    );
    assert_eq!(read(&top, "kept.txt").as_deref(), Some("one\n"));
    assert!(!top.join("made").exists() && !top.join("kept.txt.d").exists());
    assert_eq!(std::fs::read(top.join(".git/index")).expect("index"), index);
    assert_eq!(git_in(&top, &["rev-parse", "HEAD"]), head);

    let (_, stay) = go_back(&top, &undo).await;
    assert!(stay.is_empty(), "{stay:?}");
    assert_eq!(read(&top, "edited.txt").as_deref(), Some("the agent's\n"));
    assert_eq!(read(&top, "made/by agent.txt").as_deref(), Some("made\n"));
    assert_eq!(
        read(&top, "kept.txt.d/inner.txt").as_deref(),
        Some("inner\n")
    );
    assert_eq!(read(&top, "gone.txt"), None);
    assert_eq!(read(&top, "-new & \u{e9}.txt"), None);
}

#[tokio::test]
async fn a_file_that_became_a_folder_goes_back() {
    let (_home, top) = repo();
    let (_, before) = shot(&top, "before").await;
    std::fs::remove_file(top.join("gone.txt")).expect("remove");
    write(&top, "gone.txt/inside.txt", "inside\n");
    let (undo, stay) = go_back(&top, &before).await;
    // A folder in the way is not taken apart: what can be done is, and the rest is named.
    assert_eq!(stay, ["gone.txt"]);
    go_back(&top, &undo).await;
    assert_eq!(
        read(&top, "gone.txt/inside.txt").as_deref(),
        Some("inside\n")
    );

    write(&top, "was/folder.txt", "in a folder\n");
    let (_, before) = shot(&top, "folder").await;
    std::fs::remove_dir_all(top.join("was")).expect("remove");
    write(&top, "was", "now a file\n");
    let (_, stay) = go_back(&top, &before).await;
    assert!(stay.is_empty(), "{stay:?}");
    assert_eq!(
        read(&top, "was/folder.txt").as_deref(),
        Some("in a folder\n")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn links_and_the_right_to_run_a_file_go_back() {
    use std::os::unix::fs::PermissionsExt as _;
    let (home, top) = repo();
    let outside = home.path().join("outside.txt");
    std::fs::write(&outside, "outside\n").expect("write");
    let run = top.join("kept.txt");
    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o755)).expect("mode");
    std::os::unix::fs::symlink(&outside, top.join("link")).expect("link");
    let (_, before) = shot(&top, "before").await;
    std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o644)).expect("mode");
    std::fs::remove_file(top.join("link")).expect("remove");
    write(&top, "link", "a file now\n");
    go_back(&top, &before).await;
    assert_ne!(
        std::fs::metadata(&run).expect("file").permissions().mode() & 0o111,
        0
    );
    assert_eq!(std::fs::read_link(top.join("link")).expect("link"), outside);
    assert_eq!(
        std::fs::read_to_string(&outside).expect("read"),
        "outside\n"
    );
}

#[tokio::test]
async fn windows_line_endings_come_back_byte_for_byte() {
    let (_home, top) = repo();
    // As Git for Windows is set up, and as many repositories ask for in `.gitattributes`.
    git_in(&top, &["config", "core.autocrlf", "true"]);
    write(
        &top,
        ".gitattributes",
        "*.bat text eol=crlf\n*.sh text eol=lf\n",
    );
    let files = [
        ("windows.txt", "one\r\ntwo\r\n"),
        ("mixed.txt", "one\r\ntwo\nthree\r\n"),
        ("unix.txt", "one\ntwo\n"),
        ("run.bat", "echo one\r\n"),
        ("run.sh", "echo one\n"),
        ("edited.txt", "edited\r\n"),
    ];
    for (name, text) in files {
        write(&top, name, text);
    }
    let (_, before) = shot(&top, "before").await;
    for (name, _) in files {
        write(&top, name, "changed\n");
    }
    std::fs::remove_file(top.join("mixed.txt")).expect("remove");
    go_back(&top, &before).await;
    for (name, text) in files {
        assert_eq!(read(&top, name).as_deref(), Some(text), "{name}");
    }
}

#[tokio::test]
async fn a_repository_that_stores_windows_line_endings_goes_back_too() {
    let (_home, top) = repo();
    write(&top, "stored.txt", "one\r\n");
    git_in(&top, &["add", "."]);
    git_in(&top, &["commit", "-qm", "crlf inside"]);
    git_in(&top, &["config", "core.autocrlf", "true"]);
    let (_, before) = shot(&top, "before").await;
    write(&top, "stored.txt", "two\r\n");
    go_back(&top, &before).await;
    assert_eq!(read(&top, "stored.txt").as_deref(), Some("one\r\n"));
}

#[tokio::test]
async fn a_file_git_ignores_now_or_ignored_then_is_never_lost() {
    let (_home, top) = repo();
    write(&top, "notes.txt", "before\n");
    write(&top, "old.log", "older than the turn\n");
    write(&top, "cache/data.bin", "older too\n");
    write(&top, ".gitignore", "*.log\ncache/\n");
    let (_, before) = shot(&top, "before").await;

    // The agent has Git ignore the notes, and no longer the logs and the cache.
    write(&top, ".gitignore", "notes.txt\n");
    write(&top, "notes.txt", "written after Git stopped looking\n");
    let (_, mut stay) = go_back(&top, &before).await;
    stay.sort();
    assert_eq!(stay, ["cache/data.bin", "notes.txt", "old.log"]);
    assert_eq!(read(&top, ".gitignore").as_deref(), Some("*.log\ncache/\n"));
    assert_eq!(
        read(&top, "notes.txt").as_deref(),
        Some("written after Git stopped looking\n")
    );
    assert_eq!(
        read(&top, "old.log").as_deref(),
        Some("older than the turn\n")
    );
    assert_eq!(read(&top, "cache/data.bin").as_deref(), Some("older too\n"));
}

#[tokio::test]
async fn a_repository_inside_the_checkout_is_left_alone() {
    let (_home, top) = repo();
    write(&top, "inner/file.txt", "plain\n");
    let (_, before) = shot(&top, "before").await;
    git_in(&top.join("inner"), &["init", "-q"]);
    write(&top, "inner/file.txt", "work in the inner repository\n");
    write(&top, "edited.txt", "two\n");
    let (_, stay) = go_back(&top, &before).await;
    assert_eq!(stay, ["inner/file.txt"]);
    assert_eq!(
        read(&top, "inner/file.txt").as_deref(),
        Some("work in the inner repository\n")
    );
    assert_eq!(read(&top, "edited.txt").as_deref(), Some("one\n"));
}

#[tokio::test]
async fn nothing_is_put_back_when_a_file_is_not_as_the_person_was_shown() {
    let (_home, top) = repo();
    let (_, before) = shot(&top, "before").await;
    write(&top, "edited.txt", "two\n");
    write(&top, "gone.txt", "two\n");
    let (place, now) = shot(&top, "now").await;
    let list = differences(&place, &now.id, &before.id)
        .await
        .expect("list");
    // Same length, right after the picture: only a real look at the content finds it.
    write(&top, "gone.txt", "six\n");
    let done = put_back(&place, &now.id, &before.id, &list, "refs/noyce/test/undo").await;
    assert_eq!(done, Err(Problem::Moved));
    assert_eq!(read(&top, "edited.txt").as_deref(), Some("two\n"));
    assert_eq!(read(&top, "gone.txt").as_deref(), Some("six\n"));

    // Git was told not to look at this one, so no picture of now has what is in it.
    write(&top, "gone.txt", "two\n");
    let (_, goal) = shot(&top, "goal").await;
    write(&top, "gone.txt", "one\n");
    git_in(&top, &["update-index", "--assume-unchanged", "gone.txt"]);
    write(&top, "gone.txt", "hidden from Git\n");
    let (place, now) = shot(&top, "now").await;
    let list = differences(&place, &now.id, &goal.id).await.expect("list");
    assert_eq!(names(&list), ["gone.txt"]);
    let done = put_back(&place, &now.id, &goal.id, &list, "refs/noyce/test/undo").await;
    assert_eq!(done, Err(Problem::Moved));
    assert_eq!(read(&top, "gone.txt").as_deref(), Some("hidden from Git\n"));
}

#[tokio::test]
async fn an_unsolved_merge_is_seen_and_its_files_are_in_the_picture() {
    let (_home, top) = repo();
    git_in(&top, &["switch", "-qc", "side"]);
    write(&top, "edited.txt", "side\n");
    git_in(&top, &["commit", "-qam", "side"]);
    git_in(&top, &["switch", "-q", "main"]);
    write(&top, "edited.txt", "main\n");
    git_in(&top, &["commit", "-qam", "main"]);
    let (place, calm) = shot(&top, "calm").await;
    assert!(!calm.unmerged && unfinished(&place).is_none());
    let merge = std::process::Command::new("git")
        .args(["-c", "user.name=T", "-c", "user.email=t@t", "merge", "side"])
        .current_dir(&top)
        .output()
        .expect("git");
    assert!(!merge.status.success(), "the merge has to stop");
    let (place, picture) = shot(&top, "merge").await;
    assert!(picture.unmerged);
    assert_eq!(unfinished(&place), Some("A merge"));
    let file = format!("{}:files/edited.txt", picture.id);
    assert!(git_in(&top, &["show", &file]).contains("<<<<<<<"));
}

#[tokio::test]
async fn a_new_repository_without_a_commit_has_pictures() {
    let home = tempfile::tempdir().expect("dir");
    git_in(home.path(), &["init", "-q", "-b", "main"]);
    write(home.path(), "a.txt", "one\n");
    let (_, before) = shot(home.path(), "before").await;
    assert_eq!((before.head.as_str(), before.branch.as_str()), ("", "main"));
    write(home.path(), "a.txt", "two\n");
    go_back(home.path(), &before).await;
    assert_eq!(read(home.path(), "a.txt").as_deref(), Some("one\n"));
}

#[tokio::test]
async fn what_is_too_much_or_not_in_git_is_said() {
    let (_home, top) = repo();
    let big = std::fs::File::create(top.join("big.bin")).expect("file");
    big.set_len(MAX_BYTES + 1).expect("size");
    let place = place(&top).await.expect("place");
    assert_eq!(
        take(&place, "refs/noyce/test/big").await,
        Err(Problem::TooBig)
    );
    std::fs::remove_file(top.join("big.bin")).expect("remove");
    std::fs::create_dir(top.join("many")).expect("folder");
    for n in 0..=MAX_FILES {
        std::fs::write(top.join("many").join(n.to_string()), "").expect("write");
    }
    assert_eq!(
        take(&place, "refs/noyce/test/many").await,
        Err(Problem::TooMany)
    );
    assert_eq!(git_in(&top, &["for-each-ref", "refs/noyce"]), "");
    assert_eq!(
        Problem::TooBig.to_string(),
        "More than 10 MB of new and changed files."
    );

    let plain = tempfile::tempdir().expect("dir");
    assert_eq!(super::place(plain.path()).await, Err(Problem::NotGit));
}

#[tokio::test]
async fn a_diff_shows_one_file_or_all_and_says_when_it_is_cut() {
    let (_home, top) = repo();
    let (_, before) = shot(&top, "before").await;
    write(&top, "edited.txt", "two\n");
    write(&top, "caf\u{e9}.txt", "new\n");
    let (place, after) = shot(&top, "after").await;
    let (all, whole) = text(&place, &before.id, &after.id, None, None)
        .await
        .expect("diff");
    assert!(
        whole && all.contains("+two") && all.contains("b/caf\u{e9}.txt"),
        "{all}"
    );
    let (one, _) = text(&place, &before.id, &after.id, Some("edited.txt"), Some(0))
        .await
        .expect("diff");
    assert!(one.contains("+two") && !one.contains("caf"), "{one}");
    write(&top, "edited.txt", &"a long line\n".repeat(200_000));
    let (place, after) = shot(&top, "long").await;
    let (cut, whole) = text(&place, &before.id, &after.id, None, None)
        .await
        .expect("diff");
    assert!(!whole);
    assert_eq!(cut.len() as u64, MAX_DIFF);
}

/// On a disk that ignores case, `Name.txt` is there when only `name.txt` is. Neither may be
/// touched: taking one away would take the other.
#[test]
fn a_file_renamed_only_in_case_keeps_its_twin() {
    let home = tempfile::tempdir().expect("dir");
    write(home.path(), "Name.txt", "there\n");
    let place = Place {
        top: home.path().to_owned(),
        git_dir: String::new(),
        common: PathBuf::new(),
        scope: String::new(),
    };
    let object = Some(("100644".to_owned(), "a".repeat(40)));
    let file = |path: &str, from: bool| Difference {
        path: path.into(),
        from: object.clone().filter(|_| from),
        to: object.clone().filter(|_| !from),
    };
    let wanted = vec![
        file("Name.txt", false),
        file("name.txt", true),
        file("b", true),
    ];
    let (can, stay) = split_safe(&place, &HashSet::new(), wanted);
    assert_eq!(names(&can), ["b"]);
    assert_eq!(names(&stay), ["Name.txt", "name.txt"]);
}

#[test]
fn a_wsl_folder_gets_the_copied_index_through_env() {
    let dir = Path::new(r"\\wsl.localhost\Ubuntu\home\me\app");
    let index = "/home/me/app/.git/noyce-files-1";
    let (program, words) = command_line(dir, Some(index), &["write-tree"]);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let (_, argv) = noyce_platform::executables::wsl_workspace_argv(program, dir, &words)
        .expect("valid")
        .expect("a WSL folder");
    let text = argv.join(" ");
    assert!(
        text.starts_with("-d Ubuntu --cd /home/me/app --exec env "),
        "{text}"
    );
    assert!(
        text.contains(&format!("GIT_INDEX_FILE={index} git --no-pager")),
        "{text}"
    );
    assert!(text.ends_with(" write-tree"), "{text}");
    // Without a copied index, and on this computer, Git runs as it is.
    assert_eq!(command_line(dir, None, &["status"]).0, "git");
    assert_eq!(
        command_line(Path::new("/w"), Some(index), &["status"]).0,
        "git"
    );
}

#[test]
fn status_tells_staged_from_changed_and_reads_names_as_they_are() {
    let raw = b"# branch.oid (initial)\0# branch.head (detached)\0\
        1 M. N... 100644 100644 100644 a b staged only.txt\0\
        1 .M N... 100644 100644 100644 a b changed file.txt\0\
        1 .D N... 100644 100644 000000 a b gone.txt\0\
        u UU N... 100644 100644 100644 100644 a b c clash file.txt\0\
        ? new\nline.txt\0? inner/\0! out/\0";
    let status = read_status(raw);
    assert_eq!((status.head.as_str(), status.branch.as_str()), ("", ""));
    assert!(status.unmerged);
    let changed: Vec<&[u8]> = status.changed.iter().map(Vec::as_slice).collect();
    assert_eq!(
        changed,
        [
            b"changed file.txt".as_slice(),
            b"gone.txt",
            b"clash file.txt",
            b"new\nline.txt"
        ]
    );
    assert_eq!(status.ignored, [b"out/".to_vec()]);
}
