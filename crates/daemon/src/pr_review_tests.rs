use super::*;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use std::sync::Mutex as StdMutex;

/// One request the fake forge received.
#[derive(Debug, Clone)]
struct Hit {
    method: String,
    path: String,
    query: String,
    body: String,
    auth: String,
    accept: String,
}

/// A canned answer: matched by method, path and (optionally) text in the query or body.
/// `{BASE}` in the answer body becomes the fake server's own address.
#[derive(Clone)]
struct Canned {
    method: &'static str,
    path: String,
    needle: Option<&'static str>,
    status: u16,
    body: String,
    headers: Vec<(&'static str, String)>,
}

fn canned(method: &'static str, path: &str, status: u16, body: impl Into<String>) -> Canned {
    Canned {
        method,
        path: path.to_owned(),
        needle: None,
        status,
        body: body.into(),
        headers: Vec::new(),
    }
}

impl Canned {
    fn when(mut self, needle: &'static str) -> Self {
        self.needle = Some(needle);
        self
    }
    fn header(mut self, name: &'static str, value: &str) -> Self {
        self.headers.push((name, value.to_owned()));
        self
    }
}

struct Fake {
    answers: Vec<Canned>,
    hits: StdMutex<Vec<Hit>>,
}

async fn fake_handler(
    State(fake): State<Arc<Fake>>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: String,
) -> Response {
    let query = uri.query().unwrap_or("").to_owned();
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned()
    };
    fake.hits.lock().unwrap().push(Hit {
        method: method.to_string(),
        path: uri.path().to_owned(),
        query: query.clone(),
        body: body.clone(),
        auth: header("authorization") + &header("private-token"),
        accept: header("accept"),
    });
    let found = fake.answers.iter().find(|a| {
        a.method == method.as_str()
            && a.path == uri.path()
            && a.needle
                .is_none_or(|n| query.contains(n) || body.contains(n))
    });
    match found {
        Some(a) => {
            let text = a
                .body
                .replace("{BASE}", &format!("http://{}", header("host")));
            let mut resp = (StatusCode::from_u16(a.status).unwrap(), text).into_response();
            for (name, value) in &a.headers {
                resp.headers_mut().insert(*name, value.parse().unwrap());
            }
            resp
        }
        None => (
            StatusCode::NOT_FOUND,
            format!("no fake for {method} {}", uri.path()),
        )
            .into_response(),
    }
}

async fn serve(answers: Vec<Canned>) -> (String, Arc<Fake>) {
    let fake = Arc::new(Fake {
        answers,
        hits: StdMutex::default(),
    });
    let app = Router::new()
        .fallback(fake_handler)
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), fake)
}

fn hits(fake: &Fake) -> Vec<Hit> {
    fake.hits.lock().unwrap().clone()
}

fn json_body(hit: &Hit) -> Value {
    serde_json::from_str(&hit.body).unwrap()
}

const DIFF: &str = "diff --git a/src/app.rs b/src/app.rs
index 1111111..2222222 100644
--- a/src/app.rs
+++ b/src/app.rs
@@ -10,6 +10,7 @@ fn main() {
     let a = 1;
     let b = 2;
-    let c = a + b;
+    let c = a * b;
+    println!(\"{c}\");
     run(c);
 }

diff --git a/README.md b/README.md
new file mode 100644
--- /dev/null
+++ b/README.md
@@ -0,0 +1,2 @@
+# Widget
+Hello
";

#[test]
fn hunk_for_line_stops_at_the_commented_line_on_either_side() {
    let new = hunk_for_line(DIFF, "src/app.rs", 13, false);
    assert_eq!(
        new,
        "@@ -10,6 +10,7 @@ fn main() {\n     let a = 1;\n     let b = 2;\n-    let c = a + b;\n+    let c = a * b;\n+    println!(\"{c}\");"
    );
    let old = hunk_for_line(DIFF, "src/app.rs", 12, true);
    assert!(old.ends_with("-    let c = a + b;"), "{old}");
    assert_eq!(
        hunk_for_line(DIFF, "README.md", 2, false),
        "@@ -0,0 +1,2 @@\n+# Widget\n+Hello"
    );
    assert_eq!(hunk_for_line(DIFF, "src/app.rs", 99, false), "");
    assert_eq!(hunk_for_line(DIFF, "missing.rs", 1, false), "");
}

#[test]
fn long_hunks_keep_the_header_and_the_lines_nearest_the_comment() {
    let mut hunk = String::from("@@ -1,40 +1,40 @@");
    for i in 1..=40 {
        hunk.push_str(&format!("\n line {i}"));
    }
    let trimmed = trim_hunk(&hunk);
    let lines: Vec<&str> = trimmed.lines().collect();
    assert_eq!(lines.len(), MAX_HUNK_LINES + 1);
    assert_eq!(lines[0], "@@ -1,40 +1,40 @@");
    assert_eq!(lines.last(), Some(&" line 40"));
}

#[test]
fn remotes_map_to_the_right_forge() {
    assert_eq!(
        plan_forge("git@github.com:acme/widget.git", None).unwrap(),
        ForgePlan::Github {
            host: "github.com".into(),
            owner: "acme".into(),
            repo: "widget".into()
        }
    );
    assert_eq!(
        plan_forge("https://git.corp.example/acme/widget", None).unwrap(),
        ForgePlan::Github {
            host: "git.corp.example".into(),
            owner: "acme".into(),
            repo: "widget".into()
        }
    );
    assert_eq!(
        github_endpoints("git.corp.example"),
        (
            "https://git.corp.example/api/graphql".to_owned(),
            "https://git.corp.example/api/v3".to_owned()
        )
    );
    assert_eq!(
        plan_forge("git@gitlab.com:group/sub/widget.git", None).unwrap(),
        ForgePlan::Gitlab(
            "https://gitlab.com/api/v4".into(),
            "group/sub/widget".into()
        )
    );
    assert_eq!(
        plan_forge(
            "https://git.corp.example/team/widget.git",
            Some("git.corp.example")
        )
        .unwrap(),
        ForgePlan::Gitlab(
            "https://git.corp.example/api/v4".into(),
            "team/widget".into()
        )
    );
    assert_eq!(
        plan_forge("git@bitbucket.org:acme/widget.git", None).unwrap(),
        ForgePlan::Bitbucket(forge::BITBUCKET_API_BASE.into(), "acme/widget".into())
    );
    // A GitLab-looking host that is not the saved one is named instead of falling back to GitHub.
    let err = plan_forge("https://gitlab.other.example/a/b", Some("git.corp.example")).unwrap_err();
    assert!(err.contains("gitlab.other.example"), "{err}");
    let err = plan_forge("git@github.com:just-one-part.git", None).unwrap_err();
    assert!(err.contains("owner/repository"), "{err}");
}

#[test]
fn github_query_asks_for_threads_with_file_line_hunk_and_permissions() {
    let q = github_view_query();
    for field in [
        "reviewThreads(first: 100)",
        "path",
        "line",
        "originalLine",
        "startLine",
        "diffSide",
        "isResolved",
        "isOutdated",
        "viewerCanResolve",
        "viewerCanUnresolve",
        "viewerCanReply",
        "comments(first: 50)",
        "diffHunk",
        "author { login }",
        "statusCheckRollup",
        "reviews(last: 100)",
        "viewerDidAuthor",
        "pageInfo { hasNextPage endCursor }",
    ] {
        assert!(q.contains(field), "query is missing {field}");
    }
    assert!(q.starts_with("query($owner: String!, $name: String!, $number: Int!)"));
    assert!(github_threads_query().contains("reviewThreads(first: 100, after: $after)"));
    assert!(GH_REPLY_MUTATION.contains(
        "addPullRequestReviewThreadReply(input: {pullRequestReviewThreadId: $thread, body: $body})"
    ));
    assert!(GH_RESOLVE_MUTATION.contains("resolveReviewThread(input: {threadId: $thread})"));
    assert!(GH_UNRESOLVE_MUTATION.contains("unresolveReviewThread(input: {threadId: $thread})"));
}

fn gh_thread(id: &str, path: &str, line: Option<u32>, resolved: bool, body: &str) -> Value {
    json!({
        "id": id, "path": path, "line": line, "originalLine": 40, "startLine": null, "originalStartLine": null,
        "diffSide": "RIGHT", "isResolved": resolved, "isOutdated": line.is_none(),
        "viewerCanResolve": true, "viewerCanUnresolve": false, "viewerCanReply": true,
        "comments": { "totalCount": 2, "nodes": [
            { "id": format!("{id}-c1"), "author": { "login": "rev" }, "body": body, "createdAt": "2026-11-01T10:00:00Z", "url": "https://github.com/acme/widget/pull/7#discussion_r1", "diffHunk": "@@ -38,3 +38,4 @@ fn x() {\n a\n+b" },
            { "id": format!("{id}-c2"), "author": null, "body": "Agreed.", "createdAt": "2026-11-01T11:00:00Z", "url": null, "diffHunk": "" }
        ] }
    })
}

fn gh_view_data(next_page: bool) -> Value {
    json!({
        "viewer": { "login": "me" },
        "repository": { "pullRequest": {
            "id": "PR_node7", "number": 7, "title": "Add widget", "body": "Body", "url": "https://github.com/acme/widget/pull/7",
            "state": "OPEN", "isDraft": false, "mergeable": "MERGEABLE", "reviewDecision": "CHANGES_REQUESTED",
            "headRefName": "feat/widget", "baseRefName": "main", "author": { "login": "me" },
            "viewerCanUpdate": true, "viewerDidAuthor": true,
            "commits": { "nodes": [ { "commit": { "statusCheckRollup": { "contexts": { "nodes": [
                { "__typename": "CheckRun", "name": "test", "status": "COMPLETED", "conclusion": "FAILURE",
                  "detailsUrl": "https://github.com/acme/widget/actions/runs/11/job/222", "startedAt": "2026-11-01T10:00:00Z", "completedAt": "2026-11-01T10:02:05Z", "databaseId": 222 },
                { "__typename": "StatusContext", "context": "ci/legacy", "state": "SUCCESS", "targetUrl": "https://ci.example/1" }
            ] } } } } ] },
            "reviews": { "totalCount": 3, "nodes": [
                { "id": "R1", "author": { "login": "rev" }, "state": "CHANGES_REQUESTED", "body": "Please fix", "submittedAt": "2026-11-01T10:05:00Z", "url": "u" },
                { "id": "R2", "author": { "login": "rev" }, "state": "COMMENTED", "body": "", "submittedAt": "2026-11-01T10:06:00Z", "url": "u" },
                { "id": "R3", "author": { "login": "me" }, "state": "PENDING", "body": "draft", "submittedAt": null, "url": "u" }
            ] },
            "comments": { "totalCount": 1, "nodes": [ { "id": "IC1", "author": { "login": "bot" }, "body": "Deployed", "createdAt": "2026-11-01T09:00:00Z", "url": "u" } ] },
            "reviewThreads": {
                "pageInfo": { "hasNextPage": next_page, "endCursor": "CURSOR1" },
                "nodes": [ gh_thread("PRRT_1", "src/app.rs", Some(40), false, "Use a constant here") ]
            }
        } }
    })
}

fn gh_ctx(base: &str) -> GithubCtx {
    GithubCtx {
        graphql: format!("{base}/graphql"),
        rest: base.to_owned(),
        owner: "acme".into(),
        repo: "widget".into(),
        token: "gho_test".into(),
    }
}

#[tokio::test]
async fn github_view_reads_threads_across_pages_with_checks_reviews_and_permissions() {
    let page2 = json!({ "repository": { "pullRequest": { "reviewThreads": {
        "pageInfo": { "hasNextPage": false, "endCursor": null },
        "nodes": [ gh_thread("PRRT_2", "src/lib.rs", None, true, "Outdated note") ]
    } } } });
    let (base, fake) = serve(vec![
        canned(
            "POST",
            "/graphql",
            200,
            json!({ "data": page2 }).to_string(),
        )
        .when("$after"),
        canned(
            "POST",
            "/graphql",
            200,
            json!({ "data": gh_view_data(true) }).to_string(),
        ),
    ])
    .await;
    let view = github_view(&gh_ctx(&base), 7).await.unwrap();

    assert_eq!(view.forge, "github");
    assert_eq!(
        (
            view.number,
            view.state.as_str(),
            view.head_branch.as_str(),
            view.base_branch.as_str()
        ),
        (7, "OPEN", "feat/widget", "main")
    );
    assert_eq!(view.threads.len(), 2);
    let t = &view.threads[0];
    assert_eq!(
        (t.id.as_str(), t.path.as_deref(), t.line, t.side.as_str()),
        ("PRRT_1", Some("src/app.rs"), Some(40), "new")
    );
    assert_eq!(t.diff_hunk, "@@ -38,3 +38,4 @@ fn x() {\n a\n+b");
    assert!(t.can_resolve && t.can_reply && !t.is_resolved);
    assert_eq!(t.comments[0].body, "Use a constant here");
    assert_eq!(t.comments[1].author, "ghost");
    let outdated = &view.threads[1];
    assert!(outdated.is_outdated && outdated.is_resolved && outdated.line.is_none());
    assert_eq!(outdated.original_line, Some(40));
    // viewerCanUnresolve is false, so reopening is not offered and the reason is given.
    assert!(!outdated.can_resolve && outdated.resolve_note.is_some());

    assert_eq!(view.checks.len(), 2);
    assert_eq!(view.checks[0].state, CheckState::Failed);
    assert_eq!(view.checks[0].run_id.as_deref(), Some("222"));
    assert_eq!(view.checks[0].duration_secs, Some(125));
    assert_eq!(view.checks[1].state, CheckState::Passed);
    // The pending draft review and the empty "commented" container are left out.
    assert_eq!(view.reviews.len(), 1);
    assert_eq!(view.reviews[0].state, "CHANGES_REQUESTED");
    assert_eq!(view.comments[0].body, "Deployed");
    // The viewer wrote this pull request, so approving is refused with the reason.
    assert!(!view.capabilities.approve.available);
    assert!(
        view.capabilities
            .approve
            .reason
            .as_deref()
            .unwrap()
            .contains("authors")
    );
    assert!(view.capabilities.merge.available && view.capabilities.close.available);
    assert!(!view.capabilities.reopen.available);

    let sent = hits(&fake);
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|h| h.auth == "Bearer gho_test"));
    let first = json_body(&sent[0]);
    assert_eq!(
        first["variables"],
        json!({ "owner": "acme", "name": "widget", "number": 7 })
    );
    assert!(
        first["query"]
            .as_str()
            .unwrap()
            .contains("reviewThreads(first: 100)")
    );
    assert_eq!(json_body(&sent[1])["variables"]["after"], "CURSOR1");
}

#[tokio::test]
async fn github_reply_resolve_and_review_actions_send_the_right_mutations() {
    let (base, fake) = serve(vec![
        canned(
            "POST",
            "/graphql",
            200,
            r#"{"data":{"repository":{"pullRequest":{"id":"PR_node7"}}}}"#,
        )
        .when("pullRequest(number: $number) { id }"),
        canned("POST", "/graphql", 200, r#"{"data":{"ok":true}}"#),
    ])
    .await;
    let ctx = ForgeCtx::Github(gh_ctx(&base));
    let ok = |r: R<String>| r.unwrap();
    assert_eq!(
        ok(reply(&ctx, 7, "PRRT_1", "Fixed in abc123").await),
        "Reply posted on GitHub."
    );
    assert_eq!(
        ok(resolve(&ctx, 7, "PRRT_1", true).await),
        "Thread resolved on GitHub."
    );
    assert_eq!(
        ok(resolve(&ctx, 7, "PRRT_1", false).await),
        "Thread reopened on GitHub."
    );
    assert_eq!(
        ok(action(&ctx, 7, PrAction::Approve, "").await),
        "Approved on GitHub."
    );
    assert_eq!(
        ok(action(&ctx, 7, PrAction::RequestChanges, "Needs tests").await),
        "Requested changes on GitHub."
    );
    assert_eq!(
        ok(action(&ctx, 7, PrAction::Comment, "Looks close").await),
        "Comment posted on GitHub."
    );
    assert_eq!(
        ok(action(&ctx, 7, PrAction::Ready, "").await),
        "Marked ready for review."
    );
    assert_eq!(
        ok(action(&ctx, 7, PrAction::Draft, "").await),
        "Converted to draft."
    );
    assert_eq!(
        ok(action(&ctx, 7, PrAction::Close, "").await),
        "Pull request closed."
    );
    assert_eq!(
        ok(action(&ctx, 7, PrAction::Reopen, "").await),
        "Pull request reopened."
    );

    let bodies: Vec<Value> = hits(&fake).iter().map(json_body).collect();
    let find = |name: &str| {
        bodies
            .iter()
            .find(|b| b["query"].as_str().unwrap().contains(name))
            .unwrap()
            .clone()
    };
    assert_eq!(
        find("addPullRequestReviewThreadReply")["variables"],
        json!({ "thread": "PRRT_1", "body": "Fixed in abc123" })
    );
    assert_eq!(
        find("resolveReviewThread(")["variables"],
        json!({ "thread": "PRRT_1" })
    );
    assert_eq!(
        find("unresolveReviewThread")["variables"],
        json!({ "thread": "PRRT_1" })
    );
    let reviews: Vec<&Value> = bodies
        .iter()
        .filter(|b| {
            b["query"]
                .as_str()
                .unwrap()
                .contains("addPullRequestReview(")
        })
        .collect();
    assert_eq!(
        reviews[0]["variables"],
        json!({ "pr": "PR_node7", "event": "APPROVE", "body": null })
    );
    assert_eq!(
        reviews[1]["variables"],
        json!({ "pr": "PR_node7", "event": "REQUEST_CHANGES", "body": "Needs tests" })
    );
    assert_eq!(
        find("addComment")["variables"],
        json!({ "subject": "PR_node7", "body": "Looks close" })
    );
    for name in [
        "markPullRequestReadyForReview",
        "convertPullRequestToDraft",
        "closePullRequest",
        "reopenPullRequest",
    ] {
        assert_eq!(
            find(name)["variables"],
            json!({ "pr": "PR_node7" }),
            "{name}"
        );
    }
}

#[tokio::test]
async fn github_refusals_and_bad_input_are_explained() {
    let (base, _fake) = serve(vec![
        canned(
            "POST",
            "/graphql",
            200,
            r#"{"errors":[{"message":"Can not approve your own pull request"}]}"#,
        )
        .when("addPullRequestReview(input"),
        canned(
            "POST",
            "/graphql",
            200,
            r#"{"data":{"repository":{"pullRequest":{"id":"PR_node7"}}}}"#,
        )
        .when("pullRequest(number: $number) { id }"),
        canned("POST", "/graphql", 401, r#"{"message":"Bad credentials"}"#),
    ])
    .await;
    let ctx = ForgeCtx::Github(gh_ctx(&base));
    let err = action(&ctx, 7, PrAction::Approve, "").await.unwrap_err();
    assert!(
        err.contains("Can not approve your own pull request") && err.contains("Ask a teammate"),
        "{err}"
    );
    let err = reply(&ctx, 7, "PRRT_1", "x").await.unwrap_err();
    assert!(
        err.contains("HTTP 401") && err.contains("gh auth login"),
        "{err}"
    );
    let err = reply(&ctx, 7, "PRRT_1", "   ").await.unwrap_err();
    assert!(err.contains("empty"), "{err}");
    let err = resolve(&ctx, 7, "bad id/../x", true).await.unwrap_err();
    assert!(err.contains("not valid"), "{err}");
    let err = action(&ctx, 7, PrAction::RequestChanges, "")
        .await
        .unwrap_err();
    assert!(err.contains("empty"), "{err}");
}

#[tokio::test]
async fn github_diff_and_job_log_use_the_rest_api() {
    let log = "2026-11-01T10:00:00Z ##[group]Run cargo test\n2026-11-01T10:00:01Z error[E0425]: cannot find value `x`\n##[error]Process completed with exit code 101.\n";
    let (base, fake) = serve(vec![
        canned("GET", "/repos/acme/widget/pulls/7", 200, DIFF),
        canned("GET", "/repos/acme/widget/actions/jobs/222/logs", 200, log),
        canned(
            "GET",
            "/repos/acme/widget/actions/jobs/223/logs",
            404,
            r#"{"message":"Not Found"}"#,
        ),
    ])
    .await;
    let ctx = ForgeCtx::Github(gh_ctx(&base));
    let (d, truncated) = diff(&ctx, 7).await.unwrap();
    assert_eq!((d.as_str(), truncated), (DIFF, false));
    assert_eq!(hits(&fake)[0].accept, "application/vnd.github.v3.diff");
    let trimmed = check_log(&ctx, "222").await.unwrap();
    assert!(trimmed.contains("cannot find value"), "{trimmed}");
    let err = check_log(&ctx, "223").await.unwrap_err();
    assert!(err.contains("no log for this job"), "{err}");
    let err = check_log(&ctx, "--repo=x").await.unwrap_err();
    assert!(err.contains("no job id"), "{err}");
}

fn gl_ctx(base: &str) -> GitlabCtx {
    GitlabCtx {
        api_base: format!("{base}/api/v4"),
        project: "group/widget".into(),
        token: "glpat-test".into(),
    }
}

const GL_MR: &str = "/api/v4/projects/group%2Fwidget/merge_requests/5";

fn gl_note(id: u64, author: &str, body: &str, flags: (bool, bool, bool), position: Value) -> Value {
    let (system, resolvable, resolved) = flags;
    json!({ "id": id, "type": if position.is_null() { Value::Null } else { json!("DiffNote") }, "body": body,
        "author": { "username": author }, "created_at": "2026-11-02T08:00:00Z", "system": system,
        "resolvable": resolvable, "resolved": resolved, "position": position })
}

#[tokio::test]
async fn gitlab_view_turns_discussions_into_threads_with_hunks_and_timeline_comments() {
    let pos = |line: Option<u32>, old: Option<u32>, sha: &str| json!({ "base_sha": "b", "start_sha": "s", "head_sha": sha, "old_path": "src/app.rs", "new_path": "src/app.rs", "position_type": "text", "new_line": line, "old_line": old });
    let page1 = json!([
        { "id": "d1aaaa", "individual_note": false, "notes": [
            gl_note(1, "rev", "Multiply? Should this add?", (false, true, false), pos(Some(12), None, "head1")),
            gl_note(2, "me", "Yes, on purpose.", (false, true, false), Value::Null)
        ] },
        { "id": "d2bbbb", "individual_note": true, "notes": [ gl_note(3, "rev", "Nice work overall", (false, false, false), Value::Null) ] }
    ]);
    let page2 = json!([
        { "id": "d3cccc", "individual_note": true, "notes": [ gl_note(4, "gitlab", "added 1 commit", (true, false, false), Value::Null) ] },
        { "id": "d4dddd", "individual_note": false, "notes": [ gl_note(5, "rev", "Old code", (false, true, true), pos(None, Some(12), "older")) ] }
    ]);
    let diffs = json!([
        { "old_path": "src/app.rs", "new_path": "src/app.rs", "new_file": false, "deleted_file": false, "renamed_file": false,
          "diff": "@@ -10,6 +10,7 @@ fn main() {\n     let a = 1;\n     let b = 2;\n-    let c = a + b;\n+    let c = a * b;\n+    println!(\"{c}\");\n     run(c);\n }\n \n" }
    ]);
    let mr = json!({ "iid": 5, "title": "Draft: Widget", "description": "Desc", "state": "opened", "draft": true,
        "source_branch": "feat/widget", "target_branch": "main", "author": { "username": "author1" },
        "web_url": "https://gitlab.example/group/widget/-/merge_requests/5", "merge_status": "can_be_merged",
        "has_conflicts": false, "head_pipeline": { "id": 900 }, "diff_refs": { "head_sha": "head1" } });
    let (base, fake) = serve(vec![
        canned("GET", GL_MR, 200, mr.to_string()),
        canned("GET", "/api/v4/user", 200, r#"{"username":"me"}"#),
        canned("GET", &format!("{GL_MR}/discussions"), 200, page2.to_string()).when("page=2"),
        canned("GET", &format!("{GL_MR}/discussions"), 200, page1.to_string())
            .header("x-next-page", "2"),
        canned("GET", &format!("{GL_MR}/diffs"), 200, diffs.to_string()),
        canned(
            "GET",
            &format!("{GL_MR}/approvals"),
            200,
            r#"{"approved":false,"approved_by":[],"user_has_approved":false,"user_can_approve":true}"#,
        ),
        canned(
            "GET",
            "/api/v4/projects/group%2Fwidget/pipelines/900/jobs",
            200,
            r#"[{"id":31,"name":"rspec","stage":"test","status":"failed","allow_failure":false,"duration":61.5,"web_url":"https://gitlab.example/j/31"},{"id":32,"name":"lint","stage":"test","status":"failed","allow_failure":true,"duration":3.0,"web_url":"w"}]"#,
        ),
    ])
    .await;
    let view = gitlab_view(&gl_ctx(&base), 5).await.unwrap();
    assert_eq!(
        (view.forge, view.state.as_str(), view.is_draft),
        ("gitlab", "OPEN", true)
    );
    assert_eq!(view.threads.len(), 2, "{:?}", view.threads);
    let t = &view.threads[0];
    assert_eq!(
        (t.id.as_str(), t.path.as_deref(), t.line, t.side.as_str()),
        ("d1aaaa", Some("src/app.rs"), Some(12), "new")
    );
    assert!(
        t.diff_hunk.ends_with("+    let c = a * b;"),
        "{}",
        t.diff_hunk
    );
    assert_eq!(t.comments.len(), 2);
    assert!(!t.is_resolved && t.can_resolve);
    let old = &view.threads[1];
    assert!(old.is_outdated && old.is_resolved && old.line.is_none() && old.side == "old");
    // The individual note is a timeline comment; the system note is left out.
    assert_eq!(view.comments.len(), 1);
    assert_eq!(view.comments[0].body, "Nice work overall");
    assert_eq!(view.checks.len(), 2);
    assert_eq!(view.checks[0].state, CheckState::Failed);
    assert_eq!(view.checks[0].run_id.as_deref(), Some("31"));
    assert_eq!(view.checks[1].state, CheckState::Skipped);
    assert!(view.capabilities.ready.available && !view.capabilities.draft.available);
    assert!(!view.capabilities.merge.available);
    assert!(view.capabilities.approve.available);
    assert!(hits(&fake).iter().all(|h| h.auth == "glpat-test"));
}

#[tokio::test]
async fn gitlab_reply_resolve_comment_close_and_request_changes_hit_the_api() {
    let (base, fake) = serve(vec![
        canned(
            "POST",
            &format!("{GL_MR}/discussions/d1aaaa/notes"),
            201,
            r#"{"id":9}"#,
        ),
        canned(
            "PUT",
            &format!("{GL_MR}/discussions/d1aaaa"),
            200,
            r#"{"id":"d1aaaa"}"#,
        ),
        canned("POST", &format!("{GL_MR}/notes"), 201, r#"{"id":10}"#),
        canned("PUT", GL_MR, 200, r#"{"iid":5}"#),
        canned(
            "POST",
            "/api/graphql",
            200,
            r#"{"data":{"mergeRequestRequestChanges":{"errors":[]}}}"#,
        ),
    ])
    .await;
    let ctx = ForgeCtx::Gitlab(gl_ctx(&base));
    let ok = |r: R<String>| r.unwrap();
    assert_eq!(
        ok(reply(&ctx, 5, "d1aaaa", "Done").await),
        "Reply posted on GitLab."
    );
    assert_eq!(
        ok(resolve(&ctx, 5, "d1aaaa", true).await),
        "Thread resolved on GitLab."
    );
    assert_eq!(
        ok(resolve(&ctx, 5, "d1aaaa", false).await),
        "Thread reopened on GitLab."
    );
    assert_eq!(
        ok(action(&ctx, 5, PrAction::Comment, "Ship it").await),
        "Comment posted on GitLab."
    );
    assert_eq!(
        ok(action(&ctx, 5, PrAction::Close, "").await),
        "Merge request closed."
    );
    assert_eq!(
        ok(action(&ctx, 5, PrAction::Reopen, "").await),
        "Merge request reopened."
    );
    assert_eq!(
        ok(action(&ctx, 5, PrAction::RequestChanges, "Add tests").await),
        "Requested changes on GitLab."
    );
    assert!(resolve(&ctx, 5, "../d1", true).await.is_err());

    let sent = hits(&fake);
    let reply_hit = sent
        .iter()
        .find(|h| h.path.ends_with("/discussions/d1aaaa/notes"))
        .unwrap();
    assert_eq!(json_body(reply_hit), json!({ "body": "Done" }));
    let resolves: Vec<&Hit> = sent
        .iter()
        .filter(|h| h.method == "PUT" && h.path.ends_with("/discussions/d1aaaa"))
        .collect();
    assert_eq!(resolves[0].query, "resolved=true");
    assert_eq!(resolves[1].query, "resolved=false");
    let states: Vec<Value> = sent
        .iter()
        .filter(|h| h.method == "PUT" && h.path == GL_MR)
        .map(json_body)
        .collect();
    assert_eq!(
        states,
        vec![
            json!({ "state_event": "close" }),
            json!({ "state_event": "reopen" })
        ]
    );
    let gql_at = sent.iter().position(|h| h.path == "/api/graphql").unwrap();
    assert_eq!(sent[gql_at].auth, "Bearer glpat-test");
    let gql = json_body(&sent[gql_at]);
    assert!(
        gql["query"]
            .as_str()
            .unwrap()
            .contains("mergeRequestRequestChanges(input: {projectPath: $projectPath, iid: $iid})")
    );
    assert_eq!(
        gql["variables"],
        json!({ "projectPath": "group/widget", "iid": "5" })
    );
    // The change request comment goes out only after the request itself succeeded.
    let note_at = sent
        .iter()
        .rposition(|h| h.path.ends_with("/notes") && h.body.contains("Add tests"))
        .unwrap();
    assert!(note_at > gql_at);
}

#[tokio::test]
async fn gitlab_request_changes_on_an_old_server_posts_nothing_and_says_why() {
    let (base, fake) = serve(vec![
        canned(
            "POST",
            "/api/graphql",
            200,
            r#"{"errors":[{"message":"Field 'mergeRequestRequestChanges' doesn't exist on type 'Mutation'"}]}"#,
        ),
        canned("POST", &format!("{GL_MR}/notes"), 201, r#"{"id":10}"#),
    ])
    .await;
    let ctx = ForgeCtx::Gitlab(gl_ctx(&base));
    let err = action(&ctx, 5, PrAction::RequestChanges, "Add tests")
        .await
        .unwrap_err();
    assert!(
        err.contains("too old") && err.contains("Nothing was posted"),
        "{err}"
    );
    assert!(!hits(&fake).iter().any(|h| h.path.ends_with("/notes")));
}

const BB_PR: &str = "/repositories/acme/widget/pullrequests/44";

fn bb_ctx(base: &str) -> BitbucketCtx {
    BitbucketCtx {
        api_base: base.to_owned(),
        project: "acme/widget".into(),
        user: "me@example.com".into(),
        token: "bb-token".into(),
    }
}

#[tokio::test]
async fn bitbucket_view_groups_inline_replies_into_threads_with_hunks() {
    // Shaped like Bitbucket Cloud's real comment list: an inline root, a reply through
    // `parent` on the next page, a plain comment, a deleted one and a resolved old-side note.
    let page1 = json!({
        "values": [
            { "id": 100, "created_on": "2026-09-16T04:00:48+00:00", "content": { "raw": "This is dead code." },
              "user": { "display_name": "Reviewer One", "nickname": "rev1", "uuid": "{r1}" }, "deleted": false,
              "inline": { "from": null, "to": 12, "path": "src/app.rs", "start_from": null, "start_to": null },
              "links": { "html": { "href": "https://bitbucket.org/acme/widget/pull-requests/44/_/diff#comment-100" } } },
            { "id": 101, "created_on": "2026-09-16T04:14:53+00:00", "content": { "raw": "Summary of the review" },
              "user": { "nickname": "rev2", "uuid": "{r2}" }, "deleted": false },
            { "id": 102, "created_on": "2026-09-16T04:20:00+00:00", "content": { "raw": "gone" }, "user": { "nickname": "rev2" }, "deleted": true }
        ],
        "next": format!("{{BASE}}{BB_PR}/comments?pagelen=100&page=2")
    });
    let page2 = json!({ "values": [
        { "id": 103, "created_on": "2026-09-16T04:25:41+00:00", "content": { "raw": "No, it is used by the pipe." },
          "user": { "nickname": "me", "uuid": "{me}" }, "deleted": false, "parent": { "id": 100 },
          "inline": { "from": null, "to": 12, "path": "src/app.rs" }, "resolution": null },
        { "id": 104, "created_on": "2026-09-16T05:00:00+00:00", "content": { "raw": "Old side note" },
          "user": { "nickname": "rev1" }, "deleted": false, "inline": { "from": 12, "to": null, "path": "src/app.rs" },
          "resolution": { "type": "comment_resolution", "user": { "nickname": "me" } } }
    ] });
    let pr = json!({ "id": 44, "title": "Cross account push", "description": "Desc", "state": "OPEN", "draft": false,
        "source": { "branch": { "name": "feat/x" } }, "destination": { "branch": { "name": "master" } },
        "author": { "nickname": "author1", "uuid": "{a1}" },
        "links": { "html": { "href": "https://bitbucket.org/acme/widget/pull-requests/44" } },
        "participants": [ { "approved": true, "state": "approved", "user": { "nickname": "rev1", "uuid": "{r1}" }, "participated_on": "2026-09-16T06:00:00+00:00" } ] });
    let (base, fake) = serve(vec![
        canned("GET", BB_PR, 200, pr.to_string()),
        canned("GET", "/user", 200, r#"{"uuid":"{me}","nickname":"me"}"#),
        canned("GET", &format!("{BB_PR}/comments"), 200, page2.to_string()).when("page=2"),
        canned("GET", &format!("{BB_PR}/comments"), 200, page1.to_string()),
        canned("GET", &format!("{BB_PR}/diff"), 200, DIFF),
        canned(
            "GET",
            &format!("{BB_PR}/statuses"),
            200,
            r#"{"values":[{"key":"pipe","name":"Pipeline #12","state":"FAILED","url":"https://bitbucket.org/acme/widget/pipelines/results/12"}]}"#,
        ),
    ])
    .await;
    let view = bitbucket_view(&bb_ctx(&base), 44).await.unwrap();

    assert_eq!(
        (view.forge, view.state.as_str(), view.base_branch.as_str()),
        ("bitbucket", "OPEN", "master")
    );
    assert_eq!(view.threads.len(), 2, "{:?}", view.threads);
    let t = &view.threads[0];
    assert_eq!(
        (t.id.as_str(), t.path.as_deref(), t.line, t.side.as_str()),
        ("100", Some("src/app.rs"), Some(12), "new")
    );
    assert_eq!(
        t.comments
            .iter()
            .map(|c| c.author.as_str())
            .collect::<Vec<_>>(),
        vec!["rev1", "me"]
    );
    assert!(
        t.diff_hunk.ends_with("+    let c = a * b;"),
        "{}",
        t.diff_hunk
    );
    assert!(!t.is_resolved && t.can_resolve);
    let old = &view.threads[1];
    assert!(old.is_resolved && old.side == "old");
    assert!(
        old.diff_hunk.ends_with("-    let c = a + b;"),
        "{}",
        old.diff_hunk
    );
    assert_eq!(view.comments.len(), 1);
    assert_eq!(view.comments[0].body, "Summary of the review");
    assert_eq!(view.checks[0].state, CheckState::Failed);
    assert_eq!(view.reviews[0].state, "APPROVED");
    assert!(!view.capabilities.reopen.available);
    assert!(
        view.capabilities
            .reopen
            .reason
            .as_deref()
            .unwrap()
            .contains("cannot reopen")
    );
    assert!(!view.capabilities.failing_logs.available);
    assert!(view.capabilities.approve.available);
    let sent = hits(&fake);
    assert!(
        sent.iter()
            .any(|h| h.path.ends_with("/comments") && h.query.contains("page=2"))
    );
    assert!(sent.iter().all(|h| h.auth.starts_with("Basic ")));
}

#[tokio::test]
async fn bitbucket_reply_resolve_and_actions_hit_the_api_and_reopen_is_refused() {
    let (base, fake) = serve(vec![
        canned("POST", &format!("{BB_PR}/comments"), 201, r#"{"id":200}"#),
        canned(
            "POST",
            &format!("{BB_PR}/comments/100/resolve"),
            200,
            r#"{"type":"comment_resolution"}"#,
        ),
        canned("DELETE", &format!("{BB_PR}/comments/100/resolve"), 204, ""),
        canned(
            "POST",
            &format!("{BB_PR}/comments/101/resolve"),
            409,
            r#"{"error":{"message":"Comment thread is already resolved"}}"#,
        ),
        canned(
            "POST",
            &format!("{BB_PR}/request-changes"),
            200,
            r#"{"state":"changes_requested"}"#,
        ),
        canned(
            "POST",
            &format!("{BB_PR}/decline"),
            200,
            r#"{"state":"DECLINED"}"#,
        ),
        canned(
            "POST",
            &format!("{BB_PR}/approve"),
            200,
            r#"{"approved":true}"#,
        ),
    ])
    .await;
    let ctx = ForgeCtx::Bitbucket(bb_ctx(&base));
    let ok = |r: R<String>| r.unwrap();
    assert_eq!(
        ok(reply(&ctx, 44, "100", "Good catch").await),
        "Reply posted on Bitbucket."
    );
    assert_eq!(
        ok(resolve(&ctx, 44, "100", true).await),
        "Thread resolved on Bitbucket."
    );
    assert_eq!(
        ok(resolve(&ctx, 44, "100", false).await),
        "Thread reopened on Bitbucket."
    );
    let err = resolve(&ctx, 44, "101", true).await.unwrap_err();
    assert!(err.contains("already"), "{err}");
    assert_eq!(
        ok(action(&ctx, 44, PrAction::RequestChanges, "Please add tests").await),
        "Requested changes on Bitbucket."
    );
    assert_eq!(
        ok(action(&ctx, 44, PrAction::Approve, "").await),
        "Approved on Bitbucket."
    );
    assert_eq!(
        ok(action(&ctx, 44, PrAction::Close, "").await),
        "Pull request declined."
    );
    let err = action(&ctx, 44, PrAction::Reopen, "").await.unwrap_err();
    assert!(err.contains("cannot reopen"), "{err}");
    assert!(reply(&ctx, 44, "PRRT_1", "x").await.is_err());

    let sent = hits(&fake);
    let comments: Vec<Value> = sent
        .iter()
        .filter(|h| h.method == "POST" && h.path.ends_with("/comments"))
        .map(json_body)
        .collect();
    assert_eq!(
        comments[0],
        json!({ "content": { "raw": "Good catch" }, "parent": { "id": 100 } })
    );
    assert_eq!(
        comments[1],
        json!({ "content": { "raw": "Please add tests" } })
    );
    assert!(
        sent.iter()
            .any(|h| h.method == "DELETE" && h.path.ends_with("/comments/100/resolve"))
    );
    assert!(sent.iter().all(|h| h.auth.starts_with("Basic ")));
}

#[test]
fn bad_action_names_and_body_limits_are_refused() {
    assert_eq!(PrAction::parse("approve"), Some(PrAction::Approve));
    assert_eq!(PrAction::parse("merge"), None);
    assert!(
        check_body(&"x".repeat(MAX_SEND_CHARS + 1))
            .unwrap_err()
            .contains("too long")
    );
    assert!(check_body("ok").is_ok());
    assert_eq!(
        gitlab_graphql_url("https://git.corp:8443/api/v4"),
        "https://git.corp:8443/api/graphql"
    );
}

/// Live, read-only check against a real public GitHub pull request. Run with
/// `cargo test -p noyce-daemon pr_review::tests::live_ -- --ignored --nocapture`.
/// Needs `gh auth login`; set NOYCE_LIVE_GH_REPO / NOYCE_LIVE_GH_PR to pick another one.
#[tokio::test]
async fn bitbucket_create_as_draft_sends_the_draft_flag_only_when_asked() {
    let (base, fake) = serve(vec![canned(
        "POST",
        "/repositories/acme/widget/pullrequests",
        201,
        r#"{"id":45,"links":{"html":{"href":"https://bitbucket.org/acme/widget/pull-requests/45"}}}"#,
    )])
    .await;
    for draft in [true, false] {
        let url = crate::forge::bitbucket_create_pr_as(
            &base,
            "acme/widget",
            ("alice", "app-pass"),
            ("feat/new", "main"),
            "New PR",
            "Body",
            draft,
        )
        .await
        .unwrap();
        assert_eq!(url, "https://bitbucket.org/acme/widget/pull-requests/45");
    }
    let sent: Vec<Value> = hits(&fake).iter().map(json_body).collect();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0]["draft"], Value::Bool(true));
    assert_eq!(sent[0]["source"]["branch"]["name"], "feat/new");
    assert!(sent[1].get("draft").is_none(), "{}", sent[1]);
}

#[tokio::test]
#[ignore = "talks to the real GitHub API"]
async fn live_github_review_threads_parse_from_a_real_pull_request() {
    let repo = std::env::var("NOYCE_LIVE_GH_REPO").unwrap_or_else(|_| "cli/cli".into());
    let number: u64 = std::env::var("NOYCE_LIVE_GH_PR")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(9000);
    let token = std::process::Command::new("gh")
        .args(["auth", "token"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    assert!(!token.is_empty(), "run gh auth login first");
    let (owner, name) = repo.split_once('/').unwrap();
    let (graphql, rest) = github_endpoints("github.com");
    let ctx = GithubCtx {
        graphql,
        rest,
        owner: owner.into(),
        repo: name.into(),
        token,
    };
    let view = github_view(&ctx, number).await.unwrap();
    println!(
        "{repo}#{number}: {} ({}), {} threads, {} reviews, {} comments, {} checks",
        view.title,
        view.state,
        view.threads.len(),
        view.reviews.len(),
        view.comments.len(),
        view.checks.len()
    );
    for t in &view.threads {
        println!(
            "- {}:{:?} side={} resolved={} outdated={} can_resolve={} comments={} hunk_lines={}",
            t.path.as_deref().unwrap_or("?"),
            t.line.or(t.original_line),
            t.side,
            t.is_resolved,
            t.is_outdated,
            t.can_resolve,
            t.comments.len(),
            t.diff_hunk.lines().count()
        );
        println!(
            "  first: @{}: {}",
            t.comments[0].author,
            t.comments[0].body.lines().next().unwrap_or("")
        );
    }
    assert!(!view.threads.is_empty());
    assert!(
        view.threads
            .iter()
            .all(|t| t.path.is_some() && !t.comments.is_empty())
    );
    assert!(view.threads.iter().any(|t| t.diff_hunk.starts_with("@@")));
    for c in &view.checks {
        println!("check {:?} {} job={:?}", c.state, c.name, c.run_id);
    }
    let ctx = ForgeCtx::Github(ctx);
    if let Some(job) = view
        .checks
        .iter()
        .find(|c| c.state == CheckState::Failed)
        .and_then(|c| c.run_id.clone())
    {
        match check_log(&ctx, &job).await {
            Ok(log) => println!(
                "failing job {job} log, last lines:\n{}",
                log.lines()
                    .rev()
                    .take(6)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
            Err(e) => println!("failing job {job} log not available: {e}"),
        }
    }
    let (d, _) = diff(&ctx, number).await.unwrap();
    println!(
        "diff: {} bytes, {} files",
        d.len(),
        d.matches("diff --git ").count()
    );
    assert!(d.starts_with("diff --git "));
}

/// Live, read-only check against a real public Bitbucket Cloud pull request (anonymous).
#[tokio::test]
#[ignore = "talks to the real Bitbucket API"]
async fn live_bitbucket_inline_comments_parse_from_a_public_pull_request() {
    let ctx = BitbucketCtx {
        api_base: forge::BITBUCKET_API_BASE.into(),
        project: std::env::var("NOYCE_LIVE_BB_REPO")
            .unwrap_or_else(|_| "atlassian/aws-ecr-push-image".into()),
        user: String::new(),
        token: String::new(),
    };
    let number = std::env::var("NOYCE_LIVE_BB_PR")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(44);
    let view = bitbucket_view(&ctx, number).await.unwrap();
    println!(
        "{}#{number}: {} ({}), {} threads, {} comments, {} checks",
        ctx.project,
        view.title,
        view.state,
        view.threads.len(),
        view.comments.len(),
        view.checks.len()
    );
    for t in &view.threads {
        println!(
            "- {}:{:?} side={} resolved={} comments={} hunk:\n{}",
            t.path.as_deref().unwrap_or("?"),
            t.line,
            t.side,
            t.is_resolved,
            t.comments.len(),
            t.diff_hunk
        );
    }
    assert!(
        view.threads
            .iter()
            .any(|t| t.path.is_some() && !t.diff_hunk.is_empty())
    );
}

#[tokio::test]
async fn what_failed_comes_with_the_end_of_its_log() {
    let log = "Run cargo test\nerror[E0425]: cannot find value `x`\n##[error]Process completed with exit code 101.\n";
    let (base, _) = serve(vec![
        canned(
            "POST",
            "/graphql",
            200,
            json!({ "data": gh_view_data(false) }).to_string(),
        ),
        canned("GET", "/repos/acme/widget/actions/jobs/222/logs", 200, log),
        canned("GET", GL_MR, 200, r#"{"iid":5,"title":"Widget","state":"opened","head_pipeline":{"id":900}}"#),
        canned("GET", &format!("{GL_MR}/discussions"), 200, "[]"),
        canned(
            "GET",
            "/api/v4/projects/group%2Fwidget/pipelines/900/jobs",
            200,
            r#"[{"id":31,"name":"rspec","status":"failed","allow_failure":false},{"id":32,"name":"lint","status":"success"}]"#,
        ),
        canned("GET", "/api/v4/projects/group%2Fwidget/jobs/31/trace", 200, log),
    ])
    .await;
    for (ctx, number, failed, passed) in [
        (ForgeCtx::Github(gh_ctx(&base)), 7, "test", "ci/legacy"),
        (ForgeCtx::Gitlab(gl_ctx(&base)), 5, "rspec", "lint"),
    ] {
        let seen = checks(&ctx, number).await.unwrap();
        assert_eq!(seen["checks"][0]["name"], failed, "failed ones first");
        assert_eq!(seen["checks"][0]["state"], "failed");
        assert_eq!(seen["checks"][1]["name"], passed);
        let end = seen["checks"][0]["log"].as_str().unwrap();
        assert!(end.contains("cannot find value"), "{end}");
        assert!(seen["checks"][1].get("log").is_none());
    }
}
