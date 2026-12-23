//! Conversations the person takes part in, for what they left open there and who waits for them.
//! The comments are read, compared and dropped; only the person's own last one is kept, for his
//! agent to judge.

use super::github::nodes;
use super::watch::{WatchError, event, graphql, time};
use noyce_core::jake::{Comment, EventKind, EventSource, JakeEvent, TOO_OLD, nudge, speaks_to};
use noyce_core::redact::redact_chat_content;
use serde_json::Value;

/// What it is about, and what was said.
pub(super) struct Talk {
    pub(super) about: JakeEvent,
    pub(super) comments: Vec<Comment>,
}

/// What is worth bringing up.
pub(super) fn nudges(talks: Vec<Talk>) -> Vec<JakeEvent> {
    let now = chrono::Utc::now();
    let bring_up = |talk: Talk| {
        let (kind, said) = nudge(&talk.comments, now)?;
        let mut event = talk.about;
        event.kind = kind;
        // One comment is brought up once.
        event.updated_at = said.at;
        if kind == EventKind::Promised {
            event.payload_redacted = redact_chat_content(said.text.trim());
        }
        Some(event)
    };
    talks.into_iter().filter_map(bring_up).collect()
}

fn since() -> String {
    (chrono::Utc::now() - TOO_OLD)
        .format("%Y-%m-%d")
        .to_string()
}

fn comment(mine: bool, to_me: bool, text: &Value, at: &Value) -> Option<Comment> {
    at.as_str()?;
    Some(Comment {
        mine,
        to_me: to_me && !mine,
        text: text.as_str().unwrap_or_default().to_owned(),
        at: time(at),
    })
}

const GITHUB: &str = r#"query NoyceJakeTalks {
  viewer { login }
  search(type: ISSUE, first: 40, query: "is:open involves:@me archived:false updated:>=SINCE sort:updated-desc") { nodes {
    ... on Issue { number title url updatedAt repository { nameWithOwner } comments(last: 20) { nodes { ...C } } }
    ... on PullRequest { number title url updatedAt repository { nameWithOwner } author { login } comments(last: 20) { nodes { ...C } }
      reviews(last: 10) { nodes { author { login } body submittedAt } } commits(last: 1) { nodes { commit { committedDate } } } }
  } }
}
fragment C on IssueComment { author { __typename login } body createdAt }"#;

pub(super) async fn github(url: &str, token: &str) -> Result<Vec<Talk>, WatchError> {
    let (data, _) = graphql(url, token, &GITHUB.replace("SINCE", &since())).await?;
    let me = data["viewer"]["login"].as_str().unwrap_or_default();
    let talk = |node: &Value| {
        let about = super::github::item(EventSource::Github, EventKind::Commented, node)?;
        let comments = nodes(&node["comments"]).filter_map(|it| {
            let to_me = it["author"]["__typename"] == "User"
                && it["body"].as_str().is_some_and(|text| speaks_to(text, me));
            comment(
                it["author"]["login"] == me,
                to_me,
                &it["body"],
                &it["createdAt"],
            )
        });
        let mut comments: Vec<Comment> = comments.collect();
        let reviews = nodes(&node["reviews"]).filter(|it| it["author"]["login"] == me);
        comments
            .extend(reviews.filter_map(|it| comment(true, false, &it["body"], &it["submittedAt"])));
        if node["author"]["login"] == me {
            let last = &node["commits"]["nodes"][0]["commit"]["committedDate"];
            comments.extend(comment(true, false, &Value::Null, last));
        }
        Some(Talk { about, comments })
    };
    Ok(nodes(&data["search"]).filter_map(talk).collect())
}

const LINEAR: &str = r#"query NoyceJakeTalks {
  viewer { displayName }
  issues(first: 40, orderBy: updatedAt, filter: { updatedAt: { gt: "SINCE" }, state: { type: { nin: ["completed", "canceled"] } },
    or: [{ assignee: { isMe: { eq: true } } }, { comments: { some: { user: { isMe: { eq: true } } } } }] }) {
    nodes { identifier title url updatedAt team { key } comments(last: 20) { nodes { body createdAt user { isMe } } } }
  }
}"#;

pub(super) async fn linear(url: &str, token: &str) -> Result<Vec<Talk>, WatchError> {
    let (data, _) = graphql(url, token, &LINEAR.replace("SINCE", &since())).await?;
    let me = data["viewer"]["displayName"].as_str().unwrap_or_default();
    let talk = |node: &Value| {
        let about = super::linear::item(node)?;
        // A comment without a user is an integration's.
        let people = nodes(&node["comments"]).filter(|it| it["user"].is_object());
        let comments = people.filter_map(|it| {
            let to_me = it["body"].as_str().is_some_and(|text| speaks_to(text, me));
            comment(
                it["user"]["isMe"] == true,
                to_me,
                &it["body"],
                &it["createdAt"],
            )
        });
        Some(Talk {
            comments: comments.collect(),
            about,
        })
    };
    Ok(nodes(&data["issues"]).filter_map(talk).collect())
}

const GITLAB: &str = r"query NoyceJakeTalks {
  issues(assigneeUsernames: [ME], state: opened, first: 30, sort: UPDATED_DESC) { nodes { ...I } }
  currentUser {
    a: authoredMergeRequests(state: opened, first: 20, sort: UPDATED_DESC) { nodes { ...M } }
    r: reviewRequestedMergeRequests(state: opened, first: 20, sort: UPDATED_DESC) { nodes { ...M } }
  }
}
fragment I on Issue { iid title webUrl updatedAt notes(last: 20, filter: ONLY_COMMENTS) { nodes { ...N } } }
fragment M on MergeRequest { iid title webUrl updatedAt notes(last: 20, filter: ONLY_COMMENTS) { nodes { ...N } } }
fragment N on Note { body createdAt author { username bot } }";

pub(super) async fn gitlab(url: &str, token: &str, me: &str) -> Result<Vec<Talk>, WatchError> {
    let query = GITLAB.replace("ME]", &format!("{}]", Value::from(me)));
    let (data, _) = graphql(url, token, &query).await?;
    let talk = |mark: char, node: &Value| {
        let kind = EventKind::Commented;
        let about = super::gitlab::item(EventSource::Gitlab, kind, mark, node)?;
        let comments = nodes(&node["notes"]).filter_map(|it| {
            let author = &it["author"];
            let to_me = author["bot"] != true
                && it["body"].as_str().is_some_and(|text| speaks_to(text, me));
            comment(
                author["username"] == me,
                to_me,
                &it["body"],
                &it["createdAt"],
            )
        });
        Some(Talk {
            comments: comments.collect(),
            about,
        })
    };
    let user = &data["currentUser"];
    let merges = nodes(&user["a"]).chain(nodes(&user["r"]));
    let mut talks: Vec<Talk> = merges.filter_map(|node| talk('!', node)).collect();
    talks.extend(nodes(&data["issues"]).filter_map(|node| talk('#', node)));
    Ok(talks)
}

/// `issues` with their comments, as Jira gives them.
pub(super) fn jira(issues: &[Value], me: &str) -> Vec<Talk> {
    let talk = |node: &Value| {
        let fields = &node["fields"];
        let title = fields["summary"].as_str().unwrap_or_default();
        let key = node["key"].as_str()?;
        let now = chrono::Utc::now();
        let mut about = event(EventSource::Jira, EventKind::Commented, key, title, now);
        about.project_key = key.split_once('-').map(|it| it.0.to_owned());
        let comments = fields["comment"]["comments"].as_array()?.iter();
        let comments = comments.filter_map(|it| {
            let author = &it["author"];
            // Jira writes a mention with the person's id.
            let to_me = author["accountType"] != "app" && mentions(&it["body"], me);
            Some(Comment {
                mine: author["accountId"] == me,
                to_me: to_me && author["accountId"] != me,
                text: crate::jira::extract_adf_text(&it["body"]),
                at: super::jira::time(it["created"].as_str())?,
            })
        });
        Some(Talk {
            comments: comments.collect(),
            about,
        })
    };
    issues.iter().filter_map(talk).collect()
}

fn mentions(body: &Value, me: &str) -> bool {
    body["type"] == "mention" && body["attrs"]["id"] == me
        || body["content"]
            .as_array()
            .is_some_and(|parts| parts.iter().any(|it| mentions(it, me)))
}
