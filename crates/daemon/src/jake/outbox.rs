//! What others would see of a finished task: written down, held until the person approves it,
//! then sent in order.

use super::engine::{DONE, ask, set, tell, worktree};
use crate::automation::store;
use crate::automation_runs as runs;
use crate::integration_tools::{Apis, Tool, run_approved};
use crate::pr_loop::pr_number_from_url;
use crate::worktree_session::{self as worktrees, WorktreeRecord};
use chrono::Utc;
use noyce_core::jake::{
    BriefKind, DraftFacts, EventSource, JakeSettings, OutboxState, StepKind, TaskStatus, Template,
    Ticket, TrustedAction, WaitReason, issue_update, pr_body, pr_title, review_comment,
};
use noyce_core::ledger::{LedgerInput, build_view};
use noyce_core::profiles::{DEFAULT_PROFILE_ID, DEFAULT_PROFILE_NAME};
use noyce_store::{Database, JakeStepRow, JakeTask, OutboxRow};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex, OnceLock, PoisonError};
use tokio::sync::Mutex;

/// Stands in the comment for the pull request that is not there yet.
const PR_LINK: &str = "(link to the pull request)";
/// The tool name of his card.
pub(crate) const CARD: &str = "jake_publish";
/// How long one card waits. After that there is a new one.
const CARD_SECS: u64 = 86_400;

/// Tasks somebody looks after, and the card each waits with.
type Cards = Arc<StdMutex<HashMap<String, Option<String>>>>;

#[derive(Clone)]
pub(crate) struct Outbox {
    db: Arc<Mutex<Database>>,
    gh: String,
    apis: Apis,
    cards: Cards,
    sending: Arc<StdMutex<HashSet<String>>>,
}

/// The one the engine uses, so everybody sees the same cards.
static SHARED: OnceLock<Outbox> = OnceLock::new();

/// What went wrong, without what a command or a service might have repeated.
fn said(error: impl std::fmt::Display) -> String {
    noyce_core::redact::redact_chat_content(&error.to_string())
}

impl Outbox {
    pub(super) fn new(db: Arc<Mutex<Database>>, gh: &str, apis: Apis) -> Self {
        Self {
            db,
            gh: gh.to_owned(),
            apis,
            cards: Cards::default(),
            sending: Arc::default(),
        }
    }

    pub(super) fn shared(db: &Arc<Mutex<Database>>) -> Self {
        SHARED
            .get_or_init(|| Self::new(db.clone(), "gh", Apis::live()))
            .clone()
    }

    pub(super) fn apis(&self) -> &Apis {
        &self.apis
    }

    fn is_sending(&self, id: &str) -> bool {
        let sending = self.sending.lock().unwrap_or_else(PoisonError::into_inner);
        sending.contains(id)
    }

    /// Takes back the card of a task.
    pub(super) fn withdraw(&self, id: &str) {
        let cards = self.cards.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(Some(card)) = cards.get(id) {
            crate::approvals::global().cancel(card);
        }
    }

    /// Looks after the finished tasks, each on its own: a slow service holds up nothing else.
    pub(super) fn tick(&self, tasks: &[JakeTask]) {
        let finished =
            |it: &&JakeTask| matches!(it.status, TaskStatus::Drafted | TaskStatus::Publishing);
        let finished: Vec<&JakeTask> = tasks.iter().filter(finished).collect();
        let mut cards = self.cards.lock().unwrap_or_else(PoisonError::into_inner);
        for (id, card) in cards.iter() {
            if let Some(card) = card
                && !finished.iter().any(|task| task.id == *id)
            {
                crate::approvals::global().cancel(card);
            }
        }
        for task in finished {
            if cards.contains_key(&task.id) {
                continue;
            }
            cards.insert(task.id.clone(), None);
            let (it, id) = (self.clone(), task.id.clone());
            tokio::spawn(async move {
                if let Err(error) = it.settle(&id).await {
                    tracing::warn!("Jake could not finish a task: {}", said(error));
                }
                it.card(&id, None);
                let mut cards = it.cards.lock().unwrap_or_else(PoisonError::into_inner);
                cards.remove(&id);
            });
        }
    }

    fn card(&self, id: &str, card: Option<String>) {
        let mut cards = self.cards.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = cards.get_mut(id) {
            *slot = card;
        }
    }

    async fn task(&self, id: &str) -> Result<JakeTask, String> {
        let id = id.to_owned();
        let task = store(&self.db, move |db| db.jake_task(&id)).await?;
        task.ok_or_else(|| "That task is gone.".to_owned())
    }

    async fn items(&self, id: &str) -> Result<Vec<OutboxRow>, String> {
        let id = id.to_owned();
        store(&self.db, move |db| db.jake_outbox(&id)).await
    }

    /// Takes a finished task as far as it goes without the person, then waits for them.
    pub(super) async fn settle(&self, id: &str) -> Result<(), String> {
        let task = self.task(id).await?;
        match task.status {
            TaskStatus::Drafted => {}
            TaskStatus::Publishing => {
                if self.is_sending(id) {
                    return Ok(());
                }
                return self.interrupted(&task).await;
            }
            _ => return Ok(()),
        }
        let mut items = self.items(id).await?;
        if items.is_empty() || !self.unchanged(id, &items).await {
            let pr = items.into_iter().find_map(|it| it.external_ref);
            if let Err(why) = self.draft(&task, pr).await {
                return ask(&self.db, &task, &why).await;
            }
            items = self.items(id).await?;
        }
        let settings = store(&self.db, Database::jake_settings).await?;
        let free = |it: &OutboxRow| may_go(it, &settings);
        let first = items.iter().find(|it| it.state != OutboxState::Published);
        if first.is_none_or(free) {
            return self.publish(id, Some(&settings), None).await;
        }
        if settings.trusts(TrustedAction::DraftPrEarly)
            && let Some(item) = items
                .iter_mut()
                .find(|it| it.kind == TrustedAction::PrReady && it.external_ref.is_none())
        {
            match self.pull_request(&task, item, true).await {
                Ok(url) => {
                    self.note(&item.id, Some(&url), None).await?;
                    item.external_ref = Some(url);
                }
                Err(why) => return ask(&self.db, &task, &why).await,
            }
        }
        self.wait_for_yes(&task, &items).await
    }

    /// Shows one card for all of it and does what the person says.
    async fn wait_for_yes(&self, task: &JakeTask, items: &[OutboxRow]) -> Result<(), String> {
        let name = task.name();
        let id = task.id.clone();
        let session = store(&self.db, move |db| {
            Ok(db
                .jake_steps(&id)?
                .into_iter()
                .rev()
                .find_map(|it| it.run_id))
        })
        .await?
        .unwrap_or_default();
        let registry = crate::approvals::global();
        let card = registry
            .create_detailed(
                "Jake",
                &session,
                CARD,
                &format!("Send the result of {name}"),
                &shown(items),
                CARD_SECS,
            )
            .map_err(|_| "Too many requests wait for the person already.")?;
        self.card(&task.id, Some(card.id.clone()));
        let _withdraw = crate::approvals::CancelOnDrop(card.id.clone());
        match registry.wait(&card.id).await {
            crate::approvals::Outcome::Allow
            | crate::approvals::Outcome::AllowForProviderSession => {
                self.publish(&task.id, None, Some(items)).await
            }
            crate::approvals::Outcome::Deny => self.discard(&task.id).await,
            crate::approvals::Outcome::NoDecision => Ok(()),
        }
    }

    /// Nothing can be made of what these steps did, so started again they are done again.
    async fn useless(&self, steps: Vec<JakeStepRow>, why: &str) -> Result<(), String> {
        let verdict = why.to_owned();
        store(&self.db, move |db| {
            steps.into_iter().try_for_each(|mut step| {
                step.verdict = Some(verdict.clone());
                db.jake_save_step(&step)
            })
        })
        .await?;
        Err(why.to_owned())
    }

    /// Saves the work on its branch and writes down what would be sent.
    /// `pr` is a draft pull request that is open for it already.
    async fn draft(&self, task: &JakeTask, pr: Option<String>) -> Result<(), String> {
        let id = task.id.clone();
        let (steps, all) = store(&self.db, move |db| {
            Ok((db.jake_steps(&id)?, runs::load(db).unwrap_or_default()))
        })
        .await?;
        let steps: Vec<JakeStepRow> = steps
            .into_iter()
            .filter(|it| it.verdict.as_deref() == Some(DONE))
            .collect();
        let mut facts = self.facts(&steps, &all).await?;
        let ticket = Ticket {
            key: task.ticket_key.clone(),
            title: task.title.clone(),
            body: String::new(),
            url: task.url.clone(),
            ..Ticket::default()
        };
        let mut items = Vec::new();
        let changes = steps.iter().any(|it| it.kind == StepKind::Implement);
        let mut link = changes.then_some(PR_LINK);
        if changes {
            let Some(tree) = worktree(&steps) else {
                return self
                    .useless(steps, "The folder with the work is gone.")
                    .await;
            };
            let title = pr_title(task.source, &ticket);
            if !commit(&tree, &title).await? {
                let why = format!("The agent changed nothing. {}", facts.report.trim());
                return self.useless(steps, why.trim()).await;
            }
            let remotes = worktrees::run("git", Path::new(&tree.path), &["remote"]);
            if remotes.await.map_err(said)?.stdout.is_empty() {
                // There is nowhere to open a pull request.
                link = None;
                let _ = write!(
                    facts.report,
                    "\n\nThe project is on no server, so there is no pull request. The work is on the branch {} in {}.",
                    tree.branch, tree.repo
                );
            } else {
                let body = format!("{title}\n\n{}", pr_body(task.source, &ticket, &facts));
                let head = head(&tree).await?;
                items.push((TrustedAction::PrReady, tree.branch, body, Some(head), pr));
            }
        }
        if task.template == Template::Review {
            let Some(text) = review_comment(&facts) else {
                return self.useless(steps, "The agent wrote no review.").await;
            };
            let target = task.ticket_key.clone();
            items.push((TrustedAction::PrComment, target, text, None, None));
        } else if task.source.has_tickets() {
            let text = issue_update(&facts, link);
            items.push((
                TrustedAction::IssueComment,
                task.ticket_key.clone(),
                text,
                None,
                None,
            ));
        }
        let (task, now) = (task.clone(), Utc::now());
        let task_id = task.id.clone();
        let start = task
            .started_at
            .unwrap_or(task.created_at)
            .timestamp_millis();
        let rows: Vec<OutboxRow> = (1..)
            .zip(items)
            .map(
                |(seq, (kind, target, body, commit, external_ref))| OutboxRow {
                    id: format!("{}/{start}/{seq}", task.id),
                    task_id: task.id.clone(),
                    seq,
                    kind,
                    target,
                    body,
                    state: OutboxState::Draft,
                    commit,
                    external_ref,
                    error: None,
                    created_at: now,
                    approved_at: None,
                    published_at: None,
                },
            )
            .collect();
        let nothing = rows.is_empty();
        store(&self.db, move |db| {
            db.atomically(|db| {
                db.jake_clear_outbox(&task_id)?;
                rows.iter().try_for_each(|row| db.jake_add_outbox(row))
            })
        })
        .await?;
        // With nothing to send, what was found out is the result itself.
        let kind = if nothing {
            BriefKind::Sent
        } else {
            BriefKind::DraftReady
        };
        tell(&self.db, &task, kind, &facts.report).await
    }

    /// What the runs and the record of their chats say about the work.
    async fn facts(
        &self,
        steps: &[JakeStepRow],
        all: &[runs::AutomationRun],
    ) -> Result<DraftFacts, String> {
        let run_of =
            |step: &JakeStepRow| all.iter().find(|it| Some(&it.id) == step.run_id.as_ref());
        // A step on another computer has no run here, and its report in the list.
        let report = steps.iter().rev().find_map(|it| {
            let said = it.report.clone().or_else(|| run_of(it)?.output.clone());
            said.filter(|it| !it.trim().is_empty())
        });
        let sessions: Vec<String> = steps
            .iter()
            .filter_map(run_of)
            .map(|it| it.session_id.clone())
            .collect();
        let mut reviews = steps.iter().filter_map(run_of);
        let reviewed = reviews.find_map(|it| Some(it.request.review.as_ref()?.commit.clone()));
        let steps: Vec<(StepKind, String)> = steps
            .iter()
            .filter_map(|it| Some((it.kind, it.agent.clone()?)))
            .collect();
        store(&self.db, move |db| {
            let mut calls = Vec::new();
            for session in sessions {
                let chat = db.ledger_conversation_for_session(&session)?;
                calls.extend(db.ledger_steps(&chat)?);
            }
            let view = build_view(&LedgerInput {
                messages: &[],
                steps: &calls,
                marks: &[],
                subagents: &std::collections::HashSet::new(),
                recorded_since: None,
            });
            Ok(DraftFacts {
                report: report.unwrap_or_default(),
                checks: view
                    .tests
                    .into_iter()
                    .map(|it| (it.command, it.state))
                    .collect(),
                steps: steps
                    .into_iter()
                    .map(|(kind, agent)| (kind, crate::commit_writer::agent_name(db, &agent)))
                    .collect(),
                reviewed,
            })
        })
        .await
    }

    /// Sends what waits, in order; with `trusted`, only what comes before the first thing the
    /// person wants to see. `seen` is what the person said yes to. A second yes at the same time finds the task taken.
    pub(crate) async fn publish(
        &self,
        id: &str,
        trusted: Option<&JakeSettings>,
        seen: Option<&[OutboxRow]>,
    ) -> Result<(), String> {
        if !super::hop::here() {
            return Err("Jake is moving to another computer. Try again in a moment.".to_owned());
        }
        let task = self.task(id).await?;
        let waits = task.status == TaskStatus::Drafted
            || task.status == TaskStatus::Waiting && task.wait == Some(WaitReason::Approval);
        let mut items = self.items(id).await?;
        items.retain(|it| !matches!(it.state, OutboxState::Published | OutboxState::Discarded));
        if let Some(settings) = trusted {
            let free = items.iter().take_while(|it| may_go(it, settings)).count();
            items.truncate(free);
        } else if items.is_empty() {
            return Err("Nothing of that task waits to be sent.".to_owned());
        }
        let same = |it: &OutboxRow| {
            seen.is_none_or(|seen| {
                seen.iter()
                    .any(|that| that.id == it.id && that.body == it.body)
            })
        };
        if waits && !(items.iter().all(same) && self.unchanged(id, &items).await) {
            // The next look writes it down again and asks again.
            set(&self.db, &task, TaskStatus::Drafted, None).await?;
            self.withdraw(id);
            return Err(
                "The work changed after it was written up. Read the new version first.".to_owned(),
            );
        }
        let _sending = Sending::start(self, id)?;
        if !waits || !set(&self.db, &task, TaskStatus::Publishing, None).await? {
            return Err("Nothing of that task waits to be sent.".to_owned());
        }
        let result = self.send(&task, &items).await;
        let task = self.task(id).await?;
        if task.status != TaskStatus::Publishing {
            // Cancelled meanwhile.
            return result;
        }
        match result {
            Ok(()) => {
                let left = self.items(id).await?;
                if left.iter().any(|it| it.state == OutboxState::Draft) {
                    set(&self.db, &task, TaskStatus::Drafted, None).await?;
                    return Ok(());
                }
                set(&self.db, &task, TaskStatus::Published, None).await?;
                self.put_away(id).await;
                let detail = link_of(&left).unwrap_or_default();
                if !left.is_empty() {
                    tell(&self.db, &task, BriefKind::Sent, &detail).await?;
                }
                Ok(())
            }
            Err(why) => {
                ask(&self.db, &task, &format!("It could not be sent. {why}")).await?;
                Err(why)
            }
        }
    }

    async fn send(&self, task: &JakeTask, items: &[OutboxRow]) -> Result<(), String> {
        for item in items {
            self.go(item, item.state, OutboxState::Approved).await?;
        }
        for item in items {
            if self.task(&task.id).await?.status != TaskStatus::Publishing {
                return Err("The task was cancelled. What was not sent yet stays here.".to_owned());
            }
            self.go(item, OutboxState::Approved, OutboxState::Publishing)
                .await?;
            // The account knows before anybody outside does. Whoever takes over finds it there and
            // never sends it a second time.
            if let Err(why) = super::hop::about_to_send(&task.id, &item.id).await {
                self.go(item, OutboxState::Publishing, OutboxState::Approved)
                    .await?;
                return Err(why);
            }
            let sent = match item.kind {
                TrustedAction::PrReady => self.pull_request(task, item, false).await.map(Some),
                TrustedAction::IssueComment | TrustedAction::PrComment => {
                    self.comment(task, item).await.map(Some)
                }
                TrustedAction::Mail | TrustedAction::Event => {
                    super::desk::deliver(&self.db, item).await.map(|()| None)
                }
                _ => Err("Jake cannot do that yet.".to_owned()),
            };
            match sent {
                Ok(link) => {
                    self.note(&item.id, link.as_deref(), None).await?;
                    self.go(item, OutboxState::Publishing, OutboxState::Published)
                        .await?;
                }
                Err(why) => {
                    self.note(&item.id, None, Some(&why)).await?;
                    self.go(item, OutboxState::Publishing, OutboxState::Failed)
                        .await?;
                    return Err(why);
                }
            }
        }
        Ok(())
    }

    /// Whether the work is still what was written down. Only what is not sent yet matters.
    async fn unchanged(&self, id: &str, items: &[OutboxRow]) -> bool {
        let left = |it: &&OutboxRow| it.state != OutboxState::Published;
        let Some(commit) = items.iter().filter(left).find_map(|it| it.commit.as_ref()) else {
            return true;
        };
        let Some(tree) = self.tree(id).await else {
            return false;
        };
        clean(&tree).await == Ok(true) && head(&tree).await.as_ref() == Ok(commit)
    }

    async fn go(&self, item: &OutboxRow, from: OutboxState, to: OutboxState) -> Result<(), String> {
        if from == to {
            return Ok(());
        }
        let id = item.id.clone();
        let moved = store(&self.db, move |db| {
            db.jake_transition_outbox(&id, from, to, Utc::now())
        });
        if moved.await? {
            Ok(())
        } else {
            Err("Somebody else changed it meanwhile.".to_owned())
        }
    }

    async fn note(&self, id: &str, link: Option<&str>, error: Option<&str>) -> Result<(), String> {
        let (id, link) = (id.to_owned(), link.map(str::to_owned));
        let error = error.map(noyce_core::redact::redact_chat_content);
        store(&self.db, move |db| {
            db.jake_note_outbox(&id, link.as_deref(), error.as_deref())
        })
        .await
    }

    async fn tree(&self, id: &str) -> Option<WorktreeRecord> {
        let id = id.to_owned();
        let steps = store(&self.db, move |db| db.jake_steps(&id)).await.ok()?;
        worktree(&steps)
    }

    /// Opens the pull request, or marks the early draft ready. Gives its address. One that is
    /// open already is used, so trying again never makes a second.
    async fn pull_request(
        &self,
        task: &JakeTask,
        item: &OutboxRow,
        early: bool,
    ) -> Result<String, String> {
        let tree = self
            .tree(&task.id)
            .await
            .ok_or("The folder with the work is gone.")?;
        let folder = Path::new(&tree.path);
        let (title, body) = item.body.split_once("\n\n").unwrap_or((&item.body, ""));
        let url = worktrees::git_open_pr_as_for_profile(
            folder,
            &self.gh,
            Some(title),
            Some(body),
            Some(&tree.base_branch),
            early,
            DEFAULT_PROFILE_ID,
            DEFAULT_PROFILE_NAME,
        )
        .await
        .map_err(said)?;
        if !early && item.external_ref.is_some() {
            worktrees::git_ready_pr_for_profile(
                folder,
                &self.gh,
                None,
                false,
                DEFAULT_PROFILE_ID,
                DEFAULT_PROFILE_NAME,
            )
            .await
            .map_err(said)?;
        }
        Ok(url)
    }

    async fn comment(&self, task: &JakeTask, item: &OutboxRow) -> Result<String, String> {
        let items = self.items(&task.id).await?;
        let link = items
            .into_iter()
            .find(|it| it.kind == TrustedAction::PrReady);
        let link = link.and_then(|it| it.external_ref).unwrap_or_default();
        let body = item.body.replace(PR_LINK, &link);
        let (tool, args) = match task.source {
            _ if item.kind == TrustedAction::PrComment => {
                let (tool, mut args, _) = super::review::place(task.source, &task.external_id)?;
                (args["action"], args["body"]) = (json!("comment"), json!(body));
                (tool, args)
            }
            EventSource::Github => {
                let (repo, number) = task.external_id.split_once('#').unwrap_or_default();
                let number: u64 = number.parse().map_err(|_| "That is no GitHub issue.")?;
                let args = json!({"action":"comment", "repo":repo, "number":number, "body":body});
                (Tool::Github, args)
            }
            EventSource::Gitlab => {
                let (project, iid) = task.external_id.split_once('#').unwrap_or_default();
                let iid: u64 = iid.parse().map_err(|_| "That is no GitLab issue.")?;
                let args = json!({"action":"comment", "project":project, "iid":iid, "issue":true, "body":body});
                (Tool::Gitlab, args)
            }
            EventSource::Linear => (
                Tool::Linear,
                json!({"action":"comment", "id":task.external_id, "body":body}),
            ),
            _ => (
                Tool::Jira,
                json!({"action":"comment", "key":task.external_id, "body":body}),
            ),
        };
        let sent = run_approved(&self.db, DEFAULT_PROFILE_ID, tool, &args, &self.apis).await?;
        let link = sent["result"]["url"].as_str().or(task.url.as_deref());
        Ok(link.unwrap_or(&task.external_id).to_owned())
    }

    /// Noyce stopped while it was sending. A pull request can be asked for again; whether a
    /// comment got through nobody knows, so the person looks.
    async fn interrupted(&self, task: &JakeTask) -> Result<(), String> {
        for item in self.items(&task.id).await? {
            if item.state != OutboxState::Publishing {
                continue;
            }
            let to = match item.kind {
                // Asking again does it once.
                TrustedAction::PrReady | TrustedAction::Event => OutboxState::Approved,
                // It got through; only the last mark is missing.
                _ if item.external_ref.is_some() => OutboxState::Published,
                _ => OutboxState::Failed,
            };
            self.go(&item, OutboxState::Publishing, to).await?;
        }
        let unsure = self.items(&task.id).await?;
        let unsure = unsure.iter().find(|it| it.state == OutboxState::Failed);
        if let Some(item) = unsure {
            let why = match item.kind {
                TrustedAction::Mail => {
                    "Noyce stopped while it sent the mail, so it may be out already. Your Sent folder can show it, but not always. Send it again only if you are sure."
                }
                _ => {
                    "Noyce stopped while it sent the comment. Look whether it is there before you send it again."
                }
            };
            return ask(&self.db, task, why).await;
        }
        set(&self.db, task, TaskStatus::Drafted, None).await?;
        Ok(())
    }

    /// Sends nothing. The work stays on its branch; an early draft pull request is closed.
    pub(crate) async fn discard(&self, id: &str) -> Result<(), String> {
        let task = self.task(id).await?;
        let waits = matches!(task.status, TaskStatus::Drafted | TaskStatus::Waiting);
        if !waits || !set(&self.db, &task, TaskStatus::Discarded, None).await? {
            return Err("Nothing of that task waits to be sent.".to_owned());
        }
        for item in self.items(id).await? {
            if item.state == OutboxState::Published {
                continue;
            }
            if let Some(url) = &item.external_ref
                && let Err(error) = self.close(id, url).await
            {
                tracing::warn!("could not close a draft pull request: {}", said(error));
            }
            self.go(&item, item.state, OutboxState::Discarded).await?;
        }
        self.put_away(id).await;
        Ok(())
    }

    async fn close(&self, id: &str, url: &str) -> Result<(), String> {
        let tree = self
            .tree(id)
            .await
            .ok_or("The folder with the work is gone.")?;
        let number = pr_number_from_url(url).ok_or("It has no number.")?;
        let forge = crate::pr_review::forge_for_workspace_in_profile(
            Path::new(&tree.path),
            DEFAULT_PROFILE_ID,
            DEFAULT_PROFILE_NAME,
        );
        let forge = forge.await.map_err(said)?;
        let action = crate::pr_review::PrAction::Close;
        crate::pr_review::action(&forge, number, action, "")
            .await
            .map(|_| ())
            .map_err(said)
    }

    /// Frees the disk. The branch stays.
    async fn put_away(&self, id: &str) {
        let Some(tree) = self.tree(id).await else {
            return;
        };
        if !clean(&tree).await.unwrap_or(false) {
            tracing::info!("kept the folder of a finished task: it has work nobody saved");
            return;
        }
        if let Err(error) = worktrees::put_away(&worktrees::managed_root(), &tree).await {
            tracing::warn!(
                "could not remove the worktree of a finished task: {}",
                said(error)
            );
        }
    }
}

/// Marks a task as being sent, for as long as it lives.
struct Sending(Arc<StdMutex<HashSet<String>>>, String);

impl Sending {
    fn start(outbox: &Outbox, id: &str) -> Result<Self, String> {
        let mut sending = outbox
            .sending
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if !sending.insert(id.to_owned()) {
            return Err("It is being sent already.".to_owned());
        }
        Ok(Self(Arc::clone(&outbox.sending), id.to_owned()))
    }
}

impl Drop for Sending {
    fn drop(&mut self) {
        let mut sending = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        sending.remove(&self.1);
    }
}

/// Whether it may be sent without a card: approved before, or trusted. One that failed is the
/// person's to try again.
fn may_go(item: &OutboxRow, settings: &JakeSettings) -> bool {
    match item.state {
        OutboxState::Draft if matches!(item.kind, TrustedAction::Mail | TrustedAction::Event) => {
            super::desk::may_go(item, settings)
        }
        OutboxState::Draft => settings.trusts(item.kind),
        state => state == OutboxState::Approved,
    }
}

async fn clean(tree: &WorktreeRecord) -> Result<bool, String> {
    let status = worktrees::run("git", Path::new(&tree.path), &["status", "--porcelain"]).await;
    let status = status.map_err(said)?;
    Ok(status.ok && status.stdout.trim().is_empty())
}

/// The commit the task's branch is at. Another branch in the folder is an error.
async fn head(tree: &WorktreeRecord) -> Result<String, String> {
    let git = async |args: &[&str]| {
        let out = worktrees::run("git", Path::new(&tree.path), args).await;
        out.map(|it| it.stdout.trim().to_owned()).map_err(said)
    };
    let branch = git(&["branch", "--show-current"]).await?;
    if branch != tree.branch {
        return Err(format!(
            "The folder is on another branch than {}.",
            tree.branch
        ));
    }
    git(&["rev-parse", "HEAD"]).await
}

/// Saves everything in the folder on its branch. False when there is no work at all.
async fn commit(tree: &WorktreeRecord, message: &str) -> Result<bool, String> {
    head(tree).await?;
    let folder = Path::new(&tree.path);
    if !clean(tree).await? {
        worktrees::git_commit_options(folder, message, false, false)
            .await
            .map_err(said)?;
    }
    let commits = worktrees::commits_ahead(tree).await;
    Ok(commits.map_err(said)? > 0)
}

/// What would be sent, as the card shows it.
/// The first result that has an address.
fn link_of(items: &[OutboxRow]) -> Option<String> {
    items.iter().find_map(|it| it.external_ref.clone())
}

fn shown(items: &[OutboxRow]) -> String {
    let one = |it: &OutboxRow| match it.kind {
        TrustedAction::PrReady => format!("Pull request from {}\n\n{}", it.target, it.body),
        TrustedAction::Mail | TrustedAction::Event => it.body.clone(),
        _ => format!("Comment on {}\n\n{}", it.target, it.body),
    };
    let unsent = items.iter().filter(|it| it.state != OutboxState::Published);
    unsent.map(one).collect::<Vec<_>>().join("\n\n----\n\n")
}
