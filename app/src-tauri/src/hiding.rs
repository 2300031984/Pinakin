//! Keeping the window out of its own screenshots (O12, D91): it hides
//! before the capture and comes back after it, whether the capture worked,
//! failed, or was cancelled.

use std::future::Future;
use std::time::Duration;

/// How long the compositor gets to redraw the screen without the window.
pub const SETTLE: Duration = Duration::from_millis(250);

/// The parts of the app window that hiding needs.
pub trait Window {
    /// Whether the window is on screen: shown, and not minimized.
    fn is_shown(&self) -> bool;
    fn hide(&self);
    /// Shows the window again, with focus.
    fn show(&self);
}

/// Shows the window again when dropped.
struct Restore<'a, W: Window>(Option<&'a W>);

impl<W: Window> Drop for Restore<'_, W> {
    fn drop(&mut self) {
        if let Some(w) = self.0 {
            w.show();
        }
    }
}

/// Runs `capture` with `window` hidden, if it was on screen, then shows it
/// again. A window that wasn't on screen is left alone.
pub async fn without_window<W: Window, T>(
    window: Option<&W>,
    settle: Duration,
    capture: impl Future<Output = T>,
) -> T {
    let shown = window.filter(|w| w.is_shown());
    let _restore = Restore(shown);
    if let Some(w) = shown {
        w.hide();
        tokio::time::sleep(settle).await;
    }
    capture.await
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    struct Fake {
        shown: RefCell<bool>,
        log: RefCell<Vec<&'static str>>,
    }

    impl Window for Fake {
        fn is_shown(&self) -> bool {
            *self.shown.borrow()
        }
        fn hide(&self) {
            *self.shown.borrow_mut() = false;
            self.log.borrow_mut().push("hide");
        }
        fn show(&self) {
            *self.shown.borrow_mut() = true;
            self.log.borrow_mut().push("show");
        }
    }

    fn shown() -> Fake {
        Fake { shown: RefCell::new(true), ..Fake::default() }
    }

    #[tokio::test]
    async fn the_window_is_hidden_during_the_capture_and_shown_after() {
        let w = shown();
        let seen = without_window(Some(&w), Duration::ZERO, async {
            w.log.borrow_mut().push("capture");
            w.is_shown()
        })
        .await;
        assert!(!seen, "the window was on screen during the capture");
        assert_eq!(*w.log.borrow(), ["hide", "capture", "show"]);
        assert!(w.is_shown());
    }

    #[tokio::test]
    async fn the_window_comes_back_after_an_error() {
        let w = shown();
        let result: Result<(), &str> =
            without_window(Some(&w), Duration::ZERO, async { Err("portal_denied") }).await;
        assert_eq!(result, Err("portal_denied"));
        assert_eq!(*w.log.borrow(), ["hide", "show"]);
    }

    #[tokio::test]
    async fn the_window_comes_back_when_the_capture_is_cancelled() {
        let w = shown();
        let capture = without_window(Some(&w), Duration::ZERO, std::future::pending::<()>());
        let timed_out = tokio::time::timeout(Duration::from_millis(20), capture).await;
        assert!(timed_out.is_err());
        assert_eq!(*w.log.borrow(), ["hide", "show"]);
    }

    #[tokio::test]
    async fn a_hidden_window_is_left_alone() {
        let w = Fake::default();
        without_window(Some(&w), Duration::ZERO, async {}).await;
        assert!(w.log.borrow().is_empty());
        without_window(None::<&Fake>, Duration::ZERO, async {}).await;
    }
}
