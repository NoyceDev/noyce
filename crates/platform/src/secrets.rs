//! OS-protected secret storage for integration credentials (Windows DPAPI,
//! macOS Keychain, Linux Secret Service). Secrets are never written in
//! plaintext and never logged.

use crate::{Error, noyce_home, write_private_file};
use std::io;
use std::path::{Path, PathBuf};

/// Keychain / Secret Service identity. Kept from the Gnomcode era on purpose: changing it
/// would orphan secrets that existing installs already stored under this name.
#[cfg(any(unix, test))]
const KEYSTORE_ID: &str = "gnomcode";

/// Validates a secret key name to prevent path traversal or shell metacharacters.
fn validate_name(name: &str) -> Result<(), Error> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "secret name must be 1-64 ASCII letters, digits, '-' or '_'",
        )
        .into());
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn secret_file_path_in(base: &std::path::Path, name: &str) -> PathBuf {
    base.join("secrets").join(format!("{name}.dpapi"))
}

#[cfg(target_os = "windows")]
fn secret_file_path(name: &str) -> PathBuf {
    secret_file_path_in(&noyce_home(), name)
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn file_secret_path_in(base: &Path, name: &str) -> PathBuf {
    base.join("secrets").join(format!("{name}.secret"))
}

#[cfg(unix)]
fn restrict_secret_dir_700(dir: &Path) -> Result<(), Error> {
    use std::os::unix::fs::PermissionsExt as _;
    let meta = std::fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Refusing symlinked secrets directory",
        )
        .into());
    }
    let mut perms = meta.permissions();
    perms.set_mode(0o700);
    std::fs::set_permissions(dir, perms)?;
    Ok(())
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn save_file_secret_at(path: &Path, value: &str) -> Result<(), Error> {
    if let Ok(meta) = std::fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Refusing symlinked secret file",
        )
        .into());
    }
    if let Some(parent) = path.parent() {
        if let Ok(meta) = std::fs::symlink_metadata(parent)
            && meta.file_type().is_symlink()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Refusing symlinked secrets directory",
            )
            .into());
        }
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        restrict_secret_dir_700(parent)?;
    }
    write_private_file(path, value.as_bytes())
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn load_file_secret_at(path: &Path) -> Result<Option<String>, Error> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Refusing non-regular secret file",
        )
        .into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Refusing to read secret file with group or world permissions",
            )
            .into());
        }
    }
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8(bytes)
        .map_err(|_| io::Error::other("Stored file secret is not valid UTF-8"))?;
    Ok(Some(text))
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn delete_file_secret_at(path: &Path) -> Result<(), Error> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Refusing symlinked secret file",
            )
            .into());
        }
        Ok(_) => std::fs::remove_file(path)?,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err.into()),
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn secret_service_available() -> bool {
    if noyce_core::env::var_os("HEADLESS").is_some_and(|v| v == "1")
        || noyce_core::env::var_os("SECRET_BACKEND").is_some_and(|v| v == "file")
    {
        return false;
    }
    static SECRET_TOOL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|v| !v.is_empty())
        // A session bus without secret-tool (WSL, minimal desktops) made every read search PATH
        // for it, ~50 ms each on WSL; look once per run. Installing it later needs a restart.
        && *SECRET_TOOL.get_or_init(|| crate::executables::on_path("secret-tool"))
}

/// Returns the active OS/headless secret storage backend description for diagnostics.
#[must_use]
pub fn secret_backend_label() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Windows DPAPI"
    }
    #[cfg(target_os = "macos")]
    {
        "macOS Keychain, with an owner-only 0600 file fallback"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if secret_service_available() {
            "Linux Secret Service"
        } else {
            "Headless file store (0600)"
        }
    }
}

/// Saves a secret using the OS credential protection mechanism.
///
/// # Errors
/// Returns [`Error`] if the name is invalid or the OS secret store fails.
pub fn save_secret(name: &str, value: &str) -> Result<(), Error> {
    validate_name(name)?;
    save_secret_os(name, value)
}

/// Loads a secret from the OS credential protection mechanism.
///
/// # Errors
/// Returns [`Error`] if the name is invalid or the OS secret store fails.
pub fn load_secret(name: &str) -> Result<Option<String>, Error> {
    validate_name(name)?;
    load_secret_os(name)
}

/// Deletes a secret from the OS credential protection mechanism.
///
/// # Errors
/// Returns [`Error`] if the name is invalid or deletion fails.
pub fn delete_secret(name: &str) -> Result<(), Error> {
    validate_name(name)?;
    delete_secret_os(name)
}

#[cfg(target_os = "windows")]
fn run_dpapi(script: &str, stdin_data: &[u8]) -> Result<Vec<u8>, Error> {
    use std::io::Write as _;
    use std::os::windows::process::CommandExt as _;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(stdin_data)?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(io::Error::other("Windows DPAPI secret operation failed").into());
    }
    Ok(output.stdout)
}

#[cfg(target_os = "windows")]
fn save_secret_os(name: &str, value: &str) -> Result<(), Error> {
    save_secret_at(&secret_file_path(name), value)
}

#[cfg(target_os = "windows")]
fn save_secret_at(path: &std::path::Path, value: &str) -> Result<(), Error> {
    let script = concat!(
        "Add-Type -AssemblyName System.Security; ",
        "$in = [Console]::In.ReadToEnd(); ",
        "$bytes = [System.Text.Encoding]::UTF8.GetBytes($in); ",
        "$enc = [System.Security.Cryptography.ProtectedData]::Protect(",
        "$bytes, $null, [System.Security.Cryptography.DataProtectionScope]::CurrentUser); ",
        "[Console]::Out.Write([Convert]::ToBase64String($enc))"
    );
    let protected = run_dpapi(script, value.as_bytes())?;
    write_private_file(path, &protected)
}

#[cfg(target_os = "windows")]
fn load_secret_os(name: &str) -> Result<Option<String>, Error> {
    load_secret_at(&secret_file_path(name))
}

#[cfg(target_os = "windows")]
fn load_secret_at(path: &std::path::Path) -> Result<Option<String>, Error> {
    if !path.exists() {
        return Ok(None);
    }
    let protected = std::fs::read(path)?;
    let script = concat!(
        "Add-Type -AssemblyName System.Security; ",
        "$b64 = [Console]::In.ReadToEnd().Trim(); ",
        "$enc = [Convert]::FromBase64String($b64); ",
        "$plain = [System.Security.Cryptography.ProtectedData]::Unprotect(",
        "$enc, $null, [System.Security.Cryptography.DataProtectionScope]::CurrentUser); ",
        "[Console]::Out.Write([System.Text.Encoding]::UTF8.GetString($plain))"
    );
    let plain = run_dpapi(script, &protected)?;
    let text = String::from_utf8(plain)
        .map_err(|_| io::Error::other("Stored secret is not valid UTF-8"))?;
    Ok(Some(text))
}

#[cfg(target_os = "windows")]
fn delete_secret_os(name: &str) -> Result<(), Error> {
    delete_secret_at(&secret_file_path(name))
}

#[cfg(target_os = "windows")]
fn delete_secret_at(path: &std::path::Path) -> Result<(), Error> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

/// The `security -i` command line that stores `value`, or `None` when it is too long for one.
/// The secret goes in as hex (`-X`) on stdin, never in argv where process lists show it, so
/// quotes, spaces, backslashes or newlines in it cannot break out of the command. `security -i`
/// reads at most 4095 bytes a line and runs the rest as a new command, so a longer secret
/// (over about 2,000 bytes) is kept in the owner-only file store instead.
#[cfg(any(target_os = "macos", test))]
fn keychain_add_line(name: &str, value: &str) -> Option<String> {
    use std::fmt::Write as _;
    let mut line = format!("add-generic-password -U -s com.gnomcode.{name} -a {KEYSTORE_ID} -X \"");
    for byte in value.bytes() {
        let _ = write!(line, "{byte:02x}");
    }
    line.push_str("\"\n");
    (line.len() <= 4095).then_some(line)
}

/// Whether a Keychain add of `value` holds, from what `security find-generic-password -w` read
/// back: `true` as saved; `false` stored, but printed as hex (it does that for a secret with
/// unprintable bytes), so loading it would not return it and the file store keeps it instead.
/// Missing or different: the add failed, whatever `security -i` exited with.
#[cfg(any(target_os = "macos", test))]
fn keychain_read_back(value: &str, read: Option<&str>) -> Result<bool, Error> {
    use std::fmt::Write as _;
    let mut hex = String::with_capacity(value.len() * 2);
    for byte in value.bytes() {
        let _ = write!(hex, "{byte:02x}");
    }
    match read {
        Some(read) if read == value => Ok(true),
        Some(read) if read.eq_ignore_ascii_case(&hex) => Ok(false),
        _ => Err(io::Error::other("macOS Keychain save failed").into()),
    }
}

/// Saves to the Keychain, or to the owner-only file store when the Keychain cannot hold it as
/// it is (see [`keychain_add_line`] and [`keychain_read_back`]). Only one of them holds a name.
#[cfg(target_os = "macos")]
fn save_secret_os(name: &str, value: &str) -> Result<(), Error> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let file = file_secret_path_in(&noyce_home(), name);
    if let Some(line) = keychain_add_line(name, value) {
        let mut child = Command::new("security")
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let written = child
            .stdin
            .take()
            .map(|mut stdin| stdin.write_all(line.as_bytes()));
        let status = child.wait()?;
        if !matches!(written, Some(Ok(()))) || !status.success() {
            return Err(io::Error::other("macOS Keychain save failed").into());
        }
        if keychain_read_back(value, keychain_load(name)?.as_deref())? {
            // A file left from an earlier long secret would be read first.
            return delete_file_secret_at(&file);
        }
    }
    save_file_secret_at(&file, value)?;
    keychain_delete(name);
    Ok(())
}

/// The file store first: it holds the name only when the Keychain could not.
#[cfg(target_os = "macos")]
fn load_secret_os(name: &str) -> Result<Option<String>, Error> {
    match load_file_secret_at(&file_secret_path_in(&noyce_home(), name))? {
        Some(value) => Ok(Some(value)),
        None => keychain_load(name),
    }
}

#[cfg(target_os = "macos")]
fn keychain_load(name: &str) -> Result<Option<String>, Error> {
    use std::process::Command;
    let service = format!("com.gnomcode.{name}");
    let output = Command::new("security")
        .args([
            "find-generic-password",
            "-w",
            "-s",
            &service,
            "-a",
            KEYSTORE_ID,
        ])
        .output()?;
    if !output.status.success() {
        return Ok(None);
    }
    let text = String::from_utf8(output.stdout)
        .map_err(|_| io::Error::other("Keychain secret is not valid UTF-8"))?;
    Ok(Some(text.trim_end_matches(['\r', '\n']).to_owned()))
}

#[cfg(target_os = "macos")]
fn keychain_delete(name: &str) {
    use std::process::Command;
    let service = format!("com.gnomcode.{name}");
    let _ = Command::new("security")
        .args(["delete-generic-password", "-s", &service, "-a", KEYSTORE_ID])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(target_os = "macos")]
fn delete_secret_os(name: &str) -> Result<(), Error> {
    keychain_delete(name);
    delete_file_secret_at(&file_secret_path_in(&noyce_home(), name))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn save_secret_os(name: &str, value: &str) -> Result<(), Error> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    if secret_service_available()
        && let Ok(mut child) = Command::new("secret-tool")
            .args([
                "store",
                "--label",
                &format!("Noyce {name}"),
                "service",
                KEYSTORE_ID,
                "account",
                name,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(value.as_bytes());
        }
        if let Ok(status) = child.wait()
            && status.success()
        {
            return Ok(());
        }
    }
    save_file_secret_at(&file_secret_path_in(&noyce_home(), name), value)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn load_secret_os(name: &str) -> Result<Option<String>, Error> {
    use std::process::Command;
    if secret_service_available()
        && let Ok(output) = Command::new("secret-tool")
            .args(["lookup", "service", KEYSTORE_ID, "account", name])
            .output()
        && output.status.success()
        && !output.stdout.is_empty()
        && let Ok(text) = String::from_utf8(output.stdout)
    {
        return Ok(Some(text));
    }
    load_file_secret_at(&file_secret_path_in(&noyce_home(), name))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn delete_secret_os(name: &str) -> Result<(), Error> {
    use std::process::Command;
    if secret_service_available() {
        let _ = Command::new("secret-tool")
            .args(["clear", "service", KEYSTORE_ID, "account", name])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    delete_file_secret_at(&file_secret_path_in(&noyce_home(), name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_secret_names() {
        assert!(save_secret("", "val").is_err());
        assert!(save_secret("../escape", "val").is_err());
        assert!(save_secret("bad name", "val").is_err());
        assert!(load_secret("a/b").is_err());
        assert!(delete_secret("a;b").is_err());
    }

    #[test]
    fn keychain_secret_goes_in_as_hex_on_one_stdin_line() {
        let value = "a\" -w x\\\n'b c";
        let line = keychain_add_line("discord-token", value).expect("line");
        assert_eq!(
            line,
            "add-generic-password -U -s com.gnomcode.discord-token -a gnomcode \
             -X \"6122202d7720785c0a27622063\"\n"
        );
        assert_eq!(line.matches('\n').count(), 1);
        assert!(!line.contains(value));
        // `security -i` reads at most 4095 bytes a line: a longer secret goes to the file store.
        let fits = keychain_add_line("big", &"x".repeat(2000)).expect("fits");
        assert!(fits.len() <= 4095);
        assert_eq!(keychain_add_line("big", &"x".repeat(2100)), None);
    }

    #[test]
    fn a_keychain_save_counts_only_when_the_item_reads_back() {
        // Read back as saved: kept in the Keychain.
        assert!(keychain_read_back("tok-1", Some("tok-1")).expect("same"));
        // `security -w` prints a secret with unprintable bytes as hex: loading it would return
        // the hex, so the file store keeps it instead.
        assert!(!keychain_read_back("{\n}", Some("7b0a7d")).expect("hex"));
        assert!(!keychain_read_back("{\n}", Some("7B0A7D")).expect("hex"));
        // Missing or different: the add failed, even when `security -i` exited 0.
        assert!(keychain_read_back("tok-1", None).is_err());
        assert!(keychain_read_back("tok-1", Some("tok-0")).is_err());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_dpapi_roundtrip_never_stores_plaintext() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = secret_file_path_in(dir.path(), "slack_test_token");

        let secret = "xoxb-test-secret-1234567890";
        save_secret_at(&path, secret).expect("save");
        let raw = std::fs::read_to_string(&path).expect("raw");
        assert!(
            !raw.contains(secret),
            "secret must never be stored in plaintext"
        );

        let loaded = load_secret_at(&path).expect("load");
        assert_eq!(loaded.as_deref(), Some(secret));

        delete_secret_at(&path).expect("delete");
        assert_eq!(load_secret_at(&path).expect("after delete"), None);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn secret_service_is_only_used_when_secret_tool_is_installed() {
        assert!(!secret_service_available() || crate::executables::on_path("secret-tool"));
    }

    #[test]
    fn private_file_secret_roundtrip_and_delete() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = file_secret_path_in(dir.path(), "linear_test_key");
        save_file_secret_at(&path, "lin-secret-xyz").expect("save");
        assert_eq!(
            load_file_secret_at(&path).expect("load").as_deref(),
            Some("lin-secret-xyz")
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&path).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            let mut perms = std::fs::metadata(&path).expect("meta").permissions();
            perms.set_mode(0o644);
            std::fs::set_permissions(&path, perms).expect("chmod 644");
            assert!(load_file_secret_at(&path).is_err());
        }
        delete_file_secret_at(&path).expect("delete");
        assert_eq!(load_file_secret_at(&path).expect("deleted"), None);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn linux_headless_fallback_roundtrips_0600_secret_without_dbus() {
        if std::env::var_os("NOYCE_TEST_HEADLESS_SECRET").is_some() {
            save_secret("headless_ci_key", "tok-abc-123").expect("save");
            assert_eq!(
                load_secret("headless_ci_key").expect("load").as_deref(),
                Some("tok-abc-123")
            );
            assert_eq!(secret_backend_label(), "Headless file store (0600)");
            delete_secret("headless_ci_key").expect("delete");
            assert_eq!(load_secret("headless_ci_key").expect("deleted"), None);
            return;
        }
        let home = tempfile::tempdir().expect("tempdir");
        let out = std::process::Command::new(std::env::current_exe().expect("exe"))
            .args([
                "--exact",
                "secrets::tests::linux_headless_fallback_roundtrips_0600_secret_without_dbus",
            ])
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env("NOYCE_HOME", home.path())
            .env("NOYCE_HEADLESS", "1")
            .env("NOYCE_TEST_HEADLESS_SECRET", "1")
            .output()
            .expect("spawn");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
}
