//! The calendars and mailboxes the person connected. Addresses and names are kept in the
//! database; the password, or a private calendar link, only in the system's secret store.

use super::{calendar, mail};
use crate::automation::store;
#[cfg(not(test))]
use crate::profiles::{delete_profile_secret, load_profile_secret, save_profile_secret};
use noyce_core::jake::servers_of;
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::{Database, Error};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;
#[cfg(test)]
use test_vault::{delete_profile_secret, load_profile_secret, save_profile_secret};
use tokio::sync::Mutex;

const KEY: &str = "jake_accounts";
const MOST: usize = 10;

/// One calendar of an account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Calendar {
    pub(super) name: String,
    /// Empty for a calendar link, whose address is a secret.
    pub(super) url: String,
    pub(super) writable: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Account {
    pub(super) id: String,
    /// Its mail address, or the name of a calendar link.
    pub(super) user: String,
    /// The person's name on mail they send.
    pub(super) name: String,
    /// `host` or `host:port`.
    pub(super) imap: String,
    pub(super) smtp: String,
    pub(super) caldav: String,
    /// Host of a calendar link.
    pub(super) link: String,
    /// Tells one link from another without saying it.
    pub(super) mark: String,
    pub(super) calendars: Vec<Calendar>,
    /// Another one each time a password is saved, so Jake's other machines hear of it.
    pub(super) saved: String,
}

pub(super) fn all(db: &Database) -> Result<Vec<Account>, Error> {
    let kept = db.conn_query_pref(KEY)?;
    Ok(kept
        .and_then(|it| serde_json::from_str(&it).ok())
        .unwrap_or_default())
}

fn save(db: &Database, accounts: &[Account]) -> Result<(), Error> {
    db.conn_execute_pref(KEY, &serde_json::to_string(accounts)?)
}

/// What the settings show of them.
pub(super) fn shown(db: &Database) -> Result<Vec<Value>, Error> {
    let one = |it: Account| {
        let names: Vec<&str> = it.calendars.iter().map(|it| it.name.as_str()).collect();
        serde_json::json!({
            "id": it.id, "name": it.user, "mail": !it.imap.is_empty(), "calendars": names,
            "read_only": it.calendars.iter().all(|it| !it.writable),
        })
    };
    Ok(all(db)?.into_iter().map(one).collect())
}

/// Every server an account talks to.
pub(crate) fn hosts(db: &Database) -> Vec<String> {
    let mut hosts = Vec::new();
    for it in all(db).unwrap_or_default() {
        let calendars = it.calendars.iter().map(|it| it.url.as_str());
        let places = [it.imap.as_str(), &it.smtp, &it.caldav, &it.link];
        for place in places.into_iter().chain(calendars) {
            let host = host_of(place);
            if !host.is_empty() && !hosts.contains(&host) {
                hosts.push(host);
            }
        }
    }
    hosts
}

fn host_of(place: &str) -> String {
    let rest = place.split_once("://").map_or(place, |it| it.1);
    let host = rest.split(['/', '?']).next().unwrap_or_default();
    host.rsplit('@').next().unwrap_or_default().to_owned()
}

/// A short name for something, always the same.
pub(super) fn print(what: &str) -> String {
    use sha2::Digest as _;
    crate::remote_trust::hex(&sha2::Sha256::digest(what.as_bytes()))
}

pub(super) fn new_id() -> String {
    let mut bytes = [0_u8; 8];
    let _ = getrandom::fill(&mut bytes);
    crate::remote_trust::hex(&bytes)
}

fn secret_key(id: &str) -> String {
    format!("jake-{id}")
}

/// Runs something with the system's secret store, which may be slow to open.
async fn vault<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|error| error.to_string())?
}

/// The password of an account, or its private link.
pub(super) async fn secret(id: &str) -> Result<String, String> {
    kept_secret(id).await?.ok_or_else(|| {
        "The password is not saved any more. Connect it again in Settings > Jake.".to_owned()
    })
}

async fn kept_secret(id: &str) -> Result<Option<String>, String> {
    let key = secret_key(id);
    vault(move || load_profile_secret(DEFAULT_PROFILE_ID, &key)).await
}

/// Deletes every password. The accounts stay, and each says that it has to be connected again.
pub(super) async fn forget_passwords(db: &Arc<Mutex<Database>>) -> Result<(), String> {
    for it in store(db, all).await? {
        forget(&it.id).await?;
    }
    Ok(())
}

/// Deletes the password of an account.
pub(super) async fn forget(id: &str) -> Result<(), String> {
    let key = secret_key(id);
    vault(move || delete_profile_secret(DEFAULT_PROFILE_ID, &key)).await
}

/// Connects an account after trying it. The same one again is replaced.
pub(super) async fn add(db: &Arc<Mutex<Database>>, request: &Value) -> Result<(), String> {
    let word = |key: &str| {
        let it = request[key].as_str().unwrap_or_default().trim();
        it.to_owned()
    };
    let link = word("link");
    let (account, secret) = if link.is_empty() {
        with_password(&word).await?
    } else {
        with_link(&link, &word("name")).await?
    };
    let accounts = store(db, all).await?;
    let same = |it: &&Account| match account.mark.is_empty() {
        true => it.mark.is_empty() && it.user.eq_ignore_ascii_case(&account.user),
        false => it.mark == account.mark,
    };
    let old = accounts.iter().find(same);
    if old.is_none() && accounts.len() >= MOST {
        return Err(format!("Jake looks after up to {MOST} accounts."));
    }
    // A password never meets a server it was not given for: other servers are another account, and
    // what waits for a yes does not go there.
    let servers = |it: &Account| (it.imap.clone(), it.smtp.clone(), it.caldav.clone());
    let kept = old.filter(|it| servers(it) == servers(&account));
    let id = kept.map_or_else(new_id, |it| it.id.clone());
    let replaced = old.map(|it| it.id.clone()).filter(|it| *it != id);
    let (key, new) = (secret_key(&id), id.clone());
    vault(move || save_profile_secret(DEFAULT_PROFILE_ID, &key, &secret)).await?;
    let old = replaced.clone();
    let done = store(db, move |db| {
        let mut accounts = all(db)?;
        accounts.retain(|it| it.id != id && old.as_ref() != Some(&it.id));
        accounts.push(Account {
            id,
            saved: new_id(),
            ..account
        });
        save(db, &accounts)
    })
    .await;
    // What no account uses is not kept.
    let unused = if done.is_ok() {
        replaced
    } else {
        kept.is_none().then_some(new)
    };
    if let Some(id) = unused {
        forget(&id).await?;
    }
    done
}

/// The accounts with the passwords that are here, for another machine of Jake's.
pub(super) async fn carry(db: &Arc<Mutex<Database>>) -> Result<Value, String> {
    let accounts = store(db, all).await?;
    let mut secrets = serde_json::Map::new();
    for it in &accounts {
        if let Some(secret) = kept_secret(&it.id).await? {
            secrets.insert(it.id.clone(), secret.into());
        }
    }
    Ok(serde_json::json!({"accounts": accounts, "secrets": secrets}))
}

/// Takes the accounts of another machine in place of those here.
pub(super) async fn settle(db: &Arc<Mutex<Database>>, carried: Value) -> Result<(), String> {
    let accounts: Vec<Account> =
        serde_json::from_value(carried["accounts"].clone()).map_err(|error| error.to_string())?;
    let before = store(db, all).await?;
    for it in &accounts {
        let Some(secret) = carried["secrets"][&it.id].as_str() else {
            continue;
        };
        let (key, secret) = (secret_key(&it.id), secret.to_owned());
        vault(move || save_profile_secret(DEFAULT_PROFILE_ID, &key, &secret)).await?;
    }
    let gone = before
        .into_iter()
        .filter(|old| accounts.iter().all(|it| it.id != old.id));
    let gone: Vec<String> = gone.map(|it| it.id).collect();
    store(db, move |db| save(db, &accounts)).await?;
    for id in gone {
        forget(&id).await?;
    }
    Ok(())
}

async fn with_link(link: &str, name: &str) -> Result<(Account, String), String> {
    let link = match link.strip_prefix("webcal://") {
        Some(rest) => format!("https://{rest}"),
        None => link.to_owned(),
    };
    let text = calendar::read_link(&link).await?;
    let host = host_of(&link);
    let own = text.lines().find_map(|it| it.strip_prefix("X-WR-CALNAME:"));
    let own = own.map(str::trim).filter(|it| !it.is_empty());
    let name = if name.is_empty() {
        own.unwrap_or(&host)
    } else {
        name
    };
    let account = Account {
        user: name.to_owned(),
        calendars: vec![Calendar {
            name: name.to_owned(),
            url: String::new(),
            writable: false,
        }],
        mark: print(&link),
        link: host.clone(),
        ..Account::default()
    };
    Ok((account, link))
}

async fn with_password(word: &impl Fn(&str) -> String) -> Result<(Account, String), String> {
    let (user, password) = (word("user"), word("password"));
    if !user.contains('@') || password.is_empty() {
        return Err("Pass the mail address and an app password.".to_owned());
    }
    let mut account = Account {
        name: word("name"),
        imap: word("imap"),
        smtp: word("smtp"),
        caldav: word("caldav"),
        ..Account::default()
    };
    if account.imap.is_empty() && account.smtp.is_empty() && account.caldav.is_empty() {
        let known = servers_of(&user)?;
        let known = known
            .ok_or("Noyce does not know the servers of this address. Type them under Servers.")?;
        known.imap.clone_into(&mut account.imap);
        known.smtp.clone_into(&mut account.smtp);
        known.caldav.clone_into(&mut account.caldav);
    }
    if account.imap.is_empty() != account.smtp.is_empty() {
        return Err("Mail needs a server to read and one to send.".to_owned());
    }
    account.user = user;
    if !account.imap.is_empty() {
        let (reads, sends) = tokio::join!(
            mail::try_reading(&account, &password),
            mail::try_sending(&account, &password)
        );
        reads.map_err(|why| format!("Reading mail: {why}"))?;
        sends.map_err(|why| format!("Sending mail: {why}"))?;
    }
    if !account.caldav.is_empty() {
        let found = calendar::discover(&account, &password).await;
        account.calendars = found.map_err(|why| format!("Calendar: {why}"))?;
    }
    Ok((account, password))
}

/// Forgets an account and its password.
pub(super) async fn remove(db: &Arc<Mutex<Database>>, id: &str) -> Result<(), String> {
    let wanted = id.to_owned();
    let known = store(db, move |db| {
        let mut accounts = all(db)?;
        let before = accounts.len();
        accounts.retain(|it| it.id != wanted);
        save(db, &accounts)?;
        Ok(accounts.len() < before)
    });
    if !known.await? {
        return Err("That account is not connected.".to_owned());
    }
    forget(id).await
}

/// Whether a server is on this computer, such as a mail bridge. Only there a connection may go
/// without encryption.
pub(super) fn is_here(host: &str) -> bool {
    host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|it| it.is_loopback())
}

/// `host:port`, or the usual port.
pub(super) fn host_and_port(place: &str, usual: u16) -> Result<(String, u16), String> {
    let (host, port) = match place.rsplit_once(':') {
        Some((host, port)) if !host.is_empty() => {
            let port = port.parse();
            (host, port.map_err(|_| format!("{place} is no server."))?)
        }
        _ => (place, usual),
    };
    let fits = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']');
    if host.is_empty() || !host.chars().all(fits) {
        return Err(format!("{place} is no server."));
    }
    Ok((host.to_owned(), port))
}

/// Tests never open the system's secret store.
#[cfg(test)]
#[allow(clippy::unnecessary_wraps)]
mod test_vault {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};

    static KEPT: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);

    pub(super) fn save_profile_secret(_: &str, key: &str, value: &str) -> Result<(), String> {
        let mut kept = KEPT.lock().unwrap();
        kept.insert(key.to_owned(), value.to_owned());
        Ok(())
    }
    pub(super) fn load_profile_secret(_: &str, key: &str) -> Result<Option<String>, String> {
        Ok(KEPT.lock().unwrap().get(key).cloned())
    }
    pub(super) fn delete_profile_secret(_: &str, key: &str) -> Result<(), String> {
        KEPT.lock().unwrap().remove(key);
        Ok(())
    }
}
