//! Exact limits of the agents signed in on SSH machines, for providers whose exact limits are on.
//!
//! Once a minute each saved machine is asked over the person's own `ssh`. For Claude Code and
//! Codex it prints the short-lived access token and account ids, never the refresh token, and
//! this computer asks the provider; Antigravity's own `agy` reads its usage there. Nothing is
//! written on the machine and the token is only held for the request.

use crate::accounts::{Identity, note_ssh};
use crate::ssh::SshTarget;
use noyce_core::QuotaSnapshot;
use noyce_store::{Database, SourceCheckpoint};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// Under [`noyce_core::quota::STALE_AFTER`], so a reading is current until the next one.
const EVERY: Duration = Duration::from_secs(60);
/// How long a machine that did not answer is left alone.
const OFFLINE_RETRY: Duration = Duration::from_secs(5 * 60);
const TIMEOUT: Duration = Duration::from_secs(50);
/// `(limits source, quota provider)`.
const PROVIDERS: [(&str, &str); 3] = [
    ("claude", "claude-code"),
    ("codex", "codex"),
    ("antigravity", "antigravity"),
];

/// Where a machine's readings come from: its address as its chats' `ssh://` folders spell it.
fn origin(target: &SshTarget) -> String {
    format!("ssh:{}", crate::ssh::label(target))
}

/// `v <key>`: the quoted string value of a key in `$o`, else `null`.
const VALUE: &str = r#"v() { r=$(printf '%s' "$o" | grep -o "\"$1\"[[:space:]]*:[[:space:]]*\"[^\"]*\"" | head -n 1 | sed 's/^[^:]*:[[:space:]]*//'); printf '%s' "${r:-null}"; }"#;

/// Prints what one provider needs. Exit 3: not signed in (or not installed) there.
fn section(source: &str) -> String {
    match source {
        "claude" => format!(
            r#"{file}
[ -f "$f" ] || exit 3
{VALUE}
o=$(tr -d '\r\n' < "$f" | grep -o '"claudeAiOauth"[[:space:]]*:[[:space:]]*{{[^}}]*}}' | head -n 1)
[ -n "$o" ] || exit 3
x=$(printf '%s' "$o" | sed -n 's/.*"expiresAt"[[:space:]]*:[[:space:]]*\([0-9][0-9]*\).*/\1/p')
printf '{{"accessToken":%s,"expiresAt":%s}}' "$(v accessToken)" "${{x:-0}}""#,
            file = crate::credential_sync::remote_file("claude-code"),
        ),
        "claude-profile" => crate::credential_sync::profile_script("claude-code"),
        "codex" => format!(
            r#"{file}
[ -f "$f" ] || exit 3
{VALUE}
o=$(tr -d '\r\n' < "$f")
printf '{{"tokens":{{"access_token":%s,"account_id":%s,"id_token":%s}}}}' "$(v access_token)" "$(v account_id)" "$(v id_token)""#,
            file = crate::credential_sync::remote_file("codex"),
        ),
        // First line: the newest logged sign-in. Then the usage text. agy before 1.5.7 would
        // take `/usage` for a prompt, so it is never sent there. From 1.6.4 every reading writes over
        // one log (`agy_usage::reading_log`) instead of leaving a new one each minute.
        _ => format!(
            r#"{find}
p=$(noyce_find agy); [ -n "$p" ] || exit 3
PATH="${{p%/*}}:$PATH"
t=; command -v timeout >/dev/null 2>&1 && t="timeout 20"
d=$(mktemp -d) && cd "$d" || exit 5
g="${{GEMINI_HOME:-$HOME/.gemini}}/antigravity-cli/log"
v=$($t "$p" --version </dev/null 2>/dev/null)
since() {{ printf '%s\n' "$v" | awk -F. -v a="$1" -v b="$2" -v c="$3" 'NF==3 && /^[0-9.]+$/ && ($1>a || ($1==a && ($2>b || ($2==b && $3>=c)))) {{ok=1}} END {{exit !ok}}'; }}
l=; since 1 6 4 && l=1
since 1 5 7 && u=$($t "$p" ${{l:+--log-file "$g/cli-noyce.log"}} --output-format text -p=/usage </dev/null 2>/dev/null)
c=$?
cd / && rm -rf "$d"
[ "$c" = 0 ] || exit 4
e=
if cd "$g" 2>/dev/null; then
  for l in $(ls -r | grep '^cli-.*\.log$' | head -n 5); do
    e=$(grep -o 'applyAuthResult: email=[^, ]*' "$l" | tail -n 1)
    [ -n "$e" ] && break
  done
fi
printf '%s\n%s\n' "$e" "$u""#,
            find = noyce_core::agent_cli::unix_find_function(),
        ),
    }
}

/// Every section in one connection, each in its own subshell between marks with its exit code.
fn script(sections: &[&str]) -> String {
    sections
        .iter()
        .map(|name| {
            format!(
                "printf '\\036NOYCE-LIMITS {name}\\036'\n(\n{}\n)\nprintf '\\036NOYCE-EXIT %s\\036' $?\n",
                section(name)
            )
        })
        .collect()
}

/// A section's exit code and output; `None` when it is not in `stdout`.
fn answer<'a>(stdout: &'a str, name: &str) -> Option<(i32, &'a str)> {
    let (_, rest) = stdout.split_once(&format!("\x1eNOYCE-LIMITS {name}\x1e"))?;
    let (body, rest) = rest.split_once("\x1eNOYCE-EXIT ")?;
    Some((rest.split('\x1e').next()?.parse().ok()?, body))
}

/// One provider on one machine.
enum Reading {
    Rows(Vec<QuotaSnapshot>),
    /// Nobody is signed in there (any more).
    SignedOut,
    /// No answer this time; the last reading stays and ages.
    Failed(String),
}

/// Whose sign-in answered, also when its limits could not be read: a reading of the same account
/// from elsewhere then stands for both. `None` when nobody is signed in there. `own_token` is this
/// computer's Claude token: a copy of its sign-in names no account until Claude has run there.
fn signed_in(source: &str, stdout: &str, own_token: Option<&str>) -> Option<Identity> {
    let (0, body) = answer(stdout, source)? else {
        return None;
    };
    Some(match source {
        "claude" => {
            let profile = answer(stdout, "claude-profile")
                .and_then(|(_, body)| crate::credential_sync::between_marks(body.as_bytes()));
            let id = crate::credential_sync::account_of("claude-code", b"", profile);
            let there = serde_json::from_str::<Value>(body).unwrap_or_default();
            let token = there["accessToken"].as_str().filter(|it| !it.is_empty());
            if id.is_none() && token.is_some() && token == own_token {
                crate::accounts::identity_here("claude-code")
            } else {
                Identity { id, email: None }
            }
        }
        "codex" => crate::accounts::codex_identity(body.as_bytes()),
        _ => Identity {
            id: None,
            email: crate::agy_usage::logged_email(body.lines().next().unwrap_or_default()),
        },
    })
}

async fn read(client: &reqwest::Client, source: &str, stdout: &str) -> Reading {
    let (body, code) = match answer(stdout, source) {
        Some((code, body)) => (body, code),
        None => return Reading::Failed("no answer".to_owned()),
    };
    match code {
        0 => {}
        3 => return Reading::SignedOut,
        code => return Reading::Failed(format!("not readable there ({code})")),
    }
    let json = || serde_json::from_str::<Value>(body).unwrap_or_default();
    let rows = match source {
        "claude" => {
            let now_ms = chrono::Utc::now().timestamp_millis();
            let token = match crate::vendor_limits::claude_token_of(&json(), now_ms) {
                Ok(token) => token,
                // Lapsed until Claude runs there again: Noyce does not renew it from here.
                Err(reason) => return Reading::Failed(reason),
            };
            crate::vendor_limits::fetch_claude_with(client, Ok(token)).await
        }
        "codex" => {
            let auth = json();
            let Ok(credentials) = crate::vendor_limits::codex_credentials_of(&auth) else {
                return Reading::SignedOut;
            };
            crate::vendor_limits::fetch_codex_with(client, credentials).await
        }
        _ => {
            let usage = body.split_once('\n').map_or(body, |(_, usage)| usage);
            let rows = noyce_adapters::antigravity::parse_cli_usage(usage, chrono::Utc::now());
            if rows.is_empty() {
                Err("no usage windows".to_owned())
            } else {
                Ok(rows)
            }
        }
    };
    match rows {
        Ok(rows) => Reading::Rows(rows),
        Err(reason) if crate::vendor_limits::classify_auth_error(&reason).is_some() => {
            Reading::SignedOut
        }
        Err(reason) => Reading::Failed(reason),
    }
}

/// `None` when the machine could not be reached.
async fn read_machine(
    client: &reqwest::Client,
    target: &SshTarget,
    on: &[(&'static str, &'static str)],
) -> Option<Vec<(&'static str, Reading)>> {
    let mut sections = Vec::new();
    for (source, _) in on {
        sections.push(*source);
        if *source == "claude" {
            sections.push("claude-profile");
        }
    }
    let ran = match crate::ssh_remote::run_raw(target, &script(&sections), &[], None, TIMEOUT).await
    {
        Ok(ran) => ran,
        Err(error) => {
            tracing::debug!(
                "limits on an SSH machine skipped: {}",
                error.reply()["message"]
            );
            return None;
        }
    };
    let stdout = String::from_utf8_lossy(&ran.stdout);
    let own_token = crate::vendor_limits::claude_token_here();
    let mut readings = Vec::new();
    for (source, provider) in on {
        if let Some(who) = signed_in(source, &stdout, own_token.as_deref()) {
            note_ssh(provider, &origin(target), &who);
        }
        readings.push((*provider, read(client, source, &stdout).await));
    }
    Some(readings)
}

/// Asks every saved machine that is due at once, and stores what each answered.
async fn round(
    db: &Arc<Mutex<Database>>,
    on: &[(&'static str, &'static str)],
    offline: &mut HashMap<String, Instant>,
) {
    let targets = {
        let db = db.lock().await;
        let targets = crate::ssh::load_targets(&db);
        // Readings of a removed machine, or of a provider whose limits were turned off, go.
        for q in db.get_quota_snapshots_everywhere().unwrap_or_default() {
            if q.origin.starts_with("ssh:")
                && !(on.iter().any(|(_, provider)| *provider == q.provider)
                    && targets.iter().any(|target| origin(target) == q.origin))
            {
                let _ = db.clear_quota_snapshots(&q.provider, Some(&q.origin));
            }
        }
        targets
    };
    if on.is_empty() || targets.is_empty() {
        return;
    }
    let Ok(client) = crate::vendor_limits::https_client() else {
        return;
    };
    offline.retain(|_, since| since.elapsed() < OFFLINE_RETRY);
    let mut seen = std::collections::HashSet::new();
    let mut running = tokio::task::JoinSet::new();
    for target in targets {
        let origin = origin(&target);
        if offline.contains_key(&origin) || !seen.insert(origin.clone()) {
            continue;
        }
        let (client, on) = (client.clone(), on.to_vec());
        running.spawn(async move { (origin, read_machine(&client, &target, &on).await) });
    }
    while let Some(done) = running.join_next().await {
        match done {
            Ok((origin, Some(readings))) => store(db, &origin, readings).await,
            Ok((origin, None)) => {
                offline.insert(origin, Instant::now());
            }
            Err(_) => {}
        }
    }
}

async fn store(db: &Arc<Mutex<Database>>, origin: &str, readings: Vec<(&'static str, Reading)>) {
    for (provider, reading) in readings {
        match reading {
            Reading::Rows(mut rows) => {
                for row in &mut rows {
                    row.origin = origin.to_owned();
                }
                let now = chrono::Utc::now();
                let checkpoint = SourceCheckpoint {
                    file_path: format!("vendor:{provider}:{origin}"),
                    last_read_offset: 0,
                    file_size: 0,
                    fingerprint: now.to_rfc3339(),
                    last_ingested_at: now,
                };
                let stored = db
                    .lock()
                    .await
                    .commit_batch(&[], &[], &[], &[], &rows, &checkpoint);
                if stored.is_err() {
                    tracing::warn!("{provider} limits of an SSH machine could not be stored");
                }
            }
            Reading::SignedOut => {
                let _ = db
                    .lock()
                    .await
                    .clear_quota_snapshots(provider, Some(origin));
            }
            Reading::Failed(reason) => {
                tracing::debug!("{provider} limits on an SSH machine skipped: {reason}");
            }
        }
    }
    crate::changes::notify(&["limits"], Vec::new());
}

/// Reads limits on SSH machines for as long as the daemon runs.
pub(crate) async fn run(db: Arc<Mutex<Database>>) {
    let mut ticker = tokio::time::interval(EVERY);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut offline = HashMap::new();
    loop {
        ticker.tick().await;
        let on: Vec<_> = PROVIDERS
            .into_iter()
            .filter(|(source, _)| crate::vendor_limits::enabled(source))
            .collect();
        round(&db, &on, &mut offline).await;
    }
}

#[cfg(test)]
mod account_tests {
    use super::*;

    /// A machine signed in to this computer's account had a second, stale card for as long as its
    /// own limits request failed.
    #[test]
    fn the_account_is_known_without_a_reading() {
        let part = |name: &str, code: i32, body: &str| {
            format!("\x1eNOYCE-LIMITS {name}\x1e{body}\x1eNOYCE-EXIT {code}\x1e")
        };
        let token = |it: &str| format!(r#"{{"accessToken":"{it}","expiresAt":1}}"#);
        let profile = "\x1eNOYCE-SIGN-IN\x1e{\"oauthAccount\":{\"accountUuid\":\"a\",\"organizationUuid\":\"o\"}}\x1eNOYCE-END\x1e";
        let out = part("claude", 0, &token("lapsed")) + &part("claude-profile", 0, profile);
        let who = signed_in("claude", &out, None).expect("signed in");
        assert_eq!(who.id.as_deref(), Some("a o"));
        // Without a name there it is nobody's until the token says it is this computer's own.
        let out = part("claude", 0, &token("other")) + &part("claude-profile", 3, "");
        let who = signed_in("claude", &out, Some("mine")).expect("signed in");
        assert_eq!(who, Identity::default());
        assert!(signed_in("claude", &part("claude", 3, ""), None).is_none());
        let agy = part(
            "antigravity",
            0,
            "applyAuthResult: email=dev@x.com\nno windows",
        );
        let who = signed_in("antigravity", &agy, None).expect("signed in");
        assert_eq!(who.email.as_deref(), Some("dev@x.com"));
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;

    /// Runs the script as `sh` on a made-up machine whose home is `home`. Its `uname` is `echo`,
    /// so it is not a Mac, where Claude Code's sign-in is in a keychain and never read.
    fn on_machine(home: &std::path::Path, sections: &[&str]) -> String {
        let _ = std::os::unix::fs::symlink("/bin/echo", home.join("uname"));
        let output = std::process::Command::new("sh")
            .args(["-c", &script(sections)])
            .env_clear()
            .env("HOME", home)
            .env("PATH", format!("{}:/usr/bin:/bin", home.display()))
            .output()
            .expect("sh");
        String::from_utf8(output.stdout).expect("text")
    }

    #[test]
    fn a_machine_sends_access_tokens_and_ids_but_never_a_refresh_token() {
        let home = tempfile::tempdir().expect("home");
        std::fs::create_dir_all(home.path().join(".claude")).expect("dir");
        std::fs::create_dir_all(home.path().join(".codex")).expect("dir");
        std::fs::write(
            home.path().join(".claude/.credentials.json"),
            r#"{"mcpOAuth":{"x":{"accessToken":"WRONG"}},
"claudeAiOauth": {"accessToken": "claude-token", "refreshToken":"REFRESH", "expiresAt": 4102444800000,"scopes":["a"]}}"#,
        )
        .expect("claude");
        std::fs::write(
            home.path().join(".claude.json"),
            r#"{"oauthAccount":{"accountUuid":"ab-1","organizationUuid":"cd-2"}}"#,
        )
        .expect("profile");
        std::fs::write(
            home.path().join(".codex/auth.json"),
            r#"{"tokens":{"id_token":"e30.e30.s","access_token":"codex-token","refresh_token":"REFRESH","oauth_provenance":{"a":1},"account_id":"acct"}}"#,
        )
        .expect("codex");
        let out = on_machine(home.path(), &["claude", "claude-profile", "codex"]);
        assert!(!out.contains("REFRESH") && !out.contains("WRONG"), "{out}");
        let json = |name: &str| {
            let (code, body) = answer(&out, name).expect("section");
            assert_eq!(code, 0);
            serde_json::from_str::<Value>(body).expect("json")
        };
        assert_eq!(
            crate::vendor_limits::claude_token_of(&json("claude"), 1).as_deref(),
            Ok("claude-token")
        );
        assert_eq!(
            crate::vendor_limits::codex_credentials_of(&json("codex")),
            Ok(("codex-token".to_owned(), "acct".to_owned()))
        );
        let (_, profile) = answer(&out, "claude-profile").expect("profile");
        assert_eq!(
            crate::credential_sync::account_of(
                "claude-code",
                b"",
                crate::credential_sync::between_marks(profile.as_bytes())
            )
            .as_deref(),
            Some("ab-1 cd-2")
        );
    }

    #[test]
    fn a_machine_nobody_signed_in_on_says_so() {
        let home = tempfile::tempdir().expect("home");
        let out = on_machine(home.path(), &["claude", "codex", "antigravity"]);
        for name in ["claude", "codex", "antigravity"] {
            assert_eq!(answer(&out, name).map(|(code, _)| code), Some(3), "{name}");
        }
    }

    #[test]
    fn antigravity_reads_usage_there_and_an_old_one_is_never_asked() {
        let home = tempfile::tempdir().expect("home");
        let logs = home.path().join(".gemini/antigravity-cli/log");
        std::fs::create_dir_all(&logs).expect("logs");
        std::fs::write(
            logs.join("cli-20261222_080000.log"),
            "x applyAuthResult: email=dev@x.com, authMethod=consumer\n",
        )
        .expect("log");
        let agy = home.path().join("agy");
        let install = |version: &str| {
            // From a child process: a script this process wrote can be "Text file busy" when
            // another test thread starts a program at the same time.
            let script = format!(
                "#!/bin/sh\ncase $1 in --version) echo {version};; *) echo \"$@\" >> \"$HOME/asked\"; printf 'Gemini Models\\tWeekly Limit Remaining\\t63%%\\t2099-12-27T01:35:00Z\\n';; esac\n"
            );
            let status = std::process::Command::new("sh")
                .args(["-c", r#"printf '%s' "$2" > "$1" && chmod 755 "$1""#, "sh"])
                .arg(&agy)
                .arg(script)
                .status()
                .expect("sh");
            assert!(status.success());
        };
        install("1.5.6");
        let out = on_machine(home.path(), &["antigravity"]);
        assert_eq!(answer(&out, "antigravity").map(|(code, _)| code), Some(4));
        assert!(!home.path().join("asked").exists());
        install("1.5.10");
        let out = on_machine(home.path(), &["antigravity"]);
        let (code, body) = answer(&out, "antigravity").expect("section");
        let (email, usage) = body.split_once('\n').expect("lines");
        assert_eq!(code, 0);
        assert_eq!(
            crate::agy_usage::logged_email(email).as_deref(),
            Some("dev@x.com")
        );
        let rows = noyce_adapters::antigravity::parse_cli_usage(usage, chrono::Utc::now());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].used_pct, 37.0);
        // One that can name its log writes every reading to the same file.
        let asked = || std::fs::read_to_string(home.path().join("asked")).expect("asked");
        assert!(!asked().contains("--log-file"));
        install("1.6.4");
        let out = on_machine(home.path(), &["antigravity"]);
        assert_eq!(answer(&out, "antigravity").map(|(code, _)| code), Some(0));
        let log = logs.join("cli-noyce.log");
        assert!(asked().contains(&format!("--log-file {} --output-format", log.display())));
    }

    #[tokio::test]
    async fn readings_of_a_removed_machine_or_signed_out_agent_go() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let row = QuotaSnapshot {
            provider: "codex".into(),
            limit_id: "codex".into(),
            window: noyce_core::QuotaWindow::Weekly,
            used_pct: 100.0,
            resets_at: Some(chrono::Utc::now() + chrono::Duration::days(1)),
            plan: None,
            basis: noyce_core::TrustLevel::Api,
            observed_at: chrono::Utc::now(),
            origin: String::new(),
        };
        let origins = async || -> Vec<String> {
            db.lock()
                .await
                .get_quota_snapshots_everywhere()
                .expect("rows")
                .into_iter()
                .map(|q| q.origin)
                .collect()
        };
        let read = || vec![("codex", Reading::Rows(vec![row.clone()]))];
        store(&db, "ssh:dev@box", read()).await;
        assert_eq!(origins().await, ["ssh:dev@box"]);
        assert!(
            db.lock()
                .await
                .get_latest_quota_snapshots()
                .expect("rows")
                .is_empty(),
            "a machine's limits never steer work on this computer"
        );
        store(&db, "ssh:dev@box", vec![("codex", Reading::SignedOut)]).await;
        assert!(origins().await.is_empty());
        store(&db, "ssh:dev@box", read()).await;
        round(&db, &[("codex", "codex")], &mut HashMap::new()).await;
        assert!(origins().await.is_empty(), "no saved machine has it");
    }
}
