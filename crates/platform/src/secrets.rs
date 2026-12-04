//! OS-protected secret storage for integration credentials (Windows DPAPI,
//! macOS Keychain, Linux Secret Service). Secrets are never written in
//! plaintext and never logged.

use crate::Error;
#[cfg(target_os = "windows")]
use crate::{noyce_home, write_private_file};
use std::io;
#[cfg(target_os = "windows")]
use std::path::PathBuf;

/// Keychain / Secret Service identity. Kept from the Gnomcode era on purpose: changing it
/// would orphan secrets that existing installs already stored under this name.
#[cfg(unix)]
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

#[cfg(target_os = "macos")]
fn save_secret_os(name: &str, value: &str) -> Result<(), Error> {
    use std::process::Command;
    let service = format!("com.gnomcode.{name}");
    let status = Command::new("security")
        .args([
            "add-generic-password",
            "-U",
            "-s",
            &service,
            "-a",
            KEYSTORE_ID,
            "-w",
            value,
        ])
        .status()?;
    if !status.success() {
        return Err(io::Error::other("macOS Keychain save failed").into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn load_secret_os(name: &str) -> Result<Option<String>, Error> {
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
fn delete_secret_os(name: &str) -> Result<(), Error> {
    use std::process::Command;
    let service = format!("com.gnomcode.{name}");
    let _ = Command::new("security")
        .args(["delete-generic-password", "-s", &service, "-a", KEYSTORE_ID])
        .status();
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn save_secret_os(name: &str, value: &str) -> Result<(), Error> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let mut child = Command::new("secret-tool")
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
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(value.as_bytes())?;
    }
    let status = child.wait()?;
    if !status.success() {
        return Err(io::Error::other("Linux Secret Service save failed").into());
    }
    Ok(())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn load_secret_os(name: &str) -> Result<Option<String>, Error> {
    use std::process::Command;
    let output = Command::new("secret-tool")
        .args(["lookup", "service", KEYSTORE_ID, "account", name])
        .output()?;
    if !output.status.success() || output.stdout.is_empty() {
        return Ok(None);
    }
    let text = String::from_utf8(output.stdout)
        .map_err(|_| io::Error::other("Secret Service value is not valid UTF-8"))?;
    Ok(Some(text))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn delete_secret_os(name: &str) -> Result<(), Error> {
    use std::process::Command;
    let _ = Command::new("secret-tool")
        .args(["clear", "service", KEYSTORE_ID, "account", name])
        .status();
    Ok(())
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
}
