//! macOS: files arrive as Apple events rather than arguments, and ⌘Q must not lose unsaved work.
use objc2::ffi::class_addMethod;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationWillFinishLaunchingNotification};
use objc2_foundation::{NSArray, NSNotification, NSNotificationCenter, NSObject, NSString, NSURL};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

const BUNDLE: &str = "io.github.i3llmx.quire";
const PDF_TYPE: &str = "com.adobe.pdf";
type OnFiles = Box<dyn Fn(Vec<String>) + Send>;
static WAITING: Mutex<Vec<String>> = Mutex::new(vec![]);
static ON_FILES: Mutex<Option<OnFiles>> = Mutex::new(None);
static ON_QUIT: Mutex<Option<Box<dyn Fn() + Send>>> = Mutex::new(None);
static UNSAVED: AtomicBool = AtomicBool::new(false);

unsafe extern "C-unwind" fn open_urls(_: *mut AnyObject, _: Sel, _: *mut AnyObject, urls: *mut NSArray<NSURL>) {
    let Some(urls) = (unsafe { urls.as_ref() }) else { return };
    let v: Vec<String> = urls.iter().filter_map(|u| u.path()).map(|p| p.to_string()).collect();
    match &*ON_FILES.lock().unwrap() { Some(f) => f(v), None => WAITING.lock().unwrap().extend(v) }
}
/// NSTerminateCancel (0) or NSTerminateNow (1).
unsafe extern "C-unwind" fn should_terminate(_: *mut AnyObject, _: Sel, _: *mut AnyObject) -> usize {
    // Hand over to the window, which asks about unsaved documents and then quits by itself.
    if let (true, Some(f)) = (UNSAVED.load(Ordering::Relaxed), &*ON_QUIT.lock().unwrap()) { f(); return 0; }
    1
}
define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "QuireLaunchObserver"]
    struct Observer;
    impl Observer {
        /// The window library owns the application delegate, so teach that delegate the two things it doesn't
        /// know. This is the last moment before macOS delivers the files the app was opened with.
        #[unsafe(method(willFinishLaunching:))]
        fn will_finish(&self, _: &NSNotification) {
            let app = NSApplication::sharedApplication(self.mtm());
            let Some(d) = app.delegate() else { return };
            let cls = AsRef::<AnyObject>::as_ref(&*d).class() as *const _ as *mut _;
            unsafe {
                class_addMethod(cls, sel!(application:openURLs:), std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut NSArray<NSURL>), Imp>(open_urls), c"v@:@@".as_ptr());
                class_addMethod(cls, sel!(applicationShouldTerminate:), std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize, Imp>(should_terminate), c"Q@:@".as_ptr());
            }
            // AppKit remembers what a delegate can do from when it was set, so set it again.
            app.setDelegate(None);
            app.setDelegate(Some(&*d));
        }
    }
);
/// Must run on the main thread before the event loop starts, or files opened from Finder are missed.
pub fn prepare() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let o: Retained<Observer> = unsafe { msg_send![Observer::alloc(mtm), init] };
    unsafe { NSNotificationCenter::defaultCenter().addObserver_selector_name_object(&o, sel!(willFinishLaunching:), Some(NSApplicationWillFinishLaunchingNotification), None) };
    std::mem::forget(o); // needed for as long as the app runs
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
