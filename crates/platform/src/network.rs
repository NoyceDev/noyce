//! Whether what goes over the connection costs the person extra. A system that does not say is
//! `None`, never a guess: macOS has no way to ask without an app of its own.

use crate::executables::background_command;
use std::process::Stdio;

/// Whether the system calls the connection metered. Asks another program, so not on every tick.
#[must_use]
pub fn metered() -> Option<bool> {
    // Noyce for Linux can itself run inside WSL, where Windows knows.
    if cfg!(windows) || std::env::var_os("WSL_DISTRO_NAME").is_some() {
        const ASK: &str = "$p=[Windows.Networking.Connectivity.NetworkInformation,Windows.Networking.Connectivity,ContentType=WindowsRuntime]::GetInternetConnectionProfile(); if($p){$c=$p.GetConnectionCost(); \"$($c.NetworkCostType) $($c.Roaming) $($c.OverDataLimit)\"}";
        let args = ["-NoProfile", "-NonInteractive", "-Command", ASK];
        return windows(&ask("powershell.exe", &args)?);
    }
    if cfg!(target_os = "linux") {
        const NAME: &str = "org.freedesktop.NetworkManager";
        let path = "/org/freedesktop/NetworkManager";
        let args = ["--system", "--timeout=5", "get-property"];
        let args = [&args[..], &[NAME, path, NAME, "Metered"]].concat();
        return network_manager(&ask("busctl", &args)?);
    }
    None
}

fn ask(program: &str, args: &[&str]) -> Option<String> {
    let mut command = background_command(program);
    command.args(args).stdin(Stdio::null());
    let output = command.output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    output.status.success().then_some(text)
}

/// `NetworkCostType Roaming OverDataLimit`.
fn windows(text: &str) -> Option<bool> {
    let mut words = text.split_whitespace();
    let cost = match words.next()? {
        "Unrestricted" => false,
        "Fixed" | "Variable" => true,
        _ => return None,
    };
    Some(cost || words.any(|it| it.eq_ignore_ascii_case("true")))
}

/// `NMMetered`: 1 and 3 are yes and probably yes, 2 and 4 no and probably no.
fn network_manager(text: &str) -> Option<bool> {
    match text.split_whitespace().last()? {
        "1" | "3" => Some(true),
        "2" | "4" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_each_system_says() {
        assert_eq!(windows("Unrestricted False False\r\n"), Some(false));
        assert_eq!(windows("Unrestricted True False\r\n"), Some(true));
        assert_eq!(windows("Variable False False\r\n"), Some(true));
        assert_eq!((windows("Unknown False False"), windows("")), (None, None));
        assert_eq!(network_manager("u 1\n"), Some(true));
        assert_eq!(network_manager("u 4\n"), Some(false));
        assert_eq!(
            (network_manager("u 0\n"), network_manager("")),
            (None, None)
        );
    }

    #[test]
    fn this_computer_answers() {
        let _ = metered();
    }
}
