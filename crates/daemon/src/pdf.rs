//! The words of a PDF, for agents that cannot open one.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(20);

/// The words in it. `None` when there are none: it is a scan, locked or damaged.
#[must_use]
pub fn text(bytes: &[u8]) -> Option<String> {
    let it = lopdf::Document::load_mem(bytes).ok()?;
    let pages = it.get_pages();
    let words = pages
        .keys()
        .filter_map(|page| it.extract_text(&[*page]).ok());
    let words = words.collect::<Vec<_>>().join("\n");
    (!words.trim().is_empty()).then_some(words)
}

/// The words of `file`, read by a process of their own: a release build ends at a panic, and a
/// file somebody sent must not be able to end Noyce.
pub(crate) async fn read(file: &Path) -> Option<String> {
    if cfg!(test) {
        return text(&std::fs::read(file).ok()?);
    }
    let me = std::env::current_exe().ok()?;
    let mut command = noyce_platform::executables::background_command(me);
    command.arg("pdf-text").arg(file);
    let mut command = tokio::process::Command::from(command);
    command.stdin(Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(PATIENCE, command.output()).await;
    let out = out.ok()?.ok().filter(|out| out.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
pub(crate) mod tests {
    pub(crate) const BRIEF: &str = r"%PDF-1.4
1 0 obj
<</Type/Catalog/Pages 2 0 R>>
endobj
2 0 obj
<</Type/Pages/Count 2/Kids[5 0 R 7 0 R]>>
endobj
3 0 obj
<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>
endobj
4 0 obj
<</Length 100>>stream
BT /F1 14 Tf 60 700 Td 20 TL (Shop brief) Tj T* (Goal: show delivery cost before checkout.) Tj T* ET
endstream
endobj
5 0 obj
<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 4 0 R>>
endobj
6 0 obj
<</Length 113>>stream
BT /F1 14 Tf 60 700 Td 20 TL (Budget) Tj T* (The budget is 4,250 pounds.) Tj T* (Deadline: 14 February.) Tj T* ET
endstream
endobj
7 0 obj
<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F1 3 0 R>>>>/Contents 6 0 R>>
endobj
xref
0 8
0000000000 65535 f 
0000000009 00000 n 
0000000054 00000 n 
0000000111 00000 n 
0000000174 00000 n 
0000000322 00000 n 
0000000434 00000 n 
0000000595 00000 n 
trailer<</Size 8/Root 1 0 R>>
startxref
707
%%EOF";

    #[test]
    fn the_words_of_every_page_are_read() {
        let words = super::text(BRIEF.as_bytes()).expect("words");
        assert!(words.contains("Goal: show delivery cost before checkout."));
        assert!(words.contains("The budget is 4,250 pounds.\nDeadline: 14 February."));
        assert_eq!(super::text(b"%PDF-1.4 torn"), None);
        assert_eq!(super::text(b""), None);
    }
}
