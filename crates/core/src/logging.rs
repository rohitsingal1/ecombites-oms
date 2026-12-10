//! Logging that never writes secrets.
//!
//! Two layers of protection:
//! 1. Every secret the app loads or saves is registered here ([`register_secret`]) and replaced
//!    with `[REDACTED]` in every log line and crash report.
//! 2. Anything that *looks* like an Amazon token or client secret is masked even if it was
//!    never registered (e.g. inside an error body).
//!
//! Secret types (`secrecy::SecretString`) also refuse to print themselves, so most mistakes
//! never reach this module at all.

use std::borrow::Cow;
use std::io::{self, Write};
use std::path::Path;
use std::sync::{LazyLock, Mutex, RwLock};

use tracing_subscriber::fmt::writer::{BoxMakeWriter, MakeWriter};
use zeroize::Zeroizing;

pub const REDACTED: &str = "[REDACTED]";

/// Prefixes of Amazon credentials: access token, refresh token, restricted data token, client
/// secret, client ID (not strictly secret, but there is no reason to log it).
const PATTERNS: &[&str] = &[
    "Atza|",
    "Atzr|",
    "Atz.sprdt|",
    "amzn1.oa2-cs.v1.",
    "amzn1.application-oa2-client.",
];

/// Shortest value worth registering; shorter strings would cause false matches everywhere.
const MIN_SECRET_LEN: usize = 8;

static SECRETS: LazyLock<RwLock<Vec<Zeroizing<String>>>> = LazyLock::new(Default::default);

/// Remember a secret so it is scrubbed from all log output.
pub fn register_secret(secret: &str) {
    let s = secret.trim();
    if s.len() < MIN_SECRET_LEN {
        return;
    }
    let mut list = SECRETS.write().unwrap_or_else(|e| e.into_inner());
    if !list.iter().any(|x| x.as_str() == s) {
        list.push(Zeroizing::new(s.to_string()));
        // Longest first, so a secret containing another is replaced whole.
        list.sort_by_key(|x| std::cmp::Reverse(x.len()));
    }
}

/// Forget registered secrets (on lock). Pattern masking keeps working.
pub fn forget_secrets() {
    SECRETS.write().unwrap_or_else(|e| e.into_inner()).clear();
}

fn is_token_char(c: char) -> bool {
    !(c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | ',' | '&' | '}' | ']' | ')' | '<' | '>' | ';'
        ))
}

/// Replace registered secrets and secret-looking tokens with `[REDACTED]`.
pub fn redact(input: &str) -> Cow<'_, str> {
    let list = SECRETS.read().unwrap_or_else(|e| e.into_inner());
    let needs = list.iter().any(|s| input.contains(s.as_str()))
        || PATTERNS.iter().any(|p| input.contains(p));
    if !needs {
        return Cow::Borrowed(input);
    }
    let mut out = input.to_string();
    for s in list.iter() {
        if out.contains(s.as_str()) {
            out = out.replace(s.as_str(), REDACTED);
        }
    }
    for p in PATTERNS {
        let mut from = 0;
        while let Some(i) = out[from..].find(p) {
            let start = from + i;
            let end = out[start..]
                .char_indices()
                .find(|(_, c)| !is_token_char(*c))
                .map_or(out.len(), |(j, _)| start + j);
            out.replace_range(start..end, REDACTED);
            from = start + REDACTED.len();
        }
    }
    Cow::Owned(out)
}

/// A writer that buffers one log event and writes it redacted when dropped.
pub struct RedactingWriter<W: Write> {
    inner: W,
    buf: Vec<u8>,
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        if !self.buf.is_empty() {
            let text = String::from_utf8_lossy(&self.buf).into_owned();
            self.inner.write_all(redact(&text).as_bytes())?;
            self.buf.clear();
        }
        self.inner.flush()
    }
}

impl<W: Write> Drop for RedactingWriter<W> {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

/// Wraps any `MakeWriter` so everything written through it is redacted.
pub struct RedactingMakeWriter<M>(pub M);

impl<'a, M: MakeWriter<'a>> MakeWriter<'a> for RedactingMakeWriter<M> {
    type Writer = RedactingWriter<M::Writer>;
    fn make_writer(&'a self) -> Self::Writer {
        RedactingWriter {
            inner: self.0.make_writer(),
            buf: Vec::new(),
        }
    }
}

const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

/// Set up global logging: redacted, to `<log_dir>/app.log` (rotated once at 5 MB) or stderr.
/// Also installs a panic hook so crash messages are redacted too. Safe to call twice.
pub fn init(log_dir: Option<&Path>) {
    let writer = match log_dir.and_then(|d| open_log_file(d).ok()) {
        Some(f) => BoxMakeWriter::new(Mutex::new(f)),
        None => BoxMakeWriter::new(io::stderr),
    };
    let _ = tracing_subscriber::fmt()
        .with_writer(RedactingMakeWriter(writer))
        .with_ansi(false)
        .with_target(false)
        .with_max_level(tracing::Level::INFO)
        .try_init();
    install_panic_hook();
}

fn open_log_file(dir: &Path) -> io::Result<std::fs::File> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join("app.log");
    if std::fs::metadata(&path)
        .map(|m| m.len() > MAX_LOG_BYTES)
        .unwrap_or(false)
    {
        let _ = std::fs::rename(&path, dir.join("app.log.1"));
    }
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
}

pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let msg = redact(&info.to_string()).into_owned();
        tracing::error!("crash: {msg}");
        eprintln!("ecombites OMS crashed: {msg}");
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// Collects log output in memory for assertions.
    #[derive(Clone, Default)]
    pub struct Capture(Arc<Mutex<Vec<u8>>>);
    impl Write for Capture {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Capture {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
        }
    }

    // Dummy values only: never real credentials in tests.
    const DUMMY_SECRET: &str = "DUMMY-registered-secret-7f3a9c";
    const DUMMY_REFRESH: &str = "Atzr|IwEBIDUMMYdummyDUMMYdummy0000";
    const DUMMY_CLIENT_SECRET: &str = "amzn1.oa2-cs.v1.dummy0123456789abcdef";

    #[test]
    fn known_dummy_secret_never_reaches_log_output() {
        register_secret(DUMMY_SECRET);
        let cap = Capture::default();
        let c2 = cap.clone();
        let sub = tracing_subscriber::fmt()
            .with_writer(RedactingMakeWriter(move || c2.clone()))
            .with_ansi(false)
            .finish();
        tracing::subscriber::with_default(sub, || {
            tracing::info!("plain message with {DUMMY_SECRET} inside");
            tracing::warn!(token = DUMMY_REFRESH, "a field holding a refresh token");
            tracing::error!("body: {{\"client_secret\":\"{DUMMY_CLIENT_SECRET}\"}}");
            let s = secrecy::SecretString::from(DUMMY_SECRET.to_string());
            tracing::info!("debug of a secret type: {s:?}");
        });
        let out = cap.text();
        assert!(out.contains("plain message"), "logging works at all: {out}");
        for s in [
            DUMMY_SECRET,
            DUMMY_REFRESH,
            DUMMY_CLIENT_SECRET,
            "IwEBIDUMMY",
            "dummy0123456789",
        ] {
            assert!(
                !out.contains(s),
                "secret {s:?} leaked into log output:\n{out}"
            );
        }
        assert!(out.contains(REDACTED));
    }

    #[test]
    fn redact_patterns() {
        assert_eq!(redact("no secrets here"), "no secrets here");
        assert_eq!(
            redact("token=Atza|abc.DEF-123&x=1 and 'Atzr|zz'"),
            "token=[REDACTED]&x=1 and '[REDACTED]'"
        );
        assert_eq!(redact("Atzr|"), REDACTED);
    }

    #[test]
    fn short_values_not_registered() {
        register_secret("abc");
        assert_eq!(redact("abc def"), "abc def");
    }
}
