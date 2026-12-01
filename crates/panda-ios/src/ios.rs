//! What the iOS application asks of UIKit and Foundation, through Apple's
//! own calls (objc2's bindings): time to finish its writes when it leaves
//! the screen (a background task), a web address given to the system
//! (Safari, or the application that takes it), and a file presenter on
//! the library's folder (what other programs' coordinated writes there are
//! heard by). The only `unsafe` of the application is here: reading
//! UIKit's constant for "no task", the one method that objc2 leaves
//! `unsafe` (its options' type, an empty dictionary here), and the file
//! presenter's class, declared to the Objective-C runtime.

#![allow(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, define_class, msg_send};
use objc2_foundation::{
    NSDictionary, NSFileCoordinator, NSFilePresenter, NSOperationQueue, NSString, NSURL,
};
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

/// What a file presenter heard, and the paths it names.
pub type Heard = Box<dyn Fn(&'static str, Vec<PathBuf>) + Send + Sync>;

/// The file presenter's own: the folder it presents, the queue its
/// messages come on, and where they go.
pub struct Ivars {
    url: Retained<NSURL>,
    queue: Retained<NSOperationQueue>,
    heard: Heard,
}

define_class!(
    // SAFETY: NSObject has no rule for its subclasses; the class has no
    // `Drop`. Each method below has the types Foundation's
    // `NSFilePresenter` declares for it (objc2's bindings, the same
    // selectors), and none takes a lock or waits. Only messages that
    // tell are taken: none of the methods with a completion handler
    // (`relinquish…`, `accommodate…`, `save…`), so a coordinated write by
    // another program never waits on Panda.
    #[unsafe(super(NSObject))]
    #[ivars = Ivars]
    pub struct Presenter;

    unsafe impl NSObjectProtocol for Presenter {}

    unsafe impl NSFilePresenter for Presenter {
        #[unsafe(method_id(presentedItemURL))]
        fn presented_item_url(&self) -> Option<Retained<NSURL>> {
            Some(self.ivars().url.clone())
        }

        #[unsafe(method_id(presentedItemOperationQueue))]
        fn presented_item_operation_queue(&self) -> Retained<NSOperationQueue> {
            self.ivars().queue.clone()
        }

        #[unsafe(method(presentedSubitemDidChangeAtURL:))]
        fn presented_subitem_did_change(&self, url: &NSURL) {
            self.tell("changed", &[url]);
        }

        #[unsafe(method(presentedSubitemDidAppearAtURL:))]
        fn presented_subitem_did_appear(&self, url: &NSURL) {
            self.tell("appeared", &[url]);
        }

        #[unsafe(method(presentedSubitemAtURL:didMoveToURL:))]
        fn presented_subitem_did_move(&self, from: &NSURL, to: &NSURL) {
            self.tell("moved", &[from, to]);
        }
    }
);

impl Presenter {
    fn tell(&self, what: &'static str, urls: &[&NSURL]) {
        let paths = urls
            .iter()
            .filter_map(|u| u.path())
            .map(|p| PathBuf::from(p.to_string()))
            .collect();
        (self.ivars().heard)(what, paths);
    }
}

/// A file presenter on a folder, registered with the file coordinator
/// while [`Watching::on`] says so.
pub struct Watching {
    presenter: Retained<Presenter>,
    on: AtomicBool,
}

/// Makes a file presenter on `folder` and registers it
/// (`NSFileCoordinator addFilePresenter:`): from then on Foundation tells
/// `heard`, on a queue of the presenter's own (one message at a time, not
/// the main thread), of the coordinated writes other programs make in it.
pub fn present(folder: &Path, heard: Heard) -> Watching {
    let queue = NSOperationQueue::new();
    queue.setMaxConcurrentOperationCount(1);
    queue.setName(Some(&NSString::from_str("Panda's file presenter")));
    let url =
        NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&folder.to_string_lossy()), true);
    let presenter = Presenter::alloc().set_ivars(Ivars { url, queue, heard });
    // SAFETY: NSObject's `init` on an object of a subclass whose own
    // part (the ivars) is set
    let presenter: Retained<Presenter> = unsafe { msg_send![super(presenter), init] };
    let watching = Watching {
        presenter,
        on: AtomicBool::new(false),
    };
    watching.set(true);
    watching
}

impl Watching {
    /// Registers the presenter (`on`), or takes it away
    /// (`removeFilePresenter:`): Apple's documentation says an application
    /// that enters the background with a presenter registered may be
    /// terminated, to prevent a deadlock on the file. Nothing when it is
    /// already so.
    pub fn set(&self, on: bool) {
        if self.on.swap(on, Ordering::SeqCst) == on {
            return;
        }
        let p = ProtocolObject::from_ref(&*self.presenter);
        if on {
            NSFileCoordinator::addFilePresenter(p);
        } else {
            NSFileCoordinator::removeFilePresenter(p);
        }
    }
}
