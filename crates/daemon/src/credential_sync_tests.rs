use super::*;
use std::sync::Mutex as Shared;

const USER: &str = "6f1c0d6e-1111-4222-8333-944455556666";
const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const SECRET: &str = r#"{"tokens":{"refresh_token":"rt-do-not-leak-1"}}"#;
const RENEWED: &str = r#"{"tokens":{"refresh_token":"rt-do-not-leak-2"}}"#;

/// The account tables as PostgREST serves them to one user, with the same compare-and-swap.
#[derive(Default)]
struct FakeCloud {
    hosts: Shared<BTreeMap<String, HostRow>>,
    items: Shared<BTreeMap<String, ItemRow>>,
    serial: std::sync::atomic::AtomicU64,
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
        items.insert(row.item.clone(), row.clone());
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
                .map(|item| (*item, Some(home.path().join(item).join("auth.json"))))
                .collect(),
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
        std::fs::read_to_string(backup)
            .expect("backup")
            .contains("b-own")
    );
    // B renews (the agent rotated its refresh token): A takes it.
    b.sign_in("codex", RENEWED);
    b.round(&cloud).await.expect("b pushes");
    a.round(&cloud).await.expect("a pulls");
    assert_eq!(a.sign_in_text("codex").as_deref(), Some(RENEWED));
    assert_eq!(cloud.items.lock().unwrap()["codex"].version, 2);
    // State and status never hold the sign-in itself.
    let saved = serde_json::to_string(&a.state).expect("state");
    let shown = view(&a.state).to_string();
    for text in [saved, shown] {
        assert!(!text.contains("rt-do-not-leak"));
    }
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
fn every_agent_has_a_sign_in_file_and_a_bad_file_is_never_sent_or_written() {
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
    // Antigravity on the keyring (no file here): left alone.
    let fresh = Host::new(B);
    assert_eq!(
        fresh.files.write("antigravity", SECRET.as_bytes()),
        Err(KEYRING_NOTE)
    );
    assert!(fresh.files.write("opencode", SECRET.as_bytes()).is_ok());
    let current = Files::current();
    for item in ITEMS {
        let path = current.0[item].as_ref();
        if cfg!(target_os = "macos") && item == "claude-code" {
            assert!(path.is_none(), "Keychain: not read");
        } else {
            assert!(path.is_some(), "{item}");
        }
    }
}

/// An SSH machine's files, as the read and write scripts would leave them.
#[derive(Default)]
struct FakeMachine {
    files: Shared<BTreeMap<String, Vec<u8>>>,
    backups: Shared<BTreeMap<String, Vec<u8>>>,
}

impl Machine for FakeMachine {
    async fn read(&self, item: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.files.lock().unwrap().get(item).cloned())
    }
    async fn write(&self, item: &str, bytes: &[u8]) -> Result<(), String> {
        if let Some(old) = self
            .files
            .lock()
            .unwrap()
            .insert(item.into(), bytes.to_vec())
        {
            self.backups.lock().unwrap().insert(item.into(), old);
        }
        Ok(())
    }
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
    a.sign_in("codex", SECRET);
    assert_eq!(
        machine_round(&mut a.state, &a.files, "vm", &machine).await,
        "In step."
    );
    assert_eq!(machine.files.lock().unwrap()["codex"], SECRET.as_bytes());
    assert_eq!(machine.backups.lock().unwrap()["codex"], b"{\"old\":1}");
    // The agent on the machine renewed: this computer takes it (and sends it to its hosts).
    machine
        .files
        .lock()
        .unwrap()
        .insert("codex".into(), RENEWED.as_bytes().to_vec());
    machine_round(&mut a.state, &a.files, "vm", &machine).await;
    assert_eq!(a.sign_in_text("codex").as_deref(), Some(RENEWED));
    // Renewed here: written there.
    a.sign_in("codex", SECRET);
    machine_round(&mut a.state, &a.files, "vm", &machine).await;
    assert_eq!(machine.files.lock().unwrap()["codex"], SECRET.as_bytes());
}

#[test]
fn ssh_scripts_take_the_sign_in_on_stdin_and_back_up_first() {
    for item in ITEMS {
        let write = write_script(item);
        assert!(write.contains("cp -p \"$f\" \"$f.noyce-backup\""));
        assert!(write.contains("umask 077"));
        assert!(write.find("cp -p").expect("backup") < write.find("mv -f").expect("move"));
        assert!(read_script(item).contains("exec cat \"$f\""));
    }
    assert!(write_script("antigravity").contains("[ -f \"$f\" ] || exit 3"));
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
    machine_round(&mut a.state, &a.files, "vm", &FakeMachine::default()).await;
    let text = log.lock().expect("log").clone();
    assert!(text.contains("capture works"));
    assert!(!text.contains("rt-do-not-leak"), "{text}");
}
