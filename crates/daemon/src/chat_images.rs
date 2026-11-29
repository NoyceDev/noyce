//! Images in agent chats, read on demand from the agent's own log and never stored.
//!
//! The Claude Code reader keeps only a marker per image (`chat_meta::IMAGE_MARKER`). When a chat
//! is viewed, `chat_image` reopens the agent's log at the message's byte offset, reads that one
//! line and returns the requested image as a data URL.

use std::io::{BufRead, Seek, SeekFrom};
use std::sync::Arc;

use gnomcode_store::Database;
use serde_json::{Value, json};
use tokio::sync::Mutex;

/// Largest log line read to find an image (images are base64 inside the line).
const MAX_LINE: u64 = 40 * 1024 * 1024;

/// Handles `chat_image` with `event_id` and the zero-based `index` of the image in the message.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(event_id) = request["event_id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 512)
    else {
        return json!({"type": "error", "message": "Choose an image."});
    };
    let index = usize::try_from(request["index"].as_u64().unwrap_or(0)).unwrap_or(0);
    let location = {
        let db = db.lock().await;
        db.chat_event_location(event_id)
            .ok()
            .flatten()
            .and_then(|(session, offset)| {
                let native = session.rsplit(':').next().unwrap_or(&session).to_owned();
                db.find_codex_rollout_path(&native)
                    .ok()
                    .flatten()
                    .map(|path| (path, offset))
            })
    };
    let Some((path, offset)) = location else {
        return json!({"type": "error", "message": "The agent's history for this image is not on this computer."});
    };
    let event = event_id.to_owned();
    let read = tokio::task::spawn_blocking(move || read_image(&path, offset, index)).await;
    match read {
        Ok(Some((media_type, data))) => json!({
            "type": "chat_image", "event_id": event, "index": index,
            "data_url": format!("data:{media_type};base64,{data}"),
        }),
        _ => json!({"type": "error", "message": "This image is no longer in the agent's history."}),
    }
}

/// Finds the `index`th image of the message at `position` and returns its media type and
/// base64 data. Claude Code and Codex logs are addressed by byte offset and keep the image
/// inline; Antigravity transcripts are addressed by `step_index` and point to image files
/// inside the conversation's own folder, which is the only place they are read from.
fn read_image(path: &str, position: i64, index: usize) -> Option<(String, String)> {
    let log = std::path::Path::new(path);
    if log
        .file_name()
        .is_some_and(|name| name == "transcript.jsonl")
    {
        return read_antigravity_image(log, position, index);
    }
    let mut file = std::fs::File::open(log).ok()?;
    file.seek(SeekFrom::Start(u64::try_from(position).ok()?))
        .ok()?;
    let mut line = String::new();
    std::io::Read::take(std::io::BufReader::new(file), MAX_LINE)
        .read_line(&mut line)
        .ok()?;
    let value: Value = serde_json::from_str(line.trim()).ok()?;
    // Claude Code: {"message":{"content":[{"type":"image","source":{base64...}}]}}
    if let Some(blocks) = value["message"]["content"].as_array() {
        let source = &blocks.iter().filter(|b| b["type"] == "image").nth(index)?["source"];
        let media = source["media_type"]
            .as_str()
            .filter(|m| m.starts_with("image/"))?;
        return (source["type"] == "base64").then(|| {
            (
                media.to_owned(),
                source["data"].as_str().unwrap_or("").to_owned(),
            )
        });
    }
    // Codex: {"payload":{"content":[{"type":"input_image","image_url":"data:image/png;base64,..."}]}}
    let url = value["payload"]["content"]
        .as_array()?
        .iter()
        .filter(|part| part["type"] == "input_image")
        .nth(index)?["image_url"]
        .as_str()?;
    let (head, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
    head.starts_with("image/")
        .then(|| (head.to_owned(), data.to_owned()))
}

fn read_antigravity_image(
    log: &std::path::Path,
    step: i64,
    index: usize,
) -> Option<(String, String)> {
    use std::io::Read as _;
    // brain/<conversation>/.system_generated/logs/transcript.jsonl
    let conversation = log.parent()?.parent()?.parent()?.canonicalize().ok()?;
    let file = std::fs::File::open(log).ok()?;
    let entry = std::io::BufReader::new(file)
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
        .find(|v| v["step_index"].as_i64() == Some(step))?;
    let media = entry["media"]
        .as_array()?
        .iter()
        .filter(|m| {
            m["mime_type"]
                .as_str()
                .is_some_and(|t| t.starts_with("image/"))
        })
        .nth(index)?;
    let mime = media["mime_type"].as_str()?.to_owned();
    let uri = media["uri"].as_str()?;
    let raw = uri
        .strip_prefix("file:///")
        .or_else(|| uri.strip_prefix("file://"))?;
    let decoded = percent_decode(raw);
    let candidate = if cfg!(windows) {
        std::path::PathBuf::from(decoded)
    } else {
        std::path::PathBuf::from(format!("/{decoded}"))
    };
    let image = candidate.canonicalize().ok()?;
    if !image.starts_with(&conversation) || std::fs::metadata(&image).ok()?.len() > MAX_LINE {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&image)
        .ok()?
        .read_to_end(&mut bytes)
        .ok()?;
    Some((mime, gnomcode_core::file_preview::encode_base64(&bytes)))
}

/// Decodes `%XX` escapes in a file URI path.
fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        if let (b'%', Some(byte)) = (bytes[i], hex) {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_the_nth_image_from_the_line_at_an_offset() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("log.jsonl");
        let first = "{\"type\":\"user\",\"message\":{\"content\":\"hi\"}}\n";
        let second = "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"text\",\"text\":\"look\"},{\"type\":\"image\",\"source\":{\"type\":\"base64\",\"media_type\":\"image/png\",\"data\":\"AAA\"}},{\"type\":\"image\",\"source\":{\"type\":\"base64\",\"media_type\":\"image/jpeg\",\"data\":\"BBB\"}}]}}\n";
        std::fs::write(&path, format!("{first}{second}")).expect("write");
        let p = path.to_string_lossy();
        let offset = i64::try_from(first.len()).expect("len");
        assert_eq!(
            super::read_image(&p, offset, 1),
            Some(("image/jpeg".into(), "BBB".into()))
        );
        assert_eq!(super::read_image(&p, offset, 2), None);
        assert_eq!(super::read_image(&p, 0, 0), None);
        // Codex keeps a data URL.
        let codex = dir.path().join("rollout.jsonl");
        std::fs::write(&codex, "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"content\":[{\"type\":\"input_image\",\"image_url\":\"data:image/png;base64,CCC\"}]}}
").expect("codex");
        assert_eq!(
            super::read_image(&codex.to_string_lossy(), 0, 0),
            Some(("image/png".into(), "CCC".into()))
        );
    }

    #[test]
    fn antigravity_images_are_read_only_from_the_conversation_folder() {
        let root = tempfile::tempdir().expect("root");
        let convo = root.path().join("brain").join("c1");
        let logs = convo.join(".system_generated").join("logs");
        std::fs::create_dir_all(&logs).expect("dirs");
        let inside = convo.join("shot.png");
        let outside = root.path().join("secret.png");
        std::fs::write(&inside, [1u8, 2, 3]).expect("inside");
        std::fs::write(&outside, [9u8]).expect("outside");
        let uri = |p: &std::path::Path| {
            format!(
                "file:///{}",
                p.to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/")
                    .trim_start_matches('/')
            )
        };
        let line = |step: u32, p: &std::path::Path| {
            format!("{{\"step_index\":{step},\"media\":[{{\"mime_type\":\"image/png\",\"uri\":\"{}\"}}]}}
", uri(p))
        };
        let log = logs.join("transcript.jsonl");
        std::fs::write(&log, format!("{}{}", line(0, &inside), line(1, &outside))).expect("log");
        let p = log.to_string_lossy();
        assert_eq!(
            super::read_image(&p, 0, 0),
            Some(("image/png".into(), "AQID".into()))
        );
        assert_eq!(super::read_image(&p, 1, 0), None);
    }
}
