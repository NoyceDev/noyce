//! Keeps the model price list up to date: once a day the daemon downloads the public list at
//! <https://github.com/NoyceDev/prices>. Nothing about the person or their usage is sent.

use chrono::{DateTime, Duration, Utc};
use noyce_store::{Database, PriceListStatus};
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

/// Where the list lives when the website cannot be reached.
const GITHUB: &str = "https://raw.githubusercontent.com/NoyceDev/prices/main/prices.json";
/// The list is about 30 KB.
const MAX_BYTES: usize = 1024 * 1024;
const EVERY: Duration = Duration::hours(24);
/// How often to see whether a day has passed; also how soon a failed download is tried again.
const LOOK: std::time::Duration = std::time::Duration::from_secs(60 * 60);

fn addresses() -> Vec<String> {
    noyce_core::branding::branding()
        .map(|b| format!("{}/prices.json", b.base_url.trim_end_matches('/')))
        .into_iter()
        .chain([GITHUB.to_owned()])
        .collect()
}

/// Whether automatic downloads are allowed at all: `NOYCE_AUTO_UPDATE=0` turns off this one and
/// the update check. A development build does neither unless `NOYCE_AUTO_UPDATE=1` says so: it
/// is started by tests and by hand, again and again, and has no update to install.
pub(crate) fn allowed() -> bool {
    allowed_for(
        noyce_core::env::var("AUTO_UPDATE").ok().as_deref(),
        cfg!(debug_assertions),
    )
}

fn allowed_for(switch: Option<&str>, development: bool) -> bool {
    match switch.map(str::trim) {
        Some("0") => false,
        None | Some("") => !development,
        Some(_) => true,
    }
}

/// Whether the daily download is on for this install. A Noyce whose updates come from this
/// computer (`NOYCE_UPDATE_MANIFEST_URL`) is one whose updates are being tested: it asks the
/// website for no price list either.
pub(crate) fn enabled(db: &Database) -> bool {
    allowed()
        && crate::update::manifest_override_from_env().is_none()
        && db.get_price_updates_enabled().unwrap_or(true)
}

fn due(status: &PriceListStatus, now: DateTime<Utc>) -> bool {
    // A time ahead of the clock (it was set back) counts as due.
    status
        .checked_at
        .is_none_or(|at| at > now || now - at >= EVERY)
}

/// Starts the daily download.
#[must_use]
pub fn spawn(db: Arc<Mutex<Database>>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(LOOK);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let wanted = {
                let db = db.lock().await;
                enabled(&db)
                    && db
                        .price_list_status()
                        .is_ok_and(|status| due(&status, Utc::now()))
            };
            if wanted && let Err(error) = refresh(&db).await {
                tracing::debug!(%error, "model prices not refreshed; keeping the list in use");
            }
        }
    })
}

/// Downloads the price list and uses it. Returns whether any price changed. On an error the
/// list in use stays.
pub(crate) async fn refresh(db: &Arc<Mutex<Database>>) -> Result<bool, String> {
    refresh_from(db, &addresses()).await
}

async fn refresh_from(db: &Arc<Mutex<Database>>, addresses: &[String]) -> Result<bool, String> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|_| "the download could not start".to_owned())?;
    let mut problem = "no address to download from".to_owned();
    for address in addresses {
        let json = match download(&client, address).await {
            Ok(json) => json,
            Err(error) => {
                problem = error;
                continue;
            }
        };
        let db = Arc::clone(db);
        let used = tokio::task::spawn_blocking(move || {
            let mut db = db.blocking_lock();
            let changed = db.use_price_list(&json)?;
            db.set_price_list_checked(Utc::now())?;
            Ok::<_, noyce_store::Error>(changed)
        })
        .await
        .map_err(|_| "the price list could not be stored".to_owned())?;
        match used {
            Ok(changed) => return Ok(changed),
            Err(error) => problem = error.to_string(),
        }
    }
    Err(problem)
}

async fn download(client: &reqwest::Client, address: &str) -> Result<String, String> {
    let mut answer = client
        .get(address)
        .send()
        .await
        .map_err(|_| "the price list could not be reached".to_owned())?;
    if !answer.status().is_success() {
        return Err(format!(
            "the price list answered HTTP {}",
            answer.status().as_u16()
        ));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = answer
        .chunk()
        .await
        .map_err(|_| "the price list stopped part way".to_owned())?
    {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_BYTES {
            return Err("the price list is too large".to_owned());
        }
    }
    String::from_utf8(bytes).map_err(|_| "the price list is not text".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::pricing::PriceList;

    async fn serve(body: String) -> String {
        let app = axum::Router::new().route(
            "/prices.json",
            axum::routing::get(move || {
                let body = body.clone();
                async move { body }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("port");
        let address = listener.local_addr().expect("address");
        tokio::spawn(async move { axum::serve(listener, app).await });
        format!("http://{address}/prices.json")
    }

    #[tokio::test]
    async fn a_good_list_is_used_even_when_the_first_address_fails() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        assert!(due(
            &db.lock().await.price_list_status().expect("status"),
            Utc::now()
        ));
        let page = serve("<html>not here</html>".to_owned()).await;
        let good = serve(PriceList::bundled_json().to_owned()).await;
        assert_eq!(refresh_from(&db, &[page, good]).await, Ok(false));
        let status = db.lock().await.price_list_status().expect("status");
        assert!(!due(&status, Utc::now()));
        assert!(due(&status, Utc::now() + EVERY));
    }

    #[tokio::test]
    async fn a_failed_download_keeps_the_list_and_is_tried_again() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let page = serve(r#"{"format":1,"updated":"2030-01-01T00:00:00Z","suffixes":[],"aliases":{},"prices":[]}"#.to_owned()).await;
        assert!(refresh_from(&db, &[page]).await.is_err());
        let status = db.lock().await.price_list_status().expect("status");
        assert_eq!(status.updated, PriceList::bundled().updated());
        assert!(due(&status, Utc::now()));
    }

    #[test]
    fn a_development_build_downloads_nothing_by_itself() {
        // An installed Noyce: on, unless it is turned off.
        assert!(allowed_for(None, false));
        assert!(allowed_for(Some(""), false));
        assert!(allowed_for(Some("1"), false));
        assert!(!allowed_for(Some("0"), false));
        // A build for development and tests: off, unless it is turned on.
        assert!(!allowed_for(None, true));
        assert!(!allowed_for(Some(" "), true));
        assert!(!allowed_for(Some("0"), true));
        assert!(allowed_for(Some("1"), true));
        // Tests are development builds, so no test downloads the list or checks for an update.
        assert_eq!(
            allowed(),
            noyce_core::env::var("AUTO_UPDATE").is_ok_and(|switch| switch.trim() == "1")
        );
    }

    #[tokio::test]
    async fn the_daily_download_can_be_turned_off() {
        let db = Database::open_in_memory().expect("db");
        assert_eq!(enabled(&db), allowed());
        db.set_price_updates_enabled(false).expect("off");
        assert!(!enabled(&db));
    }
}
