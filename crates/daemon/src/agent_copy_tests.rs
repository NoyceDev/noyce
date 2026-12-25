use super::*;

fn log(dir: &Path, name: &str, lines: &[Value]) -> (PathBuf, Vec<u64>) {
    let (mut text, mut starts) = (String::new(), Vec::new());
    for line in lines {
        starts.push(text.len() as u64);
        text.push_str(&format!("{line}\n"));
    }
    let path = dir.join(name);
    std::fs::write(&path, text).expect("log");
    (path, starts)
}

fn started(turn: &str) -> Value {
    json!({"type":"event_msg","payload":{"type":"task_started","turn_id":turn}})
}

fn said(role: &str) -> Value {
    json!({"type":"response_item","payload":{"type":"message","role":role,"content":[]}})
}

fn meta(base: Value) -> Value {
    json!({"type":"session_meta","payload":{"id":"t","history_base":base}})
}

async fn known(logs: &[&Path]) -> Db {
    let mut db = Database::open_in_memory().expect("db");
    for log in logs {
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: log.to_string_lossy().into_owned(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: String::new(),
            last_ingested_at: chrono::Utc::now(),
        };
        db.commit_batch(&[], &[], &[], &[], &[], &checkpoint)
            .expect("log");
    }
    Arc::new(Mutex::new(db))
}

/// Codex copies whole turns only, so the turn before the message is what is asked for.
#[tokio::test]
async fn the_turn_before_a_codex_message_is_found() {
    let dir = tempfile::tempdir().expect("dir");
    let (path, at) = log(
        dir.path(),
        "rollout-x-one.jsonl",
        &[
            meta(Value::Null),
            json!("a line of a newer version"),
            started("t1"),
            said("developer"),
            said("user"),
            said("assistant"),
            started("t2"),
            said("user"),
            json!({"type":"response_item","payload":{"type":"function_call","name":"shell"}}),
            said("user"),
            started("t3"),
            said("user"),
        ],
    );
    let db = known(&[]).await;
    let before = |line: usize| turn_before(&db, path.clone(), at[line]);
    assert_eq!(
        before(4).await,
        Ok(None),
        "the first message of the session"
    );
    assert_eq!(before(7).await, Ok(Some("t1".into())));
    assert_eq!(before(9).await, Ok(None), "sent while the agent worked");
    assert_eq!(before(11).await, Ok(Some("t2".into())));
    assert_eq!(before(1).await, Ok(None), "a log without turns");
}

/// A copy's log does not repeat the first one: it names it, and where it goes on from.
#[tokio::test]
async fn the_turn_before_the_first_message_of_a_copy_is_in_the_log_it_came_from() {
    let dir = tempfile::tempdir().expect("dir");
    let (first, at) = log(
        dir.path(),
        "rollout-x-first.jsonl",
        &[started("t1"), said("user"), started("t2"), said("user")],
    );
    let base = |thread: &str, end: u64| json!({"thread_id":thread,"end_byte_offset":end});
    let (second, _) = log(
        dir.path(),
        "rollout-x-second.jsonl",
        &[meta(base("first", at[2]))],
    );
    let (third, end) = log(
        dir.path(),
        "rollout-x-third.jsonl",
        &[meta(base("second", 10_000)), started("t9"), said("user")],
    );
    let db = known(&[&first, &second]).await;
    assert_eq!(
        turn_before(&db, third.clone(), end[2]).await,
        Ok(Some("t1".into()))
    );
    let nothing_known = known(&[]).await;
    assert_eq!(turn_before(&nothing_known, third, end[2]).await, Ok(None));
}

#[test]
fn the_entry_before_a_claude_message_is_read_at_its_place() {
    let dir = tempfile::tempdir().expect("dir");
    let (path, at) = log(
        dir.path(),
        "x.jsonl",
        &[
            json!({"type":"user","uuid":"one","parentUuid":null}),
            json!({"type":"user","uuid":"two","parentUuid":"answer"}),
        ],
    );
    assert_eq!(parent(&path, at[0]).unwrap(), None);
    assert_eq!(parent(&path, at[1]).unwrap().as_deref(), Some("answer"));
    assert_eq!(parent(&path, at[1] + 3).unwrap(), None, "not a line");
    assert_eq!(parent(&path, 1 << 30).unwrap(), None);
    assert!(parent(&dir.path().join("gone"), 0).is_err());
}

#[test]
fn a_new_session_has_a_random_uuid() {
    let (one, two) = (uuid().unwrap(), uuid().unwrap());
    assert_ne!(one, two);
    let parts: Vec<&str> = one.split('-').collect();
    assert_eq!(
        parts.iter().map(|part| part.len()).collect::<Vec<_>>(),
        [8, 4, 4, 4, 12]
    );
    assert!(parts[2].starts_with('4') && "89ab".contains(&parts[3][..1]));
}

/// A WSL chat's agent is asked in its distribution, where the profile's variables are set too.
#[tokio::test]
async fn a_wsl_session_is_copied_in_its_distribution() {
    let message = Message {
        agent: "codex",
        session: "abc",
        folder: Path::new(r"\\wsl.localhost\Ubuntu\home\me\app"),
        at: 0,
        env: &[("CODEX_HOME".to_owned(), "/home/me/.other".to_owned())],
    };
    let command = command("codex", &["app-server"], &message).await.unwrap();
    let words: Vec<String> = command
        .get_args()
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    assert!(command.get_program().to_string_lossy().contains("wsl"));
    let line = words.join(" ");
    assert!(line.starts_with("-d Ubuntu --cd /home/me/app"), "{line}");
    assert!(line.contains("CODEX_HOME=/home/me/.other"), "{line}");
    assert!(line.ends_with("app-server"), "{line}");
}

/// Agents that are not installed, and those without a way of their own.
#[tokio::test]
async fn without_a_copy_there_is_none_and_no_error() {
    let dir = tempfile::tempdir().expect("dir");
    let (path, at) = log(
        dir.path(),
        "abc.jsonl",
        &[json!({"type":"user","uuid":"two","parentUuid":"answer"})],
    );
    let db = known(&[&path]).await;
    for agent in ["claude-code", "codex", "antigravity", "opencode"] {
        for session in ["abc", "unknown"] {
            let message = Message {
                agent,
                session,
                folder: dir.path(),
                at: at[0],
                env: &[],
            };
            assert_eq!(before(&db, &message).await, None, "{agent} {session}");
        }
    }
}
