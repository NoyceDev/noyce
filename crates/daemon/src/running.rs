//! Read-only Running snapshots shared by local and encrypted Remote consoles.
use noyce_core::containers::{DockerSnapshot, K8sSnapshot, age_seconds, stop_refusal};
use noyce_core::running::TaskMonitor;
use noyce_platform::listening_ports;
use noyce_store::Database;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

const SOURCE_LIMIT: u64 = 2 * 1024 * 1024;
const CONTAINER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);
/// One machine's read over SSH: connecting, then docker and kubectl at up to 3 seconds each.
const MACHINE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(12);
/// `docker stop --time 10` waits up to ten seconds before it kills, plus time to answer.
const STOP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

fn read_jobs(path: &Path, agent: &str, monitor: &mut TaskMonitor) -> std::io::Result<bool> {
    let mut file = noyce_platform::open_shared_read(path).map_err(std::io::Error::other)?;
    let size = file.metadata()?.len();
    let offset = size.saturating_sub(SOURCE_LIMIT);
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(SOURCE_LIMIT).read_to_end(&mut bytes)?;
    let mut complete = offset == 0;
    let mut lines = bytes.split(|byte| *byte == b'\n');
    if offset > 0 {
        lines.next();
    }
    for line in lines {
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        match serde_json::from_slice::<Value>(line) {
            Ok(row) => monitor.observe(agent, &row),
            Err(_) => complete = false,
        }
    }
    Ok(complete)
}

/// One ingested log a chat's jobs are read from: its path, the size Noyce ingested and when it
/// last read it.
#[derive(Clone)]
struct JobSource {
    path: String,
    size: i64,
    written: String,
}

/// The newest ingested files that can hold job records: JSONL logs, never Antigravity's
/// trajectory databases.
fn job_logs(mut found: Vec<JobSource>) -> Vec<JobSource> {
    found.retain(|source| source.path.to_ascii_lowercase().ends_with(".jsonl"));
    found.sort_by(|a, b| b.written.cmp(&a.written));
    let mut seen = HashSet::new();
    found.retain(|source| seen.insert(source.path.clone()));
    found.truncate(MAX_SOURCES);
    found
}

/// Logs read per chat: its own and its subagents' newest.
const MAX_SOURCES: usize = 8;
/// A chat thinking or in a tool whose last event is this recent works on a turn now.
const BUSY_SECS: i64 = 600;

struct ChatInput {
    id: String,
    agent: String,
    title: Option<String>,
    host: Option<noyce_pty::SessionRecord>,
    sources: Vec<JobSource>,
    /// Working on a turn now.
    busy: bool,
    /// Where it runs: `computer`, `wsl:<distro>` or `ssh:<machine id>`, and that place's name.
    place: (String, String),
}

/// The chats Running looks at. A full read takes the chats with log activity in the last
/// [`noyce_core::running::QUIET_LOG_SECS`] and the chats Noyce hosts now, never every chat ever
/// recorded: an older log can only hold jobs that no longer count as running, and reading
/// hundreds of logs (over WSL's file share, slowly) held the page for seconds. A subagent is
/// folded into the chat that started it, whose row lists its jobs.
fn inputs(
    db: &Database,
    requested: Option<&str>,
    hosted: &[noyce_pty::SessionRecord],
) -> Result<Vec<ChatInput>, noyce_store::Error> {
    use noyce_core::SessionState;
    let now = chrono::Utc::now();
    // (chat id, busy, the member whose logs it reads)
    let ids: Vec<(String, bool, String)> = if let Some(id) = requested {
        vec![(id.to_owned(), false, id.to_owned())]
    } else {
        let since = now - chrono::Duration::seconds(noyce_core::running::QUIET_LOG_SECS);
        db.list_binding_candidates(&[], &[], Some(since))?
            .into_iter()
            .map(|s| {
                let busy = matches!(
                    s.state,
                    SessionState::Thinking | SessionState::Tool | SessionState::AwaitingApproval
                ) && (now - s.last_event_at).num_seconds() <= BUSY_SECS;
                (
                    s.parent_session_id.unwrap_or_else(|| s.id.clone()),
                    busy,
                    s.id,
                )
            })
            .chain(
                hosted
                    .iter()
                    .map(|h| (h.session_id.clone(), false, h.session_id.clone())),
            )
            .collect()
    };
    let remote = crate::ssh_remote::load_sessions(db);
    let mut out: Vec<ChatInput> = Vec::new();
    let mut members: Vec<Vec<String>> = Vec::new();
    for (id, busy, member) in ids {
        let root = db.conversation_id(&id)?;
        if let Some(index) = out.iter().position(|chat| chat.id == root) {
            out[index].busy |= busy;
            if !members[index].contains(&member) {
                members[index].push(member);
            }
            continue;
        }
        let target = db.conversation_target(&root)?;
        let host_id = target
            .as_ref()
            .map_or(id.as_str(), |(host, _, _)| host.as_str());
        let mut host = hosted.iter().find(|h| h.session_id == host_id).cloned();
        let native = target
            .as_ref()
            .and_then(|(_, native, _)| native.clone())
            .or_else(|| host.as_ref().and_then(|h| h.native_id.clone()))
            .unwrap_or(id.clone());
        if host.is_none() {
            host = hosted
                .iter()
                .find(|h| h.native_id.as_deref() == Some(native.as_str()))
                .cloned();
        }
        let ssh = remote
            .iter()
            .find(|s| s.session_id == host_id || s.session_id == root);
        // A chat over SSH runs its agent through a terminal here: name the agent it runs.
        let agent = ssh
            .map(|s| noyce_core::canonical_agent(&s.agent).to_owned())
            .or_else(|| native.split_once(':').map(|(agent, _)| agent.to_owned()))
            .or_else(|| {
                host.as_ref()
                    .map(|h| noyce_core::canonical_agent(&h.agent).to_owned())
            })
            .or_else(|| {
                db.conversation_launch(&root)
                    .ok()
                    .flatten()
                    .map(|l| noyce_core::canonical_agent(&l.agent).to_owned())
            })
            .unwrap_or_else(|| "unknown".into());
        let place = match ssh {
            Some(s) => (
                format!("ssh:{}", s.target_id),
                machine_name(db, &s.target_id),
            ),
            None => ("computer".into(), String::new()),
        };
        out.push(ChatInput {
            title: crate::conversation_title(db, &root),
            id: root,
            agent,
            host,
            sources: Vec::new(),
            busy,
            place,
        });
        members.push(vec![native, member]);
    }
    for (chat, members) in out.iter_mut().zip(members) {
        if noyce_core::running::tracks_jobs(&chat.agent) {
            let mut found = Vec::new();
            for member in &members {
                let raw = member
                    .split_once(':')
                    .map_or(member.as_str(), |(_, raw)| raw);
                found.extend(
                    db.source_file_states_naming(raw, MAX_SOURCES)?
                        .into_iter()
                        .map(|(path, size, written)| JobSource {
                            path,
                            size,
                            written,
                        }),
                );
            }
            chat.sources = job_logs(found);
        }
        if chat.place.0 == "computer" {
            let wsl = chat
                .host
                .as_ref()
                .map(|h| h.repo_path.clone())
                .into_iter()
                .chain(chat.sources.iter().map(|s| s.path.clone()))
                .find_map(|path| noyce_core::wsl::distro_of(&path).map(str::to_owned));
            if let Some(distro) = wsl {
                chat.place = (format!("wsl:{distro}"), distro);
            }
        }
    }
    Ok(out)
}

fn machine_name(db: &Database, target: &str) -> String {
    crate::ssh::load_targets(db)
        .into_iter()
        .find(|it| it.id == target)
        .map_or_else(|| target.to_owned(), |it| crate::ssh::machine_name(&it))
}

/// The SSH machine the chat `host` runs on.
pub(crate) fn machine_of(db: &Database, host: &str) -> Option<String> {
    let all = crate::ssh_remote::load_sessions(db);
    let it = all.into_iter().find(|it| it.session_id == host)?;
    Some(machine_name(db, &it.target_id))
}

/// How many background jobs the agents of `chats` say still run, by chat. One without is left out.
pub(crate) async fn jobs_running(
    db: &Arc<Mutex<Database>>,
    chats: Vec<String>,
) -> BTreeMap<String, usize> {
    let mut asked = Vec::new();
    {
        let hosted = noyce_pty::list_active_sessions();
        let db = db.lock().await;
        for chat in chats {
            let found = inputs(&db, Some(&chat), &hosted).unwrap_or_default();
            asked.extend(found.into_iter().map(|it| (chat.clone(), it)));
        }
    }
    let read = tokio::task::spawn_blocking(move || {
        let now = chrono::Utc::now().to_rfc3339();
        let mut out = BTreeMap::new();
        let mut processes = None;
        for (chat, input) in asked {
            let (mut tasks, _) = chat_tasks(&input, &now);
            // Antigravity's log does not say that a job ended: it runs while its process does.
            if tasks.iter().any(|it| it.state == "unknown")
                && noyce_core::running::lifecycle_gap(&input.agent).is_some()
                && let Some(host) = &input.host
            {
                let all = processes.get_or_insert_with(listening_ports::process_snapshot);
                let starts: Vec<u64> = all
                    .owned_processes(&HashSet::from([host.child_pid]))
                    .into_iter()
                    .filter(|it| it.pid != host.child_pid)
                    .map(|it| it.started_at)
                    .collect();
                noyce_core::running::confirm_by_process(&mut tasks, &starts, &now);
            }
            let running = tasks.iter().filter(|it| it.state == "running").count();
            if running > 0 {
                *out.entry(chat).or_default() += running;
            }
        }
        out
    });
    read.await.unwrap_or_default()
}

/// Each log's jobs with the size it had, kept until it has another one.
type JobRead = (String, i64, TaskMonitor, bool);
static JOB_READS: std::sync::Mutex<Vec<JobRead>> = std::sync::Mutex::new(Vec::new());
const CACHED_LOGS: usize = 256;

/// How long the log is now. Noyce ingests it later, and an end that brings nothing else to
/// ingest would be missed. Looking into WSL could start it, so there the ingested size counts.
fn size_now(source: &JobSource) -> i64 {
    let path = Path::new(&source.path);
    if noyce_platform::wsl::is_wsl_path(path) {
        return source.size;
    }
    std::fs::metadata(path)
        .ok()
        .and_then(|it| i64::try_from(it.len()).ok())
        .unwrap_or(source.size)
}

/// The jobs in `source`, read again only when it has changed since the last read.
fn read_cached(source: &JobSource, agent: &str) -> (TaskMonitor, bool) {
    let now = size_now(source);
    if let Ok(reads) = JOB_READS.lock()
        && let Some((_, _, monitor, complete)) = reads
            .iter()
            .find(|(path, size, ..)| path == &source.path && *size == now)
    {
        return (monitor.clone(), *complete);
    }
    let mut monitor = TaskMonitor::default();
    let complete = read_jobs(Path::new(&source.path), agent, &mut monitor).unwrap_or(false);
    if let Ok(mut reads) = JOB_READS.lock() {
        reads.retain(|(path, ..)| path != &source.path);
        if reads.len() >= CACHED_LOGS {
            reads.remove(0);
        }
        reads.push((source.path.clone(), now, monitor.clone(), complete));
    }
    (monitor, complete)
}

/// A chat's jobs across its logs at `now`, and whether every log was read whole. A job in a log
/// quiet for long no longer counts as running.
fn chat_tasks(input: &ChatInput, now: &str) -> (Vec<noyce_core::running::BackgroundTask>, bool) {
    let mut tasks = Vec::new();
    let mut complete = !input.sources.is_empty();
    for source in &input.sources {
        let (monitor, read) = read_cached(source, &input.agent);
        complete &= read && monitor.tasks().len() < 256;
        let mut found = monitor.at(now);
        noyce_core::running::settle_quiet_log(&mut found, &source.written, now);
        tasks.extend(found);
    }
    (tasks, complete)
}

/// A background task of a chat, the log it was read from and the chat's host, if it has one now.
pub(crate) struct FoundTask {
    pub task: noyce_core::running::BackgroundTask,
    pub log: String,
    pub host: Option<noyce_pty::SessionRecord>,
}

/// The task `id` of `chat`, as the chat's own log tells it.
pub(crate) async fn find_task(
    db: &Arc<Mutex<Database>>,
    chat: &str,
    id: &str,
) -> Option<FoundTask> {
    let hosted = tokio::task::spawn_blocking(noyce_pty::list_active_sessions)
        .await
        .ok()?;
    let (chat, id) = (chat.to_owned(), id.to_owned());
    let found = crate::reads::read(db, move |db| inputs(db, Some(&chat), &hosted))
        .await?
        .ok()?;
    tokio::task::spawn_blocking(move || {
        let now = chrono::Utc::now().to_rfc3339();
        found.into_iter().find_map(|input| {
            input.sources.iter().find_map(|source| {
                let mut tasks = read_cached(source, &input.agent).0.at(&now);
                noyce_core::running::settle_quiet_log(&mut tasks, &source.written, &now);
                let task = tasks.into_iter().find(|task| task.id == id)?;
                Some(FoundTask {
                    task,
                    log: source.path.clone(),
                    host: input.host.clone(),
                })
            })
        })
    })
    .await
    .ok()?
}

/// Folders the user's projects live in: project roots and chat folders, never a home or drive
/// root or a scratch folder. Containers started from one of these may be stopped.
fn project_folders(db: &Database) -> Result<Vec<String>, noyce_store::Error> {
    Ok(db
        .known_workspace_folders()?
        .into_iter()
        .filter(|folder| {
            let project = noyce_core::Project::from_origin(None, folder, None);
            !project.is_unassigned() && !project.is_scratch()
        })
        .collect())
}

/// Saved SSH machines (and VMs) that have had a chat, each with the folders its chats ran in:
/// Running reads their containers, and those folders are its projects for the stop rule.
fn machines(db: &Database) -> Vec<(crate::ssh::SshTarget, Vec<String>)> {
    let sessions = crate::ssh_remote::load_sessions(db);
    crate::ssh::load_targets(db)
        .into_iter()
        .filter_map(|target| {
            let mut folders: Vec<String> = Vec::new();
            for session in sessions.iter().filter(|s| s.target_id == target.id) {
                let repo = session.worktree.as_ref().map(|tree| tree.repo.clone());
                for folder in std::iter::once(session.folder.clone()).chain(repo) {
                    if folder.starts_with('/') && !folders.contains(&folder) {
                        folders.push(folder);
                    }
                }
            }
            (!folders.is_empty()).then_some((target, folders))
        })
        .collect()
}

/// Chats, and when the reply includes containers, project folders and SSH machines.
type RunningReadPayload = (Vec<ChatInput>, Option<ContainerPlaces>);
type ContainerPlaces = (Vec<String>, Vec<(crate::ssh::SshTarget, Vec<String>)>);

pub(crate) async fn command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let requested = request
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let all = requested.is_none();
    // The page asks for chats and for containers in two reads, so chats never wait on Docker,
    // kubectl or WSL; a read that names neither gets both, as older consoles expect.
    let include_containers = request
        .get("include_containers")
        .and_then(Value::as_bool)
        .unwrap_or(all);
    let include_chats = request
        .get("chats")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let hosted = if include_chats {
        match tokio::task::spawn_blocking(noyce_pty::list_active_sessions).await {
            Ok(hosted) => hosted,
            Err(_) => {
                return json!({"type":"error","message":"Running status unavailable. Refresh to retry."});
            }
        }
    } else {
        Vec::new()
    };
    let result = crate::reads::read(
        db,
        move |db| -> Result<RunningReadPayload, noyce_store::Error> {
            let places = if include_containers {
                Some((project_folders(db)?, machines(db)))
            } else {
                None
            };
            let chats = if include_chats {
                inputs(db, requested.as_deref(), &hosted)?
            } else {
                Vec::new()
            };
            Ok((chats, places))
        },
    )
    .await;
    let payload = match result {
        Some(Ok(payload)) => payload,
        _ => {
            return json!({"type":"error","message":"Running status unavailable. Refresh to retry."});
        }
    };
    let (inputs, places) = payload;
    let (folders, machines) = places.map_or((None, Vec::new()), |(f, m)| (Some(f), m));
    // Machines are read in the background, so this computer's snapshot never waits on one; a
    // machine that answers while this computer is read is in this reply, a slower one in the next.
    // A poll without containers names no machines and leaves their reads alone.
    if folders.is_some() {
        refresh_machines(&machines);
    }
    let here = tokio::task::spawn_blocking(move || {
        let mut out = inspect_with_containers(inputs, all, folders);
        if !include_chats && let Some(fields) = out.as_object_mut() {
            fields.remove("chats");
        }
        out
    })
    .await;
    let mut out = here.unwrap_or_else(
        |_| json!({"type":"error","message":"Running inspection stopped. Refresh to retry."}),
    );
    if out["type"] == "running" && out.get("docker").is_some() {
        out["machines"] = Value::Array(machine_replies(machines));
    }
    out
}

/// A machine's last read, kept between polls.
struct MachineRead {
    /// The address it was read at: an edited machine starts afresh.
    address: String,
    /// Its containers and pods, and when they were read.
    last: Option<(DockerSnapshot, K8sSnapshot, String)>,
    reading: bool,
    /// When the last read started, and how many reads in a row could not reach it.
    started: Option<std::time::Instant>,
    unreachable: u32,
}

static MACHINE_READS: std::sync::Mutex<Vec<(String, MachineRead)>> =
    std::sync::Mutex::new(Vec::new());

/// How long after a read starts the next one may: every poll for a machine that answers, then
/// 30 seconds doubling to 5 minutes for one that cannot be reached, so an unreachable machine
/// does not hold an ssh connection attempt open all the time.
fn read_interval(unreachable: u32) -> std::time::Duration {
    let backoff = 30_u64.saturating_mul(1 << unreachable.saturating_sub(1).min(4));
    std::time::Duration::from_secs(if unreachable == 0 {
        5
    } else {
        backoff.min(300)
    })
}

fn address(target: &crate::ssh::SshTarget) -> String {
    format!("{:?}", (&target.host, &target.user, target.port))
}

/// Starts a background read of every machine whose last read is old enough, one at a time each.
fn refresh_machines(machines: &[(crate::ssh::SshTarget, Vec<String>)]) {
    let Ok(mut reads) = MACHINE_READS.lock() else {
        return;
    };
    reads.retain(|(id, _)| machines.iter().any(|(target, _)| &target.id == id));
    for (target, _) in machines {
        let here = address(target);
        let index = match reads.iter().position(|(id, _)| id == &target.id) {
            Some(index) if reads[index].1.address == here => index,
            found => {
                let fresh = MachineRead {
                    address: here,
                    last: None,
                    reading: false,
                    started: None,
                    unreachable: 0,
                };
                if let Some(index) = found {
                    reads[index].1 = fresh;
                    index
                } else {
                    reads.push((target.id.clone(), fresh));
                    reads.len() - 1
                }
            }
        };
        let read = &mut reads[index].1;
        let due = read
            .started
            .is_none_or(|at| at.elapsed() >= read_interval(read.unreachable));
        if read.reading || !due {
            continue;
        }
        read.reading = true;
        read.started = Some(std::time::Instant::now());
        let target = target.clone();
        tokio::spawn(async move {
            let result = read_machine(&target, false).await;
            let at = chrono::Utc::now().to_rfc3339();
            let Ok(mut reads) = MACHINE_READS.lock() else {
                return;
            };
            let Some((_, read)) = reads
                .iter_mut()
                .find(|(id, read)| id == &target.id && read.address == address(&target))
            else {
                return;
            };
            read.reading = false;
            read.unreachable = if result.is_ok() {
                0
            } else {
                read.unreachable.saturating_add(1)
            };
            let (docker, kubernetes) = result.unwrap_or_else(|message| failed(&message));
            read.last = Some((docker, kubernetes, at));
        });
    }
}

/// Each machine's last read, stamped with its projects now, or `checking` before its first read
/// has answered.
fn machine_replies(machines: Vec<(crate::ssh::SshTarget, Vec<String>)>) -> Vec<Value> {
    let reads = MACHINE_READS.lock().ok();
    machines
        .into_iter()
        .map(|(target, folders)| {
            let name = crate::ssh::machine_name(&target);
            let last = reads.as_ref().and_then(|reads| {
                reads
                    .iter()
                    .find(|(id, read)| id == &target.id && read.address == address(&target))
                    .and_then(|(_, read)| read.last.clone())
            });
            let Some((mut docker, mut kubernetes, at)) = last else {
                return json!({"id": target.id, "name": name, "checking": true});
            };
            let engine = format!("ssh:{}", target.id);
            for container in &mut docker.containers {
                container.engine.clone_from(&engine);
            }
            stamp(&mut docker, &mut kubernetes, &folders);
            json!({"id": target.id, "name": name, "checked_at": at,
                "docker": docker, "kubernetes": kubernetes})
        })
        .collect()
}

/// Gives each container its age and the daemon's stop decision, and each pod its age.
fn stamp(docker: &mut DockerSnapshot, kubernetes: &mut K8sSnapshot, folders: &[String]) {
    let now = chrono::Utc::now();
    for container in &mut docker.containers {
        container.age_seconds = age_seconds(container.created_at.as_deref(), now);
        container.stoppable = stop_refusal(container, folders).is_none();
    }
    for pod in &mut kubernetes.pods {
        pod.age_seconds = age_seconds(pod.started_at.as_deref(), now);
    }
}

fn failed(message: &str) -> (DockerSnapshot, K8sSnapshot) {
    (
        DockerSnapshot::unavailable(message),
        K8sSnapshot::unavailable(None, message),
    )
}

/// One machine's containers and pods, read with one ssh command through the shared connection.
/// A machine that answered says what it could not read in its own snapshots; one that could not
/// be reached (off, unreachable or slow) is an error in plain words.
async fn read_machine(
    target: &crate::ssh::SshTarget,
    docker_only: bool,
) -> Result<(DockerSnapshot, K8sSnapshot), String> {
    let args: &[&str] = if docker_only { &["docker-only"] } else { &[] };
    match crate::ssh_remote::run_raw(
        target,
        noyce_core::containers::MACHINE_SNAPSHOT_SCRIPT,
        args,
        None,
        MACHINE_TIMEOUT,
    )
    .await
    {
        Ok(ran) => Ok(noyce_core::containers::parse_machine_snapshot(
            &String::from_utf8_lossy(&ran.stdout),
        )
        .unwrap_or_else(|| {
            failed(&format!(
                "{} answered, but Noyce could not read what runs there. It needs a POSIX sh on that machine.",
                crate::ssh::machine_name(target)
            ))
        })),
        Err(error) => Err(error.reply()["message"]
            .as_str()
            .unwrap_or("Noyce could not reach that machine.")
            .to_owned()),
    }
}

#[cfg(test)]
fn inspect(inputs: Vec<ChatInput>, all: bool) -> Value {
    inspect_with_containers(inputs, all, None)
}

fn collect_containers() -> (DockerSnapshot, K8sSnapshot) {
    std::thread::scope(|scope| {
        let docker_job =
            scope.spawn(|| noyce_platform::containers::collect_docker_snapshot(CONTAINER_TIMEOUT));
        let k8s_job =
            scope.spawn(|| noyce_platform::containers::collect_k8s_snapshot(CONTAINER_TIMEOUT));
        let docker = docker_job
            .join()
            .unwrap_or_else(|_| DockerSnapshot::unavailable("Docker collector failed."));
        let kubernetes = k8s_job
            .join()
            .unwrap_or_else(|_| K8sSnapshot::unavailable(None, "Kubernetes collector failed."));
        (docker, kubernetes)
    })
}

fn inspect_with_containers(
    inputs: Vec<ChatInput>,
    all: bool,
    folders: Option<Vec<String>>,
) -> Value {
    let now = chrono::Utc::now().to_rfc3339();
    let (snapshot, ports_available) = if inputs.is_empty() {
        (
            listening_ports::Snapshot::from_entries(Vec::new(), Vec::new()),
            true,
        )
    } else {
        match listening_ports::snapshot() {
            Ok(snapshot) => (snapshot, true),
            Err(_) => (listening_ports::process_snapshot(), false),
        }
    };
    let mut chats = Vec::new();
    for input in inputs {
        let (mut tasks, complete) = chat_tasks(&input, &now);
        let tasks_notice = if !noyce_core::running::tracks_jobs(&input.agent) {
            Some("Noyce cannot see this agent's background tasks.")
        } else if let Some(gap) = noyce_core::running::lifecycle_gap(&input.agent)
            && tasks.iter().any(|task| task.state == "unknown")
        {
            Some(gap)
        } else if !complete {
            Some(
                "Some background tasks may be missing: Noyce could not read this chat's whole log.",
            )
        } else if tasks.is_empty() {
            Some("No background tasks reported. A task the agent did not report is not shown.")
        } else {
            None
        };
        let mut roots = HashSet::new();
        let mut process_notice = Some(
            "Processes not shown: Noyce did not start this chat's agent process here, so it cannot tell which processes belong to it.",
        );
        if let Some(host) = &input.host {
            if noyce_platform::wsl::is_wsl_path(Path::new(&host.repo_path)) {
                process_notice = Some(
                    "Processes in WSL are not shown from Windows. Run ps and ss -ltnp inside the distribution.",
                );
            } else if let Ok(start) = chrono::DateTime::parse_from_rfc3339(&host.started_at) {
                let candidate = HashSet::from([host.child_pid]);
                // Reject stale host metadata after PID reuse. Ancestry remains an estimate.
                if snapshot.owned_processes(&candidate).iter().any(|p| {
                    p.pid == host.child_pid
                        && i64::try_from(p.started_at)
                            .is_ok_and(|time| time.abs_diff(start.timestamp()) <= 120)
                }) {
                    roots.insert(host.child_pid);
                    process_notice = if ports_available {
                        None
                    } else {
                        Some(
                            "TCP listeners unavailable. Check netstat on Windows, ss on Linux, or lsof on macOS; refresh to retry.",
                        )
                    };
                }
            }
        }
        let processes: Vec<_> = snapshot
            .owned_processes(&roots)
            .into_iter()
            .take(256)
            .map(|p| json!({"pid":p.pid,"name":p.name,"started_at":p.started_at}))
            .collect();
        // A job whose end the log never records runs while a process started with it lives.
        if noyce_core::running::lifecycle_gap(&input.agent).is_some() && !roots.is_empty() {
            let starts: Vec<u64> = snapshot
                .owned_processes(&roots)
                .into_iter()
                .filter(|p| !roots.contains(&p.pid))
                .map(|p| p.started_at)
                .collect();
            noyce_core::running::confirm_by_process(&mut tasks, &starts, &now);
        }
        let ports: BTreeSet<_> = snapshot
            .listeners
            .iter()
            .filter(|l| snapshot.owned_by(l, &roots))
            .filter_map(|l| l.pid.map(|pid| (pid, l.address.to_string())))
            .collect();
        let ports: Vec<_> = ports
            .into_iter()
            .map(|(pid, address)| json!({"pid":pid,"address":address}))
            .collect();
        // The full page lists what runs now: a chat working on a turn, one with a job running,
        // or one whose processes listen on a port. Finished jobs stay in a listed chat's details.
        let running = tasks
            .iter()
            .any(|task| matches!(task.state.as_str(), "running" | "waiting"));
        if all && !input.busy && !running && ports.is_empty() {
            continue;
        }
        let (place, place_name) = input.place;
        chats.push(json!({"session_id":input.id,"agent":input.agent,"title":input.title,"busy":input.busy,
            "place":place,"place_name":place_name,"tasks":tasks,"tasks_notice":tasks_notice,
            "processes":processes,"ports":ports,"process_notice":process_notice,"attribution_trust":"estimated","observed_at":now}));
    }
    let mut out = json!({"type":"running","chats":chats,"observed_at":now});
    if let Some(folders) = folders {
        let (mut docker, mut kubernetes) = collect_containers();
        stamp(&mut docker, &mut kubernetes, &folders);
        out["docker"] = json!(docker);
        out["kubernetes"] = json!(kubernetes);
    }
    out
}

/// Stops one Docker container named by `id` and `engine`, if the stop rule allows it. The rule is
/// checked here against a fresh snapshot: a console only offers Stop, the daemon decides. Local
/// and Remote consoles get the same rule, as they get the same Running snapshot.
pub(crate) async fn stop_container(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let field = |key: &str| {
        request
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let (id, engine) = (field("id"), field("engine"));
    if let Some(machine) = engine.strip_prefix("ssh:") {
        return stop_on_machine(db, machine.to_owned(), id).await;
    }
    let Some(Ok(folders)) = crate::reads::read(db, project_folders).await else {
        return json!({"type":"error","message":"Noyce could not read your projects, so nothing was stopped. Try again."});
    };
    tokio::task::spawn_blocking(move || {
        let snapshot = noyce_platform::containers::collect_docker_snapshot(CONTAINER_TIMEOUT);
        let Some(container) = snapshot
            .containers
            .iter()
            .find(|c| c.id == id && c.engine == engine)
        else {
            let message = snapshot.notice.unwrap_or_else(|| {
                "That container is no longer running. Refresh to see what is.".to_owned()
            });
            return json!({"type":"error","message":message});
        };
        if let Some(reason) = stop_refusal(container, &folders) {
            return json!({"type":"error","message":reason});
        }
        match noyce_platform::containers::stop_docker_container(&engine, &container.id, STOP_TIMEOUT) {
            Ok(()) => json!({"type":"running_container_stop","id":container.id,"name":container.name}),
            Err(message) => json!({"type":"error","message":message}),
        }
    })
    .await
    .unwrap_or_else(|_| json!({"type":"error","message":"Stopping the container did not finish. Refresh to see whether it stopped."}))
}

/// [`stop_container`] for a container on a saved SSH machine: the same rule, checked against a
/// fresh read of that machine, with that machine's chat folders as its projects.
async fn stop_on_machine(db: &Arc<Mutex<Database>>, machine: String, id: String) -> Value {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return json!({"type":"error","message":"That is not a Docker container id."});
    }
    let Some(Some((target, folders))) = crate::reads::read(db, move |db| {
        machines(db)
            .into_iter()
            .find(|(target, _)| target.id == machine)
    })
    .await
    else {
        return json!({"type":"error","message":"That machine is no longer saved, or no chat ran there, so nothing was stopped."});
    };
    let docker = match read_machine(&target, true).await {
        Ok((docker, _)) => docker,
        Err(message) => return json!({"type":"error","message":message}),
    };
    let Some(container) = docker.containers.iter().find(|c| c.id == id) else {
        let message = docker.notice.unwrap_or_else(|| {
            "That container is no longer running. Refresh to see what is.".to_owned()
        });
        return json!({"type":"error","message":message});
    };
    if let Some(reason) = stop_refusal(container, &folders) {
        return json!({"type":"error","message":reason});
    }
    match crate::ssh_remote::run_raw(
        &target,
        noyce_core::containers::MACHINE_STOP_SCRIPT,
        &[&container.id],
        None,
        STOP_TIMEOUT,
    )
    .await
    {
        Ok(ran) if ran.code == 0 => {
            json!({"type":"running_container_stop","id":container.id,"name":container.name})
        }
        Ok(ran) => json!({"type":"error","message":noyce_core::containers::docker_failure_notice(
            &noyce_core::redact::redact_summary("", ran.stderr.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or_default())
        )}),
        Err(error) => error.reply(),
    }
}

fn record_notifications(
    db: &Database,
    input: &ChatInput,
    monitor: &TaskMonitor,
    now: &str,
) -> Result<usize, noyce_store::Error> {
    use noyce_core::notifications::RedactedNotificationPayload;
    let settings = db.get_notification_settings()?;
    if settings.managed_only && db.conversation_launch(&input.id)?.is_none() {
        return Ok(0);
    }
    let mut recorded = 0;
    for task in monitor.tasks() {
        let Some(kind) = task.notification(&settings, now) else {
            continue;
        };
        let key = format!(
            "background:{}",
            crate::workspace_files::revision(
                format!(
                    "{}\n{}\n{}\n{}",
                    input.id,
                    task.id,
                    task.state,
                    task.updated_at.as_deref().unwrap_or_default()
                )
                .as_bytes()
            )
        );
        let payload = RedactedNotificationPayload {
            event: kind,
            agent: input.agent.clone(),
            session_title: String::new(),
        };
        recorded += usize::from(db.automation_notice_with_push(
            &key,
            &input.id,
            None,
            kind.label(),
            &payload,
        )?);
    }
    Ok(recorded)
}

/// Job notices run independently of open views and reuse existing opt-in push delivery.
pub(crate) async fn serve(db: Arc<Mutex<Database>>) {
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(15));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        let shared = Arc::clone(&db);
        let result = tokio::task::spawn_blocking(move || {
            let hosted = noyce_pty::list_active_sessions();
            let inputs = crate::reads::read_blocking(&shared, |db| inputs(db, None, &hosted))?;
            let now = chrono::Utc::now().to_rfc3339();
            for input in inputs {
                let mut monitor = TaskMonitor::default();
                for source in &input.sources {
                    let path = Path::new(&source.path);
                    // Notification freshness is two minutes; cold logs cannot add eligible evidence.
                    let fresh = path
                        .metadata()
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|time| time.elapsed().ok())
                        .is_some_and(|age| age.as_secs() <= 120);
                    if fresh {
                        let _ = read_jobs(path, &input.agent, &mut monitor);
                    }
                }
                if !monitor.tasks().is_empty() {
                    record_notifications(&shared.blocking_lock(), &input, &monitor, &now)?;
                }
            }
            Ok::<_, noyce_store::Error>(())
        })
        .await;
        if !matches!(result, Ok(Ok(()))) {
            tracing::warn!("background job notification inspection unavailable");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A log as Noyce ingested it just now.
    fn log(path: &Path) -> JobSource {
        JobSource {
            path: path.to_string_lossy().into_owned(),
            size: std::fs::metadata(path).map_or(0, |m| i64::try_from(m.len()).unwrap_or(0)),
            written: chrono::Utc::now().to_rfc3339(),
        }
    }
    #[test]
    fn native_owned_process_and_listener_are_visible_without_host_secrets() {
        let pid = std::process::id();
        let roots = HashSet::from([pid]);
        let snapshot = listening_ports::process_snapshot();
        let processes = snapshot.owned_processes(&roots);
        let process = processes.iter().find(|p| p.pid == pid).unwrap();
        let started =
            chrono::DateTime::from_timestamp(i64::try_from(process.started_at).unwrap(), 0)
                .unwrap()
                .to_rfc3339();
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = socket.local_addr().unwrap().to_string();
        let ports_available = listening_ports::snapshot().is_ok();
        let input = ChatInput {
            id: "owned-fixture".into(),
            agent: "codex".into(),
            title: None,
            sources: vec![],
            busy: false,
            place: ("computer".into(), String::new()),
            host: Some(noyce_pty::SessionRecord {
                session_id: "owned-fixture".into(),
                agent: "codex".into(),
                repo_path: std::env::temp_dir().to_string_lossy().into_owned(),
                model: None,
                host_pid: pid,
                child_pid: pid,
                port: 0,
                token: "PRIVATE_HOST_TOKEN".into(),
                started_at: started,
                native_id: None,
                first_input_at: None,
            }),
        };
        let reply = inspect(vec![input], false);
        assert!(
            reply["chats"][0]["processes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["pid"] == pid)
        );
        if ports_available {
            assert!(
                reply["chats"][0]["ports"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p["address"] == address)
            );
        }
        assert!(!reply.to_string().contains("PRIVATE_HOST_TOKEN"));
    }

    /// Antigravity never records a job's end: the job runs while its process lives.
    #[test]
    fn an_antigravity_job_runs_while_its_process_lives() {
        // A shell stands in for the agent; the command it starts is the background job.
        let mut agent = if cfg!(windows) {
            std::process::Command::new("cmd")
                .args(["/c", "ping -n 30 127.0.0.1 >nul"])
                .spawn()
        } else {
            std::process::Command::new("sh")
                .args(["-c", "sleep 30 & wait"])
                .spawn()
        }
        .unwrap();
        let root = agent.id();
        let started = |snapshot: &listening_ports::Snapshot| {
            let owned = snapshot.owned_processes(&HashSet::from([root]));
            let at = |p: &&listening_ports::Process| {
                chrono::DateTime::from_timestamp(i64::try_from(p.started_at).unwrap(), 0).unwrap()
            };
            (
                owned.iter().find(|p| p.pid == root).map(at),
                owned.iter().find(|p| p.pid != root).map(at),
            )
        };
        let mut seen = (None, None);
        for _ in 0..50 {
            seen = started(&listening_ports::process_snapshot());
            if seen.1.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let agent_started = seen.0.expect("agent process");
        let job_started = seen.1.expect("the job process did not start");
        let dir = tempfile::tempdir().unwrap();
        let transcript = dir.path().join("transcript.jsonl");
        // The command moved to the background in the second it started (never after now).
        let step = json!({"type":"RUN_COMMAND","created_at":job_started.to_rfc3339(),
            "content":"Tool is running as a background task with task id c/task-7"});
        std::fs::write(&transcript, format!("{step}\n")).unwrap();
        let input = || ChatInput {
            id: "antigravity-fixture".into(),
            agent: "antigravity".into(),
            title: None,
            sources: vec![log(&transcript)],
            busy: false,
            place: ("computer".into(), String::new()),
            host: Some(noyce_pty::SessionRecord {
                session_id: "antigravity-fixture".into(),
                agent: "antigravity".into(),
                repo_path: std::env::temp_dir().to_string_lossy().into_owned(),
                model: None,
                host_pid: root,
                child_pid: root,
                port: 0,
                token: "fixture".into(),
                started_at: agent_started.to_rfc3339(),
                native_id: None,
                first_input_at: None,
            }),
        };
        let reply = inspect(vec![input()], false);
        let task = &reply["chats"][0]["tasks"][0];
        assert_eq!(
            (task["state"].as_str(), task["trust"].as_str()),
            (Some("running"), Some("estimated"))
        );
        // Once the agent and its job are gone, nothing says the job still runs. On Windows, killing
        // cmd leaves its ping running, so end the whole tree there, as Stop does.
        if cfg!(windows) {
            let _ = std::process::Command::new("taskkill")
                .args(["/T", "/F", "/PID", &root.to_string()])
                .status();
        } else {
            agent.kill().unwrap();
        }
        agent.wait().unwrap();
        let reply = inspect(vec![input()], false);
        assert_eq!(reply["chats"][0]["tasks"][0]["state"], "unknown");
    }

    #[test]
    fn reads_explicit_jobs_from_an_ingested_source_without_output() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.jsonl");
        std::fs::write(&path, concat!(
            "{\"timestamp\":\"2026-12-06T10:00:00Z\",\"toolUseResult\":{\"isAsync\":true,\"backgroundTaskId\":\"j\",\"description\":\"checks\"}}\r\n",
            "not json\n",
            "{\"timestamp\":\"2026-12-06T10:01:00Z\",\"type\":\"user\",\"message\":{\"content\":\"<task-notification><task-id>j</task-id><status>failed</status><result>private output</result></task-notification>\"}}\n"
        )).unwrap();
        let mut monitor = TaskMonitor::default();
        assert!(read_jobs(&path, "claude-code", &mut monitor).is_ok());
        let tasks = monitor.at("2026-12-06T10:02:00Z");
        assert_eq!(tasks[0].state, "failed");
        assert!(
            !serde_json::to_string(&tasks)
                .unwrap()
                .contains("private output")
        );
        std::fs::write(&path, "").unwrap();
        let mut replacement = TaskMonitor::default();
        read_jobs(&path, "claude-code", &mut replacement).unwrap();
        assert!(replacement.tasks().is_empty());
    }

    /// Issue #1008: a task stayed "running" until Noyce had taken in more of the log.
    #[test]
    fn a_task_ends_when_its_log_says_so_and_not_when_the_log_is_ingested() {
        let dir = tempfile::tempdir().unwrap();
        let now = chrono::Utc::now().to_rfc3339();
        let codex =
            |kind: &str, payload: Value| json!({"timestamp":now,"type":kind,"payload":payload});
        let cases = [
            (
                "codex",
                vec![
                    codex(
                        "response_item",
                        json!({"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"npm test\"}","call_id":"call_a"}),
                    ),
                    codex(
                        "response_item",
                        json!({"type":"function_call_output","call_id":"call_a","output":"Process running with session ID 7\nOutput:\n"}),
                    ),
                ],
                codex(
                    "event_msg",
                    json!({"type":"item_completed","item":{"type":"CommandExecution","process_id":"7","exit_code":0}}),
                ),
            ),
            (
                "claude-code",
                vec![
                    json!({"timestamp":now,"toolUseResult":{"isAsync":true,"backgroundTaskId":"j","description":"checks"}}),
                ],
                json!({"timestamp":now,"type":"user","message":{"content":"<task-notification><task-id>j</task-id><status>completed</status></task-notification>"}}),
            ),
        ];
        for (agent, rows, end) in cases {
            let path = dir.path().join(format!("{agent}.jsonl"));
            let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
            std::fs::write(&path, &text).unwrap();
            let ingested = log(&path);
            let state = || {
                let chat = ChatInput {
                    id: agent.into(),
                    agent: agent.into(),
                    title: None,
                    host: None,
                    sources: vec![ingested.clone()],
                    busy: false,
                    place: ("computer".into(), String::new()),
                };
                inspect(vec![chat], false)["chats"][0]["tasks"][0]["state"].clone()
            };
            assert_eq!(state(), "running", "{agent}");
            std::fs::write(&path, format!("{text}{end}\n")).unwrap();
            assert_eq!(state(), "completed", "{agent}");
        }
    }

    /// Issue: only Claude chats had their logs read, so other agents never showed a job.
    #[test]
    fn codex_and_antigravity_chats_show_jobs_from_their_logs() {
        let at = |path: &str, written: &str| JobSource {
            path: path.into(),
            size: 1,
            written: written.into(),
        };
        let picked: Vec<String> = job_logs(vec![
            at("/a/trajectory.db", "4"),
            at("/c/old.jsonl", "1"),
            at("/a/transcript.JSONL", "3"),
            at("/b/rollout.jsonl", "2"),
            at("/b/rollout.jsonl", "2"),
        ])
        .into_iter()
        .map(|s| s.path)
        .collect();
        assert_eq!(
            picked,
            ["/a/transcript.JSONL", "/b/rollout.jsonl", "/c/old.jsonl"]
        );
        let dir = tempfile::tempdir().unwrap();
        let now = chrono::Utc::now();
        let at = |seconds: i64| (now - chrono::Duration::seconds(seconds)).to_rfc3339();
        let rollout = dir.path().join("rollout.jsonl");
        let call = json!({"timestamp":at(60),"type":"response_item","payload":{"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"npm run dev\"}","call_id":"call_a"}});
        let output = json!({"timestamp":at(59),"type":"response_item","payload":{"type":"function_call_output","call_id":"call_a","output":"Process running with session ID 7\nOutput:\n"}});
        std::fs::write(&rollout, format!("{call}\n{output}\n")).unwrap();
        let transcript = dir.path().join("transcript.jsonl");
        let step = json!({"type":"RUN_COMMAND","created_at":at(30),"content":"Tool is running as a background task with task id brain/c/task-3"});
        std::fs::write(&transcript, format!("{step}\n")).unwrap();
        let chat = |agent: &str, path: &Path| ChatInput {
            id: format!("{agent}-chat"),
            agent: agent.into(),
            title: Some(format!("{agent} dev server")),
            host: None,
            sources: vec![log(path)],
            busy: false,
            place: ("computer".into(), String::new()),
        };
        let reply = inspect(
            vec![chat("codex", &rollout), chat("antigravity", &transcript)],
            false,
        );
        let codex = &reply["chats"][0];
        // Named by its title, so two chats with one agent tell apart.
        assert_eq!(codex["title"], "codex dev server");
        assert_eq!(codex["tasks"][0]["label"], "npm run dev");
        assert_eq!(codex["tasks"][0]["state"], "running");
        assert!(codex["tasks_notice"].is_null());
        let antigravity = &reply["chats"][1];
        assert_eq!(antigravity["tasks"][0]["id"], "task-3");
        assert_eq!(antigravity["tasks"][0]["state"], "unknown");
        assert!(
            antigravity["tasks_notice"]
                .as_str()
                .unwrap()
                .contains("not when it ends")
        );
    }

    /// Running covers the SSH machines chats run on: each one's containers (Podman here, which
    /// is asked when there is no docker) and pods, read over ssh, tagged with the machine, with
    /// Stop offered and allowed only by the same rule as this computer's. A stand-in `ssh` runs
    /// the remote command here, with stand-in podman and kubectl.
    #[cfg(unix)]
    #[tokio::test]
    async fn running_shows_and_stops_containers_on_ssh_machines() {
        use std::os::unix::fs::PermissionsExt as _;
        const CHILD: &str = "NOYCE_RUNNING_MACHINES_TEST";
        let Some(bin) = std::env::var_os(CHILD) else {
            let home = tempfile::tempdir().unwrap();
            let bin = home.path().join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let tool = |name: &str, body: &str| {
                std::fs::write(bin.join(name), format!("#!/bin/sh\n{body}")).unwrap();
                std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755))
                    .unwrap();
            };
            tool(
                "podman",
                r#"if [ "$1" = stop ]; then echo "$@" > "$0.stopped"; exit 0; fi
# This computer falls back to podman too: it has no containers and answers at once.
if [ -z "$ON_MACHINE" ]; then echo '[]'; exit 0; fi
# A slow machine: this computer's snapshot must not wait for it.
echo read >> "$0.reads"
/bin/sleep 2
echo '[{"Id":"5e6f7a8b9c0d1e2f","Names":["shop_web_1"],"Image":"node:22","State":"running","Status":"Up 2 minutes","Labels":{"com.docker.compose.project":"shop","com.docker.compose.project.working_dir":"/srv/shop"}},{"Id":"0a1b2c3d4e5f","Names":["by_hand"],"Image":"redis","State":"running","Status":"Up 1 hour"}]'
"#,
            );
            tool(
                "kubectl",
                r#"if [ "$1" = config ]; then echo kind-dev; exit 0; fi
echo '{"kind":"List","items":[{"metadata":{"name":"api-1","namespace":"shop"},"status":{"phase":"Running"}}]}'
"#,
            );
            // Only these tools: never this computer's own docker or kubectl.
            crate::ssh::test_ssh::local_ssh_path(&bin).unwrap();
            // What runs over ssh runs on the machine, so the fake podman can tell it apart.
            tool(
                "ssh",
                "for a; do last=$a; done\nON_MACHINE=1 exec /bin/sh -c \"$last\"\n",
            );
            std::os::unix::fs::symlink("/bin/sh", bin.join("sh")).unwrap();
            let path = bin.display().to_string();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "running::tests::running_shows_and_stops_containers_on_ssh_machines",
                    "--nocapture",
                ])
                .env(CHILD, &bin)
                .env("NOYCE_HOME", home.path().join(".noyce"))
                .env("HOME", home.path())
                .env("PATH", path)
                .status()
                .unwrap();
            assert!(status.success());
            return;
        };
        let db = Arc::new(Mutex::new(Database::open_in_memory().unwrap()));
        {
            let guard = db.lock().await;
            guard
                .conn_execute_pref(
                    "ssh_targets",
                    r#"[{"id":"vm","host":"lab","cwd":"/srv","name":"Lab VM"},{"id":"idle","host":"idle","cwd":"/srv"}]"#,
                )
                .unwrap();
            guard
                .conn_execute_pref(
                    "ssh_sessions",
                    &json!([{"session_id":"ssh-1","target_id":"vm","agent":"codex","folder":"/srv/shop",
                        "tmux":null,"title":"t","started_at":"2026-12-18T00:00:00Z",
                        "attached_at":"2026-12-18T00:00:00Z","state":"ended"}])
                    .to_string(),
                )
                .unwrap();
        }
        let started = std::time::Instant::now();
        let first = command(&db, &json!({"type": "running"})).await;
        assert!(
            started.elapsed() < std::time::Duration::from_millis(1500),
            "this computer's snapshot waited {:?} for a machine",
            started.elapsed()
        );
        let machines = first["machines"].as_array().expect("machines");
        assert_eq!(
            machines.len(),
            1,
            "a machine with no chat is not read: {first}"
        );
        // Still being read: it says so, and never reads as a machine with nothing running.
        assert_eq!(machines[0]["checking"], true, "{first}");
        assert!(machines[0].get("docker").is_none(), "{first}");
        // A single chat's poll between two full ones names no machines: the read under way
        // stays, so the next full poll starts no second ssh read of the same machine.
        command(&db, &json!({"type": "running", "session_id": "ssh-1"})).await;
        command(&db, &json!({"type": "running"})).await;
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let reads = std::fs::read_to_string(Path::new(&bin).join("podman.reads")).unwrap();
        assert_eq!(
            reads.lines().count(),
            1,
            "the machine was read again at once"
        );
        let mut reply = first;
        for _ in 0..40 {
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            reply = command(&db, &json!({"type": "running"})).await;
            if reply["machines"][0].get("docker").is_some() {
                break;
            }
        }
        let vm = &reply["machines"][0];
        assert!(vm["checked_at"].is_string(), "{vm}");
        assert_eq!(
            (vm["id"].as_str(), vm["name"].as_str()),
            (Some("vm"), Some("Lab VM"))
        );
        let containers = vm["docker"]["containers"].as_array().expect("containers");
        assert_eq!(containers.len(), 2, "{vm}");
        let by_name = |name: &str| {
            containers
                .iter()
                .find(|c| c["name"] == name)
                .expect(name)
                .clone()
        };
        assert_eq!(by_name("shop_web_1")["engine"], "ssh:vm");
        assert_eq!(by_name("shop_web_1")["stoppable"], true);
        assert_eq!(by_name("by_hand")["stoppable"], false);
        assert_eq!(vm["kubernetes"]["context"], "kind-dev");
        assert_eq!(vm["kubernetes"]["pods"][0]["name"], "api-1");

        let stop = |id: &str, engine: &str| json!({"type":"running_container_stop","id":id,"engine":engine});
        let refused = stop_container(&db, &stop("0a1b2c3d4e5f", "ssh:vm")).await;
        assert_eq!(refused["type"], "error");
        let unknown = stop_container(&db, &stop("5e6f7a8b9c0d", "ssh:idle")).await;
        assert_eq!(unknown["type"], "error");
        assert!(!Path::new(&bin).join("podman.stopped").exists());
        let stopped = stop_container(&db, &stop("5e6f7a8b9c0d", "ssh:vm")).await;
        assert_eq!(stopped["type"], "running_container_stop", "{stopped}");
        let args = std::fs::read_to_string(Path::new(&bin).join("podman.stopped")).unwrap();
        assert_eq!(args.trim(), "stop --time 10 5e6f7a8b9c0d");
    }

    /// Issue: the page read every one of the last 200 chats' logs (over WSL's file share on the
    /// owner's PC, about 8 s), listed chats with nothing running, and listed each subagent as a
    /// chat of its own beside its parent. Now only recent chats are read, a subagent's jobs show
    /// under its parent, and a chat shows only while something of it runs.
    #[test]
    fn running_lists_recent_chats_that_run_with_subagents_under_their_parent() {
        use noyce_core::{AgentId, Project, Session, SessionState, Surface};
        let dir = tempfile::tempdir().unwrap();
        let now = chrono::Utc::now();
        let at = |minutes: i64| now - chrono::Duration::minutes(minutes);
        let job = |id: &str, minutes: i64| json!({"timestamp":at(minutes).to_rfc3339(),"toolUseResult":{"isAsync":true,"backgroundTaskId":id,"description":format!("job {id}")}});
        let done = |id: &str, minutes: i64| json!({"timestamp":at(minutes).to_rfc3339(),"type":"user","message":{"content":format!("<task-notification><task-id>{id}</task-id><status>completed</status></task-notification>")}});
        let parent = "11111111-aaaa-4aaa-8aaa-111111111111";
        let logs = [
            // The parent's own log: one job done, none running.
            (
                format!("{parent}.jsonl"),
                vec![job("pdone", 30), done("pdone", 20)],
                5,
            ),
            // Its subagent's log, under the parent's folder: a job still running.
            (
                format!("{parent}/subagents/agent-a1b2c3d4e5.jsonl"),
                vec![job("subjob", 10)],
                5,
            ),
            // A chat with only finished work.
            (
                "22222222-bbbb-4bbb-8bbb-222222222222.jsonl".into(),
                vec![job("odone", 40), done("odone", 30)],
                5,
            ),
            // A chat whose log went quiet hours ago: its job no longer counts as running.
            (
                "33333333-cccc-4ccc-8ccc-333333333333.jsonl".into(),
                vec![job("stale", 150)],
                150,
            ),
        ];
        let mut db = Database::open_in_memory().unwrap();
        let project = Project::from_origin(None, "/w", None);
        let session = |id: &str, parent: Option<&str>, minutes: i64| Session {
            id: format!("claude-code:{id}"),
            agent: AgentId::ClaudeCode,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: parent.map(|p| format!("claude-code:{p}")),
            model: None,
            title: Some(id.into()),
            state: SessionState::Idle,
            pid: None,
            started_at: at(minutes),
            last_event_at: at(minutes),
        };
        let sessions = [
            session(parent, None, 5),
            session("agent-a1b2c3d4e5", Some(parent), 5),
            session("22222222-bbbb-4bbb-8bbb-222222222222", None, 5),
            session("33333333-cccc-4ccc-8ccc-333333333333", None, 150),
        ];
        for (name, rows, minutes) in &logs {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
            std::fs::write(&path, &text).unwrap();
            db.commit_batch(
                std::slice::from_ref(&project),
                &sessions,
                &[],
                &[],
                &[],
                &noyce_store::SourceCheckpoint {
                    file_path: path.to_string_lossy().into_owned(),
                    last_read_offset: text.len() as u64,
                    file_size: text.len() as u64,
                    fingerprint: name.clone(),
                    last_ingested_at: at(*minutes),
                },
            )
            .unwrap();
        }
        let chats = inputs(&db, None, &[]).unwrap();
        let ids: Vec<&str> = chats.iter().map(|c| c.id.as_str()).collect();
        // Neither the subagent nor a chat quiet for hours is a chat of its own.
        assert_eq!(chats.len(), 2, "{ids:?}");
        assert!(
            !ids.iter()
                .any(|id| id.contains("agent-") || id.contains("33333333"))
        );
        let reply = inspect(chats, true);
        let listed = reply["chats"].as_array().unwrap();
        assert_eq!(listed.len(), 1, "{reply}");
        assert_eq!(listed[0]["session_id"], format!("claude-code:{parent}"));
        let tasks = listed[0]["tasks"].as_array().unwrap();
        let state = |id: &str| {
            tasks
                .iter()
                .find(|t| t["id"] == id)
                .map(|t| t["state"].clone())
        };
        assert_eq!(state("subjob"), Some(json!("running")));
        // Finished work stays in the listed chat's details.
        assert_eq!(state("pdone"), Some(json!("completed")));
        // A single chat's read still shows a quiet log's job, as unknown, never as running.
        let quiet = inputs(
            &db,
            Some("claude-code:33333333-cccc-4ccc-8ccc-333333333333"),
            &[],
        )
        .unwrap();
        let reply = inspect(quiet, false);
        assert_eq!(reply["chats"][0]["tasks"][0]["state"], "unknown", "{reply}");
    }

    /// A machine that answers is read every poll; one that cannot be reached waits longer each
    /// time, up to five minutes.
    #[test]
    fn unreachable_machines_are_read_less_often() {
        let secs = |n| read_interval(n).as_secs();
        assert_eq!(
            [0, 1, 2, 3, 4, 5, 60].map(secs),
            [5, 30, 60, 120, 240, 300, 300]
        );
    }

    #[tokio::test]
    async fn running_command_includes_docker_and_k8s_only_when_asked() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().unwrap()));

        // Full Running request includes docker and kubernetes alongside chats.
        let full = command(&db, &json!({"type": "running"})).await;
        assert_eq!(full["type"], "running");
        assert!(full["chats"].is_array());
        assert!(full["docker"]["available"].is_boolean());
        assert!(full["docker"]["containers"].is_array());
        assert!(full["docker"]["trust"].is_string());
        assert!(full["kubernetes"]["available"].is_boolean());
        assert!(full["kubernetes"]["pods"].is_array());
        assert!(full["kubernetes"]["trust"].is_string());

        // Every container carries the daemon's stop decision; command lines and folders stay home.
        for container in full["docker"]["containers"].as_array().unwrap() {
            assert!(container["stoppable"].is_boolean());
            assert!(container.get("command").is_none() && container.get("workdir").is_none());
        }
        // Stop names a container the daemon cannot find, or one no project started: never stopped.
        for request in [
            json!({"type":"running_container_stop","id":"ffffffffffff"}),
            json!({"type":"running_container_stop","id":"--all"}),
        ] {
            assert_eq!(stop_container(&db, &request).await["type"], "error");
        }

        // The page reads chats and containers apart, so chats never wait on Docker or kubectl.
        let chats = command(
            &db,
            &json!({"type": "running", "include_containers": false}),
        )
        .await;
        assert!(
            chats["chats"].is_array() && chats.get("docker").is_none(),
            "{chats}"
        );
        let places = command(&db, &json!({"type": "running", "chats": false})).await;
        assert!(
            places.get("chats").is_none() && places["docker"].is_object(),
            "{places}"
        );

        // Single-chat poll omits docker/kubernetes unless include_containers is requested.
        let scoped = command(&db, &json!({"type": "running", "session_id": "missing"})).await;
        assert_eq!(scoped["type"], "running");
        assert!(scoped.get("docker").is_none());
        assert!(scoped.get("kubernetes").is_none());

        // A single chat's poll can ask for them too; a stale profile_id from an older console
        // is ignored rather than refused.
        let asked = command(
            &db,
            &json!({"type": "running", "profile_id": "no-such-profile", "session_id": "chat-1", "include_containers": true}),
        )
        .await;
        assert_eq!(asked["type"], "running");
        assert!(asked["kubernetes"]["available"].is_boolean());
    }
}

#[cfg(test)]
mod push_tests {
    use super::*;
    #[test]
    fn job_notifications_deduplicate_and_exclude_task_description() {
        let db = Database::open_in_memory().unwrap();
        let mut monitor = TaskMonitor::default();
        let now = chrono::Utc::now().to_rfc3339();
        monitor.observe("claude-code", &json!({"timestamp":now,"type":"user","message":{"content":"<task-notification><task-id>j</task-id><status>completed</status><summary>private task description</summary></task-notification>"}}));
        let input = ChatInput {
            id: "fixture".into(),
            agent: "claude-code".into(),
            title: None,
            host: None,
            sources: vec![],
            busy: false,
            place: ("computer".into(), String::new()),
        };
        assert_eq!(
            record_notifications(&db, &input, &monitor, &now).unwrap(),
            1
        );
        assert_eq!(
            record_notifications(&db, &input, &monitor, &now).unwrap(),
            0
        );
        let later = chrono::Utc::now().to_rfc3339();
        monitor.observe("claude-code", &json!({"timestamp":later,"type":"user","message":{"content":"<task-notification><task-id>j</task-id><status>completed</status></task-notification>"}}));
        assert_eq!(
            record_notifications(&db, &input, &monitor, &later).unwrap(),
            0
        );
        let notices = db.pending_push_notices_with_meta().unwrap();
        assert_eq!(notices.len(), 1);
        assert!(
            !serde_json::to_string(&notices[0].payload)
                .unwrap()
                .contains("private")
        );
    }
}
