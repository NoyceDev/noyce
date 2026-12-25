//! Repositories a profile can start a chat from: GitHub, GitLab and Bitbucket listings.
//!
//! Each provider is asked with the profile's signed-in connection first, then a pasted token
//! (GitLab, Bitbucket), then, for GitHub, the person's own `gh` sign-in. The same lookup gives
//! `repo_prep` the token git uses to clone, which only ever travels in the child environment
//! (see `repo_prep::credential_args`).

use crate::connections::{self, ConnError, Endpoints, Provider};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// Repositories shown per page.
pub(crate) const PAGE_SIZE: usize = 30;
/// GitHub lists every reachable repository once, then searches and pages it here.
const GITHUB_CAP: usize = 1000;
/// How long a GitHub listing is reused for paging and searching.
const CACHE_TTL: Duration = Duration::from_secs(60);

/// One repository a chat can start from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct RepoItem {
    pub(crate) provider: String,
    /// `owner/name` (GitLab: the full group path).
    pub(crate) full_name: String,
    pub(crate) owner: String,
    pub(crate) name: String,
    /// The https clone address, never with credentials in it.
    pub(crate) clone_url: String,
    pub(crate) default_branch: Option<String>,
    pub(crate) private: bool,
    pub(crate) updated_at: Option<String>,
}

/// One page of a listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct RepoPage {
    pub(crate) items: Vec<RepoItem>,
    pub(crate) page: usize,
    pub(crate) has_more: bool,
    /// Owners (accounts and organizations) seen, for the owner filter.
    pub(crate) owners: Vec<String>,
}

/// How a listing request proves who it is.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ApiAuth {
    /// A signed-in connection token: `Authorization: Bearer`.
    Bearer(String),
    /// A pasted GitLab personal access token.
    GitlabToken(String),
    /// A pasted Bitbucket API token with the account it belongs to.
    Basic { user: String, token: String },
    /// The person's own `gh` sign-in.
    Gh,
}

impl fmt::Debug for ApiAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Bearer(_) => "Bearer([REDACTED])",
            Self::GitlabToken(_) => "GitlabToken([REDACTED])",
            Self::Basic { .. } => "Basic([REDACTED])",
            Self::Gh => "Gh",
        })
    }
}

/// Where and how to list one provider's repositories for a profile.
#[derive(Debug, Clone)]
pub(crate) struct ListSource {
    pub(crate) provider: Provider,
    pub(crate) api_base: String,
    /// Host git clones from (`github.com`, `gitlab.example.com:8443`, `bitbucket.org`).
    pub(crate) git_host: String,
    pub(crate) auth: ApiAuth,
    /// `connection`, `pasted` or `gh`.
    pub(crate) via: &'static str,
}

/// A token git may use for one host, kept out of argv, URLs and config.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct GitCred {
    pub(crate) username: String,
    pub(crate) token: String,
    /// The only host the token is handed to (over HTTPS), whatever git asks about after a
    /// redirect or for another remote.
    pub(crate) host: String,
}

impl fmt::Debug for GitCred {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitCred")
            .field("username", &self.username)
            .field("token", &"[REDACTED]")
            .finish()
    }
}

/// The three hosts a repository can be listed from.
pub(crate) const REPO_PROVIDERS: [Provider; 3] =
    [Provider::Github, Provider::Gitlab, Provider::Bitbucket];

pub(crate) fn missing(provider: Provider) -> String {
    match provider {
        Provider::Github => "Noyce is not signed in to GitHub. Sign in under Settings, Connections, or install the GitHub CLI and run `gh auth login`, then try again.".to_owned(),
        _ => format!(
            "Noyce is not signed in to {name}. Sign in under Settings, Connections, or save a {name} token there, then try again.",
            name = provider.name()
        ),
    }
}

fn conn_error(error: ConnError) -> String {
    error.to_string()
}

/// Picks how to reach `provider` for `profile`: the signed-in connection, a pasted token, or
/// (GitHub) the `gh` sign-in.
///
/// # Errors
/// A sentence saying how to connect when nothing is set up, or why the sign-in stopped working.
pub(crate) async fn resolve_source(
    db: &Arc<Mutex<noyce_store::Database>>,
    profile: &str,
    provider: Provider,
    endpoints: &Endpoints,
) -> Result<ListSource, String> {
    match provider {
        Provider::Github => {
            match connections::access_token_with(db, profile, provider, endpoints)
                .await
                .map_err(conn_error)?
            {
                Some(bearer) => Ok(github_reachable(ListSource {
                    provider,
                    api_base: endpoints.github_api.clone(),
                    git_host: "github.com".to_owned(),
                    auth: ApiAuth::Bearer(bearer.token),
                    via: "connection",
                })
                .await),
                None if noyce_platform::executables::executable_available("gh") => Ok(ListSource {
                    provider,
                    api_base: endpoints.github_api.clone(),
                    git_host: "github.com".to_owned(),
                    auth: ApiAuth::Gh,
                    via: "gh",
                }),
                None => Err(missing(provider)),
            }
        }
        Provider::Gitlab => {
            let saved = crate::forge::load_saved_gitlab_config_for_profile(profile);
            let self_hosted = saved.as_ref().filter(|cfg| {
                !crate::forge::same_gitlab_server(&cfg.host, crate::forge::DEFAULT_GITLAB_HOST)
            });
            if let Some(cfg) = self_hosted {
                return Ok(pasted_gitlab(cfg));
            }
            match connections::access_token_with(db, profile, provider, endpoints)
                .await
                .map_err(conn_error)?
            {
                Some(bearer) => Ok(ListSource {
                    provider,
                    api_base: endpoints.gitlab_api.clone(),
                    git_host: crate::forge::DEFAULT_GITLAB_HOST.to_owned(),
                    auth: ApiAuth::Bearer(bearer.token),
                    via: "connection",
                }),
                None => saved
                    .as_ref()
                    .map(pasted_gitlab)
                    .ok_or_else(|| missing(provider)),
            }
        }
        Provider::Bitbucket => {
            match connections::access_token_with(db, profile, provider, endpoints)
                .await
                .map_err(conn_error)?
            {
                Some(bearer) => Ok(ListSource {
                    provider,
                    api_base: endpoints.bitbucket_api.clone(),
                    git_host: "bitbucket.org".to_owned(),
                    auth: ApiAuth::Bearer(bearer.token),
                    via: "connection",
                }),
                None => crate::forge::load_saved_bitbucket_config_for_profile(profile)
                    .map(|cfg| ListSource {
                        provider,
                        api_base: endpoints.bitbucket_api.clone(),
                        git_host: "bitbucket.org".to_owned(),
                        auth: ApiAuth::Basic {
                            user: cfg.username,
                            token: cfg.token,
                        },
                        via: "pasted",
                    })
                    .ok_or_else(|| missing(provider)),
            }
        }
        Provider::Linear | Provider::Jira => Err(format!(
            "{} does not host repositories. Choose GitHub, GitLab or Bitbucket.",
            provider.name()
        )),
    }
}

/// A Noyce GitHub sign-in whose app is installed on no account reaches no repositories, while
/// the `gh` sign-in on this computer does: use that one then, for the list and for cloning.
async fn github_reachable(source: ListSource) -> ListSource {
    if !matches!(source.auth, ApiAuth::Bearer(_))
        || !noyce_platform::executables::executable_available("gh")
    {
        return source;
    }
    let base = source.api_base.trim_end_matches('/');
    let Ok((body, _)) = get_json(&source, &format!("{base}/user/installations?per_page=1")).await
    else {
        return source;
    };
    let installed = body
        .get("installations")
        .and_then(Value::as_array)
        .is_some_and(|list| !list.is_empty());
    if installed {
        return source;
    }
    let home = noyce_platform::user_home_dir();
    let signed_in = crate::worktree_session::run("gh", &home, &["auth", "status"])
        .await
        .is_ok_and(|out| out.ok);
    if !signed_in {
        return source;
    }
    ListSource {
        auth: ApiAuth::Gh,
        via: "gh",
        ..source
    }
}

/// Where a person grants the Noyce GitHub app access to their repositories.
pub(crate) const GITHUB_APP_INSTALL_URL: &str =
    "https://github.com/apps/noyce-app/installations/new";

/// Whether the Noyce GitHub app is installed on any account the GitHub sign-in can see:
/// `Some(n)` installations, or `None` when there is no sign-in or GitHub could not be asked.
pub(crate) async fn github_installations(
    db: &Arc<Mutex<noyce_store::Database>>,
    profile: &str,
    endpoints: &Endpoints,
) -> Option<usize> {
    let bearer = connections::access_token_with(db, profile, Provider::Github, endpoints)
        .await
        .ok()??;
    let source = ListSource {
        provider: Provider::Github,
        api_base: endpoints.github_api.clone(),
        git_host: "github.com".to_owned(),
        auth: ApiAuth::Bearer(bearer.token),
        via: "connection",
    };
    let base = source.api_base.trim_end_matches('/');
    let (body, _) = get_json(&source, &format!("{base}/user/installations?per_page=100"))
        .await
        .ok()?;
    Some(
        body.get("installations")
            .and_then(Value::as_array)
            .map_or(0, Vec::len),
    )
}

pub(crate) fn pasted_gitlab(cfg: &crate::forge::GitLabConfig) -> ListSource {
    ListSource {
        provider: Provider::Gitlab,
        api_base: crate::forge::api_base_for_host(&cfg.host),
        git_host: bare_host(&cfg.host),
        auth: ApiAuth::GitlabToken(cfg.token.clone()),
        via: "pasted",
    }
}

/// `https://git.corp:8443/` -> `git.corp:8443`.
fn bare_host(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed)
        .split('/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// The git username each provider expects with a token as the password.
fn git_username(source: &ListSource) -> &'static str {
    match (source.provider, &source.auth) {
        (Provider::Github, _) => "x-access-token",
        (Provider::Bitbucket, ApiAuth::Basic { .. }) => "x-bitbucket-api-token-auth",
        (Provider::Bitbucket, _) => "x-token-auth",
        _ => "oauth2",
    }
}

/// The token git uses to clone and fetch from `source`, or `None` when git should use the
/// person's own credentials (a `gh` sign-in that would not hand out its token).
pub(crate) async fn git_credential(source: &ListSource) -> Option<GitCred> {
    let token = match &source.auth {
        ApiAuth::Bearer(token) | ApiAuth::GitlabToken(token) => token.clone(),
        ApiAuth::Basic { token, .. } => token.clone(),
        ApiAuth::Gh => {
            let home = noyce_platform::user_home_dir();
            let out = crate::worktree_session::run("gh", &home, &["auth", "token"])
                .await
                .ok()?;
            let token = out.stdout.trim().to_owned();
            if !out.ok || token.is_empty() || token.contains(char::is_whitespace) {
                return None;
            }
            token
        }
    };
    Some(GitCred {
        username: git_username(source).to_owned(),
        token,
        host: source.git_host.clone(),
    })
}

/// Which providers a profile can list from now (no network), for the provider tabs.
pub(crate) fn sources_json(db: &noyce_store::Database, profile: &str) -> Vec<Value> {
    REPO_PROVIDERS
        .into_iter()
        .filter_map(|provider| {
            let signed_in = connections::connection(db, profile, provider)
                .is_some_and(|c| c.status != "needs_sign_in");
            let via = if signed_in {
                "connection"
            } else {
                match provider {
                    Provider::Github => {
                        if noyce_platform::executables::executable_available("gh") {
                            "gh"
                        } else {
                            return None;
                        }
                    }
                    Provider::Gitlab => {
                        crate::forge::load_saved_gitlab_config_for_profile(profile)?;
                        "pasted"
                    }
                    Provider::Bitbucket => {
                        crate::forge::load_saved_bitbucket_config_for_profile(profile)?;
                        "pasted"
                    }
                    Provider::Linear | Provider::Jira => return None,
                }
            };
            Some(json!({"provider": provider.id(), "name": provider.name(), "via": via}))
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Listing

pub(crate) fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("Noyce/", env!("CARGO_PKG_VERSION")))
        .build()
        .unwrap_or_default()
}

fn host_of(url: &str) -> String {
    bare_host(url)
}

fn status_error(provider: Provider, status: u16) -> String {
    let name = provider.name();
    match status {
        401 => format!(
            "{name} did not accept the saved sign-in. Sign in again under Settings, Connections, then press Refresh."
        ),
        403 => format!(
            "{name} refused the request: the sign-in lacks access, or too many requests were made. Check the sign-in's access, wait a minute, then press Refresh."
        ),
        404 => format!(
            "{name} did not find the repository list. Check the {name} address in Settings, Connections, then press Refresh."
        ),
        429 => format!("{name} asked Noyce to slow down. Wait a minute, then press Refresh."),
        _ => format!("{name} answered with an error ({status}). Try again in a minute."),
    }
}

fn unreachable(api_base: &str) -> String {
    format!(
        "Noyce could not reach {}. Check your internet connection, then press Refresh.",
        host_of(api_base)
    )
}

/// Signs a request the way its host expects.
pub(crate) fn authorize(
    request: reqwest::RequestBuilder,
    auth: &ApiAuth,
) -> reqwest::RequestBuilder {
    match auth {
        ApiAuth::Bearer(token) => request.bearer_auth(token),
        ApiAuth::GitlabToken(token) => request.header("PRIVATE-TOKEN", token),
        ApiAuth::Basic { user, token } => request.basic_auth(user, Some(token)),
        ApiAuth::Gh => request,
    }
}

async fn get_json(
    source: &ListSource,
    url: &str,
) -> Result<(Value, reqwest::header::HeaderMap), String> {
    let request = http()
        .get(url)
        .header("Accept", "application/json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    let response = authorize(request, &source.auth)
        .send()
        .await
        .map_err(|_| unreachable(&source.api_base))?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(status_error(source.provider, status));
    }
    let headers = response.headers().clone();
    let body = response.json::<Value>().await.map_err(|_| {
        format!(
            "{} sent a reply Noyce could not read. Try again in a minute.",
            source.provider.name()
        )
    })?;
    Ok((body, headers))
}

/// Drops `user[:password]@` from an https address.
pub(crate) fn strip_userinfo(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.rsplit('@').next().unwrap_or(authority);
    format!("{scheme}://{host}/{path}")
}

fn https_url(raw: Option<&str>, fallback: String) -> String {
    raw.filter(|u| u.starts_with("https://"))
        .map_or(fallback, strip_userinfo)
}

fn github_item(v: &Value) -> Option<RepoItem> {
    let full_name = v.get("full_name")?.as_str()?.to_owned();
    let (owner, name) = full_name.split_once('/')?;
    Some(RepoItem {
        provider: "github".to_owned(),
        owner: owner.to_owned(),
        name: name.to_owned(),
        clone_url: https_url(
            v.get("clone_url").and_then(Value::as_str),
            format!("https://github.com/{full_name}.git"),
        ),
        default_branch: v
            .get("default_branch")
            .and_then(Value::as_str)
            .map(str::to_owned),
        private: v.get("private").and_then(Value::as_bool).unwrap_or(false),
        updated_at: v
            .get("pushed_at")
            .or_else(|| v.get("updated_at"))
            .and_then(Value::as_str)
            .map(str::to_owned),
        full_name,
    })
}

fn gitlab_item(v: &Value, git_host: &str) -> Option<RepoItem> {
    let full_name = v.get("path_with_namespace")?.as_str()?.to_owned();
    let (owner, name) = full_name.rsplit_once('/')?;
    Some(RepoItem {
        provider: "gitlab".to_owned(),
        owner: owner.to_owned(),
        name: name.to_owned(),
        clone_url: https_url(
            v.get("http_url_to_repo").and_then(Value::as_str),
            format!("https://{git_host}/{full_name}.git"),
        ),
        default_branch: v
            .get("default_branch")
            .and_then(Value::as_str)
            .map(str::to_owned),
        private: v.get("visibility").and_then(Value::as_str) != Some("public"),
        updated_at: v
            .get("last_activity_at")
            .and_then(Value::as_str)
            .map(str::to_owned),
        full_name,
    })
}

fn bitbucket_item(v: &Value) -> Option<RepoItem> {
    let full_name = v.get("full_name")?.as_str()?.to_owned();
    let (owner, name) = full_name.split_once('/')?;
    let https = v
        .pointer("/links/clone")
        .and_then(Value::as_array)
        .and_then(|links| {
            links
                .iter()
                .find(|l| l.get("name").and_then(Value::as_str) == Some("https"))
        })
        .and_then(|l| l.get("href"))
        .and_then(Value::as_str);
    Some(RepoItem {
        provider: "bitbucket".to_owned(),
        owner: owner.to_owned(),
        name: name.to_owned(),
        clone_url: https_url(https, format!("https://bitbucket.org/{full_name}.git")),
        default_branch: v
            .pointer("/mainbranch/name")
            .and_then(Value::as_str)
            .map(str::to_owned),
        private: v.get("is_private").and_then(Value::as_bool).unwrap_or(true),
        updated_at: v
            .get("updated_on")
            .and_then(Value::as_str)
            .map(str::to_owned),
        full_name,
    })
}

type Cache = HashMap<String, (Instant, Vec<RepoItem>)>;
static GITHUB_CACHE: LazyLock<std::sync::Mutex<Cache>> = LazyLock::new(Default::default);

/// Every GitHub repository the source can reach: the app's installations (all or selected
/// repositories, personal and organization) for a signed-in connection, else the account's own
/// and its organizations' repositories.
async fn github_all(source: &ListSource) -> Result<Vec<RepoItem>, String> {
    if matches!(source.auth, ApiAuth::Gh) {
        return github_all_gh().await;
    }
    let base = source.api_base.trim_end_matches('/');
    let mut items = Vec::new();
    match get_json(source, &format!("{base}/user/installations?per_page=100")).await {
        Ok((body, _)) => {
            let ids: Vec<u64> = body
                .get("installations")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|i| i.get("id").and_then(Value::as_u64))
                        .collect()
                })
                .unwrap_or_default();
            if ids.is_empty() {
                return Err("The Noyce app is not on your GitHub account yet. Install it and choose which repositories Noyce may use, or sign in to the GitHub CLI with `gh auth login`.".to_owned());
            }
            for id in ids {
                for page in 1..=10 {
                    let (body, _) = get_json(
                        source,
                        &format!(
                            "{base}/user/installations/{id}/repositories?per_page=100&page={page}"
                        ),
                    )
                    .await?;
                    let repos = body
                        .get("repositories")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let count = repos.len();
                    items.extend(repos.iter().filter_map(github_item));
                    let total = body.get("total_count").and_then(Value::as_u64).unwrap_or(0);
                    if count < 100 || items.len() as u64 >= total || items.len() >= GITHUB_CAP {
                        break;
                    }
                }
            }
        }
        // Not a GitHub App token: list what the account itself reaches.
        Err(_) => {
            for page in 1..=10 {
                let (body, _) = get_json(
                    source,
                    &format!(
                        "{base}/user/repos?per_page=100&page={page}&sort=pushed&affiliation=owner,collaborator,organization_member"
                    ),
                )
                .await?;
                let repos = body.as_array().cloned().unwrap_or_default();
                items.extend(repos.iter().filter_map(github_item));
                if repos.len() < 100 || items.len() >= GITHUB_CAP {
                    break;
                }
            }
        }
    }
    Ok(items)
}

async fn github_all_gh() -> Result<Vec<RepoItem>, String> {
    let home = noyce_platform::user_home_dir();
    let mut items = Vec::new();
    for page in 1..=10 {
        let path = format!(
            "/user/repos?per_page=100&page={page}&sort=pushed&affiliation=owner,collaborator,organization_member"
        );
        let out = crate::worktree_session::run("gh", &home, &["api", &path])
            .await
            .map_err(|_| missing(Provider::Github))?;
        if !out.ok {
            return Err("The GitHub CLI could not list repositories. Run `gh auth login`, or sign in to GitHub under Settings, Connections, then press Refresh.".to_owned());
        }
        let repos: Vec<Value> = serde_json::from_str(&out.stdout).unwrap_or_default();
        items.extend(repos.iter().filter_map(github_item));
        if repos.len() < 100 || items.len() >= GITHUB_CAP {
            break;
        }
    }
    Ok(items)
}

fn sort_recent(items: &mut [RepoItem]) {
    items.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.full_name.cmp(&b.full_name))
    });
}

/// One repository can be reachable through two installations: keep it once.
fn dedupe(items: Vec<RepoItem>) -> Vec<RepoItem> {
    let mut seen = std::collections::HashSet::new();
    items
        .into_iter()
        .filter(|i| seen.insert(i.full_name.to_ascii_lowercase()))
        .collect()
}

/// A page of the repositories `source` reaches, newest activity first, filtered by `query`
/// (part of the name) and `owner`.
///
/// # Errors
/// A sentence saying what went wrong and what to do.
pub(crate) async fn list(
    source: &ListSource,
    cache_key: &str,
    query: &str,
    owner: Option<&str>,
    page: usize,
    refresh: bool,
) -> Result<RepoPage, String> {
    let page = page.max(1);
    let query = query.trim();
    match source.provider {
        Provider::Github => {
            let cached = (!refresh)
                .then(|| {
                    GITHUB_CACHE.lock().ok().and_then(|cache| {
                        cache
                            .get(cache_key)
                            .filter(|(at, _)| at.elapsed() < CACHE_TTL)
                            .map(|(_, items)| items.clone())
                    })
                })
                .flatten();
            let all = match cached {
                Some(items) => items,
                None => {
                    let mut items = dedupe(github_all(source).await?);
                    sort_recent(&mut items);
                    if let Ok(mut cache) = GITHUB_CACHE.lock() {
                        cache.insert(cache_key.to_owned(), (Instant::now(), items.clone()));
                    }
                    items
                }
            };
            Ok(page_of(all, query, owner, page))
        }
        Provider::Gitlab => {
            let base = source.api_base.trim_end_matches('/');
            let mut url = format!(
                "{base}/projects?membership=true&simple=true&order_by=last_activity_at&per_page={PAGE_SIZE}&page={page}"
            );
            if !query.is_empty() {
                url.push_str("&search=");
                url.push_str(&crate::forge::encode_uri_component(query));
            }
            let (body, headers) = get_json(source, &url).await?;
            let rows = body.as_array().cloned().unwrap_or_default();
            let next = headers
                .get("x-next-page")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| !v.trim().is_empty());
            let items: Vec<RepoItem> = rows
                .iter()
                .filter_map(|v| gitlab_item(v, &source.git_host))
                .filter(|i| owner.is_none_or(|o| i.owner.eq_ignore_ascii_case(o)))
                .collect();
            let owners = owners_of(&items);
            Ok(RepoPage {
                has_more: next,
                items,
                page,
                owners,
            })
        }
        Provider::Bitbucket => {
            let base = source.api_base.trim_end_matches('/');
            let mut url = format!(
                "{base}/repositories?role=member&sort=-updated_on&pagelen={PAGE_SIZE}&page={page}"
            );
            if !query.is_empty() {
                let clean: String = query.chars().filter(|c| !matches!(c, '"' | '\\')).collect();
                url.push_str("&q=");
                url.push_str(&crate::forge::encode_uri_component(&format!(
                    "name ~ \"{clean}\""
                )));
            }
            let (body, _) = get_json(source, &url).await?;
            let items: Vec<RepoItem> = body
                .get("values")
                .and_then(Value::as_array)
                .map(|rows| rows.iter().filter_map(bitbucket_item).collect())
                .unwrap_or_default();
            let items: Vec<RepoItem> = items
                .into_iter()
                .filter(|i| owner.is_none_or(|o| i.owner.eq_ignore_ascii_case(o)))
                .collect();
            let owners = owners_of(&items);
            Ok(RepoPage {
                has_more: body.get("next").and_then(Value::as_str).is_some(),
                items,
                page,
                owners,
            })
        }
        Provider::Linear | Provider::Jira => Err(missing(source.provider)),
    }
}

fn owners_of(items: &[RepoItem]) -> Vec<String> {
    let mut owners: Vec<String> = items.iter().map(|i| i.owner.clone()).collect();
    owners.sort_by_key(|o| o.to_ascii_lowercase());
    owners.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    owners
}

fn page_of(all: Vec<RepoItem>, query: &str, owner: Option<&str>, page: usize) -> RepoPage {
    let owners = owners_of(&all);
    let needle = query.to_ascii_lowercase();
    let matching: Vec<RepoItem> = all
        .into_iter()
        .filter(|i| needle.is_empty() || i.full_name.to_ascii_lowercase().contains(&needle))
        .filter(|i| owner.is_none_or(|o| i.owner.eq_ignore_ascii_case(o)))
        .collect();
    let start = (page - 1) * PAGE_SIZE;
    let has_more = matching.len() > start + PAGE_SIZE;
    RepoPage {
        items: matching.into_iter().skip(start).take(PAGE_SIZE).collect(),
        page,
        has_more,
        owners,
    }
}

/// Whether `url` points at `source`'s git host over https, so its token may go along.
pub(crate) fn url_matches_host(url: &str, git_host: &str) -> bool {
    url.strip_prefix("https://").is_some_and(|rest| {
        let authority = rest.split('/').next().unwrap_or_default();
        let host = authority.rsplit('@').next().unwrap_or_default();
        host.eq_ignore_ascii_case(git_host)
    })
}

/// Clears cached GitHub listings (tests, sign-out).
#[cfg(test)]
pub(crate) fn clear_cache() {
    if let Ok(mut cache) = GITHUB_CACHE.lock() {
        cache.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, extract::Query, routing::get};
    use std::collections::BTreeMap;

    async fn spawn(app: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    }

    fn gh_repo(owner: &str, name: &str, pushed: &str) -> Value {
        json!({
            "full_name": format!("{owner}/{name}"),
            "clone_url": format!("https://x:y@github.com/{owner}/{name}.git"),
            "default_branch": "main",
            "private": true,
            "pushed_at": pushed,
        })
    }

    fn source(provider: Provider, base: &str, auth: ApiAuth) -> ListSource {
        ListSource {
            provider,
            api_base: base.to_owned(),
            git_host: match provider {
                Provider::Gitlab => "gitlab.com",
                Provider::Bitbucket => "bitbucket.org",
                _ => "github.com",
            }
            .to_owned(),
            auth,
            via: "connection",
        }
    }

    #[tokio::test]
    async fn github_lists_installation_repositories_with_search_owner_and_pages() {
        let app = Router::new()
            .route(
                "/user/installations",
                get(|headers: axum::http::HeaderMap| async move {
                    assert_eq!(
                        headers.get("authorization").and_then(|v| v.to_str().ok()),
                        Some("Bearer ghu_test")
                    );
                    axum::Json(json!({"installations": [{"id": 1}, {"id": 2}]}))
                }),
            )
            .route(
                "/user/installations/{id}/repositories",
                get(
                    |axum::extract::Path(id): axum::extract::Path<u64>,
                     Query(q): Query<BTreeMap<String, String>>| async move {
                        let page: usize = q.get("page").and_then(|p| p.parse().ok()).unwrap_or(1);
                        if id == 1 {
                            // 120 personal repositories over two pages.
                            let start = (page - 1) * 100;
                            let end = (start + 100).min(120);
                            let repos: Vec<Value> = (start..end)
                                .map(|n| {
                                    gh_repo(
                                        "me",
                                        &format!("repo-{n:03}"),
                                        &format!("2026-01-01T00:{:02}:{:02}Z", n / 60, n % 60),
                                    )
                                })
                                .collect();
                            axum::Json(json!({"total_count": 120, "repositories": repos}))
                        } else {
                            axum::Json(json!({"total_count": 2, "repositories": [
                                gh_repo("acme", "widgets", "2026-06-01T00:00:00Z"),
                                // Also reachable through the first installation in real life.
                                gh_repo("acme", "widgets", "2026-06-01T00:00:00Z"),
                            ]}))
                        }
                    },
                ),
            );
        let base = spawn(app).await;
        clear_cache();
        let src = source(Provider::Github, &base, ApiAuth::Bearer("ghu_test".into()));
        let first = list(&src, "t1", "", None, 1, false).await.expect("page 1");
        assert_eq!(first.items.len(), PAGE_SIZE);
        assert!(first.has_more);
        assert_eq!(first.items[0].full_name, "acme/widgets", "newest first");
        assert_eq!(
            first.items[0].clone_url,
            "https://github.com/acme/widgets.git"
        );
        assert_eq!(first.owners, vec!["acme".to_owned(), "me".to_owned()]);
        let last = list(&src, "t1", "", None, 5, false).await.expect("page 5");
        assert_eq!(last.items.len(), 121 - 4 * PAGE_SIZE);
        assert!(!last.has_more);
        let found = list(&src, "t1", "WIDG", None, 1, false)
            .await
            .expect("search");
        assert_eq!(found.items.len(), 1);
        let org = list(&src, "t1", "", Some("acme"), 1, false)
            .await
            .expect("org");
        assert_eq!(org.items.len(), 1);
    }

    #[tokio::test]
    async fn github_without_installations_says_how_to_grant_access() {
        let app = Router::new().route(
            "/user/installations",
            get(|| async { axum::Json(json!({"installations": []})) }),
        );
        let base = spawn(app).await;
        clear_cache();
        let src = source(Provider::Github, &base, ApiAuth::Bearer("t".into()));
        let err = list(&src, "t2", "", None, 1, true).await.expect_err("none");
        assert!(err.contains("choose which repositories"), "{err}");
    }

    #[tokio::test]
    async fn gitlab_and_bitbucket_page_and_search_on_the_server() {
        let app = Router::new()
            .route(
                "/projects",
                get(|headers: axum::http::HeaderMap, Query(q): Query<BTreeMap<String, String>>| async move {
                    assert_eq!(headers.get("private-token").and_then(|v| v.to_str().ok()), Some("glpat"));
                    assert_eq!(q.get("membership").map(String::as_str), Some("true"));
                    let page = q.get("page").cloned().unwrap_or_default();
                    let search = q.get("search").cloned().unwrap_or_default();
                    let mut response = axum::response::IntoResponse::into_response(axum::Json(json!([{
                        "path_with_namespace": format!("group/sub/{search}proj{page}"),
                        "http_url_to_repo": format!("https://gitlab.com/group/sub/{search}proj{page}.git"),
                        "default_branch": "develop",
                        "visibility": "private",
                    }])));
                    let next = if page == "1" { "2" } else { "" };
                    response.headers_mut().insert("x-next-page", next.parse().expect("header"));
                    response
                }),
            )
            .route(
                "/repositories",
                get(|Query(q): Query<BTreeMap<String, String>>| async move {
                    assert_eq!(q.get("role").map(String::as_str), Some("member"));
                    let query = q.get("q").cloned().unwrap_or_default();
                    axum::Json(json!({
                        "values": [{
                            "full_name": "team/app",
                            "links": {"clone": [
                                {"name": "https", "href": "https://someone@bitbucket.org/team/app.git"},
                                {"name": "ssh", "href": "git@bitbucket.org:team/app.git"}
                            ]},
                            "mainbranch": {"name": "trunk"},
                            "is_private": true,
                            "updated_on": query,
                        }],
                        "next": "https://api.bitbucket.org/2.0/repositories?page=2"
                    }))
                }),
            );
        let base = spawn(app).await;
        let gl = source(
            Provider::Gitlab,
            &base,
            ApiAuth::GitlabToken("glpat".into()),
        );
        let page = list(&gl, "g", "", None, 1, false).await.expect("gitlab");
        assert!(page.has_more);
        assert_eq!(page.items[0].full_name, "group/sub/proj1");
        assert_eq!(page.items[0].owner, "group/sub");
        assert_eq!(page.items[0].default_branch.as_deref(), Some("develop"));
        let page2 = list(&gl, "g", "abc", None, 2, false)
            .await
            .expect("gitlab 2");
        assert!(!page2.has_more);
        assert_eq!(page2.items[0].name, "abcproj2");

        let bb = source(
            Provider::Bitbucket,
            &base,
            ApiAuth::Basic {
                user: "me@example.com".into(),
                token: "tok".into(),
            },
        );
        let page = list(&bb, "b", "ap\"p", None, 1, false)
            .await
            .expect("bitbucket");
        assert!(page.has_more);
        let item = &page.items[0];
        assert_eq!(
            item.clone_url, "https://bitbucket.org/team/app.git",
            "no user in the URL"
        );
        assert_eq!(item.default_branch.as_deref(), Some("trunk"));
        assert_eq!(item.updated_at.as_deref(), Some("name ~ \"app\""));
    }

    #[tokio::test]
    async fn listing_errors_say_what_to_do() {
        let app = Router::new().route(
            "/projects",
            get(|| async { axum::http::StatusCode::UNAUTHORIZED }),
        );
        let base = spawn(app).await;
        let gl = source(Provider::Gitlab, &base, ApiAuth::Bearer("t".into()));
        let err = list(&gl, "e", "", None, 1, false).await.expect_err("401");
        assert!(err.contains("Sign in again"), "{err}");
        let dead = source(
            Provider::Gitlab,
            "http://127.0.0.1:9",
            ApiAuth::Bearer("t".into()),
        );
        let err = list(&dead, "e", "", None, 1, false)
            .await
            .expect_err("down");
        assert!(err.contains("could not reach 127.0.0.1:9"), "{err}");
    }

    #[test]
    fn credentials_match_only_their_host_and_never_print() {
        assert!(url_matches_host("https://github.com/a/b.git", "github.com"));
        assert!(!url_matches_host(
            "https://github.com.evil.dev/a/b.git",
            "github.com"
        ));
        assert!(!url_matches_host("http://github.com/a/b.git", "github.com"));
        assert!(!url_matches_host("git@github.com:a/b.git", "github.com"));
        let cred = GitCred {
            username: "x".into(),
            token: "secret-token".into(),
            host: "github.com".into(),
        };
        assert!(!format!("{cred:?}").contains("secret-token"));
        assert!(!format!("{:?}", ApiAuth::Bearer("secret-token".into())).contains("secret-token"));
        assert_eq!(
            strip_userinfo("https://u:p@host/a/b.git"),
            "https://host/a/b.git"
        );
    }
}
