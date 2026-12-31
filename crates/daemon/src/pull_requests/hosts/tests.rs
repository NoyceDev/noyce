use super::*;
use axum::extract::{Json, State};
use axum::http::{StatusCode, Uri};
use axum::response::IntoResponse as _;
use axum::routing::{any, post};
use axum::{Router, response::Response};
use std::sync::Mutex as StdMutex;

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

fn source(provider: Provider, api_base: String) -> ListSource {
    ListSource {
        provider,
        api_base,
        git_host: String::new(),
        auth: ApiAuth::Bearer("token".to_owned()),
        via: "connection",
    }
}

fn repos(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn github_node(number: u64, author: &str) -> Value {
    json!({
        "number": number, "title": "Fix\u{7} it", "url": format!("https://github.com/Acme/app/pull/{number}"),
        "isDraft": false, "createdAt": "2026-12-01T00:00:00Z", "updatedAt": "2026-12-02T00:00:00Z",
        "mergeable": "UNKNOWN", "reviewDecision": null, "headRefName": "fix/it", "baseRefName": "main",
        "isCrossRepository": false, "repository": {"nameWithOwner": "Acme/app"}, "author": {"login": author},
        "latestReviews": {"nodes": [{"state": "COMMENTED"}]},
        // A reviewer GitHub does not name to this sign-in comes back empty.
        "reviewRequests": {"nodes": [{"requestedReviewer": null}]},
        "commits": {"nodes": [{"commit": {"statusCheckRollup": {"state": "FAILURE"}}}]},
    })
}

type Asked = Arc<StdMutex<Vec<String>>>;

#[tokio::test]
async fn github_reads_every_repository_and_yours_in_one_query() {
    let asked: Asked = Asked::default();
    let app = Router::new()
        .route(
            "/graphql",
            post(|State(asked): State<Asked>, Json(body): Json<Value>| async move {
                let query = body["query"].as_str().unwrap_or_default().to_owned();
                asked.lock().expect("lock").push(query);
                let mut elsewhere = github_node(4, "ada");
                elsewhere["repository"]["nameWithOwner"] = json!("other/thing");
                Json(json!({
                    "errors": [{"type": "NOT_FOUND", "message": "no such repository"}],
                    "data": {
                        "viewer": {"login": "ada"},
                        "rateLimit": {"cost": 30, "remaining": 4000, "limit": 5000, "resetAt": "2026-12-02T00:00:00Z"},
                        "mine": {"nodes": [github_node(1, "ada"), elsewhere]},
                        "review": {"nodes": [github_node(2, "bob"), null]},
                        "r0": {"nameWithOwner": "Acme/app", "pullRequests": {"totalCount": 40, "nodes": [github_node(2, "bob"), github_node(3, "bob")]}},
                        "r1": null,
                    },
                }))
            }),
        )
        .with_state(Arc::clone(&asked));
    let base = spawn(app).await;
    let read = github(
        Ok(source(Provider::Github, base)),
        &[],
        &repos(&["acme/app", "acme/gone", "bad\"name/x"]),
    )
    .await
    .expect("read");
    assert_eq!(asked.lock().expect("lock").len(), 1);
    assert!(!asked.lock().expect("lock")[0].contains("bad"));
    let brief: Vec<_> = read
        .prs
        .iter()
        .map(|pr| (pr.number, pr.mine, pr.review_requested))
        .collect();
    assert_eq!(
        brief,
        [(1, true, false), (2, false, true), (3, false, false)],
        "one row each, without other repositories"
    );
    let pr = &read.prs[0];
    assert_eq!((pr.title.as_str(), pr.checks), ("Fix it", "failing"));
    assert_eq!((pr.review, pr.conflicts), ("waiting", None));
    assert_eq!(read.unseen, ["acme/gone"]);
    assert_eq!(read.more, [("Acme/app".to_owned(), 40)]);
    assert_eq!(read.wait, Duration::from_secs(120), "30 points, 4 s each");
}

#[tokio::test]
async fn github_leaves_the_last_of_the_limit_to_others() {
    let app = Router::new().route(
        "/graphql",
        post(|| async {
            let reset = chrono::Utc::now() + chrono::TimeDelta::seconds(900);
            Json(json!({"data": {
                "viewer": {"login": "ada"}, "r0": {"nameWithOwner": "a/b", "pullRequests": {"totalCount": 0, "nodes": []}},
                "rateLimit": {"cost": 1, "remaining": 400, "limit": 5000, "resetAt": reset.to_rfc3339()},
            }}))
        }),
    );
    let base = spawn(app).await;
    let read = github(Ok(source(Provider::Github, base)), &[], &repos(&["a/b"]))
        .await
        .expect("read");
    assert!(read.wait > Duration::from_secs(800), "{:?}", read.wait);
}

/// Answers every request with this status and headers.
async fn refusing(status: u16, headers: &'static [(&'static str, &'static str)]) -> String {
    let reply = move || async move {
        let mut response: Response = (
            StatusCode::from_u16(status).expect("status"),
            Json(json!({"message": "no"})),
        )
            .into_response();
        for (name, value) in headers {
            response
                .headers_mut()
                .insert(*name, value.parse().expect("header"));
        }
        response
    };
    spawn(Router::new().fallback(any(reply))).await
}

#[tokio::test]
async fn a_host_that_asks_for_time_gets_it() {
    for (status, headers, wait) in [
        (429, &[("retry-after", "300")][..], 300),
        (403, &[("retry-after", "5")][..], 60),
        (
            403,
            &[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1")][..],
            60,
        ),
        (429, &[][..], 600),
        (429, &[("retry-after", "999999")][..], 3600),
    ] {
        let base = refusing(status, headers).await;
        for provider in [Provider::Github, Provider::Gitlab, Provider::Bitbucket] {
            let source = source(provider, base.clone());
            let names = repos(&["a/b"]);
            let result = match provider {
                Provider::Github => github(Ok(source), &[], &names).await,
                Provider::Gitlab => gitlab(&source, &names).await,
                _ => bitbucket(&source, &names).await,
            };
            let failure = result.expect_err("refused");
            assert_eq!(failure.code, "rate_limited", "{status} {headers:?}");
            assert_eq!(failure.wait, Some(Duration::from_secs(wait)), "{headers:?}");
        }
    }
    for (status, code) in [(401, "sign_in"), (403, "refused"), (500, "error")] {
        let base = refusing(status, &[]).await;
        let failure = gitlab(&source(Provider::Gitlab, base), &repos(&["a/b"]))
            .await
            .expect_err("refused");
        assert_eq!((failure.code, failure.wait), (code, None));
    }
}

#[test]
fn what_gh_prints_is_told_apart() {
    for (said, code) in [
        ("gh: API rate limit exceeded for user", "rate_limited"),
        ("error connecting to api.github.com", "unreachable"),
        ("gh auth login", "sign_in"),
        ("something else", "error"),
    ] {
        assert_eq!(gh_failure(said).code, code, "{said}");
    }
}

fn gitlab_node(iid: &str, project: &str) -> Value {
    json!({
        "iid": iid, "title": "Fix it", "webUrl": format!("https://gitlab.com/{project}/-/merge_requests/{iid}"),
        "draft": true, "createdAt": "2026-12-01T00:00:00Z", "updatedAt": "2026-12-02T00:00:00Z",
        "sourceBranch": "fix", "targetBranch": "main", "conflicts": true, "approved": true,
        "sourceProjectId": 2, "targetProjectId": 1, "author": {"username": "bob"},
        // GitLab calls a request approved when nobody has to approve it.
        "approvedBy": {"nodes": []},
        "reviewers": {"nodes": [{"username": "ada", "mergeRequestInteraction": {"reviewState": "UNREVIEWED"}}]},
        "headPipeline": {"status": "RUNNING"}, "project": {"fullPath": project},
    })
}

#[tokio::test]
async fn gitlab_asks_few_projects_at_a_time_and_reads_who_waits() {
    let asked: Asked = Asked::default();
    let app = Router::new()
        .route(
            "/api/graphql",
            post(|State(asked): State<Asked>, Json(body): Json<Value>| async move {
                let query = body["query"].as_str().unwrap_or_default().to_owned();
                let mine = query.contains("authoredMergeRequests");
                let more = query.contains("p0: project(fullPath: \"g/a\")");
                asked.lock().expect("lock").push(query);
                Json(if mine {
                    json!({"data": {"currentUser": {
                        "username": "ada", "mine": {"nodes": []},
                        "review": {"nodes": [gitlab_node("9", "g/sub/a"), gitlab_node("5", "not/here")]},
                    }}})
                } else {
                    json!({"data": {
                        "currentUser": {"username": "ada"},
                        "p0": if more { json!({"fullPath": "g/a", "mergeRequests": {"count": 1, "nodes": [gitlab_node("1", "g/a")]}}) } else { Value::Null },
                        "p1": {"fullPath": "x", "mergeRequests": {"count": 0, "nodes": []}},
                        "p2": {"fullPath": "x", "mergeRequests": {"count": 0, "nodes": []}},
                        "p3": {"fullPath": "x", "mergeRequests": {"count": 0, "nodes": []}},
                    }})
                })
            }),
        )
        .with_state(Arc::clone(&asked));
    let base = spawn(app).await;
    let read = gitlab(
        &source(Provider::Gitlab, format!("{base}/api/v4")),
        &repos(&["g/a", "g/b", "g/c", "g/d", "g/sub/a"]),
    )
    .await
    .expect("read");
    assert_eq!(asked.lock().expect("lock").len(), 3, "yours, then 4 and 1");
    assert_eq!(read.prs.len(), 2);
    let pr = &read.prs[0];
    assert_eq!((pr.repo.as_str(), pr.number), ("g/sub/a", 9));
    assert!(pr.review_requested && pr.draft && pr.fork && !pr.mine);
    assert_eq!(
        (pr.checks, pr.review, pr.conflicts),
        ("running", "waiting", Some(true))
    );
    assert_eq!(read.unseen, ["g/sub/a"]);
}

#[tokio::test]
async fn bitbucket_reads_lists_and_checks_and_spends_requests_slowly() {
    let app = Router::new().fallback(any(|uri: Uri| async move {
        let node = |id: u64, author: &str| {
            json!({
                "id": id, "title": "Fix it", "draft": false, "created_on": "2026-12-01T00:00:00Z", "updated_on": "2026-12-02T00:00:00Z",
                "links": {"html": {"href": format!("https://bitbucket.org/ws/app/pull-requests/{id}")}},
                "author": {"nickname": "bob", "uuid": author},
                "source": {"branch": {"name": "fix"}, "repository": {"full_name": "ws/app"}},
                "destination": {"branch": {"name": "main"}, "repository": {"full_name": "ws/app"}},
                "reviewers": [{"uuid": "{ada}"}],
                "participants": [{"user": {"uuid": "{ada}"}, "state": if id == 2 { json!("approved") } else { Value::Null }}],
            })
        };
        match uri.path() {
            "/user" => Json(json!({"uuid": "{ada}"})).into_response(),
            "/repositories/ws/app/pullrequests" => {
                assert!(uri.query().unwrap_or_default().contains("%2Bvalues.participants"));
                Json(json!({"size": 2, "values": [node(1, "{bob}"), node(2, "{bob}")]})).into_response()
            }
            "/repositories/ws/app/pullrequests/1/statuses" => {
                Json(json!({"values": [{"state": "SUCCESSFUL"}, {"state": "FAILED"}]})).into_response()
            }
            "/repositories/ws/app/pullrequests/2/statuses" => StatusCode::BAD_GATEWAY.into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    }));
    let base = spawn(app).await;
    let read = bitbucket(
        &source(Provider::Bitbucket, base),
        &repos(&["ws/app", "ws/gone"]),
    )
    .await
    .expect("read");
    let brief: Vec<_> = read
        .prs
        .iter()
        .map(|pr| (pr.number, pr.review_requested, pr.checks, pr.review))
        .collect();
    assert_eq!(
        brief,
        [
            (1, true, "failing", "waiting"),
            (2, false, "unknown", "approved")
        ],
        "an answered review waits no more, and unread checks are not called good"
    );
    assert_eq!(read.prs[0].conflicts, None);
    assert_eq!(read.unseen, ["ws/gone"]);
    assert_eq!(read.wait, Duration::from_secs(60), "5 requests, 7 s each");
}

#[tokio::test]
async fn a_token_for_one_gitlab_server_is_not_sent_to_another() {
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
    let profile = "pull-requests-gitlab";
    let mut record = noyce_core::profiles::Profile::default_personal("2026-12-18T00:00:00Z");
    record.id = profile.to_owned();
    record.is_default = false;
    db.lock().await.save_profile(&record).expect("profile");
    connections::connect_for_test(
        &*db.lock().await,
        profile,
        Provider::Gitlab,
        "gl-token",
        "ada",
        None,
    );
    let ask = |host: &str| Ask {
        profile: profile.to_owned(),
        provider: Provider::Gitlab,
        host: host.to_owned(),
        repos: BTreeSet::new(),
        wsl: Vec::new(),
    };
    let endpoints = Endpoints::live();
    let own = gitlab_source(&db, &ask("gitlab.com"), &endpoints)
        .await
        .expect("signed in");
    assert_eq!(own.auth, ApiAuth::Bearer("gl-token".to_owned()));
    assert!(
        gitlab_source(&db, &ask("git.acme.com"), &endpoints)
            .await
            .is_err()
    );
}

/// How many requests a host holds at this moment, and the most it held at once.
type Load = Arc<StdMutex<(usize, usize)>>;

/// A host that takes a moment to answer every query about some repositories.
async fn slow_host(load: Load) -> String {
    let answer = |State(load): State<Load>, Json(body): Json<Value>| async move {
        {
            let mut load = load.lock().expect("lock");
            load.0 += 1;
            load.1 = load.1.max(load.0);
        }
        tokio::time::sleep(Duration::from_millis(150)).await;
        load.lock().expect("lock").0 -= 1;
        let query = body["query"].as_str().unwrap_or_default().to_owned();
        let mut data = json!({
            "viewer": {"login": "ada"},
            "currentUser": {"username": "ada"},
            "rateLimit": {"cost": 1, "remaining": 4000, "limit": 5000},
        });
        for at in (0..GITHUB_BATCH).filter(|at| query.contains(&format!("r{at}: "))) {
            data[format!("r{at}")] = json!({"nameWithOwner": "Acme/app"});
        }
        for at in (0..GITLAB_BATCH).filter(|at| query.contains(&format!("p{at}: "))) {
            data[format!("p{at}")] = json!({"fullPath": "Acme/app"});
        }
        Json(json!({ "data": data }))
    };
    spawn(
        Router::new()
            .route("/graphql", post(answer))
            .with_state(load),
    )
    .await
}

#[tokio::test]
async fn many_repositories_are_asked_about_side_by_side() {
    let names: Vec<String> = (0..25).map(|n| format!("acme/app{n}")).collect();
    let asked: BTreeSet<String> = names.into_iter().collect();

    let load = Load::default();
    let api = slow_host(Arc::clone(&load)).await;
    let read = github(Ok(source(Provider::Github, api)), &[], &asked)
        .await
        .expect("github");
    assert_eq!(read.unseen, Vec::<String>::new());
    assert_eq!(
        load.lock().expect("lock").1,
        3,
        "25 repositories, 10 a query"
    );

    let load = Load::default();
    let api = slow_host(Arc::clone(&load)).await;
    let read = gitlab(&source(Provider::Gitlab, api), &asked)
        .await
        .expect("gitlab");
    assert_eq!(read.unseen, Vec::<String>::new());
    assert_eq!(load.lock().expect("lock").1, AT_ONCE);
}
