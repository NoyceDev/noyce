// Minimal fake `adb` for the Windows device job: one emulator that answers the calls the
// daemon makes for list, status, screenshot and tap. Build with `rustc fake_adb.rs -o adb.exe`.
use std::io::Write;

// 1x1 PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0,
    0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest: Vec<&str> = if args.first().map(String::as_str) == Some("-s") {
        args.iter().skip(2).map(String::as_str).collect()
    } else {
        args.iter().map(String::as_str).collect()
    };
    let mut out = std::io::stdout().lock();
    match rest.as_slice() {
        ["version"] => {
            let _ = write!(out, "Android Debug Bridge version 1.0.41\nVersion 35.0.0-1\n");
        }
        ["devices", ..] => {
            let _ = write!(out, "List of devices attached\nemulator-5554\tdevice model:Fake\n");
        }
        ["exec-out", "screencap", ..] => {
            let _ = out.write_all(PNG);
        }
        ["shell", "wm", "size"] => {
            let _ = write!(out, "Physical size: 1080x1920\n");
        }
        ["exec-out", "uiautomator", ..] => {
            let _ = write!(out, "<hierarchy><node text=\"Fake\" bounds=\"[0,0][1080,1920]\" clickable=\"true\" /></hierarchy>");
        }
        _ => {}
    }
}
