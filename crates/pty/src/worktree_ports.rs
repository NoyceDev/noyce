use crate::Error;
use noyce_platform::executables::physical_workspace_path;
use noyce_store::WorktreePorts;
use std::path::{Component, Path};

/// Returns the managed checkout ID for a workspace, including a checkout subfolder.
#[must_use]
pub fn worktree_lane(root: &Path, workspace: &Path) -> Option<String> {
    let checkouts = root.join("checkouts");
    let physical = physical_workspace_path(workspace);
    let relative = physical
        .strip_prefix(&checkouts)
        .ok()
        .map(Path::to_owned)
        .or_else(|| noyce_platform::wsl::in_checkouts(workspace).map(Into::into))
        .or_else(|| {
            if noyce_platform::wsl::is_wsl_path(workspace) {
                return None;
            }
            Some(
                physical
                    .canonicalize()
                    .ok()?
                    .strip_prefix(checkouts.canonicalize().ok()?)
                    .ok()?
                    .to_owned(),
            )
        })?;
    let mut parts = relative.components();
    let Component::Normal(lane) = parts.next()? else {
        return None;
    };
    let lane = lane.to_str()?;
    if lane.starts_with('.')
        || !lane
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        || parts.as_path().as_os_str().is_empty()
        || !parts.all(|part| matches!(part, Component::Normal(_)))
        || !root.join("records").join(format!("{lane}.json")).is_file()
    {
        return None;
    }
    Some(lane.into())
}

pub(super) fn environment(workspace: &Path) -> Result<Vec<(String, String)>, Error> {
    let root = noyce_platform::worktrees_root();
    let Some(lane) = worktree_lane(&root, workspace) else {
        return Ok(Vec::new());
    };
    let range = WorktreePorts::open(&root).and_then(|mut ports| ports.allocate(&lane)).map_err(|error| {
        if matches!(error, noyce_store::Error::WorktreePortsExhausted) {
            Error::Process(error.to_string())
        } else {
            Error::Process("Could not assign development ports because the local reservation database is unavailable. Check that Noyce can write to its data folder, then retry.".into())
        }
    })?;
    let mut vars = vec![("PORT".into(), range.base.to_string())];
    // GNOMCODE_* copies keep project scripts written before the rename working.
    for prefix in ["NOYCE", "GNOMCODE"] {
        vars.push((format!("{prefix}_PORT_BASE"), range.base.to_string()));
        vars.push((format!("{prefix}_PORT_END"), range.end.to_string()));
        vars.push((
            format!("{prefix}_PORT_RANGE"),
            format!("{}-{}", range.base, range.end),
        ));
    }
    Ok(vars)
}
