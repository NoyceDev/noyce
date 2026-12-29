use super::*;
use std::sync::Mutex as Shared;

const USER: &str = "6f1c0d6e-1111-4222-8333-944455556666";
const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const C: &str = "cccccccccccccccccccccccccccccccc";
const SECRET: &str = r#"{"tokens":{"refresh_token":"rt-do-not-leak-1"}}"#;
const RENEWED: &str = r#"{"tokens":{"refresh_token":"rt-do-not-leak-2"}}"#;

/// A Codex `auth.json` for `account` and `user`, as Codex writes it (an unsigned test JWT).
fn codex_auth(account: &str, user: &str, refresh: &str) -> String {
    let claims =
        noyce_core::file_preview::encode_base64(json!({"sub": user}).to_string().as_bytes())
            .replace('+', "-")
            .replace('/', "_")
            .replace('=', "");
    json!({"tokens": {"account_id": account, "id_token": format!("e30.{claims}.sig"), "refresh_token": refresh}}).to_string()
}

/// The account tables as PostgREST serves them to one user, with the same compare-and-swap.
#[derive(Default)]
struct FakeCloud {
    hosts: Shared<BTreeMap<String, HostRow>>,
    items: Shared<BTreeMap<String, ItemRow>>,
    serial: std::sync::atomic::AtomicU64,
    publishes: std::sync::atomic::AtomicU64,
    not_set_up: bool,
}

impl Cloud for FakeCloud {
    async fn hosts(&self) -> Result<Vec<HostRow>, CloudError> {
        Ok(self.hosts.lock().unwrap().values().cloned().collect())
    }
    async fn publish(
        &self,
        id: &str,
        public_key: &str,
        items: &[String],
    ) -> Result<(), CloudError> {
        if self.not_set_up {
            return Err(CloudError::NotSetUp);
        }
        self.publishes
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut hosts = self.hosts.lock().unwrap();
        // Like `created_at`: kept by an upsert, new when the row is created again.
        let serial = self
            .serial
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let since = hosts
            .get(id)
            .map_or_else(|| format!("t{serial}"), |h| h.since.clone());
        let row = HostRow {
            id: id.into(),
            name: format!("Desktop {}", &id[28..]),
            public_key: public_key.into(),
            items: items.to_vec(),
            since,
        };
        hosts.insert(id.into(), row);
        Ok(())
    }
    async fn remove(&self, id: &str) -> Result<(), CloudError> {
        self.hosts.lock().unwrap().remove(id);
        // The migration's trigger: the removed host loses its envelopes, versions stay.
        for row in self.items.lock().unwrap().values_mut() {
            row.envelopes.remove(id);
        }
        Ok(())
    }
    async fn items(&self) -> Result<Vec<ItemRow>, CloudError> {
        Ok(self.items.lock().unwrap().values().cloned().collect())
    }
    async fn put(&self, row: &ItemRow, expected: i64) -> Result<bool, CloudError> {
        let mut items = self.items.lock().unwrap();
        let current = items.get(&row.item).map_or(0, |r| r.version);
        if current != expected {
            return Ok(false);
        }
        // The migration's guard: only listed hosts send, and only listed hosts get envelopes.
        let hosts = self.hosts.lock().unwrap();
        if !hosts.contains_key(&row.source_id) {
            return Err(CloudError::NotRegistered);
        }
        let mut row = row.clone();
        row.envelopes.retain(|id, _| hosts.contains_key(id));
        items.insert(row.item.clone(), row);
        Ok(true)
    }
}

/// A host: its own temp home with each agent's sign-in file.
struct Host {
    _home: tempfile::TempDir,
    files: Files,
    state: State,
}

impl Host {
    fn new(id: &str) -> Self {
        let home = tempfile::tempdir().expect("home");
        let files = Files(
            ITEMS
                .iter()
                .map(|item| (*item, Ok(home.path().join(item).join("auth.json"))))
                .collect(),
            // Beside Claude Code's sign-in, as with `CLAUDE_CONFIG_DIR` set.
            home.path().join("claude-code").join(".claude.json"),
        );
        let mut state = State {
            owner: USER.into(),
            host_id: id.into(),
            ..State::default()
        };
        apply_settings(&mut state, Some(true), Some(&[json!("codex")])).expect("on");
        Self {
            _home: home,
            files,
            state,
        }
    }
    fn path(&self, item: &str) -> PathBuf {
        self.files.0[item].clone().expect("path")
    }
    fn sign_in(&self, item: &str, value: &str) {
        let path = self.path(item);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(path, value).expect("write");
    }
    fn sign_in_text(&self, item: &str) -> Option<String> {
        std::fs::read_to_string(self.path(item)).ok()
    }
    async fn round(&mut self, cloud: &FakeCloud) -> Result<(), CloudError> {
        account_round(cloud, USER, &mut self.state, &self.files).await
    }
    fn approve(&mut self, cloud: &FakeCloud, id: &str) {
        let pin = cloud.hosts.lock().unwrap()[id].pin();
        self.state.peers.insert(id.into(), pin);
    }
}

#[tokio::test]
async fn approved_hosts_sync_renewals_both_ways_and_back_up_what_they_replace() {
    let cloud = FakeCloud::default();
    let (mut a, mut b) = (Host::new(A), Host::new(B));
    a.sign_in("codex", SECRET);
    b.sign_in("codex", r#"{"tokens":{"refresh_token":"b-own"}}"#);
    a.round(&cloud).await.expect("a");
    b.round(&cloud).await.expect("b");
    // Nothing moves until each host approves the other.
    assert!(cloud.items.lock().unwrap().is_empty());
    a.approve(&cloud, B);
    b.approve(&cloud, A);
    a.round(&cloud).await.expect("a pushes");
    let stored = serde_json::to_string(&*cloud.items.lock().unwrap()).expect("json");
    assert!(
        !stored.contains("rt-do-not-leak"),
        "the account holds ciphertext only"
    );
    b.round(&cloud).await.expect("b pulls");
    assert_eq!(b.sign_in_text("codex").as_deref(), Some(SECRET));
    let backup = b
        .path("codex")
        .with_file_name(format!("auth.json{BACKUP_SUFFIX}"));
    assert!(
        std::fs::read_to_string(&backup)
            .expect("backup")
            .contains("b-own")
    );
    // B renews (the agent rotated its refresh token): A takes it.
    b.sign_in("codex", RENEWED);
    b.round(&cloud).await.expect("b pushes");
    a.round(&cloud).await.expect("a pulls");
    assert_eq!(a.sign_in_text("codex").as_deref(), Some(RENEWED));
    assert_eq!(cloud.items.lock().unwrap()["codex"].version, 2);
    // Another renewal reaches B: its backup still holds its own sign-in from before sync.
    a.sign_in(
        "codex",
        r#"{"tokens":{"refresh_token":"rt-do-not-leak-4"}}"#,
    );
    a.round(&cloud).await.expect("a pushes");
    b.round(&cloud).await.expect("b pulls");
    assert!(
        std::fs::read_to_string(&backup)
            .expect("backup")
            .contains("b-own")
    );
    // State, status and debug output never hold the sign-in or the private key.
    let saved = serde_json::to_string(&a.state).expect("state");
    let shown = view(&a.state, &a.files, false).to_string();
    let debug = format!("{:?}", a.state);
    assert!(!debug.contains(&a.state.private));
    for text in [saved, shown, debug] {
        assert!(!text.contains("rt-do-not-leak"));
    }
}

#[tokio::test]
async fn hosts_in_step_stay_in_step_without_publishing_again() {
    let cloud = FakeCloud::default();
    let (mut a, mut b, mut c) = (Host::new(A), Host::new(B), Host::new(C));
    a.sign_in("codex", SECRET);
    for host in [&mut a, &mut b, &mut c] {
        host.round(&cloud).await.expect("listed");
    }
    // A and B approve each other; B also approves C, which A does not.
    a.approve(&cloud, B);
    b.approve(&cloud, A);
    b.approve(&cloud, C);
    c.approve(&cloud, B);
    for _ in 0..4 {
        a.round(&cloud).await.expect("a");
        b.round(&cloud).await.expect("b");
        c.round(&cloud).await.expect("c");
    }
    assert_eq!(b.sign_in_text("codex").as_deref(), Some(SECRET));
    assert_eq!(cloud.items.lock().unwrap()["codex"].version, 1);
    let publishes = cloud.publishes.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(publishes, 3, "each host lists its key once");
    // A host that lost its record of publishing sends again once, then settles.
    a.state.synced.clear();
    for _ in 0..3 {
        a.round(&cloud).await.expect("a");
        b.round(&cloud).await.expect("b");
    }
    assert_eq!(cloud.items.lock().unwrap()["codex"].version, 2);
}

#[tokio::test]
async fn compare_and_swap_keeps_the_first_renewal_and_the_loser_takes_it() {
    let cloud = FakeCloud::default();
    let (mut a, mut b) = (Host::new(A), Host::new(B));
    a.sign_in("codex", SECRET);
    a.round(&cloud).await.expect("a");
    b.round(&cloud).await.expect("b");
    a.approve(&cloud, B);
    b.approve(&cloud, A);
    a.round(&cloud).await.expect("a pushes v1");
    b.round(&cloud).await.expect("b pulls v1");
    // Both renew before either syncs: A lands first, so B's write is refused.
    a.sign_in("codex", RENEWED);
    b.sign_in("codex", r#"{"tokens":{"refresh_token":"b-late"}}"#);
    a.round(&cloud).await.expect("a pushes v2");
    let b_row = ItemRow {
        version: 2,
        ..cloud.items.lock().unwrap()["codex"].clone()
    };
    assert!(
        !cloud.put(&b_row, 1).await.expect("cas"),
        "stale version refused"
    );
    b.round(&cloud).await.expect("b round");
    assert_eq!(b.sign_in_text("codex").as_deref(), Some(RENEWED));
    assert_eq!(cloud.items.lock().unwrap()["codex"].version, 2);
}

#[tokio::test]
async fn removed_or_rekeyed_hosts_lose_approval_and_their_envelopes() {
    let cloud = FakeCloud::default();
    let (mut a, mut b) = (Host::new(A), Host::new(B));
    a.sign_in("codex", SECRET);
    a.round(&cloud).await.expect("a");
    b.round(&cloud).await.expect("b");
    a.approve(&cloud, B);
    b.approve(&cloud, A);
    a.round(&cloud).await.expect("push");
    assert!(
        cloud.items.lock().unwrap()["codex"]
            .envelopes
            .contains_key(B)
    );
    // B turns sync off: its key and envelopes leave the account, and A forgets its approval.
    apply_settings(&mut b.state, Some(false), None).expect("off");
    b.round(&cloud).await.expect("b leaves");
    assert!(!cloud.hosts.lock().unwrap().contains_key(B));
    assert!(
        !cloud.items.lock().unwrap()["codex"]
            .envelopes
            .contains_key(B)
    );
    a.round(&cloud).await.expect("a");
    assert!(!a.state.peers.contains_key(B));
    // A host that comes back with another key is not trusted until approved again.
    let mut b2 = Host::new(B);
    b2.round(&cloud).await.expect("b2");
    a.sign_in("codex", RENEWED);
    a.round(&cloud).await.expect("a");
    assert!(
        !cloud.items.lock().unwrap()["codex"]
            .envelopes
            .contains_key(B)
    );
    // Removed from the account and listed again with the same key: approval is gone too.
    let mut c = Host::new(B);
    c.round(&cloud).await.expect("c");
    a.approve(&cloud, B);
    let pinned = a.state.peers[B].clone();
    let key = cloud.hosts.lock().unwrap()[B].public_key.clone();
    cloud.remove(B).await.expect("removed");
    cloud
        .publish(B, &key, &["codex".to_owned()])
        .await
        .expect("listed again");
    a.round(&cloud).await.expect("a");
    assert!(!a.state.peers.contains_key(B), "{pinned} was dropped");
}

#[tokio::test]
async fn an_envelope_from_an_unapproved_host_or_a_swapped_key_is_never_written() {
    let cloud = FakeCloud::default();
    let (mut a, mut b) = (Host::new(A), Host::new(B));
    b.sign_in("codex", SECRET);
    a.round(&cloud).await.expect("a");
    b.round(&cloud).await.expect("b");
    b.approve(&cloud, A);
    b.round(&cloud).await.expect("b pushes to a");
    // A did not approve B: it waits and writes nothing.
    a.round(&cloud).await.expect("a");
    assert_eq!(a.sign_in_text("codex"), None);
    // A approved a key the server later swapped: the envelope does not open.
    let swapped = {
        let mut hosts = cloud.hosts.lock().unwrap();
        let b_row = hosts.get_mut(B).expect("b");
        b_row.public_key = sealing::public_key_hex([42; 32]);
        b_row.pin()
    };
    a.state.peers.insert(B.into(), swapped);
    a.round(&cloud).await.expect("a");
    assert_eq!(a.sign_in_text("codex"), None);
}

#[tokio::test]
async fn signed_out_hosts_stay_signed_out_and_a_missing_table_is_reported() {
    let cloud = FakeCloud::default();
    let (mut a, mut b) = (Host::new(A), Host::new(B));
    a.sign_in("codex", SECRET);
    a.round(&cloud).await.expect("a");
    b.round(&cloud).await.expect("b");
    a.approve(&cloud, B);
    b.approve(&cloud, A);
    a.round(&cloud).await.expect("push");
    b.round(&cloud).await.expect("pull");
    std::fs::remove_file(b.path("codex")).expect("sign out");
    a.sign_in("codex", RENEWED);
    a.round(&cloud).await.expect("push");
    b.round(&cloud).await.expect("b");
    assert_eq!(b.sign_in_text("codex"), None);
    let empty = FakeCloud {
        not_set_up: true,
        ..FakeCloud::default()
    };
    assert_eq!(Host::new(A).round(&empty).await, Err(CloudError::NotSetUp));
}

#[test]
fn every_agent_has_a_sign_in_file_or_a_reason_and_a_bad_file_is_never_sent_or_written() {
    let host = Host::new(A);
    for item in ITEMS {
        assert_eq!(host.files.read(item), Ok(None));
        host.sign_in(item, "{\"partial\":");
        assert!(
            host.files.read(item).is_err(),
            "{item}: half-written file is skipped"
        );
    }
    assert!(host.files.write("codex", b"not json").is_err());
    assert!(
        Host::new(B)
            .files
            .write("opencode", SECRET.as_bytes())
            .is_ok()
    );
    let current = Files::current();
    for item in ITEMS {
        let path = current.path(item);
        match item {
            "antigravity" => assert_eq!(path, Err(ANTIGRAVITY_KEYRING)),
            "claude-code" if cfg!(target_os = "macos") => assert_eq!(path, Err(CLAUDE_KEYCHAIN)),
            "codex" => {}
            _ => assert!(path.is_ok(), "{item}"),
        }
    }
    // Codex in keyring mode keeps no auth.json: nothing to sync.
    let codex = tempfile::tempdir().expect("codex home");
    assert_eq!(codex_uses_file(codex.path()), Some(true));
    for (config, file) in [
        ("model = \"x\"\n", true),
        ("cli_auth_credentials_store = \"file\"\n", true),
        ("cli_auth_credentials_store = \"keyring\" # safer\n", false),
        ("cli_auth_credentials_store='auto'\n", false),
        (
            "[profiles.x]\ncli_auth_credentials_store = \"keyring\"\n",
            true,
        ),
    ] {
        std::fs::write(codex.path().join("config.toml"), config).expect("config");
        assert_eq!(codex_uses_file(codex.path()), Some(file), "{config}");
    }
}

/// An SSH machine's files, as the read and write scripts would leave them.
#[derive(Default)]
struct FakeMachine {
    files: Shared<BTreeMap<String, Vec<u8>>>,
    /// Item -> the file that names its account there (Claude Code's `.claude.json`).
    profiles: Shared<BTreeMap<String, Vec<u8>>>,
    backups: Shared<BTreeMap<String, Vec<u8>>>,
    offline: bool,
    /// Reading the profile fails (a dropped connection, a timeout), unlike a missing file.
    profile_fails: std::sync::atomic::AtomicBool,
    reads: std::sync::atomic::AtomicU64,
}

impl Machine for FakeMachine {
    async fn read(&self, item: &str) -> Result<Option<Vec<u8>>, MachineError> {
        self.reads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if self.offline {
            return Err(MachineError::Unreachable("not reachable.".into()));
        }
        Ok(self.files.lock().unwrap().get(item).cloned())
    }
    async fn write(&self, item: &str, bytes: &[u8]) -> Result<(), MachineError> {
        if let Some(old) = self
            .files
            .lock()
            .unwrap()
            .insert(item.into(), bytes.to_vec())
        {
            self.backups
                .lock()
                .unwrap()
                .entry(item.into())
                .or_insert(old);
        }
        Ok(())
    }
    async fn profile(&self, item: &str) -> Result<Option<Vec<u8>>, MachineError> {
        if self
            .profile_fails
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            return Err(MachineError::Unreachable("not reachable.".into()));
        }
        Ok(self.profiles.lock().unwrap().get(item).cloned())
    }
}

/// One round with SSH machine `id`, as `once` runs it.
async fn ssh_round(host: &mut Host, id: &str, machine: &impl Machine) -> String {
    let written = host.state.ssh.entry(id.into()).or_default();
    machine_round(&host.state.items, written, &host.files, machine).await
}

fn target(id: &str, host: &str, user: Option<&str>, port: Option<u16>) -> SshTarget {
    SshTarget {
        id: id.into(),
        host: host.into(),
        user: user.map(Into::into),
        port,
        cwd: "~".into(),
        name: None,
    }
}

/// An SSH target edited to point at another host, user or port is another machine, holding
/// another sign-in: sync with it stops, so its sign-in never replaces this computer's and this
/// computer's never goes to it, until the person turns it on again here.
#[tokio::test]
async fn a_repointed_ssh_machine_is_turned_off_until_turned_on_again_here() {
    let mut a = Host::new(A);
    a.sign_in("codex", SECRET);
    let vm = target("t1", "vm.example", Some("dev"), None);
    a.state.ssh.entry("t1".into()).or_default();
    a.state.ssh_to.insert("t1".into(), destination(&vm));
    let old = FakeMachine::default();
    ssh_round(&mut a, "t1", &old).await;
    check_machines(&mut a.state, std::slice::from_ref(&vm));
    assert!(a.state.ssh.contains_key("t1"), "same address: still on");
    for moved in [
        target("t1", "other.example", Some("dev"), None),
        target("t1", "vm.example", Some("root"), None),
        target("t1", "vm.example", Some("dev"), Some(2222)),
    ] {
        let mut state = a.state.clone();
        check_machines(&mut state, std::slice::from_ref(&moved));
        assert!(!state.ssh.contains_key("t1"), "{moved:?}");
        assert!(!state.ssh_to.contains_key("t1"));
        assert!(state.repointed.contains("t1"));
        let view = view(&state, &a.files, false);
        assert_eq!(view["machines"][0]["on"], false);
        assert_eq!(view["machines"][0]["note"], REPOINTED);
    }
    // Turned on before the address was kept: treated as moved, never trusted blindly.
    let mut legacy = a.state.clone();
    legacy.ssh_to.clear();
    check_machines(&mut legacy, std::slice::from_ref(&vm));
    assert!(legacy.repointed.contains("t1"));
    // A removed target leaves nothing behind.
    let mut removed = legacy.clone();
    check_machines(&mut removed, &[]);
    assert!(removed.repointed.is_empty() && removed.ssh.is_empty() && removed.ssh_to.is_empty());
}

/// A WSL distro syncs through the same scripts as an SSH machine, run by `wsl.exe -d <distro>
/// --exec sh -lc`. Here the command after `--exec` runs in a local `sh` with a temporary home
/// standing in for the distro's.
#[cfg(unix)]
#[tokio::test]
async fn wsl_distros_sync_through_the_same_scripts_inside_the_distro() {
    let a = Host::new(A);
    let (mine, renewed) = (
        codex_auth("acct-1", "user-1", "rt-1"),
        codex_auth("acct-1", "user-1", "rt-2"),
    );
    a.sign_in("codex", &mine);
    let distro_home = tempfile::tempdir().expect("distro home");
    let auth = distro_home.path().join(".codex").join("auth.json");
    std::fs::create_dir_all(auth.parent().expect("dir")).expect("dir");
    std::fs::write(&auth, b"{\"old\":1}").expect("old");
    let home = distro_home.path().to_owned();
    let wsl = Wsl {
        distro: "Ubuntu-24.04".into(),
        command: Box::new(move |args: &[String]| {
            assert_eq!(args[..5], ["-d", "Ubuntu-24.04", "--exec", "sh", "-lc"]);
            let mut command = std::process::Command::new(&args[3]);
            command
                .args(&args[4..])
                .env("HOME", &home)
                .env_remove("CODEX_HOME")
                .env_remove("CLAUDE_CONFIG_DIR")
                .env_remove("XDG_DATA_HOME");
            command
        }),
    };
    let mut written = BTreeMap::new();
    let note = machine_round(&a.state.items, &mut written, &a.files, &wsl).await;
    assert_eq!(note, "In step.");
    assert_eq!(std::fs::read(&auth).expect("auth"), mine.as_bytes());
    let mut backup = auth.clone().into_os_string();
    backup.push(BACKUP_SUFFIX);
    assert_eq!(std::fs::read(backup).expect("backup"), b"{\"old\":1}");
    // Renewed by the agent in the distro, for the same account: it comes back here.
    std::fs::write(&auth, &renewed).expect("renew");
    machine_round(&a.state.items, &mut written, &a.files, &wsl).await;
    assert_eq!(a.sign_in_text("codex"), Some(renewed));
    // An unsafe distro name is never passed to wsl.exe.
    assert_eq!(wsl_args("-x", "true", &[]), None);
    assert_eq!(wsl_args("", "true", &[]), None);
    assert!(
        wsl_exe(&[])
            .get_envs()
            .any(|(k, v)| k == "WSLENV" && v.is_none())
    );
}

#[test]
fn wsl_distros_with_a_project_or_an_agent_are_offered() {
    let running = vec![
        "Ubuntu".to_owned(),
        "Debian".to_owned(),
        "Alpine".to_owned(),
    ];
    let projects = vec![
        r"\\wsl.localhost\ubuntu\home\a\app".to_owned(),
        r"C:\work\site".to_owned(),
    ];
    assert_eq!(
        offered_distros(running, &projects, |d| d == "Alpine"),
        ["Ubuntu", "Alpine"]
    );
}

#[tokio::test]
async fn ssh_machines_get_this_computers_sign_in_and_send_back_their_renewals() {
    let mut a = Host::new(A);
    let machine = FakeMachine::default();
    machine
        .files
        .lock()
        .unwrap()
        .insert("codex".into(), b"{\"old\":1}".to_vec());
    let (mine, renewed) = (
        codex_auth("acct-1", "user-1", "rt-1"),
        codex_auth("acct-1", "user-1", "rt-2"),
    );
    a.sign_in("codex", &mine);
    assert_eq!(ssh_round(&mut a, "vm", &machine).await, "In step.");
    assert_eq!(machine.files.lock().unwrap()["codex"], mine.as_bytes());
    assert_eq!(machine.backups.lock().unwrap()["codex"], b"{\"old\":1}");
    // In step: nothing is written again.
    ssh_round(&mut a, "vm", &machine).await;
    // The agent on the machine renewed: this computer takes it (and sends it to its hosts).
    machine
        .files
        .lock()
        .unwrap()
        .insert("codex".into(), renewed.as_bytes().to_vec());
    ssh_round(&mut a, "vm", &machine).await;
    assert_eq!(a.sign_in_text("codex"), Some(renewed));
    // Renewed here: written there.
    a.sign_in("codex", &mine);
    ssh_round(&mut a, "vm", &machine).await;
    assert_eq!(machine.files.lock().unwrap()["codex"], mine.as_bytes());
    // A half-written file there is left for the agent to finish, not overwritten.
    machine
        .files
        .lock()
        .unwrap()
        .insert("codex".into(), b"{\"tok".to_vec());
    let note = ssh_round(&mut a, "vm", &machine).await;
    assert!(note.contains("not complete"), "{note}");
    assert_eq!(machine.files.lock().unwrap()["codex"], b"{\"tok");
}

/// Claude Code's `.claude.json` beside its sign-in, naming the account (and organization) it is
/// for.
fn claude_profile(account: &str, org: Option<&str>) -> String {
    json!({"numStartups": 3, "oauthAccount": {"accountUuid": account, "emailAddress": "dev@example.com", "organizationUuid": org}}).to_string()
}

/// A changed sign-in on an SSH machine or WSL distro reaches every host from here, so it comes
/// back only for the same account: Codex names its account and user in its file, Claude Code in
/// `.claude.json` beside it; OpenCode names none. Another or an unnamed account's renewal is
/// left there until this computer's sign-in renews, which then goes there: an item never stays
/// stuck.
#[tokio::test]
async fn a_machines_renewal_comes_back_only_for_the_same_account() {
    let mut a = Host::new(A);
    apply_settings(
        &mut a.state,
        None,
        Some(&[json!("claude-code"), json!("codex"), json!("opencode")]),
    )
    .expect("items");
    let machine = FakeMachine::default();
    let mine = codex_auth("acct-1", "user-1", "rt-1");
    let claude = r#"{"claudeAiOauth":{"accessToken":"at-1","refreshToken":"rt-1"}}"#;
    let opencode = r#"{"anthropic":{"type":"oauth","refresh":"rt-1","access":"at-1"}}"#;
    a.sign_in("codex", &mine);
    a.sign_in("claude-code", claude);
    a.sign_in("opencode", opencode);
    let claude_dir = a.path("claude-code").parent().expect("dir").to_owned();
    std::fs::write(
        claude_dir.join(".claude.json"),
        claude_profile("acct-c1", None),
    )
    .expect("profile");
    let profile_there = |account: &str| {
        machine.profiles.lock().unwrap().insert(
            "claude-code".into(),
            claude_profile(account, None).into_bytes(),
        );
    };
    profile_there("acct-c1");
    assert_eq!(ssh_round(&mut a, "vm", &machine).await, "In step.");
    let there = |item: &str| machine.files.lock().unwrap()[item].clone();
    let put = |item: &str, text: &str| {
        machine
            .files
            .lock()
            .unwrap()
            .insert(item.into(), text.as_bytes().to_vec());
    };
    // Someone else signs in there: another user in the same workspace, another account, or a
    // file that does not say.
    for (other, why) in [
        (codex_auth("acct-1", "user-2", "rt-x"), "another account"),
        (codex_auth("acct-2", "user-1", "rt-x"), "another account"),
        (
            r#"{"OPENAI_API_KEY":"sk-other"}"#.to_owned(),
            "cannot tell which account",
        ),
    ] {
        put("codex", &other);
        let note = ssh_round(&mut a, "vm", &machine).await;
        assert!(
            note.contains("Codex: the sign-in there") && note.contains(why),
            "{note}"
        );
        assert_eq!(
            a.sign_in_text("codex").as_deref(),
            Some(mine.as_str()),
            "kept here"
        );
        assert_eq!(there("codex"), other.as_bytes(), "left there");
    }
    // This computer's sign-in renews: it wins, and goes there.
    let mine = codex_auth("acct-1", "user-1", "rt-3");
    a.sign_in("codex", &mine);
    ssh_round(&mut a, "vm", &machine).await;
    assert_eq!(
        there("codex"),
        mine.as_bytes(),
        "a renewal here is never stuck"
    );
    // Claude Code there for another account, or one Noyce cannot read: left there.
    let renewed_claude = r#"{"claudeAiOauth":{"accessToken":"at-2","refreshToken":"rt-2"}}"#;
    put("claude-code", renewed_claude);
    profile_there("acct-c2");
    let note = ssh_round(&mut a, "vm", &machine).await;
    assert!(
        note.contains("Claude Code: the sign-in there is for another account"),
        "{note}"
    );
    machine.profiles.lock().unwrap().clear();
    let note = ssh_round(&mut a, "vm", &machine).await;
    assert!(
        note.contains(
            "Claude Code: the sign-in there changed, but Noyce cannot tell which account"
        ),
        "{note}"
    );
    assert_eq!(a.sign_in_text("claude-code").as_deref(), Some(claude));
    // The same Claude account renewed there: it comes back, so this computer keeps a refresh
    // token the renewal there did not retire.
    profile_there("acct-c1");
    ssh_round(&mut a, "vm", &machine).await;
    assert_eq!(
        a.sign_in_text("claude-code").as_deref(),
        Some(renewed_claude)
    );
    // OpenCode names no account: never taken back, until this computer's renews and wins.
    put(
        "opencode",
        r#"{"anthropic":{"type":"oauth","refresh":"rt-2","access":"at-2"}}"#,
    );
    let note = ssh_round(&mut a, "vm", &machine).await;
    assert!(
        note.contains("OpenCode: the sign-in there changed, but Noyce cannot tell which account"),
        "{note}"
    );
    assert_eq!(a.sign_in_text("opencode").as_deref(), Some(opencode));
    let opencode = r#"{"anthropic":{"type":"oauth","refresh":"rt-3","access":"at-3"}}"#;
    a.sign_in("opencode", opencode);
    ssh_round(&mut a, "vm", &machine).await;
    assert_eq!(there("opencode"), opencode.as_bytes());
    // The same Codex account renewed there: it comes back.
    let renewed = codex_auth("acct-1", "user-1", "rt-4");
    put("codex", &renewed);
    ssh_round(&mut a, "vm", &machine).await;
    assert_eq!(a.sign_in_text("codex"), Some(renewed));
}

/// One Claude account can sign in for itself or for a Team or Enterprise organization, which
/// then pays: a renewal there comes back only for the same account in the same organization.
#[tokio::test]
async fn a_claude_renewal_for_another_organization_is_not_taken_back() {
    let mut a = Host::new(A);
    apply_settings(&mut a.state, None, Some(&[json!("claude-code")])).expect("items");
    let claude = r#"{"claudeAiOauth":{"refreshToken":"rt-1"}}"#;
    a.sign_in("claude-code", claude);
    let dir = a.path("claude-code").parent().expect("dir").to_owned();
    let machine = FakeMachine::default();
    let profiles = |here: Option<&str>, there: Option<&str>| {
        std::fs::write(dir.join(".claude.json"), claude_profile("acct-1", here)).expect("here");
        machine.profiles.lock().unwrap().insert(
            "claude-code".into(),
            claude_profile("acct-1", there).into_bytes(),
        );
    };
    profiles(Some("org-1"), Some("org-1"));
    ssh_round(&mut a, "vm", &machine).await;
    for (n, (here, there)) in [
        (Some("org-1"), Some("org-2")),
        (Some("org-1"), None),
        (None, Some("org-1")),
    ]
    .into_iter()
    .enumerate()
    {
        profiles(here, there);
        let renewed = format!(r#"{{"claudeAiOauth":{{"refreshToken":"rt-x{n}"}}}}"#);
        machine
            .files
            .lock()
            .unwrap()
            .insert("claude-code".into(), renewed.into_bytes());
        let note = ssh_round(&mut a, "vm", &machine).await;
        assert!(
            note.contains("another account"),
            "{here:?} {there:?}: {note}"
        );
        assert_eq!(a.sign_in_text("claude-code").as_deref(), Some(claude));
    }
    profiles(Some("org-1"), Some("org-1"));
    ssh_round(&mut a, "vm", &machine).await;
    assert_ne!(
        a.sign_in_text("claude-code").as_deref(),
        Some(claude),
        "same org: taken"
    );
}

/// Claude Code names its account in `.claude.json`, which it does not rewrite when it renews, so
/// after Noyce writes this computer's sign-in to a machine whose `.claude.json` names another
/// account (or that has none), a renewal there is still this computer's account while that file
/// stays as it was. A sign-in made there since (the file changed) is judged by the file.
#[tokio::test]
async fn a_claude_sign_in_noyce_wrote_comes_back_while_the_profile_there_is_out_of_date() {
    let mut a = Host::new(A);
    apply_settings(&mut a.state, None, Some(&[json!("claude-code")])).expect("items");
    let mine = r#"{"claudeAiOauth":{"refreshToken":"rt-1"}}"#;
    a.sign_in("claude-code", mine);
    let dir = a.path("claude-code").parent().expect("dir").to_owned();
    std::fs::write(
        dir.join(".claude.json"),
        claude_profile("acct-a", Some("org-a")),
    )
    .expect("profile");
    let stale = FakeMachine::default();
    stale.files.lock().unwrap().insert(
        "claude-code".into(),
        br#"{"claudeAiOauth":{"refreshToken":"rt-b"}}"#.to_vec(),
    );
    stale.profiles.lock().unwrap().insert(
        "claude-code".into(),
        claude_profile("acct-b", Some("org-b")).into_bytes(),
    );
    let none = FakeMachine::default();
    for (id, machine) in [("stale", &stale), ("none", &none)] {
        a.sign_in("claude-code", mine);
        ssh_round(&mut a, id, machine).await;
        assert_eq!(
            machine.files.lock().unwrap()["claude-code"],
            mine.as_bytes()
        );
        let renewed = format!(r#"{{"claudeAiOauth":{{"refreshToken":"rt-2-{id}"}}}}"#);
        machine
            .files
            .lock()
            .unwrap()
            .insert("claude-code".into(), renewed.clone().into_bytes());
        let note = ssh_round(&mut a, id, machine).await;
        assert_eq!(note, "In step.", "{id}");
        assert_eq!(a.sign_in_text("claude-code"), Some(renewed), "{id}");
    }
    // This computer's (renewed since) goes there; then someone signs in there to another
    // account: `.claude.json` changes, so it is left there.
    ssh_round(&mut a, "stale", &stale).await;
    let theirs = r#"{"claudeAiOauth":{"refreshToken":"rt-c"}}"#;
    stale
        .files
        .lock()
        .unwrap()
        .insert("claude-code".into(), theirs.as_bytes().to_vec());
    stale.profiles.lock().unwrap().insert(
        "claude-code".into(),
        claude_profile("acct-c", Some("org-c")).into_bytes(),
    );
    let kept = a.sign_in_text("claude-code");
    let note = ssh_round(&mut a, "stale", &stale).await;
    assert!(note.contains("another account"), "{note}");
    assert_eq!(a.sign_in_text("claude-code"), kept);
}

/// Not reading which account Claude Code's `.claude.json` names (the machine dropped the
/// connection, WSL timed out, this computer's file could not be opened) is not the same as having
/// none: nothing is taken back or written that round, and nothing is recorded.
#[tokio::test]
async fn a_claude_account_that_could_not_be_read_is_never_taken_as_none() {
    let mut a = Host::new(A);
    apply_settings(&mut a.state, None, Some(&[json!("claude-code")])).expect("items");
    let mine = r#"{"claudeAiOauth":{"refreshToken":"rt-a"}}"#;
    a.sign_in("claude-code", mine);
    let dir = a.path("claude-code").parent().expect("dir").to_owned();
    std::fs::write(dir.join(".claude.json"), claude_profile("acct-a", None)).expect("profile");
    let fails = |machine: &FakeMachine, on: bool| {
        machine
            .profile_fails
            .store(on, std::sync::atomic::Ordering::Relaxed);
    };
    // A fresh machine with no `.claude.json`: this computer's sign-in goes there.
    let machine = FakeMachine::default();
    assert_eq!(ssh_round(&mut a, "vm", &machine).await, "In step.");
    // Someone signs in there to another account; the next round cannot read which one.
    let theirs = r#"{"claudeAiOauth":{"refreshToken":"rt-b"}}"#;
    machine
        .files
        .lock()
        .unwrap()
        .insert("claude-code".into(), theirs.as_bytes().to_vec());
    machine.profiles.lock().unwrap().insert(
        "claude-code".into(),
        claude_profile("acct-b", None).into_bytes(),
    );
    fails(&machine, true);
    let note = ssh_round(&mut a, "vm", &machine).await;
    assert!(note.contains("could not read which account"), "{note}");
    assert_eq!(
        a.sign_in_text("claude-code").as_deref(),
        Some(mine),
        "not taken"
    );
    // Read again: another account, so still not taken.
    fails(&machine, false);
    let note = ssh_round(&mut a, "vm", &machine).await;
    assert!(note.contains("another account"), "{note}");
    assert_eq!(a.sign_in_text("claude-code").as_deref(), Some(mine));
    // A machine whose account cannot be read gets nothing written, and no record of "none".
    let unread = FakeMachine::default();
    fails(&unread, true);
    let note = ssh_round(&mut a, "unread", &unread).await;
    assert!(note.contains("could not read which account"), "{note}");
    assert!(unread.files.lock().unwrap().is_empty(), "not written");
    assert!(a.state.ssh["unread"].is_empty(), "nothing recorded");
    // The same when this computer's own `.claude.json` cannot be read.
    fails(&unread, false);
    std::fs::remove_file(dir.join(".claude.json")).expect("remove");
    std::fs::create_dir(dir.join(".claude.json")).expect("unreadable");
    let note = ssh_round(&mut a, "unread", &unread).await;
    assert!(
        note.contains("could not read which account the sign-in on this computer is for"),
        "{note}"
    );
    assert!(unread.files.lock().unwrap().is_empty(), "not written");
}

/// Issue #748: a `.claude.json` here that Claude Code is part way through writing does not parse.
/// It was read as naming no account, so a newly in step round dropped the record that the file
/// there names none, and one later renewal there was refused. It is now a failed read.
#[tokio::test]
async fn a_half_written_claude_profile_here_is_a_failed_read() {
    let mut a = Host::new(A);
    apply_settings(&mut a.state, None, Some(&[json!("claude-code")])).expect("items");
    let mine = r#"{"claudeAiOauth":{"refreshToken":"rt-a"}}"#;
    a.sign_in("claude-code", mine);
    let dir = a.path("claude-code").parent().expect("dir").to_owned();
    std::fs::write(dir.join(".claude.json"), claude_profile("acct-a", None)).expect("profile");
    // A machine whose `.claude.json` names no account: recorded as "none" once written there.
    let machine = FakeMachine::default();
    assert_eq!(ssh_round(&mut a, "vm", &machine).await, "In step.");
    let record = |a: &Host| a.state.ssh["vm"].get("claude-code profile").cloned();
    assert_eq!(record(&a), Some(String::new()));
    // Newly in step (the round's results were dropped) while the file here is half written.
    a.state
        .ssh
        .get_mut("vm")
        .expect("vm")
        .insert("claude-code".into(), "dropped".into());
    std::fs::write(dir.join(".claude.json"), r#"{"oauthAccount":{"accountUu"#).expect("half");
    let note = ssh_round(&mut a, "vm", &machine).await;
    assert!(note.contains("sign-in on this computer"), "{note}");
    assert_eq!(record(&a), Some(String::new()), "record kept");
}

/// A round whose results are dropped (a setting changed meanwhile, or Noyce quit before saving)
/// loses what it recorded about Claude Code's `.claude.json` there. The next round finds the files
/// already the same and records it again, so a renewal there of this computer's sign-in still
/// comes back while that file names the account it named before.
#[tokio::test]
async fn a_dropped_round_still_keeps_the_claude_account_noyce_wrote_there() {
    let mut a = Host::new(A);
    apply_settings(&mut a.state, None, Some(&[json!("claude-code")])).expect("items");
    let mine = r#"{"claudeAiOauth":{"refreshToken":"rt-a"}}"#;
    a.sign_in("claude-code", mine);
    let dir = a.path("claude-code").parent().expect("dir").to_owned();
    std::fs::write(dir.join(".claude.json"), claude_profile("acct-a", None)).expect("profile");
    let machine = FakeMachine::default();
    machine.files.lock().unwrap().insert(
        "claude-code".into(),
        br#"{"claudeAiOauth":{"refreshToken":"rt-b"}}"#.to_vec(),
    );
    machine.profiles.lock().unwrap().insert(
        "claude-code".into(),
        claude_profile("acct-b", None).into_bytes(),
    );
    let before = a.state.clone();
    ssh_round(&mut a, "vm", &machine).await;
    assert_eq!(
        machine.files.lock().unwrap()["claude-code"],
        mine.as_bytes()
    );
    a.state = before;
    assert_eq!(ssh_round(&mut a, "vm", &machine).await, "In step.");
    let renewed = r#"{"claudeAiOauth":{"refreshToken":"rt-a2"}}"#;
    machine
        .files
        .lock()
        .unwrap()
        .insert("claude-code".into(), renewed.as_bytes().to_vec());
    let note = ssh_round(&mut a, "vm", &machine).await;
    assert_eq!(note, "In step.");
    assert_eq!(a.sign_in_text("claude-code").as_deref(), Some(renewed));
}

/// Claude Code keeps `.claude.json` in `CLAUDE_CONFIG_DIR` when that is set, else in the home
/// folder, never in `~/.claude`; the account script reads the same file on other machines.
#[test]
fn claude_codes_account_is_read_where_claude_code_keeps_it() {
    let home = tempfile::tempdir().expect("home");
    let h = home.path();
    let write = |path: PathBuf, account: &str| {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        std::fs::write(path, claude_profile(account, None)).expect("profile");
    };
    write(h.join(".claude.json"), "acct-home");
    write(h.join(".claude").join(".claude.json"), "acct-stray");
    let named = |files: &Files| {
        account_of(
            "claude-code",
            b"{}",
            files.profile().expect("read").as_deref(),
        )
    };
    assert_eq!(
        named(&Files::with_home(h, |_| None)),
        Some("acct-home ".into())
    );
    let work = h.join(".claude-work");
    let files = Files::with_home(h, |var| (var == "CLAUDE_CONFIG_DIR").then(|| work.clone()));
    assert_eq!(named(&files), None, "not the home folder's");
    write(work.join(".claude.json"), "acct-work");
    assert_eq!(named(&files), Some("acct-work ".into()));
}

/// A sign-in or a Codex `config.toml` that could not be read is not a missing one: it is never
/// taken as signed out, or as Codex keeping its sign-in in a file, here or on another machine.
#[test]
fn an_unreadable_sign_in_or_codex_config_is_not_a_missing_one() {
    let codex = tempfile::tempdir().expect("codex home");
    std::fs::create_dir(codex.path().join("config.toml")).expect("unreadable");
    assert_eq!(codex_uses_file(codex.path()), None, "unreadable config");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let host = Host::new(A);
        host.sign_in("opencode", SECRET);
        let dir = host.path("opencode").parent().expect("dir").to_owned();
        let mode = |mode| {
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).expect("mode");
        };
        mode(0o000);
        // Root reads it anyway: nothing to check then.
        let locked = std::fs::read(host.path("opencode")).is_err();
        let read = host.files.read("opencode");
        mode(0o755);
        assert!(!locked || read.is_err(), "unreadable sign-in: {read:?}");
        let home = tempfile::tempdir().expect("home");
        std::fs::create_dir_all(home.path().join(".codex").join("config.toml")).expect("dir");
        for script in [read_script("codex"), write_script("codex")] {
            assert_eq!(run_script(home.path(), &script, &["2"], b"{}").0, 5);
        }
    }
}

/// The state file of the previous version (machines hold only hashes) loads as it was.
#[test]
fn a_state_file_from_the_previous_version_loads_its_machines() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join(STATE_FILE);
    std::fs::write(
        &path,
        json!({"owner": USER, "enabled": true, "items": ["claude-code"], "private": "ab", "ssh": {"vm": {"claude-code": "h1"}}, "ssh_to": {"vm": "u@vm:"}, "wsl": {"Ubuntu": {"claude-code": "h2"}}}).to_string(),
    )
    .expect("old state");
    let state = load(&path);
    assert_eq!((state.owner.as_str(), state.private.as_str()), (USER, "ab"));
    assert_eq!(state.ssh["vm"]["claude-code"], "h1");
    assert_eq!(state.wsl["Ubuntu"]["claude-code"], "h2");
}

/// The account script reads Claude Code's `.claude.json` where Claude Code does: in
/// `CLAUDE_CONFIG_DIR` when set, else in the home folder, and prints only the account and
/// organization ids of its `oauthAccount`, each only when it is shaped like an id.
#[cfg(unix)]
#[test]
fn the_profile_script_names_only_claude_codes_account() {
    let home = tempfile::tempdir().expect("home");
    let (code, _) = run_script(home.path(), &profile_script("claude-code"), &[], b"");
    assert_eq!(code, 3, "no .claude.json");
    let account = "0b6c1f4e-9a7d-4c1e-8f2a-3d5e6f708192";
    let org = "5e2d8c7b-1a3f-4e6d-9b0c-7f8e9d0a1b2c";
    let run = |file: Value| {
        std::fs::write(
            home.path().join(".claude.json"),
            serde_json::to_string_pretty(&file).expect("json"),
        )
        .expect("profile");
        let (code, out) = run_script(home.path(), &profile_script("claude-code"), &[], b"");
        assert_eq!(code, 0);
        let profile = between_marks(&out).expect("marks").to_vec();
        assert!(!String::from_utf8_lossy(&profile).contains("secret"));
        account_of("claude-code", b"{}", Some(&profile))
    };
    // Another object's ids before `oauthAccount` are not its.
    let other = json!({"accountUuid": "ffffffff-0000-4000-8000-000000000000", "organizationUuid": "eeeeeeee-0000-4000-8000-000000000000"});
    let file = |oauth: Value| json!({"cache": other, "projects": {"/x": {"history": ["secret prompt"]}}, "oauthAccount": oauth});
    assert_eq!(
        run(file(
            json!({"accountUuid": account, "emailAddress": "secret@example.com", "organizationUuid": org})
        )),
        Some(format!("{account} {org}"))
    );
    assert_eq!(
        run(file(
            json!({"accountUuid": account, "organizationUuid": null})
        )),
        Some(format!("{account} "))
    );
    assert_eq!(run(file(json!({"accountUuid": "secret\"x"}))), None);
    // Braces and escaped quotes inside a string, before the organization, are not the object's end.
    assert_eq!(
        run(file(
            json!({"accountUuid": account, "displayName": "Dev {home} \"}\" \\", "organizationName": "Acme {Labs}", "organizationUuid": org})
        )),
        Some(format!("{account} {org}"))
    );
    // One it cannot read is not "none" (exit 3), so it is never taken as no account.
    std::fs::remove_file(home.path().join(".claude.json")).expect("remove");
    std::fs::create_dir(home.path().join(".claude.json")).expect("unreadable");
    let (code, _) = run_script(home.path(), &profile_script("claude-code"), &[], b"");
    assert_eq!(code, 5, "unreadable");
    assert!(read_answer(code, b"").is_err());
    for item in ["codex", "opencode", "antigravity"] {
        assert_eq!(
            run_script(home.path(), &profile_script(item), &[], b"").0,
            4,
            "{item}"
        );
    }
}

#[tokio::test]
async fn ssh_sync_never_signs_either_side_back_in_and_stops_at_an_offline_machine() {
    let mut a = Host::new(A);
    apply_settings(
        &mut a.state,
        None,
        Some(&[json!("codex"), json!("opencode")]),
    )
    .expect("items");
    let machine = FakeMachine::default();
    a.sign_in("codex", SECRET);
    ssh_round(&mut a, "vm", &machine).await;
    // Signed out there: left signed out.
    machine.files.lock().unwrap().remove("codex");
    let note = ssh_round(&mut a, "vm", &machine).await;
    assert!(note.contains("signed out there"), "{note}");
    assert!(!machine.files.lock().unwrap().contains_key("codex"));
    // Signed out here while the machine renews: neither side changes.
    machine
        .files
        .lock()
        .unwrap()
        .insert("codex".into(), RENEWED.as_bytes().to_vec());
    a.state
        .ssh
        .get_mut("vm")
        .expect("vm")
        .insert("codex".into(), digest(SECRET.as_bytes()));
    std::fs::remove_file(a.path("codex")).expect("sign out here");
    let note = ssh_round(&mut a, "vm", &machine).await;
    assert!(note.contains("signed out on this computer"), "{note}");
    assert_eq!(a.sign_in_text("codex"), None);
    // Offline: one attempt, then the rest of its round is skipped.
    let offline = FakeMachine {
        offline: true,
        ..FakeMachine::default()
    };
    a.sign_in("codex", SECRET);
    a.sign_in("opencode", SECRET);
    ssh_round(&mut a, "down", &offline).await;
    assert_eq!(offline.reads.load(std::sync::atomic::Ordering::Relaxed), 1);
}

#[test]
fn ssh_read_output_is_taken_between_its_marks() {
    let output = b"Welcome to the VM\n\x1eNOYCE-SIGN-IN\x1e{\"a\":1}\x1eNOYCE-END\x1ebye\n";
    assert_eq!(between_marks(output), Some(&b"{\"a\":1}"[..]));
    assert_eq!(between_marks(b"{\"a\":1}"), None);
    assert_eq!(between_marks(b"\x1eNOYCE-SIGN-IN\x1e{\"a\""), None);
}

/// Runs the SSH scripts with `sh` in a temp home (never the real one).
#[cfg(unix)]
fn run_script(home: &Path, script: &str, args: &[&str], stdin: &[u8]) -> (i32, Vec<u8>) {
    use std::io::Write as _;
    let mut child = std::process::Command::new("sh")
        .arg("-c")
        .arg(script)
        .arg("sh")
        .args(args)
        .env("HOME", home)
        .env_remove("CODEX_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("XDG_DATA_HOME")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("sh");
    // A script that exits without reading its input (exit 3, 4 or 5) may close the pipe first.
    if let Err(error) = child.stdin.take().expect("stdin").write_all(stdin) {
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe, "write");
    }
    let out = child.wait_with_output().expect("wait");
    (out.status.code().unwrap_or(-1), out.stdout)
}

/// A heavy user's `.claude.json` (megabytes of per-project history) is read well inside the SSH
/// timeout with the slowest tools around: BusyBox on Alpine, mawk on Debian and Ubuntu. Both took
/// time growing with the square of the file once it was one long line, which never answered in
/// time and left the remote work running.
#[cfg(unix)]
#[test]
fn the_profile_script_reads_a_large_claude_json_in_time() {
    use std::os::unix::process::CommandExt as _;
    let home = tempfile::tempdir().expect("home");
    let bin = tempfile::tempdir().expect("bin");
    let found = |name: &str| {
        ["/usr/bin", "/bin", "/usr/local/bin"]
            .iter()
            .map(|dir| Path::new(dir).join(name))
            .find(|path| path.is_file())
    };
    let link = |to: &Path, name: &str| {
        std::os::unix::fs::symlink(to, bin.path().join(name)).expect("link");
    };
    let busybox = found("busybox").filter(|busybox| {
        std::process::Command::new(busybox)
            .args(["awk", "BEGIN{}"])
            .status()
            .is_ok_and(|status| status.success())
    });
    // With neither, the tools here were never slow: the file is still read, and checked.
    if let Some(busybox) = busybox {
        for tool in ["awk", "sed", "tr", "grep", "head"] {
            link(&busybox, tool);
        }
    } else if let Some(mawk) = found("mawk") {
        link(&mawk, "awk");
    }
    let account = "0b6c1f4e-9a7d-4c1e-8f2a-3d5e6f708192";
    let org = "5e2d8c7b-1a3f-4e6d-9b0c-7f8e9d0a1b2c";
    // History strings with braces, escaped quotes and backslashes, and plain ones that change
    // nothing (BusyBox was as slow on those).
    let projects: serde_json::Map<String, Value> = (0..2000)
        .map(|i| {
            let history: Vec<Value> = (0..20)
                .map(|j| json!({"display": if j % 2 == 0 { format!("fix the {{bug}} in \"mod{i}\" \\ step {j} }}") } else { format!("plain prompt {j}") }}))
                .collect();
            (format!("/home/u/proj{i}"), json!({"history": history}))
        })
        .collect();
    let file = json!({"projects": projects, "oauthAccount": {"accountUuid": account, "displayName": "Acme {Labs}}", "organizationName": "A {b} \\", "organizationUuid": org}});
    let text = serde_json::to_string_pretty(&file).expect("json");
    assert!(text.len() > 3_000_000, "{}", text.len());
    std::fs::write(home.path().join(".claude.json"), text).expect("profile");
    let path = std::env::join_paths(std::iter::once(bin.path().to_owned()).chain(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()),
    ))
    .expect("PATH");
    let mut child = std::process::Command::new("sh")
        .args(["-c", &profile_script("claude-code")])
        .env("HOME", home.path())
        .env("PATH", path)
        .env_remove("CLAUDE_CONFIG_DIR")
        .stdout(std::process::Stdio::piped())
        .process_group(0)
        .spawn()
        .expect("sh");
    let started = std::time::Instant::now();
    let budget = std::time::Duration::from_secs(5);
    let finished = loop {
        if child.try_wait().expect("wait").is_some() {
            break true;
        }
        if started.elapsed() > budget {
            // The whole pipeline, not only `sh`: its process group (`--`, or `-PID` reads as a
            // signal).
            let _ = std::process::Command::new("kill")
                .args(["-s", "KILL", "--", &format!("-{}", child.id())])
                .status();
            let _ = child.wait();
            break false;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert!(
        finished,
        "reading a large .claude.json took over {budget:?}"
    );
    let out = child.wait_with_output().expect("output");
    assert_eq!(out.status.code(), Some(0));
    let profile = between_marks(&out.stdout).expect("marks");
    assert_eq!(
        account_of("claude-code", b"{}", Some(profile)),
        Some(format!("{account} {org}"))
    );
}

#[cfg(unix)]
#[test]
fn ssh_scripts_write_whole_files_keep_the_first_backup_and_read_between_marks() {
    let home = tempfile::tempdir().expect("home");
    let auth = home.path().join(".codex").join("auth.json");
    let backup = home.path().join(".codex").join("auth.json.noyce-backup");
    let write = |bytes: &[u8], size: usize| {
        run_script(
            home.path(),
            &write_script("codex"),
            &[&size.to_string()],
            bytes,
        )
        .0
    };
    assert_eq!(
        run_script(home.path(), &read_script("codex"), &[], b"").0,
        3
    );
    assert_eq!(write(SECRET.as_bytes(), SECRET.len()), 0);
    assert_eq!(std::fs::read(&auth).expect("auth"), SECRET.as_bytes());
    assert!(!backup.exists(), "nothing to back up yet");
    assert_eq!(write(RENEWED.as_bytes(), RENEWED.len()), 0);
    assert_eq!(write(b"{\"third\":3}", 11), 0);
    assert_eq!(std::fs::read(&backup).expect("backup"), SECRET.as_bytes());
    // Cut off on the way (fewer bytes than sent): the file is left as it was.
    assert_eq!(write(b"{\"cut", 40), 5);
    assert_eq!(std::fs::read(&auth).expect("auth"), b"{\"third\":3}");
    assert!(
        std::fs::read_dir(auth.parent().expect("dir"))
            .expect("dir")
            .all(|e| !e
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .contains("noyce-tmp"))
    );
    let (code, out) = run_script(home.path(), &read_script("codex"), &[], b"");
    assert_eq!(code, 0);
    assert_eq!(between_marks(&out), Some(&b"{\"third\":3}"[..]));
    if let Ok(meta) = std::fs::metadata(&auth) {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(meta.permissions().mode() & 0o077, 0, "owner only");
    }
    // Codex set to the keyring, and Antigravity: not a file there.
    std::fs::write(
        home.path().join(".codex").join("config.toml"),
        "cli_auth_credentials_store = \"keyring\"\n",
    )
    .expect("config");
    assert_eq!(
        run_script(home.path(), &read_script("codex"), &[], b"").0,
        4
    );
    assert_eq!(write(SECRET.as_bytes(), SECRET.len()), 4);
    assert_eq!(
        run_script(home.path(), &read_script("antigravity"), &[], b"").0,
        4
    );
    assert!(remote_file("claude-code").contains("Darwin ] && exit 4"));
}

#[test]
fn settings_refuse_unknown_agents_and_a_new_key_starts_clean() {
    let mut state = State {
        owner: USER.into(),
        ..State::default()
    };
    assert!(apply_settings(&mut state, None, Some(&[json!("aider")])).is_err());
    assert!(state.private.is_empty(), "off: no key yet");
    apply_settings(
        &mut state,
        Some(true),
        Some(&[json!("claude-code"), json!("opencode")]),
    )
    .expect("on");
    assert!(private_key(&state).is_some());
    assert_eq!(state.items.len(), 2);
}

#[test]
fn signing_out_keeps_sync_and_another_account_starts_over_with_a_new_key() {
    let mut state = State::default();
    apply_settings(&mut state, Some(true), Some(&[json!("codex")])).expect("on while signed out");
    state.ssh.entry("vm".into()).or_default();
    let key = state.private.clone();
    // The first sign-in adopts what was set up while signed out.
    adopt_owner(&mut state, USER);
    assert_eq!(
        (state.owner.as_str(), state.private.as_str()),
        (USER, key.as_str())
    );
    state.peers.insert(B.into(), "pin".into());
    state.published = true;
    // Signed out: nothing changes.
    let kept = state.clone();
    adopt_owner(&mut state, "");
    assert_eq!(state, kept);
    // Another account: choices stay, the key and approvals do not.
    adopt_owner(&mut state, "another-account");
    assert_eq!(state.owner, "another-account");
    assert!(state.enabled && state.items.contains("codex") && state.ssh.contains_key("vm"));
    assert!(state.peers.is_empty() && !state.published);
    assert!(private_key(&state).is_some() && state.private != key);
}

#[test]
fn approval_needs_the_whole_code_typed_from_that_hosts_own_screen() {
    let mut state = State {
        owner: USER.into(),
        host_id: A.into(),
        ..State::default()
    };
    let row = HostRow {
        id: B.into(),
        name: "dev-vm".into(),
        public_key: sealing::public_key_hex([2; 32]),
        items: vec!["codex".into()],
        since: "t1".into(),
    };
    // What the VM shows as its own code, from its own key.
    let on_the_vm = sealing::fingerprint(USER, B, &row.public_key);
    // The account lists another key under the VM's id: the code typed from the VM is refused.
    let swapped = HostRow {
        public_key: sealing::public_key_hex([7; 32]),
        ..row.clone()
    };
    let refused = approve(&mut state, std::slice::from_ref(&swapped), B, &on_the_vm)
        .expect_err("swapped key");
    assert!(refused.contains("does not match dev-vm"), "{refused}");
    // Nothing typed, part of it (its last 8 digits), or this machine itself: refused.
    let digits: String = on_the_vm.chars().filter(|c| *c != ' ').collect();
    for typed in ["", &digits[12..], &digits[..19]] {
        assert!(
            approve(&mut state, std::slice::from_ref(&row), B, typed).is_err(),
            "{typed}"
        );
    }
    assert!(approve(&mut state, std::slice::from_ref(&row), A, &on_the_vm).is_err());
    assert!(state.peers.is_empty());
    // Typed as shown, or pasted with dashes, no spaces or capitals: approved.
    let pasted = digits
        .to_ascii_uppercase()
        .as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("-");
    approve(&mut state, std::slice::from_ref(&row), B, &pasted).expect("approve");
    assert_eq!(state.peers[B], row.pin());
}

#[test]
fn hosts_are_listed_without_a_code_and_with_their_date_and_a_same_name_flag() {
    let state = State {
        owner: USER.into(),
        host_id: A.into(),
        ..State::default()
    };
    let host = |id: &str, name: &str, since: &str| HostRow {
        id: id.into(),
        name: name.into(),
        public_key: sealing::public_key_hex([3; 32]),
        items: vec!["codex".into()],
        since: since.into(),
    };
    let rows = host_rows(
        &state,
        &[
            host(B, "dev-vm", "2026-12-01"),
            host(C, "dev-vm", "2026-12-18"),
            host("dddddddddddddddddddddddddddddddd", "laptop", "t"),
        ],
    );
    // A code shown here would only repeat the key the account handed out.
    assert!(
        rows.iter()
            .all(|row| row.get("fingerprint").is_none() && row.get("code").is_none())
    );
    assert_eq!(rows[1]["since"], "2026-12-18");
    let flags: Vec<bool> = rows.iter().map(|row| row["same_name"] == true).collect();
    assert_eq!(flags, [true, true, false]);
}

/// Records every log event's fields, to check that no sign-in ever reaches the log.
struct Capture(Arc<StdMutex<String>>);

impl tracing::Subscriber for Capture {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        struct Fields<'a>(&'a mut String);
        impl tracing::field::Visit for Fields<'_> {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.push_str(&format!("{}={value:?} ", field.name()));
            }
        }
        if let Ok(mut log) = self.0.lock() {
            event.record(&mut Fields(&mut log));
        }
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[tokio::test]
async fn no_sign_in_reaches_the_log_on_success_or_failure() {
    let log = Arc::new(StdMutex::new(String::new()));
    let _guard = tracing::subscriber::set_default(Capture(Arc::clone(&log)));
    tracing::warn!(probe = "capture works");
    let cloud = FakeCloud::default();
    let (mut a, mut b) = (Host::new(A), Host::new(B));
    a.sign_in("codex", SECRET);
    a.round(&cloud).await.expect("a");
    b.round(&cloud).await.expect("b");
    a.approve(&cloud, B);
    b.approve(&cloud, A);
    a.round(&cloud).await.expect("push");
    // A tampered envelope, a half-written file and an SSH write all fail or pass quietly.
    if let Some(row) = cloud.items.lock().unwrap().get_mut("codex") {
        row.envelopes
            .get_mut(B)
            .expect("b")
            .ciphertext
            .replace_range(0..4, "ffff");
    }
    b.round(&cloud).await.expect("b");
    b.sign_in(
        "codex",
        "{\"tokens\":{\"refresh_token\":\"rt-do-not-leak-3\"",
    );
    b.round(&cloud).await.expect("b");
    ssh_round(&mut a, "vm", &FakeMachine::default()).await;
    let text = log.lock().expect("log").clone();
    assert!(text.contains("capture works"));
    assert!(!text.contains("rt-do-not-leak"), "{text}");
}

#[tokio::test]
async fn wiped_claude_credentials_are_never_synced_over_ssh_or_cloud() {
    let valid_claude = r#"{"claudeAiOauth":{"accessToken":"at-1","refreshToken":"rt-1","expiresAt":1800000000000}}"#;
    let wiped_claude = r#"{"mcpOAuth":{"srv":{}},"claudeAiOauth":{"accessToken":"","refreshToken":"","expiresAt":0,"subscriptionType":"max","scopes":["user:inference"]}}"#;

    // 1. Remote SSH machine wipes tokens after a failed refresh: local valid sign-in is kept.
    let mut a = Host::new(A);
    apply_settings(&mut a.state, None, Some(&[json!("claude-code")])).expect("items");
    a.sign_in("claude-code", valid_claude);
    let dir = a.path("claude-code").parent().expect("dir").to_owned();
    std::fs::write(dir.join(".claude.json"), claude_profile("acct-1", None)).expect("profile");
    let machine = FakeMachine::default();
    machine.profiles.lock().unwrap().insert(
        "claude-code".into(),
        claude_profile("acct-1", None).into_bytes(),
    );
    ssh_round(&mut a, "vm", &machine).await;
    assert_eq!(
        machine.files.lock().unwrap()["claude-code"],
        valid_claude.as_bytes()
    );

    machine
        .files
        .lock()
        .unwrap()
        .insert("claude-code".into(), wiped_claude.as_bytes().to_vec());
    let note = ssh_round(&mut a, "vm", &machine).await;
    assert!(note.contains("signed out there"), "{note}");
    assert_eq!(
        a.sign_in_text("claude-code").as_deref(),
        Some(valid_claude),
        "wiped remote Claude credentials must not overwrite local valid credentials"
    );

    // 2. Local machine wipes tokens: remote valid sign-in is kept untouched.
    machine
        .files
        .lock()
        .unwrap()
        .insert("claude-code".into(), valid_claude.as_bytes().to_vec());
    a.sign_in("claude-code", wiped_claude);
    let note = ssh_round(&mut a, "vm", &machine).await;
    assert!(note.contains("signed out on this computer"), "{note}");
    assert_eq!(
        machine.files.lock().unwrap()["claude-code"],
        valid_claude.as_bytes(),
        "wiped local Claude credentials must not overwrite remote valid credentials"
    );

    // 3. Defense-in-depth: Files::write refuses wiped Claude credentials (e.g. from an older peer).
    assert!(
        a.files
            .write("claude-code", wiped_claude.as_bytes())
            .is_err(),
        "Files::write must reject wiped Claude credentials"
    );
    assert!(
        a.files.write("claude-code", br#"{"mcpOAuth":{}}"#).is_err(),
        "Files::write must reject Claude credentials without claudeAiOauth"
    );
    assert!(
        a.files
            .write(
                "claude-code",
                br#"{"claudeAiOauth":{"accessToken":"at-only","expiresAt":1800000000000}}"#
            )
            .is_ok(),
        "Files::write must still accept a non-expired accessToken without refreshToken"
    );

    // 4. Cloud sync: wiped local Claude credentials are treated as signed out and never pushed.
    let cloud = FakeCloud::default();
    let (mut h1, mut h2) = (Host::new(A), Host::new(B));
    apply_settings(&mut h1.state, None, Some(&[json!("claude-code")])).expect("items");
    apply_settings(&mut h2.state, None, Some(&[json!("claude-code")])).expect("items");
    h1.sign_in("claude-code", valid_claude);
    h1.round(&cloud).await.expect("h1");
    h2.round(&cloud).await.expect("h2");
    h1.approve(&cloud, B);
    h2.approve(&cloud, A);
    h1.round(&cloud).await.expect("push valid");
    h2.round(&cloud).await.expect("pull valid");
    assert_eq!(
        h2.sign_in_text("claude-code").as_deref(),
        Some(valid_claude)
    );

    h1.sign_in("claude-code", wiped_claude);
    h1.round(&cloud).await.expect("h1 wiped");
    h2.round(&cloud).await.expect("h2 after h1 wiped");
    assert_eq!(
        h2.sign_in_text("claude-code").as_deref(),
        Some(valid_claude),
        "wiped Claude credentials must not be pushed through cloud sync"
    );
}
