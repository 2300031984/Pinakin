//! Consent rules (5.3, 5.4), checked before every request runs:
//!
//! 1. Private mode refuses every agent request, and the user's captures.
//! 2. Agents can't switch private mode.
//! 3. Agents must pass a display or region (R4) unless
//!    `agent_full_display` is on.
//! 4. Agent requests that capture or show captures need approval
//!    (`agent_approval`).
//! 5. Selections are for the person at the screen: agents can't freeze,
//!    save or drop one (D98).

use pinakin_core::Config;

use crate::protocol::{Client, ErrorReply, Request, describe_target};
use crate::server::{State, connect_desktop};

pub(crate) fn private_mode_error() -> ErrorReply {
    ErrorReply::new(
        "private_mode",
        "private mode is on, so Pinakin captures nothing; the user can turn it off with \
         `pinakin private off`",
    )
}

/// Whether the request takes a new screenshot or recording.
fn is_capture(request: &Request) -> bool {
    matches!(
        request,
        Request::Screenshot(_) | Request::RecordStart(_) | Request::SelectFreeze | Request::SelectSave(_)
    )
}

/// What an agent asks for, in words for the approval prompt; `None` when the
/// request needs no approval.
fn approval_subject(client: &Client, request: &Request) -> Option<String> {
    let what = match request {
        Request::Screenshot(a) => format!(
            "take a screenshot of {}",
            describe_target(a.display.as_deref(), a.region.as_ref(), false)
        ),
        Request::RecordStart(a) => {
            format!("record {}", describe_target(a.display.as_deref(), a.region.as_ref(), true))
        }
        Request::ListCaptures(_) if client.tool.as_deref() == Some("latest_screenshots") => {
            "see your latest screenshots".to_owned()
        }
        Request::ListCaptures(_) => "list your screenshots and recordings".to_owned(),
        Request::ExtractFrames(a) => format!("see frames of the recording {}", a.path.display()),
        Request::Status
        | Request::RecordStop(_)
        | Request::ListDisplays
        | Request::SetPrivateMode(_)
        | Request::SelectFreeze
        | Request::SelectSave(_)
        | Request::SelectDiscard(_) => {
            return None;
        }
    };
    Some(what)
}

/// Fails with the error the client should get, or lets the request run.
pub(crate) async fn check(client: &Client, request: &Request, state: &State) -> Result<(), ErrorReply> {
    if state.private_mode() && (client.is_agent() || is_capture(request)) {
        return Err(private_mode_error());
    }
    if !client.is_agent() {
        return Ok(());
    }
    if matches!(request, Request::SetPrivateMode(_)) {
        return Err(ErrorReply::new("agent_not_allowed", "agents can't switch private mode"));
    }
    if matches!(request, Request::SelectFreeze | Request::SelectSave(_) | Request::SelectDiscard(_)) {
        return Err(ErrorReply::new(
            "agent_not_allowed",
            "selections are drawn by the person at the screen; agents pass a display or region",
        ));
    }

    let config = Config::load(&state.opts.config_path)?;
    let unscoped = match request {
        Request::Screenshot(a) => a.display.is_none() && a.region.is_none(),
        Request::RecordStart(a) => a.display.is_none() && a.region.is_none(),
        _ => false,
    };
    if unscoped && !config.privacy.agent_full_display {
        return Err(ErrorReply::new(
            "scope_denied",
            "agents must pass a display or a region (see list_displays); capturing \
             everything needs agent_full_display = true under [privacy] in the user's config",
        ));
    }

    let Some(what) = approval_subject(client, request) else { return Ok(()) };
    let bus = state.opts.bus_address.clone();
    state
        .approvals
        .require(&client.name, &what, config.privacy.agent_approval, async move || {
            connect_desktop(bus.as_deref()).await
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{FramesArgs, ListArgs, PrivateArgs, RecordArgs, ScreenshotArgs};

    #[test]
    fn captures_and_their_files_need_approval() {
        let agent = |tool: &str| Client::agent("claude-code", tool);
        let shot =
            Request::Screenshot(ScreenshotArgs { display: Some("eDP-1".into()), ..Default::default() });
        assert_eq!(
            approval_subject(&agent("screenshot"), &shot).as_deref(),
            Some("take a screenshot of display eDP-1")
        );
        let record = Request::RecordStart(RecordArgs::default());
        assert_eq!(
            approval_subject(&agent("record_start"), &record).as_deref(),
            Some("record a display chosen in the dialog")
        );
        let list = Request::ListCaptures(ListArgs::default());
        assert_eq!(
            approval_subject(&agent("latest_screenshots"), &list).as_deref(),
            Some("see your latest screenshots")
        );
        assert!(approval_subject(&agent("list_captures"), &list).is_some());
        let frames = Request::ExtractFrames(FramesArgs { path: "/v/a.mp4".into(), ..Default::default() });
        assert!(approval_subject(&agent("extract_frames"), &frames).is_some());

        for free in [
            Request::Status,
            Request::ListDisplays,
            Request::RecordStop(Default::default()),
            Request::SetPrivateMode(PrivateArgs::default()),
        ] {
            assert_eq!(approval_subject(&agent("x"), &free), None, "{free:?}");
        }
    }

    #[test]
    fn only_new_captures_count_as_captures() {
        assert!(is_capture(&Request::Screenshot(Default::default())));
        assert!(is_capture(&Request::RecordStart(Default::default())));
        assert!(!is_capture(&Request::RecordStop(Default::default())));
        assert!(!is_capture(&Request::ListCaptures(Default::default())));
    }
}
