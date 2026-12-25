//! The projects a person used last, as their computers tell each other through the account, and
//! how much of them is copied to where Jake may work next.

use chrono::{DateTime, Duration, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Most copies a computer keeps ready.
pub const MOST_COPIES: usize = 5;
/// A larger project is not copied.
pub const MOST_BYTES: u64 = 2_000_000_000;
/// This much of the disk stays free.
pub const FREE_BYTES: u64 = 10_000_000_000;
/// Most projects on the list.
const MOST_NAMED: usize = 20;
const LONGEST_NAME: usize = 100;

/// One project on the list. Only its address goes to the account, never a file or a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedProject {
    /// What the person calls it.
    pub name: String,
    /// Where it is cloned from, without a user name or password.
    pub remote: String,
    /// The day it was used last. Not the time: that would write to the account all day long.
    pub used_at: DateTime<Utc>,
}

impl SharedProject {
    /// `None` when `remote` leads nowhere from another computer.
    #[must_use]
    pub fn new(name: &str, remote: &str, used_at: DateTime<Utc>) -> Option<Self> {
        Some(Self {
            name: name.chars().take(LONGEST_NAME).collect(),
            remote: shared_remote(remote)?,
            used_at: day_of(used_at),
        })
    }

    /// The same for every address of one repository.
    #[must_use]
    pub fn key(&self) -> String {
        repo_key(&self.remote)
    }
}

fn day_of(at: DateTime<Utc>) -> DateTime<Utc> {
    at.date_naive().and_time(NaiveTime::MIN).and_utc()
}

/// The same for every address of one repository, and for the key of a project.
#[must_use]
pub fn repo_key(address: &str) -> String {
    crate::byovm::normalize_repo_id(address).unwrap_or_else(|| address.trim().to_lowercase())
}

/// The address another computer can clone from: no user name, password or token in it, and over
/// https where a sign-in in Noyce opens it. `None` for a folder, for this computer itself, for an
/// address without encryption, and for a server that knows the person by their own user name.
#[must_use]
pub fn shared_remote(remote: &str) -> Option<String> {
    let url = remote.trim();
    let odd = |it: char| it.is_control() || it.is_whitespace() || matches!(it, '?' | '#' | '\\');
    if url.len() > 1024 || url.starts_with('-') || url.contains("::") || url.contains(odd) {
        return None;
    }
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let scheme = scheme.to_ascii_lowercase();
    let (authority, path) = match scheme.as_str() {
        "https" | "ssh" => rest.split_once('/')?,
        // git@host:owner/repo
        "" => rest.split_once(':').filter(|it| !it.0.contains('/'))?,
        _ => return None,
    };
    let (user, host) = authority.rsplit_once('@').unwrap_or(("", authority));
    let host = host.to_ascii_lowercase();
    let path = path.trim_matches('/');
    let name = host.split(':').next().unwrap_or_default();
    // One letter is a drive of Windows.
    if name.len() < 2 || name == "localhost" || name.starts_with(['-', '[']) || path.is_empty() {
        return None;
    }
    if name.starts_with("127.") {
        return None;
    }
    let known = ["github.com", "gitlab.com", "bitbucket.org"].contains(&host.as_str());
    match scheme.as_str() {
        "https" => Some(format!("https://{host}/{path}")),
        _ if known => Some(format!("https://{host}/{path}")),
        // The one name everybody signs in with.
        "ssh" if user == "git" => Some(format!("ssh://git@{host}/{path}")),
        "" if user == "git" => Some(format!("git@{host}:{path}")),
        _ => None,
    }
}

/// The list of `known` and `more`, the project used last first. The order of `known` stays within
/// a day, so nothing is written because two computers sort differently. No day is after `now`: a
/// wrong clock would keep its projects on top.
#[must_use]
pub fn newest(
    known: &[SharedProject],
    more: &[SharedProject],
    now: DateTime<Utc>,
) -> Vec<SharedProject> {
    let mut all: Vec<SharedProject> = Vec::new();
    let mut places = HashMap::new();
    for project in known.iter().chain(more) {
        let project = SharedProject {
            used_at: project.used_at.min(day_of(now)),
            ..project.clone()
        };
        let place = *places.entry(project.key()).or_insert(all.len());
        match all.get_mut(place) {
            Some(same) => same.used_at = same.used_at.max(project.used_at),
            None => all.push(project),
        }
    }
    all.sort_by_key(|it| std::cmp::Reverse(it.used_at));
    all.truncate(MOST_NAMED);
    all
}

/// How long to wait after a project could not be copied `fails` times in a row.
#[must_use]
pub fn copy_again_after(fails: u32) -> Duration {
    Duration::minutes(10 * (1 << fails.saturating_sub(1).min(7)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(day: u32, hour: u32) -> DateTime<Utc> {
        let at = chrono::NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
        at.and_hms_opt(hour, 30, 0).unwrap().and_utc()
    }

    fn project(name: &str, at: DateTime<Utc>) -> SharedProject {
        SharedProject::new(name, &format!("https://github.com/acme/{name}.git"), at).unwrap()
    }

    #[test]
    fn an_address_leaves_without_names_and_secrets() {
        for (from, to) in [
            (
                "https://me:tok-SECRET@github.com/acme/shop.git",
                "https://github.com/acme/shop.git",
            ),
            (
                "https://me@dev.azure.com/acme/shop/_git/shop",
                "https://dev.azure.com/acme/shop/_git/shop",
            ),
            (
                "git@github.com:acme/Shop.git",
                "https://github.com/acme/Shop.git",
            ),
            (
                "ssh://git@bitbucket.org/acme/shop",
                "https://bitbucket.org/acme/shop",
            ),
            ("git@git.acme.dev:a/b.git", "git@git.acme.dev:a/b.git"),
            (
                "ssh://git@git.acme.dev:2222/a/b.git",
                "ssh://git@git.acme.dev:2222/a/b.git",
            ),
        ] {
            assert_eq!(shared_remote(from).as_deref(), Some(to), "{from}");
            // Cleaned again it stays what it is, and it is the same repository.
            assert_eq!(shared_remote(to).as_deref(), Some(to));
            assert_eq!(repo_key(from), repo_key(to));
        }
        for from in [
            "",
            "/home/me/shop",
            "../shop.git",
            "C:/code/shop",
            r"C:\code\shop",
            "file:///srv/shop.git",
            "http://git.acme.dev/a/b.git",
            "https://localhost:3000/a/b",
            "https://127.0.0.1/a/b",
            "https://[::1]/a/b",
            "https://git.acme.dev/a/b?token=tok-SECRET",
            "me@server.acme.dev:repos/shop.git",
            "ssh://me@server.acme.dev/repos/shop.git",
            "ext::sh -c touch% /tmp/x",
            "--upload-pack=x:y",
            "https://github.com/",
        ] {
            assert_eq!(shared_remote(from), None, "{from}");
        }
    }

    #[test]
    fn the_list_is_by_day_and_names_each_repository_once() {
        let now = day(26, 12);
        let known = [project("shop", day(25, 1)), project("api", day(25, 9))];
        // The same day again: nothing to write.
        assert_eq!(newest(&known, &[project("api", day(25, 23))], now), known);
        let ssh = SharedProject::new("API", "git@github.com:Acme/api", day(26, 2)).unwrap();
        let next = newest(&known, &[ssh, project("site", day(24, 3))], now);
        let names: Vec<&str> = next.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names, ["api", "shop", "site"]);
        assert_eq!(next[0].used_at, day_of(now));
        // A clock that is a year ahead does not win for a year.
        let ahead = project("ahead", now + Duration::days(365));
        assert_eq!(newest(&[ahead], &[], now)[0].used_at, day_of(now));
        let many: Vec<_> = (0..40)
            .map(|it| project(&format!("p{it}"), day(1, 1)))
            .collect();
        assert_eq!(newest(&[], &many, now).len(), MOST_NAMED);
    }

    #[test]
    fn the_item_has_the_shape_the_others_read() {
        let item = serde_json::to_value([project("shop", day(25, 9))]).unwrap();
        let shape = serde_json::json!([{
            "name": "shop",
            "remote": "https://github.com/acme/shop.git",
            "used_at": "2026-12-25T00:00:00Z",
        }]);
        assert_eq!(item, shape);
    }

    #[test]
    fn what_fails_is_tried_less_and_less() {
        let minutes = |fails| copy_again_after(fails).num_minutes();
        assert_eq!((minutes(1), minutes(2), minutes(3)), (10, 20, 40));
        assert_eq!((minutes(8), minutes(u32::MAX)), (1280, 1280));
    }
}
