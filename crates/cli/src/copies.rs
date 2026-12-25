//! `noyce copies`: the copies of the chats that Noyce keeps before an update.

use anyhow::{Context as _, Result};
use noyce_store::{Copies, CopyKind, DatabaseCopy};
use std::path::Path;

#[derive(clap::Subcommand, Debug)]
pub(crate) enum CopiesAction {
    /// Go back to a copy. What your chats are now is kept as another copy. Quit Noyce first.
    Use {
        /// The name of the copy, as `noyce copies` lists it.
        name: String,
    },
    /// Delete a copy.
    Delete {
        /// The name of the copy, as `noyce copies` lists it.
        name: String,
    },
}

pub(crate) fn run(db: &Path, action: Option<CopiesAction>) -> Result<()> {
    let copies = Copies::of(db);
    match action {
        None => list(&copies.list()),
        Some(CopiesAction::Use { name }) => {
            let _alone = noyce_daemon::DaemonLock::hold(0)
                .ok()
                .context("Noyce is running. Quit it, then run this again.")?;
            let had = copies.go_back(&name)?;
            println!(
                "Your chats are back at that copy. What they were until now is kept as {had}.\nTo use an older version of Noyce with them, install it before you start Noyce again."
            );
        }
        Some(CopiesAction::Delete { name }) => {
            copies.delete(&name)?;
            println!("The copy is deleted.");
        }
    }
    Ok(())
}

fn list(copies: &[DatabaseCopy]) {
    if copies.is_empty() {
        println!(
            "There are no copies. Noyce makes one before an update changes how your chats are stored."
        );
    }
    for copy in copies {
        println!("{}\n  {}", copy.name, describe(copy));
    }
}

fn describe(copy: &DatabaseCopy) -> String {
    #[allow(clippy::cast_precision_loss)]
    let mb = copy.bytes as f64 / 1e6;
    let why = match copy.kind {
        CopyKind::Before => format!("before the update to Noyce {}", copy.version),
        CopyKind::Aside => "what you had when you went back to an older copy".to_owned(),
    };
    let newer = if copy.readable {
        ""
    } else {
        ", needs a newer version of Noyce"
    };
    format!("{}, {why}, {mb:.0} MB{newer}", when(copy))
}

fn when(copy: &DatabaseCopy) -> String {
    copy.made_at
        .with_timezone(&chrono::Local)
        .format("%-d %B %Y, %H:%M")
        .to_string()
}

/// `noyce update --back` in a terminal: whether the chats go back as well.
pub(crate) fn wanted(copy: &DatabaseCopy) -> bool {
    use std::io::{IsTerminal as _, Write as _};
    let when = when(copy);
    if !std::io::stdin().is_terminal() {
        println!(
            "Your chats stay as they are. Noyce also has a copy of them from {when}, before the update; --with-copy goes back to it."
        );
        return false;
    }
    print!(
        "Noyce has a copy of your chats from {when}, before the update. Go back to it as well? What you have now is kept beside it. [y/N] "
    );
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer).is_ok()
        && matches!(answer.trim(), "y" | "Y" | "yes" | "Yes")
}
