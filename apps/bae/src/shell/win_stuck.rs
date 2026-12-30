//! A plug-in's window that waits for the user keeps BAE's own from taking anything until it is
//! closed (Windows). When the plug-in is stuck neither can be used, and what is not saved
//! would be lost: the user is asked whether to end the plug-in, in a box of the system's that
//! belongs to neither window.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bae_ui::tr;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    IDYES, IsHungAppWindow, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO, MessageBoxW,
};
use windows::core::HSTRING;

const LOOK: Duration = Duration::from_millis(500);
/// The window has not answered the system for this long before the user is asked, and for this
/// long after they said to wait. (It may only be busy: with a preview of its own.)
const PATIENCE: Duration = Duration::from_secs(10);
const LONGER: Duration = Duration::from_secs(60);

/// Looks after one plug-in's window for as long as it is there.
#[derive(Default)]
pub(super) struct Watch(Arc<AtomicBool>);

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl Watch {
    /// The process `pid` runs the plug-in `name`.
    pub(super) fn start(&self, pid: u32, name: String) {
        let over = self.0.clone();
        let started = std::thread::Builder::new()
            .name("bae-aex-stuck".into())
            .spawn(move || run(pid, &name, &over));
        if let Err(e) = started {
            tracing::warn!("nobody looks after the plug-in's window: {e}");
        }
    }
}

fn run(pid: u32, name: &str, over: &AtomicBool) {
    let is_over = || over.load(Ordering::Relaxed);
    let (mut since, mut patience) = (None::<Instant>, PATIENCE);
    while !is_over() {
        std::thread::sleep(LOOK);
        let window = bae_platform::unseen::window_of(pid, false, &[]);
        // SAFETY: any window, also one that is gone.
        let stuck = window.is_some_and(|w| unsafe { IsHungAppWindow(HWND(w.id as _)) }.as_bool());
        if !stuck {
            since = None;
            continue;
        }
        if since.get_or_insert_with(Instant::now).elapsed() < patience {
            continue;
        }
        tracing::warn!("the window of the plug-in {name} does not answer");
        let ends = ask(name);
        if is_over() {
            return;
        }
        if ends {
            tracing::warn!("the user ends the plug-in {name}");
            if let Err(e) = bae_platform::process::signal(pid, 1) {
                tracing::warn!("the plug-in {name} did not end: {e}");
            }
            return;
        }
        (since, patience) = (None, LONGER);
    }
}

fn ask(name: &str) -> bool {
    let text = tr(
        "The window of the plug-in “{name}” does not respond, and BAE cannot be used while it is open.\n\nEnd the plug-in? What you changed in its window is lost. Your project stays as it is and can be saved.",
    );
    let text = HSTRING::from(text.replace("{name}", name));
    let how = MB_YESNO | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST;
    // SAFETY: strings that outlive the call, and no window it belongs to.
    unsafe { MessageBoxW(None, &text, &HSTRING::from("BAE"), how) == IDYES }
}
