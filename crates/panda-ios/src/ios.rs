//! What the iOS application asks of UIKit and Foundation, through Apple's
//! own calls (objc2's bindings): time to finish its writes when it leaves
//! the screen (a background task), a web address given to the system
//! (Safari, or the application that takes it), a file presenter on each
//! library's folder (what other programs' writes there are heard by), and
//! for the folders the person picks (DESIGN, "Several libraries"): the
//! system's folder picker, the folder's security scope and its bookmark,
//! and an alert for what has no row to be said in; for a file the system
//! opens in Panda ("Open in…": DESIGN, "A file opened alone"), its access
//! and bookmark taken from the URL object UIKit gives, before tao turns it
//! into an address. The only `unsafe` of the application is here: reading
//! UIKit's constant for "no task", the methods objc2 leaves `unsafe` (an
//! options dictionary, a bookmark's stale flag, the security scope's two
//! calls, a class looked up at run time), the two classes declared to the
//! Objective-C runtime (the presenter, the picker's delegate), and Panda's
//! part put before tao's two methods that receive opened files.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{
    AnyClass, AnyObject, Bool, Imp, NSObject, NSObjectProtocol, ProtocolObject, Sel,
};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
    sel,
};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSError, NSFileCoordinator, NSFilePresenter, NSOperationQueue,
    NSString, NSURL, NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions,
};
use objc2_ui_kit::{
    UIAlertAction, UIAlertActionStyle, UIAlertController, UIAlertControllerStyle, UIApplication,
    UIBackgroundTaskInvalid, UIDevice, UIDocumentPickerDelegate, UIDocumentPickerViewController,
    UIUserInterfaceIdiom, UIViewController,
};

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

        // (the folder itself: all a change iCloud brings from another
        // device may say, a rename there among them)
        #[unsafe(method(presentedItemDidChange))]
        fn presented_item_did_change(&self) {
            self.tell("folder", &[]);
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
    // (a file opened alone is presented as a file: its changes come as
    // `presentedItemDidChange`, "folder" here, which has it looked at again)
    let url = NSURL::fileURLWithPath_isDirectory(
        &NSString::from_str(&folder.to_string_lossy()),
        !folder.is_file(),
    );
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
    /// The presenter itself: the file coordination of its library makes
    /// its coordinators with it (`coordinate.rs`), so that it hears nothing
    /// of Panda's own operations.
    pub fn presenter(&self) -> Retained<Presenter> {
        self.presenter.clone()
    }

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

// ---- the folders the person picks

/// A folder the person granted, accessed (`startAccessingSecurityScopedResource`)
/// until this is dropped (`stop…`, which Apple asks to balance each start).
pub struct Scope(Retained<NSURL>);

// SAFETY: an NSURL is immutable, and Foundation's immutable objects may be
// used from any thread (Apple's "Thread Safety Summary"); the scope's two
// calls are made once each
unsafe impl Send for Scope {}
// SAFETY: as above
unsafe impl Sync for Scope {}

impl Drop for Scope {
    fn drop(&mut self) {
        // SAFETY: a plain call on a file URL whose access this started
        unsafe { self.0.stopAccessingSecurityScopedResource() }
    }
}

/// A folder granted: where it is now, the bookmark that opens it again,
/// and its access.
pub struct Granted {
    pub path: PathBuf,
    pub bookmark: Vec<u8>,
    pub scope: Scope,
}

fn path_of(url: &NSURL) -> PathBuf {
    url.path()
        .map(|p| PathBuf::from(p.to_string()))
        .unwrap_or_default()
}

fn error(e: &NSError) -> String {
    format!("{} {}: {}", e.domain(), e.code(), e.localizedDescription())
}

/// The bookmark of `url` (no options: iOS has no security-scope option;
/// a plain bookmark resolved after a relaunch and a restart, 1.8 KB).
fn bookmark(url: &NSURL) -> Result<Vec<u8>, String> {
    url.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
        NSURLBookmarkCreationOptions::empty(),
        None,
        None,
    )
    .map(|d| d.to_vec())
    .map_err(|e| error(&e))
}

/// Accesses the folder the picker gave (`url`) and makes its bookmark. On
/// the main thread, in the picker's answer.
fn grant(url: &NSURL) -> Result<Granted, String> {
    // SAFETY: a plain call on the picker's file URL
    if !unsafe { url.startAccessingSecurityScopedResource() } {
        return Err("iOS did not give Panda access to it".into());
    }
    let scope = Scope(url.retain());
    Ok(Granted {
        path: path_of(url),
        bookmark: bookmark(url)?,
        scope,
    })
}

/// Opens a kept bookmark: the folder's path now, its access, and the
/// bookmark to keep (a new one when the old one is stale: the folder moved
/// or was renamed). `Err`: iOS's own words, for the log.
pub fn resolve(kept: &[u8]) -> Result<Granted, String> {
    let data = NSData::with_bytes(kept);
    let mut stale = Bool::NO;
    // SAFETY: `stale` is a valid pointer for the call
    let url = unsafe {
        NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
            &data,
            NSURLBookmarkResolutionOptions::empty(),
            None,
            &mut stale,
        )
    }
    .map_err(|e| error(&e))?;
    // SAFETY: a plain call on the resolved file URL
    if !unsafe { url.startAccessingSecurityScopedResource() } {
        return Err("access refused".into());
    }
    let scope = Scope(url.clone());
    let bookmark = if stale.as_bool() {
        bookmark(&url)?
    } else {
        kept.to_vec()
    };
    Ok(Granted {
        path: path_of(&url),
        bookmark,
        scope,
    })
}

/// What the picker gave: a folder granted, an error, or nothing (cancelled).
pub type Picked = Box<dyn Fn(Option<Result<Granted, String>>)>;

pub struct PickerIvars {
    picked: Picked,
}

define_class!(
    // SAFETY: NSObject has no rule for its subclasses; no `Drop`; the two
    // methods have UIKit's selectors and types
    // (`UIDocumentPickerDelegate`)
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = PickerIvars]
    struct PickerDelegate;

    unsafe impl NSObjectProtocol for PickerDelegate {}

    unsafe impl UIDocumentPickerDelegate for PickerDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn did_pick(&self, _c: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) {
            (self.ivars().picked)(urls.firstObject().map(|u| grant(&u)));
        }

        #[unsafe(method(documentPickerWasCancelled:))]
        fn cancelled(&self, _c: &UIDocumentPickerViewController) {
            (self.ivars().picked)(None);
        }
    }
);

/// Shows the system's folder picker over the web view's view controller
/// `vc` (Tauri's `PlatformWebview::view_controller`), opened in `at` when
/// it is given; `picked` is told on the main thread. On the main thread.
pub fn pick_folder(vc: *mut c_void, at: Option<&Path>, picked: Picked) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("not on the main thread")?;
    if vc.is_null() {
        return Err("no window to show it over".into());
    }
    // SAFETY: Tauri gives the web view's UIViewController, alive while
    // its window is
    let vc: &UIViewController = unsafe { &*vc.cast::<UIViewController>() };
    let cls = AnyClass::get(c"UTType").ok_or("no UTType")?;
    // SAFETY: +[UTType typeWithIdentifier:] takes a string and gives a
    // UTType or nil
    let folder: Option<Retained<AnyObject>> =
        unsafe { msg_send![cls, typeWithIdentifier: &*NSString::from_str("public.folder")] };
    let types = NSArray::from_retained_slice(&[folder.ok_or("no folder type")?]);
    // SAFETY: the initializer takes an array of UTType
    let picker: Retained<UIDocumentPickerViewController> = unsafe {
        msg_send![UIDocumentPickerViewController::alloc(mtm), initForOpeningContentTypes: &*types]
    };
    if let Some(at) = at {
        let url =
            NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&at.to_string_lossy()), true);
        picker.setDirectoryURL(Some(&url));
    }
    let delegate = PickerDelegate::alloc(mtm).set_ivars(PickerIvars { picked });
    // SAFETY: NSObject's init on an object whose ivars are set
    let delegate: Retained<PickerDelegate> = unsafe { msg_send![super(delegate), init] };
    picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    // (the picker holds its delegate weakly: kept for the process's life,
    // a few dozen bytes a pick)
    std::mem::forget(delegate);
    vc.presentViewController_animated_completion(&picker, true, None);
    Ok(())
}

/// A sentence in an alert with one button, over `vc`. On the main thread.
pub fn alert(vc: *mut c_void, message: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if vc.is_null() {
        return;
    }
    // SAFETY: as in `pick_folder`
    let vc: &UIViewController = unsafe { &*vc.cast::<UIViewController>() };
    let a = UIAlertController::alertControllerWithTitle_message_preferredStyle(
        Some(&NSString::from_str("Panda")),
        Some(&NSString::from_str(message)),
        UIAlertControllerStyle::Alert,
        mtm,
    );
    let ok = UIAlertAction::actionWithTitle_style_handler(
        Some(&NSString::from_str("OK")),
        UIAlertActionStyle::Default,
        None,
        mtm,
    );
    a.addAction(&ok);
    vc.presentViewController_animated_completion(&a, true, None);
}

/// "On My iPhone" or "On My iPad", as Files says it. On the main thread
/// ("On My iPhone" elsewhere).
pub fn on_my() -> &'static str {
    match MainThreadMarker::new().map(|mtm| UIDevice::currentDevice(mtm).userInterfaceIdiom()) {
        Some(UIUserInterfaceIdiom::Pad) => "On My iPad",
        _ => "On My iPhone",
    }
}

/// The bench's build: a folder given by its path taken as picked (its
/// bookmark made from a plain file URL; the simulator does not confine an
/// application).
#[cfg(feature = "bench")]
pub fn granted_path(path: &Path) -> Result<Granted, String> {
    let url =
        NSURL::fileURLWithPath_isDirectory(&NSString::from_str(&path.to_string_lossy()), true);
    grant(&url)
}

// ---- a file given by the system ("Open in…" in Files: DESIGN, "A file
// opened alone", on iOS)

/// What the system gave with the files it opened in place, before Tauri
/// heard of them: each file's path, and its access and bookmark, or why
/// there are none. Taken by [`take_opened`].
static OPENED: std::sync::Mutex<Vec<(PathBuf, Result<Granted, String>)>> =
    std::sync::Mutex::new(Vec::new());

type AppOpen = unsafe extern "C-unwind" fn(
    *mut AnyObject,
    Sel,
    *mut AnyObject,
    *mut NSURL,
    *mut AnyObject,
) -> Bool;
type SceneOpen = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut AnyObject);

/// tao's own methods, called after Panda's.
static APP_OPEN: std::sync::OnceLock<AppOpen> = std::sync::OnceLock::new();
static SCENE_OPEN: std::sync::OnceLock<SceneOpen> = std::sync::OnceLock::new();

/// A file URL the system gave: accessed, its bookmark made, kept for
/// [`take_opened`]. (Its access must be started on this very object: it
/// carries the right, which a URL made again from its path does not.)
fn keep(url: &NSURL) {
    if !url.isFileURL() {
        return;
    }
    let path = path_of(url);
    let granted = grant(url);
    OPENED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((path, granted));
}

/// `application:openURL:options:` of tao's application delegate, Panda's
/// part first (the application's lifecycle without scenes, Panda's today:
/// a launch by "Open in…" and one while Panda runs both come here).
unsafe extern "C-unwind" fn app_open(
    this: *mut AnyObject,
    cmd: Sel,
    app: *mut AnyObject,
    url: *mut NSURL,
    options: *mut AnyObject,
) -> Bool {
    // SAFETY: UIKit gives a URL, or nothing
    if let Some(url) = unsafe { url.as_ref() } {
        keep(url);
    }
    match APP_OPEN.get() {
        // SAFETY: tao's own implementation, with the arguments UIKit gave
        Some(tao) => unsafe { tao(this, cmd, app, url, options) },
        None => Bool::YES,
    }
}

/// `scene:openURLContexts:` of tao's scene delegate, Panda's part first
/// (should Panda run with scenes: a file opened while it runs).
unsafe extern "C-unwind" fn scene_open(
    this: *mut AnyObject,
    cmd: Sel,
    scene: *mut AnyObject,
    contexts: *mut AnyObject,
) {
    // SAFETY: UIKit gives a set (`NSSet`) of UIOpenURLContext, or nothing
    if let Some(set) = unsafe { contexts.as_ref() } {
        // SAFETY: `-[NSSet allObjects]` gives an array
        let all: Retained<NSArray<AnyObject>> = unsafe { msg_send![set, allObjects] };
        for context in all.iter() {
            // SAFETY: `-[UIOpenURLContext URL]` gives the URL
            let url: Option<Retained<NSURL>> = unsafe { msg_send![&*context, URL] };
            if let Some(url) = url {
                keep(&url);
            }
        }
    }
    if let Some(tao) = SCENE_OPEN.get() {
        // SAFETY: tao's own implementation, with the arguments UIKit gave
        unsafe { tao(this, cmd, scene, contexts) }
    }
}

/// Puts `imp` in the place of the method `sel` of the class `class`'s own
/// (not one it inherits), and gives the one it replaces.
fn replace(class: &std::ffi::CStr, sel: Sel, imp: Imp) -> Option<Imp> {
    let cls = AnyClass::get(class)?;
    if !cls.instance_methods().iter().any(|m| m.name() == sel) {
        return None;
    }
    let method = cls.instance_method(sel)?;
    // SAFETY: `imp` has the method's own types (`AppOpen`, `SceneOpen`:
    // UIKit's declarations of the two selectors)
    Some(unsafe { method.set_implementation(imp) })
}

/// Has the files the system opens in Panda in place ("Open in…" in Files)
/// accessed and their bookmarks made as UIKit hands them to tao, which
/// tells Tauri only their addresses (`RunEvent::Opened`): the right to a
/// file outside the container is carried by the URL object itself. Puts
/// Panda's part before tao's two methods that take them; tao's run after,
/// unchanged. Once; what was not found is said (`Err`): its files then
/// open only where Panda may read them anyway. On the main thread, before
/// the system's first file (Tauri's `setup`).
pub fn catch_opened() -> Result<(), String> {
    let mut missing = Vec::new();
    if APP_OPEN.get().is_none() {
        // SAFETY: a function pointer as the runtime's untyped IMP
        let imp: Imp = unsafe { std::mem::transmute::<AppOpen, Imp>(app_open) };
        match replace(c"AppDelegate", sel!(application:openURL:options:), imp) {
            // SAFETY: the method replaced has the types of `AppOpen`
            Some(old) => {
                let _ = APP_OPEN.set(unsafe { std::mem::transmute::<Imp, AppOpen>(old) });
            }
            None => missing.push("AppDelegate application:openURL:options:"),
        }
    }
    if SCENE_OPEN.get().is_none() {
        // SAFETY: as above
        let imp: Imp = unsafe { std::mem::transmute::<SceneOpen, Imp>(scene_open) };
        match replace(c"TaoSceneDelegate", sel!(scene:openURLContexts:), imp) {
            // SAFETY: the method replaced has the types of `SceneOpen`
            Some(old) => {
                let _ = SCENE_OPEN.set(unsafe { std::mem::transmute::<Imp, SceneOpen>(old) });
            }
            None => missing.push("TaoSceneDelegate scene:openURLContexts:"),
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("not found: {}", missing.join(", ")))
    }
}

/// The files the system gave since the last call, each with its access and
/// bookmark or why there are none.
pub fn take_opened() -> Vec<(PathBuf, Result<Granted, String>)> {
    std::mem::take(&mut *OPENED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// A file by its path, accessed and its bookmark made, where the process
/// may reach it without the system's grant (the simulator, which does not
/// confine an application; a file of Panda's own container): what a file
/// the system gave is opened with when its grant was not caught.
pub fn grant_path(path: &Path) -> Result<Granted, String> {
    let url = NSURL::fileURLWithPath_isDirectory(
        &NSString::from_str(&path.to_string_lossy()),
        path.is_dir(),
    );
    grant(&url)
}

/// The bench's build: the process's physical footprint (what Xcode's gauge
/// and the system's limit count: `task_info`'s `TASK_VM_INFO`) and what is
/// left before the limit (`os_proc_available_memory`), in MB.
#[cfg(feature = "bench")]
pub fn memory() -> String {
    /// `struct task_vm_info` of `<mach/task_info.h>` up to
    /// `phys_footprint` (its first revision)
    #[repr(C)]
    #[derive(Default)]
    struct VmInfo {
        virtual_size: u64,
        region_count: i32,
        page_size: i32,
        resident_size: u64,
        resident_size_peak: u64,
        rest: [u64; 14],
        phys_footprint: u64,
    }
    const TASK_VM_INFO: u32 = 22;
    unsafe extern "C" {
        static mach_task_self_: u32;
        fn task_info(task: u32, flavor: u32, out: *mut i32, count: *mut u32) -> i32;
        fn os_proc_available_memory() -> usize;
    }
    let mut info = VmInfo::default();
    let mut count = (std::mem::size_of::<VmInfo>() / 4) as u32;
    // SAFETY: our own task, a buffer of `count` words of the flavour's
    // layout; the other call takes nothing
    let (r, avail) = unsafe {
        (
            task_info(
                mach_task_self_,
                TASK_VM_INFO,
                (&raw mut info).cast(),
                &mut count,
            ),
            os_proc_available_memory(),
        )
    };
    let mb = |b: u64| b as f64 / 1_048_576.0;
    if r != 0 {
        return format!("task_info failed ({r})");
    }
    format!(
        "footprint {:.1} MB (resident {:.1}), available {:.0} MB",
        mb(info.phys_footprint),
        mb(info.resident_size),
        mb(avail as u64)
    )
}
