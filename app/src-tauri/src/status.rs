//! The daemon's state as the UI and tray show it: the indicator (5.4).

use pinakin_daemon::protocol::{ActiveRecording, Activity, ActivityKind, ClientKind, Status};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StatusView {
    pub running: bool,
    pub version: Option<String>,
    pub private_mode: bool,
    pub recordings: Vec<ActiveRecording>,
    /// What is being captured, and for whom.
    pub active: Vec<Activity>,
}

/// The tray icon's colour (5.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayState {
    /// The daemon isn't running: shown like idle, with a note in the menu.
    Stopped,
    Idle,
    Recording,
    Private,
}

impl From<Option<Status>> for StatusView {
    fn from(status: Option<Status>) -> Self {
        match status {
            None => StatusView {
                running: false,
                version: None,
                private_mode: false,
                recordings: Vec::new(),
                active: Vec::new(),
            },
            Some(s) => StatusView {
                running: true,
                version: Some(s.version),
                private_mode: s.private_mode,
                recordings: s.recordings,
                active: s.active,
            },
        }
    }
}

fn who(a: &Activity) -> String {
    match a.client.kind {
        ClientKind::Agent => a.client.name.clone(),
        ClientKind::User => "you".into(),
    }
}

impl StatusView {
    pub fn tray_state(&self) -> TrayState {
        if !self.running {
            TrayState::Stopped
        } else if self.private_mode {
            TrayState::Private
        } else if !self.recordings.is_empty() {
            TrayState::Recording
        } else {
            TrayState::Idle
        }
    }

    pub fn is_recording(&self) -> bool {
        !self.recordings.is_empty()
    }

    /// One line for the tray menu.
    pub fn summary(&self) -> String {
        match self.tray_state() {
            TrayState::Stopped => "Pinakin daemon is not running".into(),
            TrayState::Private => "Private mode is on".into(),
            TrayState::Recording => match self.active.iter().find(|a| a.kind == ActivityKind::Recording) {
                Some(a) => format!("Recording {} for {}", a.target, who(a)),
                None => "Recording".into(),
            },
            TrayState::Idle => match self.active.first() {
                Some(a) => format!("Taking a screenshot of {} for {}", a.target, who(a)),
                None => "Ready to capture".into(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use pinakin_daemon::protocol::Client;

    use super::*;

    fn status(private_mode: bool, recording: bool) -> Status {
        Status {
            version: "0.1.0".into(),
            pid: 1,
            uptime_secs: 5,
            captures_pending: 0,
            recordings: if recording {
                vec![ActiveRecording {
                    id: "r".into(),
                    path: PathBuf::from("/v/r.mp4"),
                    fps: 30,
                    elapsed_secs: 1.0,
                }]
            } else {
                Vec::new()
            },
            private_mode,
            active: if recording {
                vec![Activity {
                    kind: ActivityKind::Recording,
                    client: Client::agent("claude-code", "record_start"),
                    target: "display eDP-1".into(),
                }]
            } else {
                Vec::new()
            },
        }
    }

    /// M6 exit criterion: the tray state matches the daemon.
    #[test]
    fn the_tray_follows_the_daemon() {
        let cases = [
            (None, TrayState::Stopped, "Pinakin daemon is not running"),
            (Some(status(false, false)), TrayState::Idle, "Ready to capture"),
            (Some(status(false, true)), TrayState::Recording, "Recording display eDP-1 for claude-code"),
            (Some(status(true, false)), TrayState::Private, "Private mode is on"),
        ];
        for (status, state, line) in cases {
            let view = StatusView::from(status);
            assert_eq!(view.tray_state(), state);
            assert_eq!(view.summary(), line);
        }
    }
}
