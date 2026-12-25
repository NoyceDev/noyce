//! The person's mail: read over IMAP without leaving a mark, sent over SMTP after their yes.
//! Nothing is ever deleted, and what a mail says is not kept.

use super::accounts::{self, Account, host_and_port, is_here};
use async_imap::Session;
use async_imap::imap_proto::{MailboxDatum, Response, Status};
use async_imap::types::{Fetch, NameAttribute};
use chrono::{DateTime, Utc};
use futures_util::TryStreamExt as _;
use lettre::message::Mailboxes;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport as _, Message, Tokio1Executor};
use mail_parser::{Address, MessageParser, MimeHeaders as _};
use noyce_core::jake::{Letter, from_a_person};
use rustls_platform_verifier::ConfigVerifierExt as _;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::ClientConfig;
use tokio_rustls::rustls::pki_types::ServerName;

/// How long one look at a mailbox may take.
const PATIENCE: Duration = Duration::from_secs(25);
/// Most mails in a list.
pub(super) const MOST: usize = 25;
/// Bytes of a mail that are read. Attachments come last and are only named.
const MAX_BYTES: usize = 512 * 1024;
/// Most bytes a mail server may say in one look.
const MAX_TALK: u64 = 16 * 1024 * 1024;

const SILENT: &str = "The mail server did not answer.";
const REFUSED: &str = "The mail server did not accept the sign-in. Most need an app password.";

trait Line: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug> Line for T {}

type Mailbox = Session<Box<dyn Line>>;

/// One mail in a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Head {
    pub(super) uid: u32,
    /// Changes when the server gives out its numbers anew.
    pub(super) numbering: u32,
    /// In the folder with everything, not the inbox.
    pub(super) archived: bool,
    pub(super) from: String,
    pub(super) address: String,
    pub(super) subject: String,
    pub(super) at: Option<DateTime<Utc>>,
    /// Sent by a person, not a list or a machine.
    pub(super) person: bool,
}

/// One mail in full.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Mail {
    pub(super) from: String,
    /// Where an answer goes.
    pub(super) answer_to: String,
    pub(super) to: String,
    pub(super) cc: String,
    pub(super) subject: String,
    pub(super) at: Option<DateTime<Utc>>,
    pub(super) text: String,
    pub(super) files: Vec<String>,
    pub(super) id: String,
    pub(super) references: Vec<String>,
}

async fn open(account: &Account, password: &str) -> Result<Mailbox, String> {
    let (host, port) = host_and_port(&account.imap, 993)?;
    let tcp = TcpStream::connect((host.trim_matches(['[', ']']), port));
    let tcp = tcp.await.map_err(|_| SILENT.to_owned())?;
    let line: Box<dyn Line> = if is_here(&host) {
        Box::new(tcp)
    } else {
        let config = ClientConfig::with_platform_verifier()
            .map_err(|_| "Noyce could not read this computer's certificates.".to_owned())?;
        let name = ServerName::try_from(host).map_err(|_| "That is no server.".to_owned())?;
        let tls = TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await;
        Box::new(tls.map_err(|_| {
            "The mail server has no safe connection there. Look at the port.".to_owned()
        })?)
    };
    // A server that never stops talking is hung up on.
    let (reads, writes) = tokio::io::split(line);
    let line: Box<dyn Line> = Box::new(tokio::io::join(reads.take(MAX_TALK), writes));
    let mut client = async_imap::Client::new(line);
    let hello = client.read_response().await;
    if !matches!(hello, Ok(Some(_))) {
        return Err(SILENT.to_owned());
    }
    let signed_in = client.login(&account.user, password).await;
    signed_in.map_err(|(error, _)| match error {
        async_imap::error::Error::Io(_) | async_imap::error::Error::ConnectionLost => {
            SILENT.to_owned()
        }
        _ => REFUSED.to_owned(),
    })
}

/// Gives up on a server that is silent.
async fn patient<T>(work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    let done = tokio::time::timeout(PATIENCE, work).await;
    done.unwrap_or_else(|_| Err(SILENT.to_owned()))
}

/// What a server said no to, in our words: its own could repeat anything.
fn failed<E>(what: &'static str) -> impl FnOnce(E) -> String {
    move |_| format!("The mail server could not {what}.")
}

pub(super) async fn try_reading(account: &Account, password: &str) -> Result<(), String> {
    patient(async {
        let mut it = open(account, password).await?;
        let inbox = it.examine("INBOX").await;
        let _ = it.logout().await;
        inbox.map(|_| ()).map_err(failed("open the inbox"))
    })
    .await
}

/// The folder with a special use, such as `\All` or `\Sent`.
async fn folder(mailbox: &mut Mailbox, used: &NameAttribute<'_>) -> Option<String> {
    let names = mailbox.list(Some(""), Some("*")).await.ok()?;
    let names: Vec<_> = names.try_collect().await.ok()?;
    let found = names.iter().find(|it| it.attributes().contains(used))?;
    Some(found.name().to_owned())
}

/// What to look for.
#[derive(Debug, Clone, Default)]
pub(super) struct Search {
    pub(super) text: String,
    pub(super) from: String,
    pub(super) days: u32,
    /// Only what is unread and not answered, in the inbox.
    pub(super) waiting: bool,
}

/// The search as IMAP takes it. The person's words cannot end their quotes.
fn query(it: &Search) -> String {
    let quoted = |text: &str| {
        let bad = |c: &char| !c.is_control() && !matches!(c, '"' | '\\');
        format!("\"{}\"", text.chars().filter(bad).collect::<String>())
    };
    let since = Utc::now() - chrono::Duration::days(i64::from(it.days.max(1)));
    let mut out = format!("SINCE {}", since.format("%d-%b-%Y"));
    if it.waiting {
        out.push_str(" UNSEEN UNANSWERED");
    }
    for (key, text) in [("FROM", &it.from), ("TEXT", &it.text)] {
        if !text.trim().is_empty() {
            out = format!("{out} {key} {}", quoted(text.trim()));
        }
    }
    if out.is_ascii() {
        out
    } else {
        format!("CHARSET UTF-8 {out}")
    }
}

const HEADS: &str = "(UID INTERNALDATE BODY.PEEK[HEADER.FIELDS (FROM REPLY-TO SUBJECT DATE RETURN-PATH LIST-ID LIST-UNSUBSCRIBE LIST-POST PRECEDENCE AUTO-SUBMITTED X-AUTO-RESPONSE-SUPPRESS FEEDBACK-ID)])";

/// Mails that fit, newest first.
pub(super) async fn list(
    account: &Account,
    password: &str,
    search: &Search,
) -> Result<Vec<Head>, String> {
    patient(async {
        let mut it = open(account, password).await?;
        let out = list_in(&mut it, search).await;
        let _ = it.logout().await;
        out
    })
    .await
}

/// The numbers of the mails that fit. The library's own search takes a refusal for "none".
async fn numbers(it: &mut Mailbox, query: &str) -> Result<Vec<u32>, String> {
    let no = failed("search");
    let Ok(asked) = it.run_command(format!("UID SEARCH {query}")).await else {
        return Err(no(()));
    };
    let mut found = Vec::new();
    while let Ok(Some(answer)) = it.read_response().await {
        match answer.parsed() {
            Response::MailboxData(MailboxDatum::Search(some)) => found.extend(some),
            Response::Done { tag, status, .. } if *tag == asked => {
                return match status {
                    Status::Ok => Ok(found),
                    _ => Err(no(())),
                };
            }
            _ => {}
        }
    }
    Err(SILENT.to_owned())
}

async fn list_in(it: &mut Mailbox, search: &Search) -> Result<Vec<Head>, String> {
    let everything = match search.waiting {
        true => None,
        false => folder(it, &NameAttribute::All).await,
    };
    let archived = everything.is_some();
    let place = everything.unwrap_or_else(|| "INBOX".to_owned());
    let open = it.examine(&place).await.map_err(failed("open the inbox"))?;
    let numbering = open.uid_validity.unwrap_or_default();
    let asked = query(search);
    let mut found = numbers(it, &asked).await;
    if found.is_err() && !asked.is_ascii() {
        // Not every server looks for letters beyond English ones.
        let plain = |text: &str| {
            let words = text.split_whitespace().filter(|it| it.is_ascii());
            words.collect::<Vec<_>>().join(" ")
        };
        let less = Search {
            text: plain(&search.text),
            from: plain(&search.from),
            ..search.clone()
        };
        if less.text.is_empty() && less.from.is_empty() {
            return Err(
                "The mail server cannot search for those letters. Try another word.".into(),
            );
        }
        found = numbers(it, &query(&less)).await;
    }
    let mut found = found?;
    found.sort_unstable_by(|a, b| b.cmp(a));
    // Lists and machines are taken out below.
    found.truncate(MOST * if search.waiting { 4 } else { 1 });
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let ids: Vec<String> = found.iter().map(u32::to_string).collect();
    let mails: Vec<Fetch> = it
        .uid_fetch(ids.join(","), HEADS)
        .await
        .map_err(failed("list the mail"))?
        .try_collect()
        .await
        .map_err(failed("list the mail"))?;
    if mails.is_empty() {
        return Err(failed("list the mail")(()));
    }
    let mut heads: Vec<Head> = mails
        .iter()
        .filter_map(|it| head(it, archived, numbering))
        .collect();
    heads.sort_by_key(|it| std::cmp::Reverse((it.at, it.uid)));
    if search.waiting {
        heads.retain(|it| it.person);
    }
    heads.truncate(MOST);
    Ok(heads)
}

fn head(it: &Fetch, archived: bool, numbering: u32) -> Option<Head> {
    let bytes = it.header()?;
    let mail = MessageParser::default().parse(bytes)?;
    let sender = mail.from().and_then(Address::first);
    let address = sender.and_then(|it| it.address()).unwrap_or_default();
    Some(Head {
        uid: it.uid?,
        numbering,
        archived,
        from: sender
            .map(|it| one(it.name(), it.address()))
            .unwrap_or_default(),
        address: address.to_owned(),
        subject: mail.subject().unwrap_or("(no subject)").to_owned(),
        at: it.internal_date().map(|it| it.to_utc()),
        person: is_personal(&mail),
    })
}

/// Whether a person wrote it, by what its headers say about how it was sent.
pub(super) fn is_personal(mail: &mail_parser::Message<'_>) -> bool {
    let has = |name: &str| {
        mail.header_raw(name.to_owned())
            .map(|it| it.trim().to_lowercase())
    };
    let named = [
        "List-Id",
        "List-Unsubscribe",
        "List-Post",
        // Senders of bulk mail are told about complaints by it.
        "Feedback-ID",
        "X-Auto-Response-Suppress",
    ];
    let bulk = named.iter().any(|it| has(it).is_some())
        || has("Precedence").is_some_and(|it| ["bulk", "list", "junk"].contains(&it.as_str()))
        || has("Auto-Submitted").is_some_and(|it| it != "no");
    let first = |it: Option<&Address<'_>>| {
        let address = it.and_then(Address::first)?.address()?;
        Some(address.to_owned())
    };
    let from = first(mail.from()).unwrap_or_default();
    // Mail that cannot be delivered goes back to a machine, or to nobody, when a machine sent it.
    let back = has("Return-Path").map(|it| it.trim_matches(['<', '>']).to_owned());
    // Some name the machine in the address, others only in its domain.
    let bounces = back.as_deref().is_some_and(|it| {
        let mut words = it.split(|it: char| !it.is_alphanumeric());
        words.any(|it| it == "bounce" || it == "bounces")
    });
    let others = [first(mail.reply_to()), back];
    from_a_person(&from, bulk || bounces)
        && others.iter().flatten().all(|it| from_a_person(it, false))
}

fn one(name: Option<&str>, address: Option<&str>) -> String {
    let address = address.unwrap_or_default();
    match name
        .map(str::trim)
        .filter(|it| !it.is_empty() && *it != address)
    {
        Some(name) => {
            let quoted: String = name.chars().filter(|c| !matches!(c, '"' | '\\')).collect();
            format!("\"{quoted}\" <{address}>")
        }
        None => address.to_owned(),
    }
}

fn many(it: Option<&Address<'_>>) -> String {
    let all = it.map(|it| it.iter().map(|it| one(it.name(), it.address())).collect());
    let all: Vec<String> = all.unwrap_or_default();
    all.join(", ")
}

/// Reads one mail. It stays unread for the person.
pub(super) async fn read(
    account: &Account,
    password: &str,
    (archived, numbering, uid): (bool, u32, u32),
) -> Result<Mail, String> {
    patient(async {
        let mut it = open(account, password).await?;
        let out = read_in(&mut it, (archived, numbering, uid)).await;
        let _ = it.logout().await;
        out
    })
    .await
}

async fn read_in(
    it: &mut Mailbox,
    (archived, numbering, uid): (bool, u32, u32),
) -> Result<Mail, String> {
    // The same number is another mail in another folder.
    let gone = "That mail is not there any more. Look it up again.";
    let place = match archived {
        true => folder(it, &NameAttribute::All).await.ok_or(gone)?,
        false => "INBOX".to_owned(),
    };
    let open = it.examine(&place).await.map_err(failed("open the inbox"))?;
    if open.uid_validity.unwrap_or_default() != numbering {
        return Err(gone.to_owned());
    }
    let what = format!("(UID BODY.PEEK[]<0.{MAX_BYTES}>)");
    let mails: Vec<Fetch> = it
        .uid_fetch(uid.to_string(), what)
        .await
        .map_err(failed("open that mail"))?
        .try_collect()
        .await
        .map_err(failed("open that mail"))?;
    let bytes = mails.iter().find(|it| it.uid == Some(uid));
    let bytes = bytes.and_then(Fetch::body).ok_or(gone)?;
    full(bytes).ok_or_else(|| "Noyce cannot read that mail.".to_owned())
}

fn full(bytes: &[u8]) -> Option<Mail> {
    let mail = MessageParser::default().parse(bytes)?;
    let from = many(mail.from());
    let answer_to = many(mail.reply_to());
    let known = mail.references();
    let mut references: Vec<String> = known
        .as_text_list()
        .map(|all| all.iter().map(ToString::to_string).collect())
        .or_else(|| known.as_text().map(|it| vec![it.to_owned()]))
        .unwrap_or_default();
    let id = mail.message_id().unwrap_or_default().to_owned();
    if !id.is_empty() {
        references.push(id.clone());
    }
    let named = |it: &mail_parser::MessagePart<'_>| {
        it.attachment_name()
            .unwrap_or("a file without a name")
            .to_owned()
    };
    Some(Mail {
        answer_to: if answer_to.is_empty() {
            from.clone()
        } else {
            answer_to
        },
        from,
        to: many(mail.to()),
        cc: many(mail.cc()),
        subject: mail.subject().unwrap_or_default().to_owned(),
        at: mail
            .date()
            .and_then(|it| DateTime::from_timestamp(it.to_timestamp(), 0)),
        text: mail.body_text(0).unwrap_or_default().trim().to_owned(),
        files: mail.attachments().map(named).collect(),
        id,
        references,
    })
}

fn post(account: &Account, password: &str) -> Result<AsyncSmtpTransport<Tokio1Executor>, String> {
    let (host, port) = host_and_port(&account.smtp, 465)?;
    let no = |_| "That is no server.".to_owned();
    let post = if is_here(&host) {
        AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(host)
    } else if port == 465 {
        AsyncSmtpTransport::<Tokio1Executor>::relay(&host).map_err(no)?
    } else {
        AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&host).map_err(no)?
    };
    Ok(post
        .port(port)
        .timeout(Some(PATIENCE))
        .credentials(Credentials::new(account.user.clone(), password.to_owned()))
        .build())
}

pub(super) async fn try_sending(account: &Account, password: &str) -> Result<(), String> {
    match post(account, password)?.test_connection().await {
        Ok(true) => Ok(()),
        Err(error) if error.is_permanent() => Err(REFUSED.to_owned()),
        _ => Err(SILENT.to_owned()),
    }
}

/// The mail an answer belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Thread {
    /// The account it is sent with.
    pub(super) account: String,
    pub(super) answers: String,
    pub(super) references: Vec<String>,
}

/// The mail as it goes out. `id` stays the same when it is tried again.
pub(super) fn compose(
    account: &Account,
    letter: &Letter,
    thread: &Thread,
    id: &str,
) -> Result<Message, String> {
    let wrong = |which: &str| format!("{which} is no mail address Noyce can write to.");
    let from = one(Some(&account.name), Some(&account.user));
    let host = account.user.rsplit('@').next().unwrap_or("localhost");
    let mut mail = Message::builder()
        .from(from.parse().map_err(|_| wrong(&account.user))?)
        .message_id(Some(format!("<{id}@{host}>")))
        .subject(&letter.subject);
    let to: Mailboxes = letter.to.parse().map_err(|_| wrong(&letter.to))?;
    for it in to {
        mail = mail.to(it);
    }
    if !letter.cc.is_empty() {
        let cc: Mailboxes = letter.cc.parse().map_err(|_| wrong(&letter.cc))?;
        for it in cc {
            mail = mail.cc(it);
        }
    }
    let quoted = |it: &str| format!("<{}>", it.trim_matches(['<', '>']));
    if !thread.answers.is_empty() {
        mail = mail.in_reply_to(quoted(&thread.answers));
        let all: Vec<String> = thread.references.iter().map(|it| quoted(it)).collect();
        mail = mail.references(all.join(" "));
    }
    mail.header(lettre::message::header::ContentType::TEXT_PLAIN)
        .body(letter.text.clone())
        .map_err(|_| "That is no mail Noyce can send.".to_owned())
}

/// Sends a mail and puts a copy where the person's own are.
pub(super) async fn send(account: &Account, password: &str, mail: Message) -> Result<(), String> {
    let bytes = mail.formatted();
    let sent = post(account, password)?.send(mail).await;
    sent.map_err(|error| {
        if error.is_permanent() {
            "The mail server did not take it. Look at the addresses.".to_owned()
        } else if error.is_transient() {
            "The mail server cannot take it now. Try again later.".to_owned()
        } else {
            SILENT.to_owned()
        }
    })?;
    // Google keeps one itself.
    if !account.smtp.contains("gmail.com") {
        // It is sent, whatever becomes of the copy.
        let (account, password) = (account.clone(), password.to_owned());
        tokio::spawn(keep(account, password, bytes));
    }
    Ok(())
}

async fn keep(account: Account, password: String, bytes: Vec<u8>) {
    let keep = patient(async {
        let mut it = open(&account, &password).await?;
        if let Some(place) = folder(&mut it, &NameAttribute::Sent).await {
            let kept = it.append(&place, Some("(\\Seen)"), None, &bytes).await;
            kept.map_err(failed("keep a copy"))?;
        }
        let _ = it.logout().await;
        Ok(())
    });
    if keep.await.is_err() {
        tracing::warn!("a mail was sent, but no copy could be kept in Sent");
    }
}

/// Looks in all mailboxes at once: what was found with the account's id, newest first, and what
/// could not be read.
pub(super) async fn look(
    accounts: &[Account],
    search: &Search,
) -> (Vec<(String, Head)>, Vec<String>) {
    let asked = accounts.iter().map(|it| async move {
        let look = async {
            let password = accounts::secret(&it.id).await?;
            list(it, &password, search).await
        };
        let found = look.await.map_err(|why| format!("{}: {why}", it.user))?;
        Ok::<_, String>(found.into_iter().map(|head| (it.id.clone(), head)))
    });
    let mut found = Vec::new();
    let mut failed = Vec::new();
    for answer in futures_util::future::join_all(asked).await {
        match answer {
            Ok(heads) => found.extend(heads),
            Err(why) => failed.push(why),
        }
    }
    found.sort_by_key(|(_, it)| std::cmp::Reverse(it.at));
    (found, failed)
}
