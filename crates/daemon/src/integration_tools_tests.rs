use super::*;
use axum::{
    Router,
    extract::{Json as AxJson, Path},
    routing::{get, post},
};
use noyce_core::approval::{Approval, Decider, Decision};
use std::sync::Mutex as StdMutex;

/// Requests that changed something in a fake service: `METHOD path`.
type Writes = Arc<StdMutex<Vec<String>>>;

fn auth(headers: &HeaderMap) -> String {
    headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default()
        .to_owned()
}

/// Every provider's API on one local port. Reads echo the credential they received into
/// titles and bodies, so a test can prove no result carries it.
async fn fake() -> (Apis, Writes) {
    let writes: Writes = Arc::default();
    let w = |writes: &Writes| Arc::clone(writes);
    let (w1, w2, w3, w4, w5, w6, w7) = (
        w(&writes),
        w(&writes),
        w(&writes),
        w(&writes),
        w(&writes),
        w(&writes),
        w(&writes),
    );
    let app = Router::new()
        .route(
            "/github/repos/{o}/{r}/issues",
            get(|headers: HeaderMap| async move {
                let token = auth(&headers);
                AxJson(json!([
                    {"number": 7, "title": format!("Crash on save {token}"), "state": "open", "user": {"login": "ada"},
                     "labels": [{"name": "bug"}], "comments": 2, "updated_at": "2026-12-15T10:00:00Z", "html_url": "https://github.com/acme/app/issues/7"},
                    {"number": 8, "title": "A pull request", "state": "open", "user": {"login": "bob"}, "pull_request": {}, "html_url": "https://github.com/acme/app/pull/8"}
                ]))
            })
            .post(move |headers: HeaderMap, AxJson(body): AxJson<Value>| {
                let w = Arc::clone(&w1);
                async move {
                    w.lock().unwrap().push(format!("POST github issue {} {}", body["title"], auth(&headers)));
                    AxJson(json!({"number": 99, "html_url": "https://github.com/acme/app/issues/99"}))
                }
            }),
        )
        .route(
            "/github/repos/{o}/{r}/issues/{n}",
            get(|headers: HeaderMap| async move {
                AxJson(json!({"number": 7, "title": "Crash on save", "state": "open", "user": {"login": "ada"}, "comments": 2,
                    "body": format!("Steps: open, save. Header was {}", auth(&headers)), "html_url": "https://github.com/acme/app/issues/7"}))
            })
            .patch({
                let w = Arc::clone(&writes);
                move |Path((o, r, n)): Path<(String, String, u64)>, AxJson(body): AxJson<Value>| {
                    let w = Arc::clone(&w);
                    async move {
                        w.lock().unwrap().push(format!("PATCH github issue {o}/{r}#{n} {}", body["state"]));
                        AxJson(json!({"state": body["state"], "html_url": format!("https://github.com/{o}/{r}/issues/{n}")}))
                    }
                }
            }),
        )
        .route(
            "/github/repos/{o}/{r}/issues/{n}/comments",
            get(|| async {
                AxJson(json!([
                    {"user": {"login": "bob"}, "created_at": "2026-12-15T11:00:00Z", "body": "Same here"},
                    {"user": {"login": "ada"}, "created_at": "2026-12-15T12:00:00Z", "body": "Fixed on main?"}
                ]))
            })
            .post(move |headers: HeaderMap, Path((o, r, n)): Path<(String, String, u64)>, AxJson(body): AxJson<Value>| {
                let w = Arc::clone(&w2);
                async move {
                    w.lock().unwrap().push(format!("POST github comment {o}/{r}#{n} {} {}", body["body"], auth(&headers)));
                    AxJson(json!({"id": 555, "html_url": format!("https://github.com/{o}/{r}/issues/{n}#issuecomment-555")}))
                }
            }),
        )
        .route(
            "/github/repos/{o}/{r}/pulls/{n}",
            get(|| async {
                AxJson(json!({"number": 8, "title": "Add retries", "state": "open", "draft": false, "user": {"login": "bob"},
                    "head": {"ref": "feat/retries"}, "base": {"ref": "main"}, "merged": false, "additions": 10, "deletions": 2,
                    "changed_files": 1, "body": "Retries failed saves.", "html_url": "https://github.com/acme/app/pull/8"}))
            }),
        )
        .route(
            "/github/graphql",
            post(|| async {
                AxJson(json!({"data": {"repository": {"pullRequest": {"number": 8, "title": "Add retries",
                    "commits": {"nodes": [{"commit": {"statusCheckRollup": {"contexts": {"nodes": [
                        {"__typename": "CheckRun", "name": "lint", "status": "COMPLETED", "conclusion": "SUCCESS", "databaseId": 1},
                        {"__typename": "CheckRun", "name": "test (macos)", "status": "COMPLETED", "conclusion": "FAILURE",
                         "detailsUrl": "https://github.com/acme/app/actions/runs/11/job/222", "databaseId": 222}
                    ]}}}}]}}}}}))
            }),
        )
        .route(
            "/github/repos/{o}/{r}/actions/jobs/{id}/logs",
            get(|headers: HeaderMap| async move { format!("error: the save test failed {}", auth(&headers)) }),
        )
        .route(
            "/github/user",
            get(|| async { AxJson(json!({"login": "cli-user"})) }),
        )
        .route(
            "/gitlab/projects/{p}/merge_requests",
            get(|Path(p): Path<String>, headers: HeaderMap| async move {
                assert_eq!(p, "group/app");
                AxJson(json!([{"iid": 4, "title": format!("Faster builds {}", auth(&headers)), "state": "opened", "author": {"username": "ada"},
                    "source_branch": "fast", "target_branch": "main", "web_url": "https://gitlab.com/group/app/-/merge_requests/4"}]))
            }),
        )
        .route(
            "/gitlab/projects/{p}/merge_requests/{iid}/notes",
            post(move |Path((p, iid)): Path<(String, u64)>, AxJson(body): AxJson<Value>| {
                let w = Arc::clone(&w3);
                async move {
                    w.lock().unwrap().push(format!("POST gitlab note {p}!{iid} {}", body["body"]));
                    AxJson(json!({"id": 12}))
                }
            }),
        )
        .route(
            "/bitbucket/repositories/{w}/{r}/pullrequests/{id}",
            get(|headers: HeaderMap| async move {
                AxJson(json!({"id": 3, "title": "Tidy", "state": "OPEN", "author": {"display_name": "Ada"},
                    "source": {"branch": {"name": "tidy"}}, "destination": {"branch": {"name": "main"}},
                    "description": format!("{} Seen with {}", "\u{754c}".repeat(5000), auth(&headers)), "links": {"html": {"href": "https://bitbucket.org/acme/app/pull-requests/3"}}}))
            }),
        )
        .route(
            "/bitbucket/repositories/{w}/{r}/pullrequests/{id}/comments",
            get(|| async { AxJson(json!({"values": [{"user": {"display_name": "Bob"}, "created_on": "2026-12-15", "content": {"raw": "Looks good"}}]})) }),
        )
        .route(
            "/atlassian/ex/jira/{cloud}/rest/api/3/search/jql",
            post(|Path(cloud): Path<String>, headers: HeaderMap| async move {
                assert_eq!(cloud, "cloud-1");
                AxJson(json!({"issues": [{"key": "ENG-42", "fields": {"summary": format!("Login fails {}", auth(&headers)),
                    "status": {"name": "To Do"}, "project": {"key": "ENG"}}}]}))
            }),
        )
        .route(
            "/atlassian/ex/jira/{cloud}/rest/api/3/issue/{key}/transitions",
            get(|| async {
                AxJson(json!({"transitions": [{"id": "21", "name": "Start", "to": {"name": "In Progress"}}, {"id": "31", "name": "Done", "to": {"name": "Done"}}]}))
            })
            .post(move |Path((_, key)): Path<(String, String)>, AxJson(body): AxJson<Value>| {
                let w = Arc::clone(&w4);
                async move {
                    w.lock().unwrap().push(format!("POST jira transition {key} {}", body["transition"]["id"]));
                    axum::http::StatusCode::NO_CONTENT
                }
            }),
        )
        .route("/linear/graphql", {
            let w = Arc::clone(&writes);
            post(move |headers: HeaderMap, AxJson(body): AxJson<Value>| {
                let w = Arc::clone(&w);
                async move { linear_fake(&w, &auth(&headers), &body) }
            })
        })
        .route(
            "/gitlab/projects/{p}/issues",
            get(|axum::extract::RawQuery(query): axum::extract::RawQuery| async move {
                assert!(query.unwrap().contains("state=opened"));
                AxJson(json!([{"iid": 5, "title": "Flaky test", "state": "opened", "labels": ["ci"], "assignees": [{"username": "ada"}]}]))
            })
            .post({
                let w = Arc::clone(&writes);
                move |Path(p): Path<String>, AxJson(body): AxJson<Value>| {
                    let w = Arc::clone(&w);
                    async move {
                        w.lock().unwrap().push(format!("POST gitlab issue {p} {} {}", body["title"], body["description"]));
                        AxJson(json!({"iid": 9, "web_url": "https://gitlab.com/group/app/-/issues/9"}))
                    }
                }
            }),
        )
        .route(
            "/gitlab/projects/{p}/issues/{iid}",
            get(|Path((_, iid)): Path<(String, u64)>| async move {
                AxJson(json!({"iid": iid, "title": "Flaky test", "state": "opened"}))
            })
            .put({
                let w = Arc::clone(&writes);
                move |Path((p, iid)): Path<(String, u64)>, AxJson(body): AxJson<Value>| {
                    let w = Arc::clone(&w);
                    async move {
                        w.lock().unwrap().push(format!("PUT gitlab issue {p}#{iid} {}", body["state_event"]));
                        AxJson(json!({"state": "closed", "web_url": "https://gitlab.com/group/app/-/issues/9"}))
                    }
                }
            }),
        )
        .route(
            "/atlassian/ex/jira/{cloud}/rest/api/3/issue/createmeta/{project}/issuetypes",
            get(|Path((_, project)): Path<(String, String)>| async move {
                if project != "ENG" {
                    return (axum::http::StatusCode::NOT_FOUND, AxJson(json!({"errorMessages": ["No project could be found with key"]})));
                }
                (axum::http::StatusCode::OK, AxJson(json!({"issueTypes": [
                    {"id": "10001", "name": "Task", "subtask": false},
                    {"id": "10002", "name": "Bug", "subtask": false},
                    {"id": "10003", "name": "Sub-task", "subtask": true}
                ]})))
            }),
        )
        .route(
            "/atlassian/ex/jira/{cloud}/rest/api/3/issue",
            post({
                let w = Arc::clone(&writes);
                move |AxJson(body): AxJson<Value>| {
                    let w = Arc::clone(&w);
                    async move {
                        let f = &body["fields"];
                        w.lock().unwrap().push(format!("POST jira issue {} {} {} {}", f["project"]["key"], f["issuetype"]["id"], f["summary"], f["description"]["content"][0]["content"][0]["text"]));
                        AxJson(json!({"id": "10500", "key": "ENG-43"}))
                    }
                }
            }),
        )
        .route(
            "/slack/chat.postMessage",
            post(move |headers: HeaderMap, AxJson(body): AxJson<Value>| {
                let w = Arc::clone(&w5);
                async move {
                    w.lock().unwrap().push(format!("POST slack {} {} {}", body["channel"], body["text"], auth(&headers)));
                    AxJson(json!({"ok": true}))
                }
            }),
        )
        .route(
            "/discord/users/@me",
            get(|| async { AxJson(json!({"id": "900", "username": "noyce-helper"})) }),
        )
        .route(
            "/discord/channels/{id}/messages",
            post(move |Path(id): Path<String>, AxJson(body): AxJson<Value>| {
                let w = Arc::clone(&w6);
                async move {
                    w.lock().unwrap().push(format!("POST discord {id} {}", body["content"]));
                    AxJson(json!({"id": "777"}))
                }
            }),
        )
        .fallback(move |uri: axum::http::Uri| {
            let w = Arc::clone(&w7);
            async move {
                w.lock().unwrap().push(format!("UNEXPECTED {uri}"));
                axum::http::StatusCode::NOT_FOUND
            }
        });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("addr"));
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (
        Apis {
            conn: Endpoints {
                broker: base.clone(),
                github_api: format!("{base}/github"),
                gitlab_api: format!("{base}/gitlab"),
                linear_api: format!("{base}/linear"),
                atlassian_api: format!("{base}/atlassian"),
                bitbucket_api: format!("{base}/bitbucket"),
            },
            slack: format!("{base}/slack"),
            discord: format!("{base}/discord"),
            gh_cli: false,
        },
        writes,
    )
}

/// Linear's GraphQL endpoint, answering by which query arrives.
fn linear_fake(w: &Writes, key: &str, body: &Value) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    if key == "lin_api_bad_key" {
        return (
            axum::http::StatusCode::UNAUTHORIZED,
            AxJson(json!({"errors": [{"message": "Authentication required, not authenticated"}]})),
        )
            .into_response();
    }
    let query = body["query"].as_str().unwrap_or_default();
    let vars = &body["variables"];
    let state = |id: &str, name: &str| json!({"id": id, "name": name});
    let data = if query.contains("issues(") {
        w.lock().unwrap().push(format!("linear issues {vars}"));
        json!({"issues": {"pageInfo": {"hasNextPage": true, "endCursor": "c1"}, "nodes": [
            {"identifier": "ENG-12", "title": format!("Polish {key}"), "url": "https://linear.app/acme/issue/ENG-12", "state": {"name": "Todo"}, "team": {"key": "ENG"},
             "assignee": {"name": "Ada"}, "project": {"name": "Shop"}, "labels": {"nodes": [{"name": "bug"}]}}
        ]}})
    } else if query.contains("issueUpdate") {
        w.lock().unwrap().push(format!(
            "linear issueUpdate {} {}",
            vars["id"], vars["state"]
        ));
        json!({"issueUpdate": {"success": true, "issue": {"identifier": "ENG-12", "url": "https://linear.app/acme/issue/ENG-12", "state": {"name": "Done"}}}})
    } else if query.contains("issueCreate") {
        if vars["input"]["title"] == "boom" {
            return AxJson(
                json!({"data": null, "errors": [{"message": "Argument Validation Error"}]}),
            )
            .into_response();
        }
        w.lock()
            .unwrap()
            .push(format!("linear issueCreate {}", vars["input"]));
        json!({"issueCreate": {"success": true, "issue": {"identifier": "ENG-13", "url": "https://linear.app/acme/issue/ENG-13"}}})
    } else if query.contains("teams(") {
        json!({"teams": {"nodes": [
            {"id": "team-eng", "key": "ENG", "name": "Engineering"},
            {"id": "team-ops", "key": "OPS", "name": "Operations"}
        ]}})
    } else if query.contains("issueLabels") {
        assert_eq!(vars["team"], "team-eng");
        json!({"issueLabels": {"nodes": [{"id": "label-bug", "name": "Bug"}, {"id": "label-ui", "name": "UI"}]}})
    } else if query.contains("viewer { id") {
        json!({"viewer": {"id": "user-me", "name": "Ada Lovelace"}})
    } else if query.contains("users(") {
        let users = match vars["q"].as_str() {
            Some("grace@example.com") => {
                json!([{"id": "user-grace", "name": "Grace Hopper", "email": "grace@example.com"}])
            }
            Some("Sam") => {
                json!([{"id": "user-sam1", "name": "Sam"}, {"id": "user-sam2", "name": "Sam"}])
            }
            _ => json!([]),
        };
        json!({"users": {"nodes": users}})
    } else if query.contains("issue(id:") && vars["id"] == "ENG-12" {
        json!({"issue": {"id": "issue-uuid-12", "identifier": "ENG-12", "title": "Polish the editor", "description": "\u{754c}".repeat(5000), "state": {"name": "Todo"},
        "team": {"key": "ENG", "name": "Engineering", "states": {"nodes": [
            state("state-backlog", "Backlog"),
            state("state-todo", "Todo"),
            state("state-progress", "In Progress"),
            state("state-done", "Done")
        ]}}}})
    } else if query.contains("issue(id:") {
        // `issue` is non-null in Linear's schema: an unknown one is an error, not null.
        return AxJson(json!({"data": null, "errors": [{"message": "Entity not found: Issue"}]}))
            .into_response();
    } else {
        w.lock().unwrap().push(format!("UNEXPECTED linear {query}"));
        Value::Null
    };
    AxJson(json!({"data": data})).into_response()
}

fn profile_record(id: &str) -> noyce_core::profiles::Profile {
    let mut profile = noyce_core::profiles::Profile::default_personal("2026-12-16T00:00:00Z");
    profile.id = id.to_owned();
    profile.name = format!("{id} name");
    profile.is_default = false;
    profile
}

/// A database with the profiles `it-{tag}` and `it-{tag}-b`, and a chat host on each.
/// Profile and host ids are unique per test: secrets and approvals are shared between tests.
fn setup(tag: &str) -> (Arc<Mutex<Database>>, String, String) {
    let db = Database::open_in_memory().expect("db");
    let (a, b) = (format!("it-{tag}"), format!("it-{tag}-b"));
    for (profile, host) in [(&a, format!("host-{tag}")), (&b, format!("host-{tag}-b"))] {
        db.save_profile(&profile_record(profile)).expect("profile");
        db.save_conversation_launch(&host, "claude-code", "/work/app", None)
            .expect("launch");
        db.save_conversation_profile(&host, profile)
            .expect("chat profile");
    }
    (Arc::new(Mutex::new(db)), format!("host-{tag}"), a)
}

async fn call(
    db: &Arc<Mutex<Database>>,
    apis: &Apis,
    host: &str,
    tool: &str,
    args: Value,
) -> Result<Value, String> {
    run(db, host, tool, &args, apis, 30).await
}

/// The approval the chat `host` is waiting on.
async fn pending_for(host: &str) -> Approval {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Some(item) = crate::approvals::global()
                .pending()
                .into_iter()
                .find(|item| item.session_id == host)
            {
                return item;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the write is waiting for an approval")
}

fn no_token(value: &impl std::fmt::Display, tokens: &[&str]) {
    let text = value.to_string();
    for token in tokens {
        assert!(!text.contains(token), "{token} leaked in {text}");
    }
}

#[tokio::test]
async fn github_reads_use_the_chats_sign_in_and_never_return_the_token() {
    let (apis, writes) = fake().await;
    let (db, host, profile) = setup("gh-read");
    connections::connect_for_test(
        &*db.lock().await,
        &profile,
        Provider::Github,
        "gh-token-read-1",
        "octo",
        None,
    );
    let list = call(
        &db,
        &apis,
        &host,
        "noyce_github",
        json!({"action": "list_issues", "repo": "acme/app"}),
    )
    .await
    .expect("list");
    let issues = list["issues"].as_array().expect("issues");
    assert_eq!(issues.len(), 1, "pull requests are left out: {list}");
    assert_eq!(issues[0]["number"], 7);
    assert_eq!(issues[0]["labels"], json!(["bug"]));
    let issue = call(
        &db,
        &apis,
        &host,
        "noyce_github",
        json!({"action": "get_issue", "repo": "acme/app", "number": 7}),
    )
    .await
    .expect("issue");
    assert!(
        issue["body"]
            .as_str()
            .unwrap()
            .starts_with("Steps: open, save.")
    );
    assert_eq!(issue["recent_comments"].as_array().unwrap().len(), 2);
    let pr = call(
        &db,
        &apis,
        &host,
        "noyce_github",
        json!({"action": "get_pull_request", "repo": "acme/app", "number": 8}),
    )
    .await
    .expect("pull request");
    assert_eq!(pr["head"], "feat/retries");
    // Asked which check failed, an agent could only tell that one did.
    let checks = call(
        &db,
        &apis,
        &host,
        "noyce_github",
        json!({"action": "get_checks", "repo": "acme/app", "number": 8}),
    )
    .await
    .expect("checks");
    assert_eq!(checks["checks"][0]["name"], "test (macos)");
    let log = checks["checks"][0]["log"].as_str().unwrap();
    assert!(log.contains("the save test failed"), "{log}");
    for result in [&list, &issue, &pr, &checks] {
        no_token(result, &["gh-token-read-1"]);
    }
    let bad = call(
        &db,
        &apis,
        &host,
        "noyce_github",
        json!({"action": "list_issues", "repo": "../etc"}),
    )
    .await
    .expect_err("bad repo");
    assert!(bad.contains("owner/name"), "{bad}");
    assert!(writes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_write_waits_for_approval_that_names_provider_account_target_and_text() {
    let (apis, writes) = fake().await;
    let (db, host, profile) = setup("gh-ask");
    connections::connect_for_test(
        &*db.lock().await,
        &profile,
        Provider::Github,
        "gh-token-ask-1",
        "octo",
        None,
    );
    let text = "Reproduced on main.\nThe fix is in #8.";
    let task = tokio::spawn({
        let (db, apis, host) = (Arc::clone(&db), apis.clone(), host.clone());
        async move {
            call(
                &db,
                &apis,
                &host,
                "noyce_github",
                json!({"action": "comment", "repo": "acme/app", "number": 7, "body": text}),
            )
            .await
        }
    });
    let approval = pending_for(&host).await;
    assert_eq!(approval.tool, "noyce_github");
    assert_eq!(approval.agent, "claude-code");
    assert!(
        approval
            .summary
            .contains("GitHub comment on acme/app#7 as octo"),
        "{}",
        approval.summary
    );
    let detail = approval.detail.clone().expect("detail");
    for part in [
        "Provider: GitHub",
        "Account: octo",
        "Target: acme/app#7",
        text,
    ] {
        assert!(detail.contains(part), "{part} missing from {detail}");
    }
    // Nothing reaches GitHub while the person has not answered.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(writes.lock().unwrap().is_empty());
    assert!(!task.is_finished());
    crate::approvals::global()
        .decide(&approval.id, Decision::Allow, Decider::Phone)
        .expect("allow");
    let done = task.await.expect("join").expect("written");
    assert_eq!(done["outcome"], "approved and done");
    assert_eq!(done["result"]["comment_id"], 555);
    assert_eq!(done["result"]["as"], "octo");
    no_token(&done, &["gh-token-ask-1"]);
    let sent = writes.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(
        sent[0].starts_with("POST github comment acme/app#7"),
        "{sent:?}"
    );
    assert!(sent[0].ends_with("Bearer gh-token-ask-1"), "{sent:?}");
}

#[tokio::test]
async fn a_denied_or_unanswered_write_sends_nothing() {
    let (apis, writes) = fake().await;
    let (db, host, profile) = setup("gh-deny");
    connections::connect_for_test(
        &*db.lock().await,
        &profile,
        Provider::Github,
        "gh-token-deny-1",
        "octo",
        None,
    );
    let args = json!({"action": "create_issue", "repo": "acme/app", "title": "Flaky test", "body": "It fails one run in ten."});
    let task = tokio::spawn({
        let (db, apis, host, args) = (Arc::clone(&db), apis.clone(), host.clone(), args.clone());
        async move { call(&db, &apis, &host, "noyce_github", args).await }
    });
    let approval = pending_for(&host).await;
    assert!(
        approval
            .detail
            .as_deref()
            .unwrap()
            .contains("Title: Flaky test\n\nIt fails one run in ten.")
    );
    crate::approvals::global()
        .decide(&approval.id, Decision::Deny, Decider::Console)
        .expect("deny");
    let denied = task.await.expect("join").expect("not an error");
    assert_eq!(denied["outcome"], "denied");
    assert!(
        denied["message"]
            .as_str()
            .unwrap()
            .contains("Nothing was sent")
    );

    let started = std::time::Instant::now();
    let timed_out = run(&db, &host, "noyce_github", &args, &apis, 1)
        .await
        .expect("not an error");
    assert_eq!(timed_out["outcome"], "timed out");
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(
        writes.lock().unwrap().is_empty(),
        "{:?}",
        writes.lock().unwrap()
    );
}

#[tokio::test]
async fn policy_off_hides_writes_and_allow_skips_the_question() {
    let (apis, writes) = fake().await;
    let (db, host, profile) = setup("gh-policy");
    connections::connect_for_test(
        &*db.lock().await,
        &profile,
        Provider::Github,
        "gh-token-policy-1",
        "octo",
        None,
    );
    let comment = json!({"action": "comment", "repo": "acme/app", "number": 7, "body": "Done."});
    set_policy(&*db.lock().await, &profile, Tool::Github, Policy::Off).expect("off");
    let off = call(&db, &apis, &host, "noyce_github", comment.clone())
        .await
        .expect_err("refused");
    assert!(off.contains("Settings > GitHub > Agent tools"), "{off}");
    // Reads still work, and other providers keep their own policy.
    call(
        &db,
        &apis,
        &host,
        "noyce_github",
        json!({"action": "list_issues", "repo": "acme/app"}),
    )
    .await
    .expect("read");
    assert_eq!(
        chat_policies(&*db.lock().await, &host).get("slack"),
        Some(&Policy::Ask)
    );

    set_policy(&*db.lock().await, &profile, Tool::Github, Policy::Allow).expect("allow");
    let done = call(&db, &apis, &host, "noyce_github", comment)
        .await
        .expect("written");
    assert_eq!(done["outcome"], "done");
    assert!(
        !crate::approvals::global()
            .pending()
            .iter()
            .any(|item| item.session_id == host)
    );
    assert_eq!(writes.lock().unwrap().len(), 1);

    // Even when allowed, text that looks like a secret is not sent.
    let secret = call(&db, &apis, &host, "noyce_github",
        json!({"action": "comment", "repo": "acme/app", "number": 7, "body": "use ghp_abcdefghijklmnopqrstuvwxyz0123456789"}))
        .await
        .expect_err("refused");
    assert!(secret.contains("password, token or key"), "{secret}");
    assert_eq!(writes.lock().unwrap().len(), 1);
}

/// An Allow chosen when a tool could do fewer writes (Linear and GitLab could only comment,
/// Jira could not create issues) does not cover the writes added since: it asks first again
/// until the person chooses Allow again, and Settings hears which tools that is.
#[tokio::test]
async fn an_allow_covers_only_the_writes_it_was_chosen_for() {
    let (db, _host, profile) = setup("allow-lapse");
    {
        let guard = db.lock().await;
        // Saved before Noyce noted what an Allow covers.
        let old = json!({"github": "allow", "gitlab": "allow", "bitbucket": "allow",
            "jira": "allow", "linear": "allow", "slack": "allow", "discord": "off"});
        guard
            .set_profile_pref(&profile, POLICY_PREF, &old.to_string())
            .expect("old policy");
        let now = policies(&guard, &profile);
        for (tool, policy) in [
            ("github", Policy::Ask),
            ("gitlab", Policy::Ask),
            ("jira", Policy::Ask),
            ("linear", Policy::Ask),
            ("bitbucket", Policy::Allow),
            ("slack", Policy::Allow),
            ("discord", Policy::Off),
        ] {
            assert_eq!(now[tool], policy, "{tool}");
        }
        assert_eq!(
            lapsed_allows(&guard, &profile),
            ["github", "gitlab", "jira", "linear"]
        );
        // A write list noted with an Allow that lacks a write the tool has now.
        guard
            .set_profile_pref(
                &profile,
                ALLOWED_PREF,
                &json!({"linear": ["comment", "create_issue"]}).to_string(),
            )
            .expect("covered");
        assert_eq!(policies(&guard, &profile)["linear"], Policy::Ask);
    }
    let reply = remote_command(
        &db,
        &json!({"type": "agent_tool_policy", "profile_id": profile}),
    )
    .await;
    assert_eq!(reply["policies"]["linear"], "ask", "{reply}");
    assert_eq!(
        reply["allow_lapsed"],
        json!(["github", "gitlab", "jira", "linear"])
    );
    // Choosing Allow again covers every write the tool has now.
    let reply = remote_command(
        &db,
        &json!({"type": "agent_tool_policy_set", "profile_id": profile, "provider": "linear", "policy": "allow"}),
    )
    .await;
    assert_eq!(reply["policies"]["linear"], "allow", "{reply}");
    assert_eq!(
        reply["policies"]["github"], "ask",
        "the others are unchanged"
    );
    assert_eq!(reply["allow_lapsed"], json!(["github", "gitlab", "jira"]));
}

#[tokio::test]
async fn each_chat_uses_only_its_own_profile_and_says_what_is_missing() {
    let (apis, writes) = fake().await;
    let (db, _, profile) = setup("iso");
    let other_host = "host-iso-b";
    // Every provider is set up in the first profile only.
    {
        let guard = db.lock().await;
        for provider in Provider::ALL {
            connections::connect_for_test(&guard, &profile, provider, "iso-token-1", "octo", None);
        }
    }
    let store = crate::profiles::integration_secrets();
    for key in [
        crate::slack::SLACK_SECRET_KEY,
        crate::bot_inbound::DISCORD_TOKEN_KEY,
        "linear_api_key",
    ] {
        crate::profiles::save_profile_secret_with(store, &profile, key, "xoxb-iso-secret-1")
            .expect("secret");
    }
    let calls = [
        (
            "noyce_github",
            json!({"action": "list_issues", "repo": "acme/app"}),
        ),
        (
            "noyce_gitlab",
            json!({"action": "list_merge_requests", "project": "group/app"}),
        ),
        (
            "noyce_bitbucket",
            json!({"action": "get_pull_request", "repo": "acme/app", "id": 3}),
        ),
        (
            "noyce_jira",
            json!({"action": "search", "jql": "project = ENG"}),
        ),
        (
            "noyce_linear",
            json!({"action": "list_issues", "mine": true}),
        ),
        (
            "noyce_slack",
            json!({"action": "post_message", "channel": "#builds", "text": "hi"}),
        ),
        (
            "noyce_discord",
            json!({"action": "post_message", "channel_id": "123456789012345678", "text": "hi"}),
        ),
    ];
    for (tool, args) in calls {
        let name = Tool::from_tool_name(tool).unwrap().name();
        let error = call(&db, &apis, other_host, tool, args)
            .await
            .expect_err("no credentials in this profile");
        assert!(
            error.contains(&format!(
                "{name} is not connected for this chat's profile (it-iso-b name)"
            )),
            "{error}"
        );
        assert!(error.contains(&format!("Settings > {name}")), "{error}");
        assert!(!error.contains('\u{2014}'));
    }
    assert!(
        writes.lock().unwrap().is_empty(),
        "{:?}",
        writes.lock().unwrap()
    );
    let unhosted = call(
        &db,
        &apis,
        "",
        "noyce_github",
        json!({"action": "list_issues", "repo": "a/b"}),
    )
    .await
    .expect_err("no chat");
    assert_eq!(unhosted, NOT_HOSTED);
}

#[tokio::test]
async fn the_other_providers_read_and_write_through_their_own_clients() {
    let (apis, writes) = fake().await;
    let (db, host, profile) = setup("multi");
    {
        let guard = db.lock().await;
        connections::connect_for_test(
            &guard,
            &profile,
            Provider::Gitlab,
            "gl-token-1",
            "gl-ada",
            None,
        );
        connections::connect_for_test(
            &guard,
            &profile,
            Provider::Bitbucket,
            "bb-token-1",
            "bb-ada",
            None,
        );
        connections::connect_for_test(
            &guard,
            &profile,
            Provider::Jira,
            "jira-token-1",
            "ada@example.com",
            Some(connections::Site {
                url: "https://acme.atlassian.net".to_owned(),
                cloud_id: "cloud-1".to_owned(),
                name: None,
            }),
        );
        for tool in Tool::ALL {
            set_policy(&guard, &profile, tool, Policy::Allow).expect("allow");
        }
        set_policy(&guard, &profile, Tool::Discord, Policy::Ask).expect("ask");
    }
    let store = crate::profiles::integration_secrets();
    crate::profiles::save_profile_secret_with(
        store,
        &profile,
        "linear_api_key",
        "lin_api_pasted_key_1",
    )
    .expect("linear");
    crate::profiles::save_profile_secret_with(
        store,
        &profile,
        crate::slack::SLACK_SECRET_KEY,
        "xoxb-slack-token-1",
    )
    .expect("slack");
    crate::profiles::save_profile_secret_with(
        store,
        &profile,
        crate::bot_inbound::DISCORD_TOKEN_KEY,
        "discord-token-1.abc.def",
    )
    .expect("discord");
    let tokens = [
        "gl-token-1",
        "bb-token-1",
        "jira-token-1",
        "lin_api_pasted_key_1",
        "xoxb-slack-token-1",
        "discord-token-1.abc.def",
    ];

    let mrs = call(
        &db,
        &apis,
        &host,
        "noyce_gitlab",
        json!({"action": "list_merge_requests", "project": "group/app"}),
    )
    .await
    .expect("gitlab");
    assert_eq!(mrs["merge_requests"][0]["iid"], 4);
    let note = call(
        &db,
        &apis,
        &host,
        "noyce_gitlab",
        json!({"action": "comment", "project": "group/app", "iid": 4, "body": "Ship it"}),
    )
    .await
    .expect("gitlab note");
    assert_eq!(note["result"]["as"], "gl-ada");

    let pr = call(
        &db,
        &apis,
        &host,
        "noyce_bitbucket",
        json!({"action": "get_pull_request", "repo": "acme/app", "id": 3}),
    )
    .await
    .expect("bitbucket");
    assert_eq!(pr["title"], "Tidy");
    assert!(
        pr["description"]
            .as_str()
            .unwrap()
            .starts_with(&"\u{754c}".repeat(5000))
    );
    assert_eq!(pr["recent_comments"][0]["body"], "Looks good");

    let found = call(
        &db,
        &apis,
        &host,
        "noyce_jira",
        json!({"action": "search", "jql": "project = ENG", "limit": 500}),
    )
    .await
    .expect("jira");
    assert_eq!(found["issues"][0]["key"], "ENG-42");
    assert_eq!(
        found["issues"][0]["url"],
        "https://acme.atlassian.net/browse/ENG-42"
    );
    let moved = call(
        &db,
        &apis,
        &host,
        "noyce_jira",
        json!({"action": "transition", "key": "eng-42", "transition": "done"}),
    )
    .await
    .expect("transition");
    assert_eq!(moved["result"]["to_status"], "Done");
    let missing = call(
        &db,
        &apis,
        &host,
        "noyce_jira",
        json!({"action": "transition", "key": "ENG-42", "transition": "Archive"}),
    )
    .await
    .expect_err("no such transition");
    assert!(missing.contains("Available: Start, Done."), "{missing}");

    let mine = call(
        &db,
        &apis,
        &host,
        "noyce_linear",
        json!({"action": "list_issues", "mine": true}),
    )
    .await
    .expect("linear, with the pasted key");
    assert_eq!(mine["issues"][0]["id"], "ENG-12");

    let full = call(
        &db,
        &apis,
        &host,
        "noyce_linear",
        json!({"action": "get_issue", "id": "ENG-12"}),
    )
    .await
    .expect("full Linear issue");
    assert_eq!(full["description"], "\u{754c}".repeat(5000));
    // Everyone's, by a word or a state of their own: what an agent cannot see it calls impossible.
    let args = json!({"action": "list_issues", "state": "Todo", "query": "shop", "after": "c0", "limit": 1});
    let all = call(&db, &apis, &host, "noyce_linear", args)
        .await
        .expect("everyone's");
    let issue = &all["issues"][0];
    assert_eq!(
        (&issue["assignee"], &issue["project"], &issue["labels"]),
        (&json!("Ada"), &json!("Shop"), &json!(["bug"]))
    );
    assert_eq!(all["next"], "c1", "{all}");
    let asked = writes
        .lock()
        .unwrap()
        .iter()
        .filter(|it| it.starts_with("linear issues"))
        .cloned()
        .collect::<Vec<_>>();
    writes
        .lock()
        .unwrap()
        .retain(|it| !it.starts_with("linear issues"));
    assert!(asked[0].contains("isMe"), "{asked:?}");
    assert!(!asked[1].contains("isMe"), "{asked:?}");
    for part in ["\"eqIgnoreCase\":\"Todo\"", "\"shop\"", "\"after\":\"c0\""] {
        assert!(asked[1].contains(part), "{part}: {asked:?}");
    }
    let args = json!({"action": "list_issues", "project": "group/app", "limit": 1});
    let gitlab = call(&db, &apis, &host, "noyce_gitlab", args)
        .await
        .expect("gitlab issues");
    assert_eq!(gitlab["issues"][0]["iid"], 5);
    // A full page is not the whole list, and is never told as one.
    assert!(gitlab["note"].as_str().unwrap().contains("first 1"));

    let posted = call(
        &db,
        &apis,
        &host,
        "noyce_slack",
        json!({"action": "post_message", "channel": "#builds", "text": "Build is green"}),
    )
    .await
    .expect("slack");
    assert_eq!(posted["outcome"], "done");

    let task = tokio::spawn({
        let (db, apis, host) = (Arc::clone(&db), apis.clone(), host.clone());
        async move {
            call(&db, &apis, &host, "noyce_discord", json!({"action": "post_message", "channel_id": "123456789012345678", "text": "Deployed"})).await
        }
    });
    let approval = pending_for(&host).await;
    assert!(
        approval.summary.contains(
            "Discord post message on channel 123456789012345678 as the noyce-helper Discord bot"
        ),
        "{}",
        approval.summary
    );
    crate::approvals::global()
        .decide(&approval.id, Decision::Allow, Decider::Console)
        .expect("allow");
    let discord = task.await.expect("join").expect("discord");
    assert_eq!(discord["result"]["message_id"], "777");

    for result in [&mrs, &note, &pr, &found, &moved, &mine, &posted, &discord] {
        no_token(result, &tokens);
    }
    let sent = writes.lock().unwrap().clone();
    assert_eq!(sent.len(), 4, "{sent:?}");
    assert!(
        sent.iter()
            .any(|s| s == "POST gitlab note group/app!4 \"Ship it\""),
        "{sent:?}"
    );
    assert!(
        sent.iter()
            .any(|s| s == "POST jira transition ENG-42 \"31\""),
        "{sent:?}"
    );
    assert!(
        sent.iter()
            .any(|s| s == "POST slack \"#builds\" \"Build is green\" Bearer xoxb-slack-token-1"),
        "{sent:?}"
    );
    assert!(
        sent.iter()
            .any(|s| s == "POST discord 123456789012345678 \"Deployed\""),
        "{sent:?}"
    );
}

#[tokio::test]
async fn the_loopback_route_needs_the_daemon_token_and_the_settings_commands_round_trip() {
    use tower::ServiceExt as _;
    let (db, host, profile) = setup("route");
    db.lock()
        .await
        .set_active_profile_id(&profile)
        .expect("active");
    let state = AppState {
        db: Arc::clone(&db),
        bearer_token: "tools-test-token".to_owned(),
        orchestrator: None,
        remote: Arc::new(crate::remote::RemoteManager::new()),
    };
    let app = crate::api::build_router(state);
    let request = |token: &str, body: Value| {
        axum::http::Request::builder()
            .method("POST")
            .uri("/api/v1/agent-tools/call")
            .header("host", "127.0.0.1")
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .expect("request")
    };
    let body = json!({"session_id": host, "tool": "noyce_gitlab", "arguments": {"action": "list_merge_requests", "project": "group/app"}});
    let refused = app
        .clone()
        .oneshot(request("wrong", body.clone()))
        .await
        .expect("response");
    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    let answered = app
        .clone()
        .oneshot(request("tools-test-token", body))
        .await
        .expect("response");
    assert_eq!(answered.status(), StatusCode::OK);
    let reply: Value = serde_json::from_slice(
        &axum::body::to_bytes(answered.into_body(), 65536)
            .await
            .expect("body"),
    )
    .expect("json");
    assert_eq!(reply["ok"], false);
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("Settings > GitLab"),
        "{reply}"
    );

    let read = remote_command(&db, &json!({"type": "agent_tool_policy"})).await;
    assert_eq!(read["profile_id"], profile.as_str());
    assert_eq!(read["policies"]["gitlab"], "ask");
    let set = remote_command(
        &db,
        &json!({"type": "agent_tool_policy_set", "provider": "gitlab", "policy": "off"}),
    )
    .await;
    assert_eq!(set["policies"]["gitlab"], "off");
    assert_eq!(set["policies"]["github"], "ask");
    let bad = remote_command(
        &db,
        &json!({"type": "agent_tool_policy_set", "provider": "gitlab", "policy": "sometimes"}),
    )
    .await;
    assert_eq!(bad["type"], "error");
    let off = app
        .oneshot(request("tools-test-token", json!({"session_id": host, "tool": "noyce_gitlab", "arguments": {"action": "comment", "project": "group/app", "iid": 4, "body": "x"}})))
        .await
        .expect("response");
    let reply: Value = serde_json::from_slice(
        &axum::body::to_bytes(off.into_body(), 65536)
            .await
            .expect("body"),
    )
    .expect("json");
    assert!(
        reply["error"]
            .as_str()
            .unwrap()
            .contains("Agent writes to GitLab are off"),
        "{reply}"
    );
}

#[test]
fn off_hides_write_actions_and_removes_write_only_tools() {
    let mut tools = definitions();
    assert_eq!(tools.len(), Tool::ALL.len());
    for tool in &tools {
        assert_eq!(
            tool["annotations"]["openWorldHint"], true,
            "{}",
            tool["name"]
        );
        assert_eq!(
            tool["annotations"]["destructiveHint"], false,
            "{}",
            tool["name"]
        );
        assert!(!tool.to_string().contains('\u{2014}'));
    }
    let mut policies = BTreeMap::new();
    policies.insert("github".to_owned(), Policy::Off);
    policies.insert("slack".to_owned(), Policy::Off);
    apply_policies(&mut tools, &policies);
    assert!(!tools.iter().any(|t| t["name"] == "noyce_slack"));
    let github = tools
        .iter()
        .find(|t| t["name"] == "noyce_github")
        .expect("github");
    assert_eq!(
        github["inputSchema"]["properties"]["action"]["enum"],
        json!([
            "list_issues",
            "get_issue",
            "list_pull_requests",
            "get_pull_request",
            "get_checks"
        ])
    );
    assert_eq!(github["annotations"]["readOnlyHint"], true);
    let jira = tools
        .iter()
        .find(|t| t["name"] == "noyce_jira")
        .expect("jira");
    assert_eq!(
        jira["inputSchema"]["properties"]["action"]["enum"],
        json!([
            "search",
            "get_issue",
            "comment",
            "transition",
            "create_issue"
        ])
    );
    let linear = tools
        .iter()
        .find(|t| t["name"] == "noyce_linear")
        .expect("linear");
    assert_eq!(
        linear["inputSchema"]["properties"]["action"]["enum"],
        json!([
            "list_issues",
            "get_issue",
            "comment",
            "create_issue",
            "set_issue_state"
        ])
    );
}

/// A profile signed in to every tracker, with the given policy for each.
async fn trackers(tag: &str, policy: Policy) -> (Apis, Writes, Arc<Mutex<Database>>, String) {
    let (apis, writes) = fake().await;
    let (db, host, profile) = setup(tag);
    {
        let guard = db.lock().await;
        connections::connect_for_test(
            &guard,
            &profile,
            Provider::Github,
            &format!("gh-{tag}-token"),
            "octo",
            None,
        );
        connections::connect_for_test(
            &guard,
            &profile,
            Provider::Gitlab,
            &format!("gl-{tag}-token"),
            "gl-ada",
            None,
        );
        connections::connect_for_test(
            &guard,
            &profile,
            Provider::Jira,
            &format!("jira-{tag}-token"),
            "ada@example.com",
            Some(connections::Site {
                url: "https://acme.atlassian.net".to_owned(),
                cloud_id: "cloud-1".to_owned(),
                name: None,
            }),
        );
        for tool in Tool::ALL {
            set_policy(&guard, &profile, tool, policy).expect("policy");
        }
    }
    crate::profiles::save_profile_secret_with(
        crate::profiles::integration_secrets(),
        &profile,
        "linear_api_key",
        &format!("lin_api_{tag}_key"),
    )
    .expect("linear");
    (apis, writes, db, host)
}

/// Every issue-tracker write that changes a state or creates an issue, with the request the
/// fake service records when it runs.
fn tracker_writes() -> Vec<(&'static str, Value, &'static str)> {
    vec![
        (
            "noyce_github",
            json!({"action": "set_issue_state", "repo": "acme/app", "number": 7, "state": "closed"}),
            "PATCH github issue acme/app#7 \"closed\"",
        ),
        (
            "noyce_gitlab",
            json!({"action": "create_issue", "project": "group/app", "title": "Flaky test", "body": "One run in ten."}),
            "POST gitlab issue group/app \"Flaky test\" \"One run in ten.\"",
        ),
        (
            "noyce_gitlab",
            json!({"action": "set_issue_state", "project": "group/app", "iid": 9, "state": "closed"}),
            "PUT gitlab issue group/app#9 \"close\"",
        ),
        (
            "noyce_jira",
            json!({"action": "create_issue", "project": "eng", "summary": "Login fails", "body": "On Safari.", "issue_type": "bug"}),
            "POST jira issue \"ENG\" \"10002\" \"Login fails\" \"On Safari.\"",
        ),
        (
            "noyce_linear",
            json!({"action": "set_issue_state", "id": "ENG-12", "state": "done"}),
            "linear issueUpdate \"issue-uuid-12\" \"state-done\"",
        ),
        (
            "noyce_linear",
            json!({"action": "create_issue", "team": "eng", "title": "Polish", "body": "Tighten spacing."}),
            "linear issueCreate {\"description\":\"Tighten spacing.\",\"teamId\":\"team-eng\",\"title\":\"Polish\"}",
        ),
    ]
}

#[tokio::test]
async fn tracker_state_and_create_writes_ask_first_and_send_nothing_until_allowed() {
    let (apis, writes, db, host) = trackers("tw-ask", Policy::Ask).await;
    for (tool, args, request) in tracker_writes() {
        let state_change = args["action"] == "set_issue_state";
        let task = tokio::spawn({
            let (db, apis, host) = (Arc::clone(&db), apis.clone(), host.clone());
            async move { call(&db, &apis, &host, tool, args).await }
        });
        let approval = pending_for(&host).await;
        assert_eq!(approval.tool, tool);
        // A state change names the issue by its title, on every tracker.
        if state_change {
            let detail = approval.detail.clone().expect("detail");
            let title = match tool {
                "noyce_github" => "Close: Crash on save",
                "noyce_gitlab" => "Close: Flaky test",
                _ => "Move from Todo to Done: Polish the editor",
            };
            assert!(detail.contains(title), "{tool}: {detail}");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            writes.lock().unwrap().is_empty(),
            "{tool} wrote before the answer"
        );
        assert!(!task.is_finished());
        crate::approvals::global()
            .decide(&approval.id, Decision::Allow, Decider::Console)
            .expect("allow");
        let done = task.await.expect("join").expect("written");
        assert_eq!(done["outcome"], "approved and done", "{tool}: {done}");
        assert_eq!(
            writes.lock().unwrap().drain(..).collect::<Vec<_>>(),
            [request]
        );
    }
}

#[tokio::test]
async fn tracker_state_and_create_writes_run_when_allowed_and_are_refused_when_off() {
    let (apis, writes, db, host) = trackers("tw-allow", Policy::Allow).await;
    for (tool, args, request) in tracker_writes() {
        let done = call(&db, &apis, &host, tool, args).await.expect("written");
        assert_eq!(done["outcome"], "done", "{tool}: {done}");
        no_token(
            &done,
            &[
                "gh-tw-allow-token",
                "gl-tw-allow-token",
                "jira-tw-allow-token",
                "lin_api_tw-allow_key",
            ],
        );
        assert_eq!(
            writes.lock().unwrap().drain(..).collect::<Vec<_>>(),
            [request]
        );
    }
    assert!(
        !crate::approvals::global()
            .pending()
            .iter()
            .any(|a| a.session_id == host)
    );

    let (apis, writes, db, host) = trackers("tw-off", Policy::Off).await;
    for (tool, args, _) in tracker_writes() {
        let refused = call(&db, &apis, &host, tool, args).await.expect_err("off");
        assert!(
            refused.contains("are off for this chat's profile"),
            "{refused}"
        );
    }
    assert!(
        writes.lock().unwrap().is_empty(),
        "{:?}",
        writes.lock().unwrap()
    );
}

#[tokio::test]
async fn linear_moves_an_issue_by_state_name_or_id_and_creates_issues_with_optional_fields() {
    let (apis, writes, db, host) = trackers("lin-w", Policy::Allow).await;
    let run = |args: Value| {
        let (db, apis, host) = (Arc::clone(&db), apis.clone(), host.clone());
        async move { call(&db, &apis, &host, "noyce_linear", args).await }
    };
    let by_name = run(json!({"action": "set_issue_state", "id": "ENG-12", "state": "in progress"}))
        .await
        .expect("by name");
    assert_eq!(by_name["result"]["from"], "Todo");
    run(json!({"action": "set_issue_state", "id": "ENG-12", "state": "state-done"}))
        .await
        .expect("by id");
    let created = run(json!({"action": "create_issue", "team": "Engineering", "title": "Crash on save",
        "body": "Steps: open, save.", "assignee": "me", "labels": ["bug", "UI", "Bug"], "priority": "high"}))
        .await
        .expect("create");
    assert_eq!(created["result"]["id"], "ENG-13");
    assert_eq!(created["result"]["team"], "ENG");
    let with_email = run(json!({"action": "create_issue", "team": "ENG", "title": "Docs", "assignee": "grace@example.com"}))
        .await
        .expect("by email");
    assert_eq!(with_email["outcome"], "done");
    let sent = writes.lock().unwrap().clone();
    assert_eq!(
        sent[0],
        "linear issueUpdate \"issue-uuid-12\" \"state-progress\""
    );
    assert_eq!(
        sent[1],
        "linear issueUpdate \"issue-uuid-12\" \"state-done\""
    );
    let input: Value =
        serde_json::from_str(sent[2].trim_start_matches("linear issueCreate ")).expect("input");
    assert_eq!(
        input,
        json!({"teamId": "team-eng", "title": "Crash on save", "description": "Steps: open, save.",
            "assigneeId": "user-me", "labelIds": ["label-bug", "label-ui"], "priority": 2})
    );
    assert!(
        sent[3].contains("\"assigneeId\":\"user-grace\""),
        "{sent:?}"
    );
    assert_eq!(sent.len(), 4, "{sent:?}");
}

#[tokio::test]
async fn tracker_writes_explain_what_is_wrong_and_send_nothing() {
    let (apis, writes, db, host) = trackers("tw-err", Policy::Allow).await;
    let cases = [
        (
            "noyce_linear",
            json!({"action": "set_issue_state", "id": "ENG-12", "state": "Archived"}),
            "ENG-12's team (ENG) has no workflow state 'Archived'. Pass state as one of: Backlog, Todo, In Progress, Done.",
        ),
        (
            "noyce_linear",
            json!({"action": "set_issue_state", "id": "ENG-404", "state": "Done"}),
            "Linear refused the request: Entity not found: Issue",
        ),
        (
            "noyce_linear",
            json!({"action": "create_issue", "team": "DESIGN", "title": "x"}),
            "Linear has no team 'DESIGN' that this account can see. Pass team as one of: ENG, OPS.",
        ),
        (
            "noyce_linear",
            json!({"action": "create_issue", "team": "ENG", "title": "x", "labels": ["Bug", "Perf"]}),
            "Linear has no label 'Perf' for team ENG. Pass labels from: Bug, UI.",
        ),
        (
            "noyce_linear",
            json!({"action": "create_issue", "team": "ENG", "title": "x", "assignee": "nobody@example.com"}),
            "Linear has no user 'nobody@example.com'",
        ),
        (
            "noyce_linear",
            json!({"action": "create_issue", "team": "ENG", "title": "x", "assignee": "Sam"}),
            "'Sam' matches more than one Linear user (Sam, Sam). Pass their email instead.",
        ),
        (
            "noyce_linear",
            json!({"action": "create_issue", "team": "ENG", "title": "x", "priority": "asap"}),
            "priority 'asap' is not one of none, urgent, high, medium or low.",
        ),
        (
            "noyce_linear",
            json!({"action": "create_issue", "team": "ENG", "title": "boom"}),
            "Linear refused the request: Argument Validation Error",
        ),
        (
            "noyce_linear",
            json!({"action": "create_issue", "team": "ENG", "title": "  "}),
            "Missing title.",
        ),
        (
            "noyce_jira",
            json!({"action": "create_issue", "project": "OPS", "summary": "x"}),
            "Jira has no project OPS that ada@example.com on acme.atlassian.net can create issues in.",
        ),
        (
            "noyce_jira",
            json!({"action": "create_issue", "project": "ENG", "summary": "x", "issue_type": "Epic"}),
            "Jira project ENG has no issue type 'Epic' for a new issue. Pass issue_type as one of: Task, Bug.",
        ),
        (
            "noyce_github",
            json!({"action": "set_issue_state", "repo": "acme/app", "number": 7, "state": "all"}),
            "state 'all' is not open or closed.",
        ),
        (
            "noyce_gitlab",
            json!({"action": "set_issue_state", "project": "group/app", "iid": 9, "state": "merged"}),
            "state 'merged' is not opened or closed.",
        ),
    ];
    for (tool, args, expected) in cases {
        let error = call(&db, &apis, &host, tool, args)
            .await
            .expect_err("refused");
        assert!(error.contains(expected), "{tool}: {error}");
    }
    assert!(
        writes.lock().unwrap().is_empty(),
        "{:?}",
        writes.lock().unwrap()
    );

    // A key Linear does not accept is named as such, and never repeated.
    crate::profiles::save_profile_secret_with(
        crate::profiles::integration_secrets(),
        "it-tw-err",
        "linear_api_key",
        "lin_api_bad_key",
    )
    .expect("key");
    let bad = call(
        &db,
        &apis,
        &host,
        "noyce_linear",
        json!({"action": "create_issue", "team": "ENG", "title": "x"}),
    )
    .await
    .expect_err("401");
    assert!(
        bad.contains("did not accept the saved sign-in or token (HTTP 401)"),
        "{bad}"
    );
    no_token(&bad, &["lin_api_bad_key"]);
}

#[derive(Clone, Default)]
struct LogBuf(Arc<StdMutex<Vec<u8>>>);

impl std::io::Write for LogBuf {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn tracker_writes_never_log_a_token() {
    let logs = LogBuf::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer({
            let logs = logs.clone();
            move || logs.clone()
        })
        .finish();
    // Process-wide: a thread-local subscriber races other test threads over tracing's
    // callsite cache and can miss events. No other test in this crate sets one.
    tracing::subscriber::set_global_default(subscriber).expect("the only global subscriber");
    let (apis, _writes, db, host) = trackers("tw-log", Policy::Ask).await;
    for (tool, args, _) in tracker_writes() {
        let task = tokio::spawn({
            let (db, apis, host) = (Arc::clone(&db), apis.clone(), host.clone());
            async move { call(&db, &apis, &host, tool, args).await }
        });
        let approval = pending_for(&host).await;
        crate::approvals::global()
            .decide(&approval.id, Decision::Allow, Decider::Console)
            .expect("allow");
        task.await.expect("join").expect("written");
    }
    let text = String::from_utf8(logs.0.lock().unwrap().clone()).expect("utf8");
    assert!(
        text.contains("approval decided"),
        "the capture saw the run: {text}"
    );
    no_token(
        &text,
        &[
            "gh-tw-log-token",
            "gl-tw-log-token",
            "jira-tw-log-token",
            "lin_api_tw-log_key",
        ],
    );
}

#[tokio::test]
async fn a_policy_save_finishes_when_the_window_goes_away_while_it_waits() {
    use tower::ServiceExt as _;
    let (db, _host, profile) = setup("gone");
    db.lock()
        .await
        .set_active_profile_id(&profile)
        .expect("active");
    let app = crate::api::build_router(AppState {
        db: Arc::clone(&db),
        bearer_token: "tools-test-token".to_owned(),
        orchestrator: None,
        remote: Arc::new(crate::remote::RemoteManager::new()),
    });
    let save = axum::http::Request::builder()
        .method("POST")
        .uri("/api/v1/command")
        .header("host", "127.0.0.1")
        .header("authorization", "Bearer tools-test-token")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(
            json!({"type": "agent_tool_policy_set", "provider": "gitlab", "policy": "off"})
                .to_string(),
        ))
        .expect("request");
    // Another write holds the database; the window reloads before the save gets its turn.
    let busy = db.lock().await;
    let dropped = tokio::time::timeout(Duration::from_millis(200), app.oneshot(save)).await;
    assert!(dropped.is_err(), "the request should still be waiting");
    drop(busy);
    let saved = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if policies(&*db.lock().await, &profile).get("gitlab") == Some(&Policy::Off) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(saved.is_ok(), "the save was dropped with the request");
}

/// A policy that cannot be saved leaves a lapsed Allow lapsed: the writes an Allow covers are
/// noted only once the policy itself is saved, never before.
#[test]
fn a_failed_save_never_turns_a_lapsed_allow_into_a_full_one() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("noyce.db");
    let db = Database::open(&path).expect("db");
    db.set_profile_pref("work", POLICY_PREF, &json!({"github": "allow"}).to_string())
        .expect("old policy");
    assert_eq!(policies(&db, "work")["github"], Policy::Ask);
    rusqlite::Connection::open(&path)
        .expect("conn")
        .execute_batch(
            "CREATE TRIGGER no_policy_insert BEFORE INSERT ON desktop_preferences
               WHEN NEW.key LIKE '%agent_tool_policy' BEGIN SELECT RAISE(ABORT, 'disk full'); END;
             CREATE TRIGGER no_policy_update BEFORE UPDATE ON desktop_preferences
               WHEN NEW.key LIKE '%agent_tool_policy' BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
        )
        .expect("trigger");
    assert!(set_policy(&db, "work", Tool::Github, Policy::Off).is_err());
    assert_eq!(policies(&db, "work")["github"], Policy::Ask);
}

#[tokio::test]
async fn a_phone_sees_which_integrations_are_connected_for_the_profile() {
    let (db, _, profile) = setup("phone-integrations");
    {
        let guard = db.lock().await;
        connections::connect_for_test(&guard, &profile, Provider::Github, "t", "octo", None);
        connections::connect_for_test(&guard, &profile, Provider::Jira, "t", "octo", None);
    }
    for key in [crate::slack::SLACK_SECRET_KEY, "linear_api_key"] {
        crate::profiles::save_profile_secret_with(
            crate::profiles::integration_secrets(),
            &profile,
            key,
            "saved",
        )
        .expect("secret");
    }
    let reply = connected_command(
        &db,
        &json!({"type": "integrations", "profile_id": profile.as_str()}),
    )
    .await;
    assert_eq!(reply["type"], "integrations", "{reply}");
    let connected = &reply["connected"];
    for on in ["github", "jira", "slack", "linear"] {
        assert_eq!(connected[on], true, "{on}: {reply}");
    }
    for off in ["gitlab", "bitbucket"] {
        assert_eq!(connected[off], false, "{off}: {reply}");
    }
    let other = connected_command(
        &db,
        &json!({"type": "integrations", "profile_id": format!("{profile}-b")}),
    )
    .await;
    assert!(
        other["connected"]
            .as_object()
            .expect("map")
            .values()
            .all(|on| on == false),
        "{other}"
    );
}
