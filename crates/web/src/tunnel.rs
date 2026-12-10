//! The Cloudflare quick tunnel: runs the bundled `cloudflared` program, which connects out to
//! Cloudflare and gives the local web server a public `https://<words>.trycloudflare.com`
//! address. No Cloudflare account. The address is new every time the tunnel starts.
//! Traffic is encrypted between the browser and Cloudflare, and between Cloudflare and this
//! computer; Cloudflare itself passes it on (see the app's notes on "Access from anywhere").

use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum TunnelState {
    Starting,
    On { url: String },
    Failed { message: String },
}

/// A running tunnel. Dropping it stops `cloudflared`.
pub struct Tunnel {
    _child: Child,
    state: Arc<Mutex<TunnelState>>,
}

/// Finds the public address in a line of `cloudflared` output.
pub fn find_url(line: &str) -> Option<String> {
    let start = line.find("https://")?;
    let rest = &line[start..];
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '|' || c == '"')
        .unwrap_or(rest.len());
    let url = &rest[..end];
    let host = url.trim_start_matches("https://");
    let ok = host.ends_with(".trycloudflare.com")
        && host != "api.trycloudflare.com"
        && host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.');
    ok.then(|| url.to_string())
}

impl Tunnel {
    /// Start `cloudflared` pointing at `http://127.0.0.1:<port>`.
    pub fn start(bin: &Path, port: u16) -> Result<Tunnel, String> {
        if !bin.is_file() {
            return Err("This copy of the app doesn't include the tunnel program.".into());
        }
        let mut cmd = Command::new(bin);
        cmd.args([
            "tunnel",
            "--no-autoupdate",
            "--url",
            &format!("http://127.0.0.1:{port}"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
        #[cfg(windows)]
        {
            // No console window.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Could not start the tunnel program: {e}"))?;
        let state = Arc::new(Mutex::new(TunnelState::Starting));
        let stderr = child
            .stderr
            .take()
            .ok_or("no output from the tunnel program")?;
        let st = state.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            let mut last_err = String::new();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(url) = find_url(&line) {
                    tracing::info!("tunnel ready");
                    *st.lock().unwrap_or_else(|e| e.into_inner()) = TunnelState::On { url };
                } else if line.contains(" ERR ") {
                    last_err = line;
                }
            }
            // Output closed: cloudflared has exited.
            let mut s = st.lock().unwrap_or_else(|e| e.into_inner());
            if !matches!(*s, TunnelState::Failed { .. }) {
                tracing::warn!("tunnel stopped: {last_err}");
                *s = TunnelState::Failed {
                    message: "The tunnel stopped. Check the internet connection, then switch \
                              Access from anywhere off and on again."
                        .into(),
                };
            }
        });
        Ok(Tunnel {
            _child: child,
            state,
        })
    }

    pub fn state(&self) -> TunnelState {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_quick_tunnel_address() {
        let line = "2026-12-07T10:00:00Z INF |  https://calm-river-maple-stone.trycloudflare.com                           |";
        assert_eq!(
            find_url(line).as_deref(),
            Some("https://calm-river-maple-stone.trycloudflare.com")
        );
        assert_eq!(
            find_url("INF Requesting new quick Tunnel on trycloudflare.com..."),
            None
        );
        assert_eq!(find_url("see https://developers.cloudflare.com/x"), None);
        assert_eq!(find_url("https://api.trycloudflare.com"), None);
        assert_eq!(find_url("https://evil.com/.trycloudflare.com"), None);
    }
}
