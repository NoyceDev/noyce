//! Questions an agent asks the person, answered from a card in the console or on a phone.
//!
//! The card does not know which agent asks. Each agent route translates its own question
//! format into [`Question`] and the chosen [`Answer`]s back, and declares only what the agent
//! supports (multi-select, free text). A route that cannot translate a question returns
//! `None`, and the agent asks in its own terminal instead. Pure: no I/O.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Most questions one request may carry.
pub const MAX_QUESTIONS: usize = 8;
/// Most options one question may offer.
pub const MAX_OPTIONS: usize = 12;
/// Longest question text kept.
const MAX_TEXT: usize = 600;
/// Longest header, option label or id kept.
const MAX_LABEL: usize = 120;
/// Longest option description kept.
const MAX_DESCRIPTION: usize = 300;
/// Longest free-text answer accepted.
pub const MAX_FREE_TEXT: usize = 2000;

/// One option the agent offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// What is sent back when chosen.
    pub label: String,
    /// What choosing it means, when the agent says.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// One question as shown on the card.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// The agent's own handle for the question, echoed in the answer.
    pub id: String,
    /// Short title, when the agent gives one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub header: String,
    /// The question.
    pub text: String,
    /// Options to choose from; empty means free text only.
    #[serde(default)]
    pub options: Vec<Choice>,
    /// Whether several options may be chosen.
    #[serde(default)]
    pub multi: bool,
    /// Whether the agent accepts an answer of the person's own words.
    #[serde(default)]
    pub free_text: bool,
}

/// The person's answer to one question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// [`Question::id`] it answers.
    pub question_id: String,
    /// Chosen option labels, or one free-text value.
    pub values: Vec<String>,
}

fn clean(value: &str, max: usize) -> String {
    value
        .chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .take(max)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Bounds and cleans a question set from an agent route. `None` when it is empty, too large,
/// or a question cannot be answered (no text, or no options and no free text).
#[must_use]
pub fn sanitize(questions: &[Question]) -> Option<Vec<Question>> {
    if questions.is_empty() || questions.len() > MAX_QUESTIONS {
        return None;
    }
    let mut out = Vec::with_capacity(questions.len());
    for question in questions {
        if question.options.len() > MAX_OPTIONS {
            return None;
        }
        let options: Vec<Choice> = question
            .options
            .iter()
            .map(|choice| Choice {
                label: clean(&choice.label, MAX_LABEL),
                description: clean(&choice.description, MAX_DESCRIPTION),
            })
            .collect();
        let cleaned = Question {
            id: clean(&question.id, MAX_TEXT),
            header: clean(&question.header, MAX_LABEL),
            text: clean(&question.text, MAX_TEXT),
            multi: question.multi && !options.is_empty(),
            free_text: question.free_text,
            options,
        };
        let labels_ok = cleaned.options.iter().all(|c| !c.label.is_empty());
        let distinct = cleaned
            .options
            .iter()
            .enumerate()
            .all(|(i, c)| cleaned.options[..i].iter().all(|o| o.label != c.label));
        if cleaned.id.is_empty()
            || cleaned.text.is_empty()
            || !labels_ok
            || !distinct
            || (cleaned.options.is_empty() && !cleaned.free_text)
            || out.iter().any(|q: &Question| q.id == cleaned.id)
        {
            return None;
        }
        out.push(cleaned);
    }
    Some(out)
}

/// Checks answers against the questions: every question answered once, single-select with
/// one value, options only from those offered unless free text is allowed. Returns the
/// answers in question order, or `None` when they do not fit.
#[must_use]
pub fn validate(questions: &[Question], answers: &[Answer]) -> Option<Vec<Answer>> {
    if answers.len() != questions.len() {
        return None;
    }
    let mut out = Vec::with_capacity(questions.len());
    for question in questions {
        let mut found = answers.iter().filter(|a| a.question_id == question.id);
        let answer = found.next()?;
        if found.next().is_some() {
            return None;
        }
        let values: Vec<String> = answer
            .values
            .iter()
            .map(|v| clean(v, MAX_FREE_TEXT))
            .collect();
        if values.is_empty() || values.iter().any(String::is_empty) {
            return None;
        }
        let offered = |v: &String| question.options.iter().any(|c| &c.label == v);
        let fits = if values.iter().all(offered) {
            question.multi || values.len() == 1
        } else {
            // Own words: exactly one value, and only where the agent takes it.
            question.free_text && values.len() == 1
        };
        let distinct = values
            .iter()
            .enumerate()
            .all(|(i, v)| !values[..i].contains(v));
        if !fits || !distinct {
            return None;
        }
        out.push(Answer {
            question_id: question.id.clone(),
            values,
        });
    }
    Some(out)
}

/// How an agent's questions and permission prompts reach the person. Every agent goes
/// through this one table; the card itself never checks which agent asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Route {
    /// Permission prompts can be answered on a card.
    pub permission_card: bool,
    /// Questions can be answered on a card.
    pub question_card: bool,
    /// Why anything without a card is answered in the agent's terminal.
    pub fallback_reason: Option<&'static str>,
}

/// The adapter routes for an agent slug. Unknown agents use the terminal.
#[must_use]
pub fn route(agent: &str) -> Route {
    let (permission_card, question_card, fallback_reason) = match agent {
        // PermissionRequest hook (passed per launch with --settings for chats Noyce starts,
        // or from `noyce integrate claude`): tool approvals and AskUserQuestion.
        "claude-code" | "claude" => (true, true, None),
        // app-server approvals and item/tool/requestUserInput.
        "codex" => (true, true, None),
        // ACP permission requests, and `elicitation/create` for questions.
        "antigravity" | "agy" | "acp" => (true, true, None),
        "opencode" => (
            false,
            false,
            Some("OpenCode runs in its own terminal with no approval or question protocol"),
        ),
        _ => (
            false,
            false,
            Some("this agent runs in its own terminal with no structured prompt protocol"),
        ),
    };
    Route {
        permission_card,
        question_card,
        fallback_reason,
    }
}

/// The route for an agent as this chat actually runs it. Codex's cards come from its app-server
/// and Antigravity's from ACP: in a chat that runs the agent's own terminal instead, its prompts
/// are answered there. Claude Code's cards come from its hook, which works in both.
#[must_use]
pub fn route_for(agent: &str, protocol: bool) -> Route {
    let route = route(agent);
    match agent {
        "codex" | "antigravity" | "agy" | "acp" if !protocol => Route {
            permission_card: false,
            question_card: false,
            fallback_reason: Some(
                "this chat runs the agent in its own terminal, so its approvals and questions are answered there",
            ),
        },
        _ => route,
    }
}

/// Claude Code tool that asks the person questions.
pub const CLAUDE_TOOL: &str = "AskUserQuestion";

/// Questions in a Claude Code `AskUserQuestion` tool input. Claude matches answers by the
/// question text, so the text is the id. Claude always offers its own "Other" entry, so free
/// text is allowed.
#[must_use]
pub fn claude_questions(tool_input: &Value) -> Option<Vec<Question>> {
    let raw = tool_input.get("questions")?.as_array()?;
    let mut questions = Vec::with_capacity(raw.len());
    for item in raw {
        let text = item.get("question")?.as_str()?;
        let options = item
            .get("options")
            .and_then(Value::as_array)
            .map(|options| {
                options
                    .iter()
                    .map(|o| {
                        Some(Choice {
                            label: o.get("label")?.as_str()?.to_owned(),
                            description: o
                                .get("description")
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_owned(),
                        })
                    })
                    .collect::<Option<Vec<_>>>()
            })
            .unwrap_or(Some(Vec::new()))?;
        questions.push(Question {
            id: text.to_owned(),
            header: item
                .get("header")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            text: text.to_owned(),
            options,
            multi: item.get("multiSelect").and_then(Value::as_bool) == Some(true),
            free_text: true,
        });
    }
    let cleaned = sanitize(&questions)?;
    // The text is Claude's key: if cleaning changed it, the answer would not match.
    cleaned
        .iter()
        .zip(&questions)
        .all(|(c, q)| c.id == q.id)
        .then_some(cleaned)
}

/// JSON a Claude Code `PermissionRequest` hook prints to answer an `AskUserQuestion` call:
/// allow, with the original input plus `answers` (question text to label; several labels
/// joined with commas).
#[must_use]
pub fn claude_answer_output(tool_input: &Value, answers: &[Answer]) -> String {
    let mut input = tool_input.as_object().cloned().unwrap_or_default();
    let mut map = Map::new();
    for answer in answers {
        map.insert(
            answer.question_id.clone(),
            Value::String(answer.values.join(", ")),
        );
    }
    input.insert("answers".to_owned(), Value::Object(map));
    serde_json::json!({"hookSpecificOutput": {
        "hookEventName": "PermissionRequest",
        "decision": {"behavior": "allow", "updatedInput": Value::Object(input)},
    }})
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn claude_input() -> Value {
        json!({"questions": [
            {"question": "Which framework?", "header": "Framework", "multiSelect": false,
             "options": [{"label": "React", "description": "Component library"},
                         {"label": "Vue", "description": "Progressive framework"}]},
            {"question": "Which checks?", "header": "Checks", "multiSelect": true,
             "options": [{"label": "Lint", "description": ""}, {"label": "Tests", "description": ""}]}
        ]})
    }

    fn answer(id: &str, values: &[&str]) -> Answer {
        Answer {
            question_id: id.to_owned(),
            values: values.iter().map(|v| (*v).to_owned()).collect(),
        }
    }

    #[test]
    fn claude_questions_translate_with_free_text_and_multi_select() {
        let questions = claude_questions(&claude_input()).unwrap();
        assert_eq!(questions.len(), 2);
        assert_eq!(questions[0].id, "Which framework?");
        assert_eq!(questions[0].header, "Framework");
        assert_eq!(questions[0].options[1].description, "Progressive framework");
        assert!(!questions[0].multi && questions[0].free_text);
        assert!(questions[1].multi);
    }

    #[test]
    fn unreadable_claude_input_falls_back_to_the_terminal() {
        assert!(claude_questions(&json!({})).is_none());
        assert!(claude_questions(&json!({"questions": []})).is_none());
        assert!(claude_questions(&json!({"questions": [{"header": "x"}]})).is_none());
        assert!(
            claude_questions(&json!({"questions": [{"question": "q", "options": [{"x": 1}]}]}))
                .is_none()
        );
    }

    #[test]
    fn answers_must_fit_what_each_question_offers() {
        let qs = claude_questions(&claude_input()).unwrap();
        let ok = validate(
            &qs,
            &[
                answer("Which checks?", &["Lint", "Tests"]),
                answer("Which framework?", &["Vue"]),
            ],
        )
        .unwrap();
        assert_eq!(ok[0].question_id, "Which framework?");
        // Own words are fine where free text is allowed.
        assert!(
            validate(
                &qs,
                &[
                    answer("Which framework?", &["Svelte"]),
                    answer("Which checks?", &["Lint"])
                ]
            )
            .is_some()
        );
        for bad in [
            vec![answer("Which framework?", &["Vue"])],
            vec![
                answer("Which framework?", &["React", "Vue"]),
                answer("Which checks?", &["Lint"]),
            ],
            vec![
                answer("Which framework?", &[]),
                answer("Which checks?", &["Lint"]),
            ],
            vec![
                answer("Which framework?", &["Vue"]),
                answer("Which checks?", &["Lint", "Lint"]),
            ],
            vec![
                answer("Which framework?", &["Vue"]),
                answer("Which framework?", &["Vue"]),
            ],
        ] {
            assert!(validate(&qs, &bad).is_none(), "{bad:?}");
        }
        let mut closed = qs.clone();
        closed[0].free_text = false;
        assert!(
            validate(
                &closed,
                &[
                    answer("Which framework?", &["Svelte"]),
                    answer("Which checks?", &["Lint"])
                ]
            )
            .is_none()
        );
    }

    #[test]
    fn claude_output_keeps_the_input_and_adds_answers() {
        let out: Value = serde_json::from_str(&claude_answer_output(
            &claude_input(),
            &[
                answer("Which framework?", &["React"]),
                answer("Which checks?", &["Lint", "Tests"]),
            ],
        ))
        .unwrap();
        let decision = &out["hookSpecificOutput"]["decision"];
        assert_eq!(
            out["hookSpecificOutput"]["hookEventName"],
            "PermissionRequest"
        );
        assert_eq!(decision["behavior"], "allow");
        assert_eq!(
            decision["updatedInput"]["questions"],
            claude_input()["questions"]
        );
        assert_eq!(
            decision["updatedInput"]["answers"],
            json!({"Which framework?": "React", "Which checks?": "Lint, Tests"})
        );
    }

    #[test]
    fn sanitize_rejects_what_cannot_be_answered() {
        let q = |id: &str, options: Vec<Choice>, free_text| Question {
            id: id.into(),
            header: String::new(),
            text: "t".into(),
            options,
            multi: false,
            free_text,
        };
        let c = |l: &str| Choice {
            label: l.into(),
            description: String::new(),
        };
        assert!(sanitize(&[]).is_none());
        assert!(sanitize(&[q("a", vec![], false)]).is_none());
        assert!(sanitize(&[q("a", vec![c("x"), c("x")], false)]).is_none());
        assert!(sanitize(&[q("a", vec![c("x")], false), q("a", vec![c("y")], false)]).is_none());
        assert!(sanitize(&[q("a", vec![], true)]).is_some());
        let many: Vec<Question> = (0..=MAX_QUESTIONS)
            .map(|i| q(&i.to_string(), vec![c("x")], false))
            .collect();
        assert!(sanitize(&many).is_none());
    }

    #[test]
    fn every_agent_has_a_route_and_each_fallback_says_why() {
        for agent in [
            "claude-code",
            "codex",
            "antigravity",
            "opencode",
            "generic-cli",
            "other",
        ] {
            let r = route(agent);
            assert_eq!(
                r.fallback_reason.is_none(),
                r.permission_card && r.question_card,
                "{agent}"
            );
        }
        assert!(route("codex").question_card && route("claude-code").question_card);
        assert!(route("antigravity").permission_card && route("antigravity").question_card);
        assert!(route("acp").permission_card && route("acp").question_card);
        // In their own terminal, Codex and Antigravity have no cards; Claude Code's hook still works.
        assert!(
            !route_for("codex", false).question_card && !route_for("codex", false).permission_card
        );
        assert!(!route_for("agy", false).permission_card);
        assert_eq!(route_for("codex", true), route("codex"));
        assert_eq!(route_for("claude-code", false), route("claude-code"));
    }
}
