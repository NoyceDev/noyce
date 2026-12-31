//! Ends a program together with everything it started.

/// A program Noyce started. Dropping this ends it and what it started, unless it is
/// [`finished`](Self::finished). `git` for one does its work in other programs, which go on
/// writing when only `git` is ended.
#[derive(Debug)]
pub struct ProcessTree(Option<u32>);

impl ProcessTree {
    /// Makes `command` start apart from Noyce, so what it starts can be told from Noyce's own.
    pub fn apart(command: &mut std::process::Command) {
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            command.process_group(0);
        }
        #[cfg(windows)]
        let _ = command;
    }

    /// The program with the process ID `pid`, started from a command that went through
    /// [`apart`](Self::apart).
    #[must_use]
    pub const fn new(pid: u32) -> Self {
        Self(Some(pid))
    }

    /// It ended by itself, so there is nothing to end.
    pub fn finished(mut self) {
        self.0 = None;
    }
}

impl Drop for ProcessTree {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            // One that ended meanwhile is what was wanted.
            let _ = crate::stop_owned_process(pid);
        }
    }
}
