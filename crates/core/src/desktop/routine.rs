//! Routines: steps that worked once, kept so they can run again with no model. A routine
//! holds selectors, checks and values; never what was on the screen.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::node::AppId;
use super::plan::{Expect, Op, Step, Target};
use super::selector::Selector;
use crate::redact::redact_chat_content;

/// The format this version writes and reads.
pub const ROUTINE_VERSION: u32 = 1;
/// Most steps in one routine.
pub const MAX_ROUTINE_STEPS: usize = 200;
/// Most routines kept.
pub const MAX_ROUTINES: usize = 200;
/// Largest routine file.
pub const MAX_ROUTINE_BYTES: usize = 32 * 1024;

/// A value a step types or sets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutineValue {
    /// Always this text.
    Literal(String),
    /// Given each time the routine runs; never stored.
    Param(String),
}

/// One step of a routine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoutineStep {
    /// What to do.
    pub op: Op,
    /// To which control.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Selector>,
    /// The text, key or direction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<RoutineValue>,
    /// What must be true afterwards; its target is a selector.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<Expect>,
    /// The parameter a `value_is` check compares with, in place of its stored value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_param: Option<String>,
    /// Whether the step was marked as one that cannot be taken back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub consequential: bool,
}

/// A saved routine for one app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Routine {
    /// [`ROUTINE_VERSION`] when it was written.
    pub version: u32,
    /// Its name: lowercase letters, digits and hyphens.
    pub name: String,
    /// The app it runs in.
    pub app: AppId,
    /// Part of the window title it was recorded in, to pick the right window.
    pub title_hint: String,
    /// The names of the values to give when running it.
    pub params: Vec<String>,
    /// The steps.
    pub steps: Vec<RoutineStep>,
    /// When it was saved.
    pub created_at: DateTime<Utc>,
}

/// Why a routine cannot be saved or run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RoutineError {
    /// Not a usable name.
    #[error(
        "A routine name is 1 to 48 lowercase letters, digits or hyphens, starting with a letter or digit."
    )]
    BadName,
    /// Nothing to save.
    #[error("There are no successful steps to save.")]
    NoSteps,
    /// Over [`MAX_ROUTINE_STEPS`].
    #[error("A routine holds at most 200 steps.")]
    TooManySteps,
    /// A step's control could not be described for later.
    #[error("Step {0} has no lasting description of its control, so it cannot be replayed.")]
    NotSelector(usize),
    /// A literal value looks like a password or key.
    #[error(
        "Step {0} types something that looks like a secret. Save it as a parameter instead, so it is never stored."
    )]
    SecretLiteral(usize),
    /// A parameter the routine needs was not given.
    #[error("The routine needs a value for `{0}`.")]
    MissingParam(String),
    /// A parameter the routine does not have.
    #[error("`{0}` is not a parameter of this routine.")]
    UnknownParam(String),
    /// A step clicked a point.
    #[error("Step {0} clicks a point on the screen, which does not replay reliably.")]
    PointStep(usize),
}

/// Whether a name is safe as a file name on every system.
#[must_use]
pub fn routine_name_ok(name: &str) -> bool {
    const RESERVED: &[&str] = &["con", "prn", "aux", "nul"];
    let bytes = name.as_bytes();
    let charset = |b: &u8| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-';
    let device = |prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|n| n.len() == 1 && n != "0" && n.bytes().all(|b| b.is_ascii_digit()))
    };
    (1..=48).contains(&bytes.len())
        && bytes[0] != b'-'
        && bytes.iter().all(charset)
        && !RESERVED.contains(&name)
        && !device("com")
        && !device("lpt")
}

fn lasting(target: Option<&Target>, index: usize) -> Result<Option<Selector>, RoutineError> {
    match target {
        None => Ok(None),
        Some(Target::Selector(sel)) => Ok(Some(sel.clone())),
        Some(Target::Point { .. }) => Err(RoutineError::PointStep(index)),
        Some(Target::Id(_)) => Err(RoutineError::NotSelector(index)),
    }
}

/// Makes a routine from recorded steps. `params` maps a parameter name to the sample value
/// that stands for it in the steps. Step numbers in errors start at 1.
pub fn routine_from(
    name: &str,
    app: &AppId,
    title_hint: &str,
    steps: &[Step],
    params: &BTreeMap<String, String>,
    now: DateTime<Utc>,
) -> Result<Routine, RoutineError> {
    if !routine_name_ok(name) {
        return Err(RoutineError::BadName);
    }
    if steps.is_empty() {
        return Err(RoutineError::NoSteps);
    }
    if steps.len() > MAX_ROUTINE_STEPS {
        return Err(RoutineError::TooManySteps);
    }
    let param_for = |value: &str| {
        params
            .iter()
            .find(|(_, sample)| sample.as_str() == value)
            .map(|(name, _)| name.clone())
    };
    let mut used = BTreeSet::new();
    let mut out = Vec::with_capacity(steps.len());
    for (i, step) in steps.iter().enumerate() {
        let number = i + 1;
        let value = match &step.value {
            None => None,
            Some(v) => Some(match param_for(v) {
                Some(param) => {
                    used.insert(param.clone());
                    RoutineValue::Param(param)
                }
                None if redact_chat_content(v) != *v => {
                    return Err(RoutineError::SecretLiteral(number));
                }
                None => RoutineValue::Literal(v.clone()),
            }),
        };
        let mut expect_param = None;
        let expect = match &step.expect {
            None => None,
            Some(expect) => {
                let mut kept = match lasting(expect.target(), number)? {
                    Some(sel) => expect.clone().with_target(Target::Selector(sel)),
                    None => expect.clone(),
                };
                if let Expect::ValueIs { value, .. } = &mut kept {
                    if let Some(param) = param_for(value) {
                        used.insert(param.clone());
                        expect_param = Some(param);
                        value.clear();
                    } else if redact_chat_content(value) != *value {
                        return Err(RoutineError::SecretLiteral(number));
                    }
                }
                Some(kept)
            }
        };
        // A drag ends at a point, and a point does not hold in a later run.
        if step.to.is_some() {
            return Err(RoutineError::PointStep(number));
        }
        out.push(RoutineStep {
            op: step.op,
            target: lasting(step.target.as_ref(), number)?,
            value,
            expect,
            expect_param,
            consequential: step.consequential,
        });
    }
    if let Some(unused) = params.keys().find(|k| !used.contains(*k)) {
        return Err(RoutineError::UnknownParam(unused.clone()));
    }
    Ok(Routine {
        version: ROUTINE_VERSION,
        name: name.to_string(),
        app: app.clone(),
        title_hint: title_hint.to_string(),
        params: used.into_iter().collect(),
        steps: out,
        created_at: now,
    })
}

/// The steps to run, with this run's values filled in.
pub fn bind(
    routine: &Routine,
    params: &BTreeMap<String, String>,
) -> Result<Vec<Step>, RoutineError> {
    if let Some(extra) = params.keys().find(|k| !routine.params.contains(k)) {
        return Err(RoutineError::UnknownParam(extra.clone()));
    }
    let given = |name: &String| {
        params
            .get(name)
            .cloned()
            .ok_or_else(|| RoutineError::MissingParam(name.clone()))
    };
    routine
        .steps
        .iter()
        .map(|step| {
            let value = match &step.value {
                None => None,
                Some(RoutineValue::Literal(v)) => Some(v.clone()),
                Some(RoutineValue::Param(name)) => Some(given(name)?),
            };
            let mut expect = step.expect.clone();
            if let (Some(Expect::ValueIs { value, .. }), Some(name)) =
                (&mut expect, &step.expect_param)
            {
                *value = given(name)?;
            }
            Ok(Step {
                op: step.op,
                target: step.target.clone().map(Target::Selector),
                value,
                to: None,
                expect,
                consequential: step.consequential,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::{NodeId, Role};

    fn sel(role: Role, name: &str) -> Target {
        Target::Selector(Selector {
            role: Some(role),
            name: Some(name.to_string()),
            ..Selector::default()
        })
    }

    fn steps() -> Vec<Step> {
        let proxy = sel(Role::Edit, "Proxy address");
        vec![
            Step {
                op: Op::SetText,
                target: Some(proxy.clone()),
                value: Some("10.0.0.1".into()),
                to: None,
                expect: Some(Expect::ValueIs {
                    target: proxy,
                    value: "10.0.0.1".into(),
                }),
                consequential: false,
            },
            Step {
                op: Op::Key,
                target: None,
                value: Some("tab".into()),
                to: None,
                expect: None,
                consequential: false,
            },
            Step {
                op: Op::Invoke,
                target: Some(sel(Role::Button, "Save")),
                value: None,
                to: None,
                expect: Some(Expect::TitleContains {
                    text: "Saved".into(),
                }),
                consequential: true,
            },
        ]
    }

    fn params(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect()
    }

    fn make(steps: &[Step], p: &[(&str, &str)]) -> Result<Routine, RoutineError> {
        routine_from(
            "set-proxy",
            &AppId("systemsettings.exe".into()),
            "Settings",
            steps,
            &params(p),
            DateTime::UNIX_EPOCH,
        )
    }

    #[test]
    fn routine_from_marks_params() {
        let r = make(&steps(), &[("proxy", "10.0.0.1")]).unwrap();
        assert_eq!(r.params, ["proxy"]);
        assert_eq!(r.steps[0].value, Some(RoutineValue::Param("proxy".into())));
        assert_eq!(r.steps[0].expect_param.as_deref(), Some("proxy"));
        assert_eq!(r.steps[1].value, Some(RoutineValue::Literal("tab".into())));
        assert!(r.steps[2].consequential);
        // The sample value itself is not kept anywhere.
        assert!(!serde_json::to_string(&r).unwrap().contains("10.0.0.1"));

        let plain = make(&steps(), &[]).unwrap();
        assert!(plain.params.is_empty());
        assert_eq!(
            make(&steps(), &[("port", "8080")]),
            Err(RoutineError::UnknownParam("port".into()))
        );
        assert_eq!(make(&[], &[]), Err(RoutineError::NoSteps));
        assert_eq!(
            make(&vec![steps()[1].clone(); 201], &[]),
            Err(RoutineError::TooManySteps)
        );
    }

    #[test]
    fn secret_literal_refuses_save() {
        let mut s = steps();
        s[0].value = Some("sk-ant-api03-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789".into());
        s[0].expect = None;
        assert_eq!(make(&s, &[]), Err(RoutineError::SecretLiteral(1)));
        // Marked as a parameter, the same value is fine: it is not stored.
        let key = s[0].value.clone().unwrap();
        assert!(make(&s, &[("key", &key)]).is_ok());
    }

    #[test]
    fn point_and_id_steps_refused() {
        let mut s = steps();
        s[2].target = Some(Target::Point { x: 5, y: 5 });
        assert_eq!(make(&s, &[]), Err(RoutineError::PointStep(3)));
        s[2].target = Some(Target::Id(NodeId(9)));
        assert_eq!(make(&s, &[]), Err(RoutineError::NotSelector(3)));
    }

    #[test]
    fn bind_fills_and_checks_params() {
        let r = make(&steps(), &[("proxy", "10.0.0.1")]).unwrap();
        let bound = bind(&r, &params(&[("proxy", "192.168.1.1")])).unwrap();
        assert_eq!(bound[0].value.as_deref(), Some("192.168.1.1"));
        assert!(matches!(
            &bound[0].expect,
            Some(Expect::ValueIs { value, .. }) if value == "192.168.1.1"
        ));
        assert!(matches!(bound[2].target, Some(Target::Selector(_))));
        assert_eq!(
            bind(&r, &params(&[])),
            Err(RoutineError::MissingParam("proxy".into()))
        );
        assert_eq!(
            bind(&r, &params(&[("proxy", "x"), ("port", "1")])),
            Err(RoutineError::UnknownParam("port".into()))
        );
    }

    #[test]
    fn names() {
        for ok in ["set-proxy", "a", "2fa", &"a".repeat(48)] {
            assert!(routine_name_ok(ok), "{ok}");
        }
        for bad in [
            "",
            "Set-Proxy",
            "../x",
            "con",
            "com1",
            "lpt9",
            "-x",
            "a b",
            "a.b",
            &"a".repeat(49),
        ] {
            assert!(!routine_name_ok(bad), "{bad}");
        }
        assert!(routine_name_ok("com10") && routine_name_ok("console"));
    }

    #[test]
    fn serde_round_trip_is_stable() {
        let r = make(&steps(), &[("proxy", "10.0.0.1")]).unwrap();
        let json = serde_json::to_string(&r).unwrap();
        assert!(
            json.starts_with(r#"{"version":1,"name":"set-proxy","app":"systemsettings.exe""#),
            "{json}"
        );
        let back: Routine = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
        assert_eq!(serde_json::to_string(&back).unwrap(), json);
    }
}
