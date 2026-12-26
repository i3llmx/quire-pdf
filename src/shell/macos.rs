//! macOS: files arrive as Apple events rather than arguments, and ⌘Q must not lose unsaved work.
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSApplicationDelegate, NSApplicationTerminateReply};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString, NSURL};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const BUNDLE: &str = "io.github.i3llmx.quire";
const PDF_TYPE: &str = "com.adobe.pdf";
type OnFiles = Box<dyn Fn(Vec<String>) + Send>;
static WAITING: Mutex<Vec<String>> = Mutex::new(vec![]);
static ON_FILES: Mutex<Option<OnFiles>> = Mutex::new(None);
static ON_QUIT: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);
static UNSAVED: AtomicBool = AtomicBool::new(false);

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "QuireAppDelegate"]
    struct Delegate;
    unsafe impl NSObjectProtocol for Delegate {}
    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(application:openURLs:))]
        fn open_urls(&self, _: &NSApplication, urls: &NSArray<NSURL>) {
            let v: Vec<String> = urls.iter().filter_map(|u| u.path()).map(|p| p.to_string()).collect();
            match &*ON_FILES.lock().unwrap() { Some(f) => f(v), None => WAITING.lock().unwrap().extend(v) }
        }
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _: &NSApplication) -> NSApplicationTerminateReply {
            // Hand over to the window, which asks about unsaved documents and then quits by itself.
            if let (true, Some(f)) = (UNSAVED.load(Ordering::Relaxed), &*ON_QUIT.lock().unwrap()) { f(); return NSApplicationTerminateReply::TerminateCancel; }
            NSApplicationTerminateReply::TerminateNow
        }
        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn secure_state(&self, _: &NSApplication) -> bool { true }
    }
);
/// Must run on the main thread before the event loop starts, or files opened from Finder are missed.
pub fn prepare() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let d: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
    NSApplication::sharedApplication(mtm).setDelegate(Some(ProtocolObject::from_ref(&*d)));
    std::mem::forget(d); // the application only keeps a weak reference
}
pub fn set_unsaved(v: bool) { UNSAVED.store(v, Ordering::Relaxed); }
pub fn on_quit(f: impl Fn() + Send + 'static) { *ON_QUIT.lock().unwrap() = Some(Box::new(f)); }
pub fn listen(f: impl Fn(Vec<String>) + Send + 'static) {
    let mut slot = ON_FILES.lock().unwrap();
    let early = std::mem::take(&mut *WAITING.lock().unwrap());
    if !early.is_empty() { f(early); }
    *slot = Some(Box::new(f));
}
/// macOS itself keeps a single copy running.
pub fn hand_off(_: &[String]) -> bool { false }

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn LSCopyDefaultRoleHandlerForContentType(ty: *const NSString, role: u32) -> *mut NSString;
    fn LSSetDefaultRoleHandlerForContentType(ty: *const NSString, role: u32, id: *const NSString) -> i32;
}
const ALL_ROLES: u32 = 0xffff_ffff;
pub fn is_default() -> bool {
    let p = unsafe { LSCopyDefaultRoleHandlerForContentType(&*NSString::from_str(PDF_TYPE), ALL_ROLES) };
    unsafe { Retained::from_raw(p) }.is_some_and(|s| s.to_string().eq_ignore_ascii_case(BUNDLE))
}
/// Only an app in a bundle can be a default app.
pub fn is_registered() -> bool { std::env::current_exe().is_ok_and(|p| p.to_string_lossy().contains(".app/")) }
pub fn make_default() -> bool { unsafe { LSSetDefaultRoleHandlerForContentType(&*NSString::from_str(PDF_TYPE), ALL_ROLES, &*NSString::from_str(BUNDLE)) == 0 } }

pub(super) fn launch(target: &str) { let _ = std::process::Command::new("/usr/bin/open").arg(target).spawn(); }
pub fn show_in_folder(p: &std::path::Path) { let _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(p).spawn(); }
pub fn today() -> String { std::process::Command::new("/bin/date").arg("+%Y-%m-%d").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default() }
