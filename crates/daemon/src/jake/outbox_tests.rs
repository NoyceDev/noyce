#![cfg(unix)]
#![allow(clippy::panic)]

use super::engine::{Computer, Engine, cancel_task, new_worktree};
use super::outbox::Outbox;
use super::tests::{Fake, serve};
use super::watch::Watcher;
use crate::automation_runs::{self as runs, RunRequest, RunStatus};
use crate::connections::{Endpoints, Provider, connect_for_test};
use crate::integration_tools::Apis;
use chrono::Utc;
use noyce_core::SessionState;
use noyce_core::approval::{Approval, Decider, Decision};
use noyce_core::jake::{
    AutoStartRule, BriefKind, EventSource, JakeSettings, LoadSnapshot, OutboxState, SourceMapping,
    StepKind, TaskStatus, Template, TrustedAction, WaitReason,
};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::{Database, JakeStepRow, JakeTask};
use serde_json::json;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use tokio::sync::Mutex;

const ID: &str = "linear:NOY-42";

/// A finished task: real git, a stand-in for `gh` and one for Linear.
struct Done {
    dir: tempfile::TempDir,
    db: Arc<Mutex<Database>>,
    linear: Arc<Fake>,
    linear_url: String,
    outbox: Outbox,
    _one: tokio::sync::MutexGuard<'static, ()>,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}: {error}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// Knows one pull request, writes down what it was asked, and refuses while `refuse` exists.
fn gh(dir: &Path) -> String {
    let path = dir.join("gh");
    let script = format!(
        r#"#!/bin/sh
cd '{}'
case "$1 $2" in
"pr view") if [ -f pr ]; then cat pr; else echo "no pull requests found" >&2; exit 1; fi ;;
"pr create")
  [ -f slow ] && sleep 0.4
  if [ -f refuse ]; then echo "GitHub is down" >&2; exit 1; fi
  draft=false; for a in "$@"; do [ "$a" = --draft ] && draft=true; done
  echo "create draft=$draft" >> asked
  printf '%s\n' "$@" > created
  echo '{{"number":7,"url":"https://github.com/acme/shop/pull/7","state":"OPEN","title":"t","isDraft":'$draft'}}' > pr
  echo https://github.com/acme/shop/pull/7 ;;
"pr ready") echo ready >> asked ;;
esac
"#,
        dir.display()
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path.to_string_lossy().into_owned()
}

/// A project with nothing done in it yet.
async fn shop(settings: &JakeSettings) -> Done {
    let one = crate::bot_inbound::tests::SERIAL.lock().await;
    let dir = tempfile::tempdir().unwrap();
    let (origin, repo) = (dir.path().join("origin.git"), dir.path().join("shop"));
    std::fs::create_dir(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    let from = origin.to_string_lossy().into_owned();
    git(dir.path(), &["clone", "-q", &from, "shop"]);
    git(&repo, &["config", "user.name", "t"]);
    git(&repo, &["config", "user.email", "t@example.com"]);
    git(&repo, &["switch", "-q", "-c", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "one"]);
    git(&repo, &["push", "-q", "-u", "origin", "main"]);
    git(&repo, &["remote", "set-head", "origin", "main"]);

    let db = Database::open_in_memory().unwrap();
    db.jake_set_settings(settings).unwrap();
    connect_for_test(
        &db,
        DEFAULT_PROFILE_ID,
        Provider::Linear,
        "lin-token",
        "me",
        None,
    );
    let (linear, url) = serve().await;
    linear.answers(json!({ "data": {
        "issue": { "id": "u1", "identifier": "NOY-42" },
        "commentCreate": { "success": true, "comment": { "id": "c", "url": "https://linear.app/c" } },
    }}));
    let apis = Apis {
        conn: Endpoints {
            linear_api: url.clone(),
            ..Endpoints::live()
        },
        ..Apis::live()
    };
    let db = Arc::new(Mutex::new(db));
    let outbox = Outbox::new(db.clone(), &gh(dir.path()), apis);
    Done {
        dir,
        db,
        linear,
        linear_url: url,
        outbox,
        _one: one,
    }
}

/// A project where Jake finished NOY-42.
async fn done(name: &str, settings: JakeSettings, template: Template) -> Done {
    let done = shop(&settings).await;
    let repo = done.dir.path().join("shop");
    let db = done.db.lock().await;
    let now = Utc::now();
    db.jake_save_task(&JakeTask {
        id: ID.into(),
        source: EventSource::Linear,
        external_id: "NOY-42".into(),
        project_id: "p".into(),
        repo: None,
        ticket_key: "NOY-42".into(),
        title: "Fix export".into(),
        body: "It crashes.".into(),
        url: Some("https://linear.app/acme/issue/NOY-42".into()),
        template,
        status: TaskStatus::Drafted,
        wait: None,
        branch: None,
        auto_started_at: Some(now),
        started_at: Some(now),
        wanted: None,
        created_at: now,
        updated_at: now,
    })
    .unwrap();
    let kinds: &[_] = if template == Template::InvestigateOnly {
        &[(StepKind::Investigate, "codex")]
    } else {
        &[
            (StepKind::Implement, "claude-code"),
            (StepKind::Verify, "codex"),
        ]
    };
    let mut first = None;
    for (seq, (kind, agent)) in (1..).zip(kinds) {
        let request = RunRequest {
            source: "jake".into(),
            source_id: ID.into(),
            event_key: format!("{name}-{}-{seq}", std::process::id()),
            repo: repo.to_string_lossy().into_owned(),
            agent: (*agent).into(),
            prompt: "p".into(),
            ..RunRequest::default()
        };
        let mut run = runs::enqueue(&db, request, None).unwrap();
        run.status = RunStatus::Completed;
        run.output = Some(format!("Report {seq}: an empty export is an empty file."));
        runs::save_one(&db, &run).unwrap();
        db.jake_save_step(&JakeStepRow {
            id: format!("s{seq}"),
            task_id: ID.into(),
            kind: *kind,
            seq,
            agent: Some((*agent).into()),
            model: None,
            run_id: Some(run.id.clone()),
            machine_id: None,
            started_at: now,
            finished_at: Some(now),
            verdict: Some("Finished.".into()),
            state: noyce_core::jake::StepState::Done,
            ..JakeStepRow::default()
        })
        .unwrap();
        first.get_or_insert(run.id.clone());
    }
    let first = first.unwrap();
    if template != Template::InvestigateOnly {
        let tree = new_worktree(&repo, &first, "jake/noy-42").await.unwrap();
        std::fs::write(Path::new(&tree.path).join("export.rs"), "fixed").unwrap();
    }
    drop(db);
    done
}

impl Done {
    async fn task(&self) -> JakeTask {
        self.db.lock().await.jake_task(ID).unwrap().unwrap()
    }
    async fn states(&self) -> Vec<OutboxState> {
        let items = self.db.lock().await.jake_outbox(ID).unwrap();
        items.into_iter().map(|it| it.state).collect()
    }
    async fn briefs(&self) -> Vec<BriefKind> {
        let items = self.db.lock().await.jake_brief_items(false).unwrap();
        items.into_iter().map(|it| it.kind).collect()
    }
    fn asked(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("asked")).unwrap_or_default()
    }
    fn pushed(&self) -> String {
        git(
            &self.dir.path().join("origin.git"),
            &["branch", "--list", "jake/*"],
        )
    }
    /// Comments Linear was sent.
    fn comments(&self) -> Vec<String> {
        let asked = self.linear.asked.lock().unwrap();
        let of =
            |it: &(_, serde_json::Value)| it.1["variables"]["body"].as_str().map(str::to_owned);
        asked.iter().filter_map(of).collect()
    }
    async fn tree(&self) -> Option<PathBuf> {
        let steps = self.db.lock().await.jake_steps(ID).unwrap();
        let tree = super::engine::worktree(&steps)?;
        Some(tree.path.into())
    }
    /// Lets him go on until a card shows, and gives it.
    async fn card(&self) -> Approval {
        let run = self
            .db
            .lock()
            .await
            .jake_steps(ID)
            .unwrap()
            .pop()
            .unwrap()
            .run_id;
        for _ in 0..200 {
            let task = self.task().await;
            self.outbox.tick(&[task]);
            let mut pending = crate::approvals::global().pending();
            pending.retain(|it| Some(&it.session_id) == run.as_ref());
            if let Some(card) = pending.pop() {
                return card;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("no card: {:?}", self.task().await);
    }
    async fn has_project(&self) {
        let project = noyce_core::Project {
            id: "p".into(),
            canonical_key: "github.com/acme/shop".into(),
            repo_root: self.dir.path().join("shop").to_string_lossy().into_owned(),
            name: "shop".into(),
            git_branch: None,
        };
        let read = super::engine_tests::log("projects");
        let mut db = self.db.lock().await;
        db.commit_batch(&[project], &[], &[], &[], &[], &read)
            .unwrap();
    }
    /// One agent does the work and another checks it; only the agents are made up.
    async fn works(&self, repo: &Path) {
        let look = || Computer {
            load: LoadSnapshot::default(),
            agents: vec!["codex", "antigravity"],
        };
        let engine = Engine::on(self.db.clone(), look, self.outbox.clone());
        let mut agents = Vec::new();
        for says in ["Fixed it.", "It works."] {
            engine.tick().await.unwrap();
            let mut run = runs::load(&*self.db.lock().await).unwrap().pop().unwrap();
            if agents.is_empty() {
                let branch = run.request.branch.clone().unwrap();
                let tree = new_worktree(repo, &run.id, &branch).await.unwrap();
                std::fs::write(Path::new(&tree.path).join("export.rs"), "fixed").unwrap();
            }
            run.status = RunStatus::Completed;
            run.output = Some(says.into());
            runs::save_one(&*self.db.lock().await, &run).unwrap();
            agents.push(run.request.agent);
            engine.tick().await.unwrap();
            // A check only where the person wants it.
            let id = &run.request.source_id;
            let task = self.db.lock().await.jake_task(id).unwrap().unwrap();
            if task.template != Template::Fix {
                return;
            }
        }
        assert_ne!(agents[0], agents[1], "another agent checks");
    }
    async fn until(&self, status: TaskStatus) {
        for _ in 0..200 {
            if self.task().await.status == status {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("never {status:?}: {:?}", self.task().await);
    }
}

fn trusting(kinds: &[TrustedAction]) -> JakeSettings {
    JakeSettings {
        trusted: kinds.iter().map(|kind| (*kind, Utc::now())).collect(),
        ..JakeSettings::default()
    }
}

#[tokio::test]
async fn nothing_leaves_the_computer_before_the_yes_and_then_all_of_it_in_order() {
    let done = done("yes", JakeSettings::default(), Template::Fix).await;
    let card = done.card().await;
    assert_eq!(
        (done.asked(), done.pushed()),
        (String::new(), String::new())
    );
    assert!(done.comments().is_empty());
    assert_eq!(done.briefs().await, [BriefKind::DraftReady]);
    let detail = card.detail.unwrap();
    for part in [
        "NOY-42: Fix export",
        "Report 2",
        "Made by Claude Code, checked by Codex",
        "Comment on NOY-42",
    ] {
        assert!(detail.contains(part), "{part}: {detail}");
    }
    let before = done.tree().await.unwrap();
    assert!(
        crate::approvals::global()
            .decide(&card.id, Decision::Allow, Decider::Phone)
            .is_ok()
    );
    done.until(TaskStatus::Published).await;
    assert_eq!(done.asked(), "create draft=false\n");
    assert_eq!(done.pushed(), "jake/noy-42");
    let comments = done.comments();
    assert_eq!(comments.len(), 1);
    assert!(
        comments[0].contains("https://github.com/acme/shop/pull/7"),
        "{comments:?}"
    );
    assert_eq!(done.states().await, [OutboxState::Published; 2]);
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(!before.exists(), "the disk is freed");
}

#[tokio::test]
async fn work_on_a_project_without_a_server_stays_on_its_branch() {
    let done = done("alone", JakeSettings::default(), Template::Fix).await;
    let shop = done.dir.path().join("shop");
    git(&shop, &["remote", "remove", "origin"]);
    let mut task = done.task().await;
    task.source = EventSource::Local;
    done.db.lock().await.jake_save_task(&task).unwrap();
    done.outbox.settle(ID).await.unwrap();
    // No card, which could only fail.
    assert_eq!(done.task().await.status, TaskStatus::Published);
    assert_eq!(done.asked(), "");
    let news = done.db.lock().await.jake_brief_items(true).unwrap();
    let said = &news[0].event.payload_redacted;
    assert!(said.contains("branch jake/noy-42 in "), "{said}");
    let commits = git(&shop, &["log", "--format=%s", "main..jake/noy-42"]);
    assert_eq!(commits.lines().count(), 1, "{commits}");
}

#[tokio::test]
async fn a_no_sends_nothing_and_keeps_the_branch() {
    let done = done("no", JakeSettings::default(), Template::Fix).await;
    let card = done.card().await;
    assert!(
        crate::approvals::global()
            .decide(&card.id, Decision::Deny, Decider::Console)
            .is_ok()
    );
    done.until(TaskStatus::Discarded).await;
    assert_eq!(
        (done.asked(), done.pushed()),
        (String::new(), String::new())
    );
    assert!(done.comments().is_empty());
    let shop = done.dir.path().join("shop");
    assert!(git(&shop, &["log", "-1", "--format=%s", "jake/noy-42"]).contains("NOY-42"));
}

#[tokio::test]
async fn two_yeses_send_once() {
    let done = done("twice", JakeSettings::default(), Template::Fix).await;
    done.card().await;
    let (one, two) = tokio::join!(
        done.outbox.publish(ID, None, None),
        done.outbox.publish(ID, None, None)
    );
    assert!(one.is_ok() != two.is_ok(), "{one:?} {two:?}");
    assert_eq!(done.asked(), "create draft=false\n");
    assert_eq!(done.comments().len(), 1);
}

#[tokio::test]
async fn what_failed_is_told_and_sent_again_without_a_second_pull_request() {
    let done = done("again", JakeSettings::default(), Template::Fix).await;
    let refuse = done.dir.path().join("refuse");
    std::fs::write(&refuse, "").unwrap();
    done.card().await;
    done.outbox.publish(ID, None, None).await.unwrap_err();
    assert_eq!(done.task().await.wait, Some(WaitReason::Approval));
    assert_eq!(
        done.states().await,
        [OutboxState::Failed, OutboxState::Approved]
    );
    assert!(
        done.comments().is_empty(),
        "no comment about a pull request that is not there"
    );
    assert_eq!(done.briefs().await[0], BriefKind::ApprovalWaiting);
    std::fs::remove_file(&refuse).unwrap();
    *done.linear.refuse.lock().unwrap() = Some((500, None));
    done.outbox.publish(ID, None, None).await.unwrap_err();
    assert_eq!(
        done.states().await,
        [OutboxState::Published, OutboxState::Failed]
    );
    *done.linear.refuse.lock().unwrap() = None;
    done.outbox.publish(ID, None, None).await.unwrap();
    assert_eq!(done.asked(), "create draft=false\n");
    assert_eq!(done.task().await.status, TaskStatus::Published);
}

#[tokio::test]
async fn an_early_draft_opens_only_when_trusted_and_the_rest_still_waits() {
    let settings = trusting(&[TrustedAction::DraftPrEarly, TrustedAction::IssueComment]);
    let done = done("early", settings, Template::Fix).await;
    let card = done.card().await;
    assert_eq!(done.asked(), "create draft=true\n");
    assert!(
        done.comments().is_empty(),
        "the comment comes after the pull request"
    );
    crate::approvals::global()
        .decide(&card.id, Decision::Allow, Decider::Console)
        .unwrap();
    done.until(TaskStatus::Published).await;
    assert_eq!(done.asked(), "create draft=true\nready\n");
    assert_eq!(done.comments().len(), 1);
}

#[tokio::test]
async fn what_the_person_trusts_goes_without_a_card() {
    let settings = trusting(&[TrustedAction::PrReady, TrustedAction::IssueComment]);
    let done = done("trust", settings, Template::Fix).await;
    done.outbox.settle(ID).await.unwrap();
    assert_eq!(done.task().await.status, TaskStatus::Published);
    assert_eq!(done.comments().len(), 1);
}

#[tokio::test]
async fn findings_are_offered_as_a_comment() {
    let done = done("look", JakeSettings::default(), Template::InvestigateOnly).await;
    let card = done.card().await;
    assert!(card.detail.unwrap().contains("Looked into by Codex"));
    done.outbox.publish(ID, None, None).await.unwrap();
    assert_eq!(done.asked(), "");
    assert!(done.comments()[0].contains("Report 1"));
}

#[tokio::test]
async fn an_agent_that_changed_nothing_is_a_question() {
    let on = JakeSettings {
        enabled: true,
        ..JakeSettings::default()
    };
    let done = done("nothing", on, Template::Fix).await;
    std::fs::remove_file(done.tree().await.unwrap().join("export.rs")).unwrap();
    done.outbox.settle(ID).await.unwrap();
    assert_eq!(done.task().await.wait, Some(WaitReason::Approval));
    assert!(done.states().await.is_empty());

    // Started again, an agent does it again; what was useless is not offered a second time.
    super::engine::start_task(&*done.db.lock().await, ID, Utc::now()).unwrap();
    let look = || Computer {
        load: LoadSnapshot::default(),
        agents: vec!["codex"],
    };
    let engine = Engine::on(done.db.clone(), look, done.outbox.clone());
    let before = runs::load(&*done.db.lock().await).unwrap().len();
    engine.tick().await.unwrap();
    assert_eq!(done.task().await.status, TaskStatus::Running);
    let steps = done.db.lock().await.jake_steps(ID).unwrap();
    assert_eq!(steps.last().unwrap().kind, StepKind::Implement);
    let after = runs::load(&*done.db.lock().await).unwrap().len();
    assert_eq!(after, before + 1);
    let news = done.db.lock().await.jake_brief_items(true).unwrap();
    let on_it = |it: &&noyce_store::BriefItemRow| it.kind == noyce_core::jake::BriefKind::Working;
    assert_eq!(news.iter().filter(on_it).count(), 1, "he says so again");
}

#[tokio::test]
async fn stopped_while_sending_a_comment_is_a_question_and_a_pull_request_is_asked_for_again() {
    let done = done("crash", JakeSettings::default(), Template::Fix).await;
    done.card().await;
    let stop_at = async |at: usize| {
        let db = done.db.lock().await;
        let items = db.jake_outbox(ID).unwrap();
        for (seq, item) in items.iter().enumerate() {
            let now = if seq < at {
                OutboxState::Published
            } else if seq == at {
                OutboxState::Publishing
            } else {
                OutboxState::Approved
            };
            if item.state != now {
                assert!(
                    db.jake_transition_outbox(&item.id, item.state, now, Utc::now())
                        .unwrap()
                );
            }
        }
        let mut task = db.jake_task(ID).unwrap().unwrap();
        task.status = TaskStatus::Publishing;
        task.wait = None;
        db.jake_save_task(&task).unwrap();
    };
    stop_at(1).await;
    done.outbox.settle(ID).await.unwrap();
    assert_eq!(done.task().await.wait, Some(WaitReason::Approval));
    assert!(
        done.comments().is_empty(),
        "nobody knows whether it got through"
    );
    stop_at(0).await;
    done.outbox.settle(ID).await.unwrap();
    done.outbox.settle(ID).await.unwrap();
    assert_eq!(
        done.task().await.status,
        TaskStatus::Published,
        "it was approved before"
    );
    assert_eq!(done.comments().len(), 1);
}

#[tokio::test]
async fn a_cancelled_task_takes_its_card_away() {
    let done = done("cancel", JakeSettings::default(), Template::Fix).await;
    let card = done.card().await;
    cancel_task(&*done.db.lock().await, ID, Utc::now()).unwrap();
    done.outbox.tick(&[]);
    let pending = crate::approvals::global().pending();
    assert!(pending.iter().all(|it| it.id != card.id));
    assert_eq!(done.asked(), "");
}

/// From a ticket somebody else labelled to a pull request, with one yes in between.
#[tokio::test]
async fn a_night_from_the_ticket_to_the_pull_request() {
    let settings = JakeSettings {
        enabled: true,
        sources: vec![EventSource::Linear],
        auto_start: vec![AutoStartRule {
            project_id: None,
            source: None,
            label: Some("jake".into()),
        }],
        mappings: vec![SourceMapping {
            source: EventSource::Linear,
            key: "NOY".into(),
            project_id: "p".into(),
        }],
        ..JakeSettings::default()
    };
    let night = shop(&settings).await;
    let repo = night.dir.path().join("shop");
    night.has_project().await;
    night.linear.answers(json!({ "data": {
        "issues": { "pageInfo": { "hasNextPage": false }, "nodes": [{
            "identifier": "NOY-42", "title": "Fix export", "description": "It crashes.",
            "url": "https://linear.app/acme/issue/NOY-42", "updatedAt": "2026-12-22T03:00:00Z",
            "team": { "key": "NOY" }, "labels": { "nodes": [{ "name": "jake" }] },
        }] },
        "issue": { "id": "u1", "identifier": "NOY-42" },
        "commentCreate": { "success": true, "comment": { "id": "c", "url": "https://linear.app/c" } },
    }}));
    let endpoints = Endpoints {
        linear_api: night.linear_url.clone(),
        ..Endpoints::live()
    };
    Watcher::new(night.db.clone(), endpoints)
        .tick()
        .await
        .unwrap();
    assert_eq!(night.task().await.status, TaskStatus::Queued);
    night.works(&repo).await;
    let card = night.card().await;
    assert_eq!((night.asked(), night.pushed()), Default::default());
    assert!(night.comments().is_empty());
    crate::approvals::global()
        .decide(&card.id, Decision::Allow, Decider::Phone)
        .unwrap();
    night.until(TaskStatus::Published).await;
    assert_eq!(night.asked(), "create draft=false\n");
    assert_eq!(night.comments().len(), 1);
}

/// GitHub, GitLab and Bitbucket in one: each knows pull request 7, and keeps what is posted.
async fn forge(
    commit: &str,
) -> (
    Arc<std::sync::Mutex<Vec<(String, serde_json::Value)>>>,
    String,
) {
    let posted: Arc<std::sync::Mutex<Vec<_>>> = Arc::default();
    let (kept, commit) = (posted.clone(), commit.to_owned());
    let answer = move |method: axum::http::Method, uri: axum::http::Uri, body: String| {
        let path = uri.path().to_owned();
        let pull = json!({
            "number": 7, "iid": 7, "id": 7, "title": "Faster cart", "body": "Please merge.", "description": "Please merge.",
            "state": if path.contains("merge_requests") { "opened" } else { "open" }, "pull_request": {}, "comments": 0,
            "head": { "ref": "cart", "sha": commit }, "base": { "ref": "main" },
            "sha": commit, "source_branch": "cart", "target_branch": "main",
            "source": { "branch": { "name": "cart" }, "commit": { "hash": &commit[..12] } },
            "destination": { "branch": { "name": "main" } },
        });
        let list = path.ends_with("notes") || path.ends_with("comments");
        let reply = if method == axum::http::Method::POST {
            kept.lock()
                .unwrap()
                .push((path, serde_json::from_str(&body).unwrap()));
            json!({ "id": 1, "html_url": "https://github.com/c" })
        } else if list {
            json!([])
        } else {
            pull
        };
        async move { axum::Json(reply) }
    };
    let app = axum::Router::new().fallback(answer);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (posted, url)
}

/// From the address of a pull request to the comment on it, with real git.
async fn review(address: &str, provider: Provider, settings: JakeSettings) -> (Done, String) {
    let settings = JakeSettings {
        enabled: true,
        // Those of the other tests are in the same place.
        max_worktrees: u32::MAX,
        ..settings
    };
    let mut done = shop(&settings).await;
    let repo = done.dir.path().join("shop");
    git(&repo, &["switch", "-q", "-c", "cart"]);
    std::fs::create_dir(repo.join(".claude")).unwrap();
    std::fs::write(repo.join(".claude/settings.json"), "{}").unwrap();
    std::fs::write(repo.join("cart.rs"), "fn total() {}\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "cart"]);
    let commit = git(&repo, &["rev-parse", "HEAD"]);
    for to in ["pull/7/head", "merge-requests/7/head", "heads/cart"] {
        git(&repo, &["push", "-q", "origin", &format!("cart:refs/{to}")]);
    }
    git(&repo, &["switch", "-q", "main"]);
    git(&repo, &["branch", "-q", "-D", "cart"]);
    std::fs::write(repo.join("later.rs"), "").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "later"]);
    git(&repo, &["push", "-q"]);

    let (posted, url) = forge(&commit).await;
    let apis = Apis {
        conn: Endpoints {
            github_api: url.clone(),
            gitlab_api: url.clone(),
            bitbucket_api: url,
            ..Endpoints::live()
        },
        ..Apis::live()
    };
    done.outbox = Outbox::new(done.db.clone(), "no-gh", apis.clone());
    connect_for_test(
        &*done.db.lock().await,
        DEFAULT_PROFILE_ID,
        provider,
        "token",
        "me",
        None,
    );
    done.has_project().await;
    let start = json!({"op":"start","ticket":address,"project":"shop"});
    let mut code = start.clone();
    code["how"] = json!("fix");
    let no = super::tools::work(&done.db, &code, &apis).await;
    assert!(no.unwrap_err().contains("only be reviewed"));
    super::tools::work(&done.db, &start, &apis).await.unwrap();

    let look = || Computer {
        load: LoadSnapshot::default(),
        agents: vec!["codex"],
    };
    let engine = Engine::on(done.db.clone(), look, done.outbox.clone());
    engine.tick().await.unwrap();
    let all = runs::load(&*done.db.lock().await).unwrap();
    let news = done.db.lock().await.jake_brief_items(false).unwrap();
    let why = news.first().map(|it| it.event.payload_redacted.clone());
    let mut run = all.last().unwrap_or_else(|| panic!("{why:?}")).clone();
    let request = run.request.clone();
    assert_eq!(
        (request.agent.as_str(), request.access.as_deref()),
        ("codex", Some("read"))
    );
    assert!(request.prompt.contains(noyce_core::jake::CHANGES));
    assert!(request.prompt.contains("Please merge."));
    let (branch, of) = (request.branch.unwrap(), request.review.unwrap());
    let tree = super::review_worktree(&repo, &run.id, &branch, &of);
    let folder = PathBuf::from(tree.await.unwrap().cwd);
    let changes = std::fs::read_to_string(folder.join(noyce_core::jake::CHANGES)).unwrap();
    assert!(changes.contains("+fn total() {}"), "{changes}");
    assert!(!changes.contains("later.rs"), "{changes}");
    assert!(!folder.join("cart.rs").exists());
    assert!(
        !folder.join(".claude").exists(),
        "what they wrote runs nothing"
    );
    let kept = git(&repo, &["for-each-ref", "refs/noyce"]);
    assert_eq!(kept, "");

    run.status = RunStatus::Completed;
    runs::save_one(&*done.db.lock().await, &run).unwrap();
    let says = "cart.rs:1: total() returns nothing.";
    super::engine_tests::wrote(&mut *done.db.lock().await, &run, says, SessionState::Idle);
    engine.tick().await.unwrap();
    engine.tick().await.unwrap();
    assert!(!folder.exists(), "nothing is left behind");
    assert_eq!(git(&repo, &["branch", "--list", "jake/*"]), "");
    assert!(posted.lock().unwrap().is_empty());
    let task = done.db.lock().await.jake_tasks(false).unwrap().remove(0);
    assert_eq!(task.status, TaskStatus::Drafted);
    if settings.trusted.is_empty() {
        let ends = std::time::Duration::from_millis(500);
        let waits = done.outbox.settle(&task.id);
        assert!(tokio::time::timeout(ends, waits).await.is_err(), "he waits");
        assert!(posted.lock().unwrap().is_empty());
        done.outbox.publish(&task.id, None, None).await.unwrap();
    } else {
        done.outbox.settle(&task.id).await.unwrap();
    }
    let posted: Vec<(String, serde_json::Value)> = posted.lock().unwrap().clone();
    let [(path, body)] = &posted[..] else {
        panic!("one comment: {posted:?}")
    };
    let said = body["body"].as_str().or(body["content"]["raw"].as_str());
    let end = format!(
        "Reviewed by Codex at {}. Prepared by Jake in Noyce.",
        &commit[..7]
    );
    assert_eq!(
        said.unwrap(),
        format!("cart.rs:1: total() returns nothing.\n\n{end}")
    );
    let path = path.clone();
    (done, path)
}

#[tokio::test]
async fn a_broken_main_branch_gets_a_fix_that_waits_for_the_yes() {
    let settings = JakeSettings {
        enabled: true,
        max_worktrees: u32::MAX,
        sources: vec![EventSource::Ci],
        auto_start: vec![AutoStartRule {
            source: Some(EventSource::Ci),
            ..AutoStartRule::default()
        }],
        ..JakeSettings::default()
    };
    let flight = shop(&settings).await;
    let repo = flight.dir.path().join("shop");
    flight.has_project().await;
    connect_for_test(
        &*flight.db.lock().await,
        DEFAULT_PROFILE_ID,
        Provider::Github,
        "token",
        "me",
        None,
    );
    let (github, url) = serve().await;
    github.answers(json!({ "data": {
        "viewer": { "pullRequests": { "nodes": [] } },
        "r0": { "isArchived": false, "viewerPermission": "WRITE", "url": "https://github.com/acme/shop",
            "defaultBranchRef": { "name": "main", "target": { "messageHeadline": "Add export",
            "statusCheckRollup": { "state": "FAILURE", "contexts": { "nodes": [
                { "name": "test", "conclusion": "FAILURE" }] } } } } },
    }}));
    let endpoints = Endpoints {
        github_api: url,
        ..Endpoints::live()
    };
    let mut watcher = Watcher::new(flight.db.clone(), endpoints);
    watcher.tick().await.unwrap();
    let task = flight.db.lock().await.jake_tasks(true).unwrap().remove(0);
    assert_eq!(task.status, TaskStatus::Queued);
    flight.works(&repo).await;
    let run = runs::load(&*flight.db.lock().await).unwrap().remove(0);
    assert!(run.request.prompt.contains("Failed: test"));
    let waits = flight.outbox.settle(&task.id);
    let ends = std::time::Duration::from_millis(500);
    assert!(tokio::time::timeout(ends, waits).await.is_err(), "he waits");
    assert_eq!((flight.asked(), flight.pushed()), Default::default());
    let publish = flight.outbox.publish(&task.id, None, None);
    publish.await.unwrap();
    assert_eq!(flight.asked(), "create draft=false\n");
    let created = std::fs::read_to_string(flight.dir.path().join("created")).unwrap();
    assert!(created.contains("Checks fail on main"), "{created}");
}

#[tokio::test]
async fn a_review_becomes_a_comment_on_the_pull_request_after_the_yes() {
    for (address, provider, posted) in [
        (
            "https://github.com/acme/shop/pull/7",
            Provider::Github,
            "/repos/acme/shop/issues/7/comments",
        ),
        (
            "https://gitlab.com/acme/shop/-/merge_requests/7",
            Provider::Gitlab,
            "/projects/acme%2Fshop/merge_requests/7/notes",
        ),
        (
            "https://bitbucket.org/acme/shop/pull-requests/7",
            Provider::Bitbucket,
            "/repositories/acme/shop/pullrequests/7/comments",
        ),
    ] {
        let (_done, path) = review(address, provider, JakeSettings::default()).await;
        assert_eq!(path, posted);
    }
}

#[tokio::test]
async fn a_trusted_comment_on_a_pull_request_goes_without_a_card() {
    let settings = trusting(&[TrustedAction::PrComment]);
    let address = "https://github.com/acme/shop/pull/7";
    let (done, _) = review(address, Provider::Github, settings).await;
    let tasks = done.db.lock().await.jake_tasks(false).unwrap();
    assert_eq!(tasks[0].status, TaskStatus::Published);
}

/// The person's own yes, as the app and the phone send it.
fn yes(card: &Approval) {
    crate::approvals::global()
        .decide(&card.id, Decision::Allow, Decider::Phone)
        .unwrap();
}

#[tokio::test]
async fn work_that_changed_after_it_was_shown_is_shown_again() {
    let done = done("changed", JakeSettings::default(), Template::Fix).await;
    let card = done.card().await;
    let tree = done.tree().await.unwrap();
    std::fs::write(tree.join("more.rs"), "more").unwrap();
    let refused = done.outbox.publish(ID, None, None).await.unwrap_err();
    assert!(refused.contains("changed"), "{refused}");
    assert_eq!((done.asked(), done.pushed()), Default::default());
    let shown = || crate::approvals::global().pending();
    for _ in 0..100 {
        if shown().iter().all(|it| it.id != card.id) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let again = done.card().await;
    assert_ne!(again.id, card.id);
    assert_eq!(
        git(&tree, &["status", "--porcelain"]),
        "",
        "it is in the draft now"
    );
    yes(&again);
    done.until(TaskStatus::Published).await;
}

#[tokio::test]
async fn another_branch_in_the_folder_is_a_question() {
    let done = done("branch", JakeSettings::default(), Template::Fix).await;
    done.card().await;
    let tree = done.tree().await.unwrap();
    git(&tree, &["switch", "-q", "-c", "mine"]);
    assert!(done.outbox.publish(ID, None, None).await.is_err());
    done.outbox.settle(ID).await.unwrap();
    assert_eq!(done.task().await.wait, Some(WaitReason::Approval));
    assert_eq!((done.asked(), done.pushed()), Default::default());
}

#[tokio::test]
async fn a_comment_that_failed_is_never_sent_again_on_its_own() {
    let settings = trusting(&[TrustedAction::PrReady, TrustedAction::IssueComment]);
    let done = done("failed", settings, Template::InvestigateOnly).await;
    done.linear
        .answers(json!({ "errors": [{ "message": "down" }] }));
    done.outbox.settle(ID).await.ok();
    assert_eq!(done.states().await, [OutboxState::Failed]);
    let sent = done.linear.asked.lock().unwrap().len();
    // Noyce stopped before it could hold the task.
    let mut task = done.task().await;
    task.status = TaskStatus::Drafted;
    task.wait = None;
    done.db.lock().await.jake_save_task(&task).unwrap();
    done.card().await;
    assert_eq!(done.linear.asked.lock().unwrap().len(), sent);
}

#[tokio::test]
async fn a_task_that_did_not_work_out_cannot_be_sent_and_keeps_its_work() {
    let done = done("empty", JakeSettings::default(), Template::Fix).await;
    let mut task = done.task().await;
    task.status = TaskStatus::Waiting;
    task.wait = Some(WaitReason::Approval);
    done.db.lock().await.jake_save_task(&task).unwrap();
    assert!(done.outbox.publish(ID, None, None).await.is_err());
    assert_eq!(done.task().await.status, TaskStatus::Waiting);
    let tree = done.tree().await.unwrap();
    done.outbox.discard(ID).await.unwrap();
    assert!(tree.join("export.rs").exists(), "unsaved work stays");
}

#[tokio::test]
async fn what_he_found_out_is_said_once_and_whole() {
    let done = done("found", JakeSettings::default(), Template::InvestigateOnly).await;
    let mut task = done.task().await;
    task.source = EventSource::Local;
    let db = done.db.lock().await;
    db.jake_save_task(&task).unwrap();
    let mut run = runs::load(&db).unwrap().pop().unwrap();
    let found = "The cart divides by the number of items. ".repeat(20);
    run.output = Some(found.clone());
    runs::save_one(&db, &run).unwrap();
    drop(db);
    done.outbox.settle(ID).await.unwrap();
    assert_eq!(done.task().await.status, TaskStatus::Published);
    let news = done.db.lock().await.jake_brief_items(true).unwrap();
    let [said] = &news[..] else {
        panic!("said once: {news:?}")
    };
    assert_eq!(said.kind, noyce_core::jake::BriefKind::Sent);
    let line = noyce_core::jake::news_line(said.kind, "x", &said.event.payload_redacted);
    assert!(line.contains(found.trim()), "{line}");
}

#[tokio::test]
async fn a_task_being_sent_is_not_taken_for_one_that_was_interrupted() {
    let done = done("live", JakeSettings::default(), Template::InvestigateOnly).await;
    let card = done.card().await;
    done.linear
        .delay
        .store(400, std::sync::atomic::Ordering::Relaxed);
    let sender = done.outbox.clone();
    let sending = tokio::spawn(async move { sender.publish(ID, None, None).await });
    done.until(TaskStatus::Publishing).await;
    for _ in 0..5 {
        done.outbox.settle(ID).await.unwrap();
    }
    sending.await.unwrap().unwrap();
    assert_eq!(done.task().await.status, TaskStatus::Published);
    assert_eq!(done.comments().len(), 1);
    crate::approvals::global().cancel(&card.id);
}

#[tokio::test]
async fn cancelling_between_two_sends_stops_the_second() {
    let done = done("stop", JakeSettings::default(), Template::Fix).await;
    done.card().await;
    let slow = done.dir.path().join("slow");
    std::fs::write(&slow, "").unwrap();
    let sender = done.outbox.clone();
    let sending = tokio::spawn(async move { sender.publish(ID, None, None).await });
    done.until(TaskStatus::Publishing).await;
    cancel_task(&*done.db.lock().await, ID, Utc::now()).unwrap();
    assert!(sending.await.unwrap().is_err());
    assert_eq!(
        done.states().await,
        [OutboxState::Published, OutboxState::Approved]
    );
    assert!(done.comments().is_empty());
    assert_eq!(done.task().await.status, TaskStatus::Cancelled);
}

#[tokio::test]
async fn a_phone_sees_his_card_and_notices_only_after_the_switch() {
    use crate::remote::{CommandOrigin, dispatch_with_origin};
    let done = done("phone", JakeSettings::default(), Template::Fix).await;
    let card = done.card().await;
    done.db
        .lock()
        .await
        .set_conversation_remote_exposed(&card.session_id, true)
        .unwrap();
    let ask = async |body: serde_json::Value| {
        dispatch_with_origin(&done.db, body, CommandOrigin::Remote).await
    };
    let seen = async || {
        let cards = ask(json!({"type":"approvals"})).await.to_string();
        let notices = ask(json!({"type":"notices"})).await.to_string();
        (cards.contains(&card.id), notices.contains("Fix export"))
    };
    crate::automation::notice(
        &done.db,
        "jake-sent:x",
        noyce_store::JAKE,
        "I sent Fix export",
    )
    .await;
    assert_eq!(seen().await, (false, false));
    let approve = json!({"type":"approval","id":card.id,"decision":"approve"});
    assert_eq!(
        ask(approve.clone()).await["message"],
        crate::jake::NOT_ON_PHONE
    );
    let on = JakeSettings {
        on_phone: true,
        ..JakeSettings::default()
    };
    done.db.lock().await.jake_set_settings(&on).unwrap();
    assert_eq!(seen().await, (true, true));
    assert_ne!(ask(approve).await["type"], "error");
    done.until(TaskStatus::Published).await;
}
