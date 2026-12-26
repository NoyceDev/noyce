//! The address of a project without the user name, password or token that can be in it.
//!
//! A project's id is a hash of its whole address, so a clone with a token in its address is a
//! project of its own, and stays one. Its key is the address without the login, then `#` and the
//! id: it names no secret, differs from the key of a clone without one, and leads to the same id.

use crate::{normalize_git_remote, short_sha256_hex};

/// Id and key of the project with this Git remote, or with this stored key.
pub(crate) fn id_and_key(remote: &str) -> (String, String) {
    if let (_, Some(id)) = parts(remote) {
        return (id.to_owned(), remote.to_owned());
    }
    let key = normalize_git_remote(remote);
    let id = short_sha256_hex(&key);
    let key = key_without_login(&id, &key).unwrap_or(key);
    (id, key)
}

/// The address in a key, and the id after it when the address had a login.
pub(crate) fn parts(key: &str) -> (&str, Option<&str>) {
    let hex =
        |id: &str| id.len() == 16 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    match key.rsplit_once('#') {
        Some((address, id)) if hex(id) => (address, Some(id)),
        _ => (key, None),
    }
}

/// The key to store in place of `key`, that of project `id`, when a login is in it. Older versions
/// stored `https://user:token@host/owner/repo` as `user/token@host/owner/repo`.
#[must_use]
pub fn key_without_login(id: &str, key: &str) -> Option<String> {
    if key.contains('\\') || parts(key).1.is_some() {
        return None;
    }
    // A scheme that is not taken off is kept as `ftp///`.
    let rest = match key.split_once("///") {
        Some((scheme, rest)) if !scheme.is_empty() && !scheme.contains('/') => rest,
        _ => key,
    };
    let (first, path) = rest.split_once('/').unwrap_or((rest, ""));
    let at = if let Some(at) = first.rfind('@') {
        at
    } else {
        // Not a folder: `/home/...`, `c:/...` or `../...`.
        if first.is_empty() || first.contains(':') || first.starts_with('.') {
            return None;
        }
        let second = path.split('/').next().unwrap_or_default();
        let before = second.rfind('@')?;
        // An owner, as in `github.com/@team/repo`, and not a token with an empty password.
        if before == 0 && first.contains('.') && !second.contains('.') {
            return None;
        }
        first.len() + 1 + before
    };
    let address = &rest[at + 1..];
    let (host, path) = address.split_once('/').unwrap_or((address, ""));
    // The port is a part of its own, as in the key of a clone without a login.
    let host = host.replacen(':', "/", 1);
    let slash = if path.is_empty() { "" } else { "/" };
    Some(format!("{host}{slash}{path}#{id}"))
}

/// A Git remote as it may be shown: without user name, password or token. An ssh address keeps the
/// user name, which is no secret and part of the address.
#[must_use]
pub fn remote_without_login(remote: &str) -> String {
    let Some((scheme, rest)) = remote.split_once("://") else {
        return remote.to_owned();
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let Some((login, host)) = authority.rsplit_once('@') else {
        return remote.to_owned();
    };
    let user = match login.split(':').next() {
        Some(user) if scheme.eq_ignore_ascii_case("ssh") => format!("{user}@"),
        _ => String::new(),
    };
    format!("{scheme}://{user}{host}{path}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Project;

    fn project(remote: &str) -> Project {
        Project::from_origin(Some(remote), "/code/shop", None)
    }

    #[test]
    fn a_login_is_not_in_the_key_and_the_id_stays() {
        let clean = project("https://github.com/acme/shop.git");
        for (remote, before) in [
            (
                "https://me:tok-1@github.com/acme/Shop.git",
                "me/tok-1@github.com/acme/shop",
            ),
            (
                "https://tok-1@github.com/acme/shop",
                "tok-1@github.com/acme/shop",
            ),
            (
                "https://tok-1:@github.com/acme/shop.git",
                "tok-1/@github.com/acme/shop",
            ),
            (
                "http://j.doe:a:b@github.com/acme/shop/",
                "j.doe/a:b@github.com/acme/shop",
            ),
            (
                "HTTPS://me:tok-1@github.com/acme/shop.git",
                "https///me:tok-1@github.com/acme/shop",
            ),
        ] {
            let it = project(remote);
            assert_eq!(
                it.id,
                short_sha256_hex(before),
                "{remote}: the id of older versions"
            );
            assert_eq!(it.canonical_key, format!("github.com/acme/shop#{}", it.id));
            assert_eq!((it.address(), &*it.name), ("github.com/acme/shop", "shop"));
            assert!(it.has_remote_key());
            assert_ne!(it.canonical_key, clean.canonical_key, "both can be stored");
            // The stored key, of this version and of older ones, leads to the same project.
            assert_eq!(project(&it.canonical_key), it);
            assert_eq!(
                key_without_login(&it.id, before),
                Some(it.canonical_key.clone())
            );
            assert_eq!(key_without_login(&it.id, &it.canonical_key), None);
        }
        let port = project("https://me:tok-1@git.example.com:8443/acme/shop.git");
        assert_eq!(
            port.address(),
            project("https://git.example.com:8443/acme/shop").canonical_key
        );
        let bare = project("https://me:tok-1@git.example.com");
        assert_eq!(
            (bare.address(), &*bare.name),
            ("git.example.com", "git.example.com")
        );
    }

    #[test]
    fn an_address_without_a_login_keeps_its_key() {
        for (remote, key) in [
            ("git@github.com:acme/shop.git", "github.com/acme/shop"),
            ("https://github.com/acme/shop.git", "github.com/acme/shop"),
            ("https://github.com/@team/repo.git", "github.com/@team/repo"),
            (
                "ssh://git@git.example.com:2222/acme/shop.git",
                "git.example.com/2222/acme/shop",
            ),
            (
                "https://git.example.com:8443/acme/shop",
                "git.example.com/8443/acme/shop",
            ),
        ] {
            let it = project(remote);
            assert_eq!((&*it.canonical_key, it.address()), (key, key));
            assert_eq!(it.id, short_sha256_hex(key));
        }
        // Folders, which are keys too.
        for key in [
            "/home/me/@acme/shop",
            "/a@b/shop",
            "c:/a@b/shop",
            "//server/a@b/shop",
            "/unknown",
        ] {
            assert_eq!(key_without_login("0123456789abcdef", key), None, "{key}");
        }
        let folder = Project::from_origin(None, "/work/x#0123456789abcdef", None);
        assert_eq!(folder.address(), folder.canonical_key);
    }

    #[test]
    fn a_remote_is_shown_without_its_login() {
        for (remote, shown) in [
            (
                "https://me:tok-1@github.com/acme/shop.git",
                "https://github.com/acme/shop.git",
            ),
            (
                "https://tok-1@git.example.com:8443/a/b",
                "https://git.example.com:8443/a/b",
            ),
            (
                "https://github.com/acme/@shop",
                "https://github.com/acme/@shop",
            ),
            ("ssh://git:pw@host:22/a/b", "ssh://git@host:22/a/b"),
            (
                "git@github.com:acme/shop.git",
                "git@github.com:acme/shop.git",
            ),
            ("/srv/shop.git", "/srv/shop.git"),
        ] {
            assert_eq!(remote_without_login(remote), shown);
        }
    }
}
