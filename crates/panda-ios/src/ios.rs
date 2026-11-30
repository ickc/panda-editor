//! What the iOS application asks of UIKit, through Apple's own calls
//! (objc2's bindings): time to finish its writes when it leaves the screen
//! (a background task), and a web address given to the system (Safari, or
//! the application that takes it). The only `unsafe` of the application
//! is here: reading UIKit's constant for "no task", and the one method
//! that objc2 leaves `unsafe` (its options' type, an empty dictionary
//! here).

#![allow(unsafe_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::runtime::AnyObject;
use objc2_foundation::{NSDictionary, NSString, NSURL};
use objc2_ui_kit::{UIApplication, UIBackgroundTaskInvalid};

/// A background task begun, until [`end`]: its identifier, or "no task"
/// once it has ended (by `end`, or by the system's expiry, whichever comes
/// first: each ends it once).
pub struct Task(Arc<AtomicUsize>);

fn invalid() -> usize {
    // SAFETY: a constant of UIKit's, read only
    unsafe { UIBackgroundTaskInvalid }
}

/// Ends the task whose identifier `held` keeps, unless it has ended.
fn end_held(mtm: MainThreadMarker, held: &AtomicUsize) {
    let id = held.swap(invalid(), Ordering::SeqCst);
    if id != invalid() {
        UIApplication::sharedApplication(mtm).endBackgroundTask(id);
    }
}

/// Asks iOS for time to finish work after the application leaves the
/// screen (`beginBackgroundTaskWithExpirationHandler:`, which Apple asks
/// for "as early as possible" before such work). On the main thread; `None`
/// elsewhere, or when iOS gives no time. Should the time run out first,
/// the task is ended there, as Apple requires (else the process is
/// killed).
pub fn begin_background_task() -> Option<Task> {
    let mtm = MainThreadMarker::new()?;
    let held = Arc::new(AtomicUsize::new(invalid()));
    let expired = held.clone();
    let handler = RcBlock::new(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            end_held(mtm, &expired);
        }
    });
    let id = UIApplication::sharedApplication(mtm)
        .beginBackgroundTaskWithExpirationHandler(Some(&handler));
    if id == invalid() {
        return None;
    }
    held.store(id, Ordering::SeqCst);
    Some(Task(held))
}

/// Ends `task` (`endBackgroundTask:`). On the main thread.
pub fn end(task: Task) {
    if let Some(mtm) = MainThreadMarker::new() {
        end_held(mtm, &task.0);
    }
}

/// Gives `address` to the system (`openURL:options:completionHandler:`):
/// Safari for a web address, Mail for `mailto`. On the main thread.
pub fn open_in_browser(address: &str) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let Some(url) = NSURL::URLWithString(&NSString::from_str(address)) else {
        return false;
    };
    let options = NSDictionary::<NSString, AnyObject>::new();
    // SAFETY: the options are an empty dictionary of the type UIKit asks
    // for (`UIApplicationOpenExternalURLOptionsKey` is a string)
    unsafe {
        UIApplication::sharedApplication(mtm)
            .openURL_options_completionHandler(&url, &options, None);
    }
    true
}
