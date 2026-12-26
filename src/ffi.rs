//! Thin PDFium bindings. PDFium is not thread-safe: only the engine thread may call these.
#![allow(non_snake_case, clippy::too_many_arguments, clippy::missing_safety_doc)]
use std::ffi::{c_char, c_int, c_void};
use std::sync::OnceLock;

pub type H = *mut c_void;
pub const NULL: H = std::ptr::null_mut();

#[repr(C)] #[derive(Clone, Copy, Default, Debug)]
pub struct Matrix { pub a: f32, pub b: f32, pub c: f32, pub d: f32, pub e: f32, pub f: f32 }
#[repr(C)] #[derive(Clone, Copy, Default, Debug)]
pub struct RectF { pub left: f32, pub top: f32, pub right: f32, pub bottom: f32 }
#[repr(C)] #[derive(Clone, Copy, Default, Debug)]
pub struct SizeF { pub w: f32, pub h: f32 }
#[repr(C)] #[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct PointF { pub x: f32, pub y: f32 }
#[repr(C)] #[derive(Clone, Copy, Default, Debug)]
pub struct Quad { pub x1: f32, pub y1: f32, pub x2: f32, pub y2: f32, pub x3: f32, pub y3: f32, pub x4: f32, pub y4: f32 }

#[repr(C)]
pub struct FileWrite { pub version: c_int, pub write: unsafe extern "C" fn(*mut FileWrite, *const c_void, u32) -> c_int, pub out: Vec<u8> }
#[repr(C)]
pub struct FileAccess { pub len: u32, pub get: unsafe extern "C" fn(*mut c_void, u32, *mut u8, u32) -> c_int, pub param: *mut c_void }
#[repr(C)]
pub struct Pause { pub version: c_int, pub need: unsafe extern "C" fn(*mut Pause) -> c_int, pub user: *mut c_void }

#[repr(C)] #[derive(Default)]
pub struct SysTime([u16; 8]);
type Cb = Option<unsafe extern "C" fn()>;
#[repr(C)]
pub struct FormInfo {
    pub version: c_int,
    pub release: Cb,
    pub invalidate: Option<unsafe extern "C" fn(*mut FormInfo, H, f64, f64, f64, f64)>,
    pub sel_rect: Option<unsafe extern "C" fn(*mut FormInfo, H, f64, f64, f64, f64)>,
    pub set_cursor: Option<unsafe extern "C" fn(*mut FormInfo, c_int)>,
    pub set_timer: Option<unsafe extern "C" fn(*mut FormInfo, c_int, *mut c_void) -> c_int>,
    pub kill_timer: Option<unsafe extern "C" fn(*mut FormInfo, c_int)>,
    pub local_time: Option<unsafe extern "C" fn(*mut FormInfo) -> SysTime>,
    pub on_change: Option<unsafe extern "C" fn(*mut FormInfo)>,
    pub get_page: Option<unsafe extern "C" fn(*mut FormInfo, H, c_int) -> H>,
    pub cur_page: Option<unsafe extern "C" fn(*mut FormInfo, H) -> H>,
    pub rotation: Option<unsafe extern "C" fn(*mut FormInfo, H) -> c_int>,
    pub named: Option<unsafe extern "C" fn(*mut FormInfo, *const c_char)>,
    pub focus: Option<unsafe extern "C" fn(*mut FormInfo, *const u16, u32, c_int)>,
    pub uri: Option<unsafe extern "C" fn(*mut FormInfo, *const c_char)>,
    pub goto: Option<unsafe extern "C" fn(*mut FormInfo, c_int, c_int, *mut f32, c_int)>,
    pub js: H,
    pub rest: [usize; 24],
    pub pages: std::collections::HashMap<i32, H>, // read back by get_page
}

macro_rules! api {
    ($(fn $n:ident($($a:ident: $t:ty),* $(,)?) $(-> $r:ty)?;)*) => {
        struct Api { _lib: libloading::Library, $($n: unsafe extern "C" fn($($t),*) $(-> $r)?),* }
        static API: OnceLock<Api> = OnceLock::new();
        pub fn load(path: &std::path::Path) -> Result<(), String> {
            if API.get().is_some() { return Ok(()); }
            unsafe {
                let lib = libloading::Library::new(path).map_err(|e| format!("{}: {e}", path.display()))?;
                $(let $n = *lib.get::<unsafe extern "C" fn($($t),*) $(-> $r)?>(stringify!($n).as_bytes()).map_err(|e| e.to_string())?;)*
                let _ = API.set(Api { _lib: lib, $($n),* });
                FPDF_InitLibrary();
            }
            Ok(())
        }
        $(#[inline] pub unsafe fn $n($($a: $t),*) $(-> $r)? { unsafe { (API.get().expect("pdfium not loaded").$n)($($a),*) } })*
    };
}

api! {
    fn FPDF_InitLibrary();
    fn FPDF_LoadMemDocument64(data: *const u8, size: usize, pw: *const c_char) -> H;
    fn FPDF_CreateNewDocument() -> H;
    fn FPDF_CloseDocument(d: H);
    fn FPDF_GetLastError() -> u32;
    fn FPDF_GetFileVersion(d: H, v: *mut c_int) -> c_int;
    fn FPDF_GetDocPermissions(d: H) -> u32;
    fn FPDF_GetSecurityHandlerRevision(d: H) -> c_int;
    fn FPDF_GetPageCount(d: H) -> c_int;
    fn FPDF_LoadPage(d: H, i: c_int) -> H;
    fn FPDF_ClosePage(p: H);
    fn FPDF_GetPageBoundingBox(p: H, r: *mut RectF) -> c_int;
    fn FPDF_GetPageSizeByIndexF(d: H, i: c_int, s: *mut SizeF) -> c_int;
    fn FPDF_RenderPage(dc: H, p: H, x: c_int, y: c_int, w: c_int, h: c_int, rot: c_int, flags: c_int) -> c_int;
    fn FPDF_RenderPageBitmap(b: H, p: H, x: c_int, y: c_int, w: c_int, h: c_int, rot: c_int, flags: c_int);
    fn FPDF_RenderPageBitmap_Start(b: H, p: H, x: c_int, y: c_int, w: c_int, h: c_int, rot: c_int, flags: c_int, pause: *mut Pause) -> c_int;
    fn FPDF_RenderPage_Continue(p: H, pause: *mut Pause) -> c_int;
    fn FPDF_RenderPage_Close(p: H);
    fn FPDFBitmap_CreateEx(w: c_int, h: c_int, fmt: c_int, buf: H, stride: c_int) -> H;
    fn FPDFBitmap_GetFormat(b: H) -> c_int;
    fn FPDFBitmap_GetBuffer(b: H) -> H;
    fn FPDFBitmap_GetWidth(b: H) -> c_int;
    fn FPDFBitmap_GetHeight(b: H) -> c_int;
    fn FPDFBitmap_GetStride(b: H) -> c_int;
    fn FPDFBitmap_Destroy(b: H);
    fn FPDF_SaveAsCopy(d: H, w: *mut FileWrite, flags: u32) -> c_int;
    fn FPDF_ImportPagesByIndex(dst: H, src: H, idx: *const c_int, n: u32, at: c_int) -> c_int;
    fn FPDF_CopyViewerPreferences(dst: H, src: H) -> c_int;
    fn FPDF_GetMetaText(d: H, tag: *const c_char, buf: H, len: u32) -> u32;
    fn FPDF_GetSignatureCount(d: H) -> c_int;

    fn FPDFPage_New(d: H, i: c_int, w: f64, h: f64) -> H;
    fn FPDFPage_Delete(d: H, i: c_int);
    fn FPDF_MovePages(d: H, idx: *const c_int, n: u32, dest: c_int) -> c_int;
    fn FPDFPage_GetRotation(p: H) -> c_int;
    fn FPDFPage_SetRotation(p: H, r: c_int);
    fn FPDFPage_SetCropBox(p: H, l: f32, b: f32, r: f32, t: f32);
    fn FPDFPage_GetMediaBox(p: H, l: *mut f32, b: *mut f32, r: *mut f32, t: *mut f32) -> c_int;
    fn FPDFPage_Flatten(p: H, flag: c_int) -> c_int;
    fn FPDFPage_InsertObject(p: H, o: H) -> c_int;
    fn FPDFPage_InsertObjectAtIndex(p: H, o: H, i: usize) -> c_int;
    fn FPDFPage_RemoveObject(p: H, o: H) -> c_int;
    fn FPDFPage_CountObjects(p: H) -> c_int;
    fn FPDFPage_GetObject(p: H, i: c_int) -> H;
    fn FPDFPage_GenerateContent(p: H) -> c_int;
    fn FPDFPageObj_Destroy(o: H);
    fn FPDFPageObj_GetType(o: H) -> c_int;
    fn FPDFPageObj_Transform(o: H, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64);
    fn FPDFPageObj_GetMatrix(o: H, m: *mut Matrix) -> c_int;
    fn FPDFPageObj_SetMatrix(o: H, m: *const Matrix) -> c_int;
    fn FPDFPageObj_GetBounds(o: H, l: *mut f32, b: *mut f32, r: *mut f32, t: *mut f32) -> c_int;
    fn FPDFPageObj_NewImageObj(d: H) -> H;
    fn FPDFImageObj_SetBitmap(pages: *mut H, n: c_int, o: H, b: H) -> c_int;
    fn FPDFImageObj_GetRenderedBitmap(d: H, p: H, o: H) -> H;
    fn FPDFImageObj_GetBitmap(o: H) -> H;
    fn FPDFImageObj_LoadJpegFileInline(pages: *mut H, n: c_int, o: H, f: *mut FileAccess) -> c_int;
    fn FPDFPageObj_CreateNewPath(x: f32, y: f32) -> H;
    fn FPDFPageObj_CreateNewRect(x: f32, y: f32, w: f32, h: f32) -> H;
    fn FPDFPageObj_SetStrokeColor(o: H, r: u32, g: u32, b: u32, a: u32) -> c_int;
    fn FPDFPageObj_SetFillColor(o: H, r: u32, g: u32, b: u32, a: u32) -> c_int;
    fn FPDFPageObj_GetFillColor(o: H, r: *mut u32, g: *mut u32, b: *mut u32, a: *mut u32) -> c_int;
    fn FPDFPageObj_SetStrokeWidth(o: H, w: f32) -> c_int;
    fn FPDFPageObj_SetLineJoin(o: H, j: c_int) -> c_int;
    fn FPDFPageObj_SetLineCap(o: H, c: c_int) -> c_int;
    fn FPDFPath_LineTo(o: H, x: f32, y: f32) -> c_int;
    fn FPDFPath_BezierTo(o: H, a: f32, b: f32, c: f32, d: f32, e: f32, f: f32) -> c_int;
    fn FPDFPath_Close(o: H) -> c_int;
    fn FPDFPath_SetDrawMode(o: H, fill: c_int, stroke: c_int) -> c_int;
    fn FPDFPageObj_CreateTextObj(d: H, font: H, size: f32) -> H;
    fn FPDFText_SetText(o: H, s: *const u16) -> c_int;
    fn FPDFText_SetCharcodes(o: H, c: *const u32, n: usize) -> c_int;
    fn FPDFText_LoadCidType2Font(d: H, data: *const u8, size: u32, to_unicode: *const c_char, cid_gid: *const u8, n: u32) -> H;
    fn FPDFText_LoadStandardFont(d: H, name: *const c_char) -> H;
    fn FPDFTextObj_GetFontSize(o: H, s: *mut f32) -> c_int;
    fn FPDFTextObj_GetFont(o: H) -> H;
    fn FPDFTextObj_SetTextRenderMode(o: H, m: c_int) -> c_int;
    fn FPDFTextObj_GetTextRenderMode(o: H) -> c_int;
    fn FPDFFont_GetBaseFontName(f: H, buf: *mut u8, len: usize) -> usize;
    fn FPDFFont_GetWeight(f: H) -> c_int;
    fn FPDFFont_GetFlags(f: H) -> c_int;
    fn FPDFFont_GetItalicAngle(f: H, a: *mut c_int) -> c_int;

    fn FPDFText_LoadPage(p: H) -> H;
    fn FPDFText_ClosePage(t: H);
    fn FPDFText_CountChars(t: H) -> c_int;
    fn FPDFText_GetUnicode(t: H, i: c_int) -> u32;
    fn FPDFText_GetTextObject(t: H, i: c_int) -> H;
    fn FPDFText_IsGenerated(t: H, i: c_int) -> c_int;
    fn FPDFText_GetCharAngle(t: H, i: c_int) -> f32;
    fn FPDFText_GetLooseCharBox(t: H, i: c_int, r: *mut RectF) -> c_int;
    fn FPDFText_GetCharBox(t: H, i: c_int, l: *mut f64, r: *mut f64, b: *mut f64, top: *mut f64) -> c_int;
    fn FPDFText_GetCharOrigin(t: H, i: c_int, x: *mut f64, y: *mut f64) -> c_int;
    fn FPDFText_FindStart(t: H, s: *const u16, flags: u32, start: c_int) -> H;
    fn FPDFText_FindNext(h: H) -> c_int;
    fn FPDFText_GetSchResultIndex(h: H) -> c_int;
    fn FPDFText_GetSchCount(h: H) -> c_int;
    fn FPDFText_FindClose(h: H);
    fn FPDFLink_LoadWebLinks(t: H) -> H;
    fn FPDFLink_CountWebLinks(l: H) -> c_int;
    fn FPDFLink_GetURL(l: H, i: c_int, b: *mut u16, n: c_int) -> c_int;
    fn FPDFLink_CountRects(l: H, i: c_int) -> c_int;
    fn FPDFLink_GetRect(l: H, i: c_int, j: c_int, le: *mut f64, t: *mut f64, r: *mut f64, b: *mut f64) -> c_int;
    fn FPDFLink_CloseWebLinks(l: H);

    fn FPDFBookmark_GetFirstChild(d: H, b: H) -> H;
    fn FPDFBookmark_GetNextSibling(d: H, b: H) -> H;
    fn FPDFBookmark_GetTitle(b: H, buf: H, len: u32) -> u32;
    fn FPDFBookmark_GetDest(d: H, b: H) -> H;
    fn FPDFBookmark_GetAction(b: H) -> H;
    fn FPDFAction_GetType(a: H) -> u32;
    fn FPDFAction_GetDest(d: H, a: H) -> H;
    fn FPDFAction_GetURIPath(d: H, a: H, buf: H, len: u32) -> u32;
    fn FPDFDest_GetDestPageIndex(d: H, x: H) -> c_int;
    fn FPDFDest_GetLocationInPage(x: H, hx: *mut c_int, hy: *mut c_int, hz: *mut c_int, a: *mut f32, b: *mut f32, z: *mut f32) -> c_int;
    fn FPDFLink_GetDest(d: H, l: H) -> H;
    fn FPDFLink_GetAction(l: H) -> H;
    fn FPDFLink_Enumerate(p: H, pos: *mut c_int, l: *mut H) -> c_int;
    fn FPDFLink_GetAnnotRect(l: H, r: *mut RectF) -> c_int;

    fn FPDFPage_CreateAnnot(p: H, sub: c_int) -> H;
    fn FPDFPage_GetAnnotCount(p: H) -> c_int;
    fn FPDFPage_GetAnnot(p: H, i: c_int) -> H;
    fn FPDFPage_CloseAnnot(a: H);
    fn FPDFPage_RemoveAnnot(p: H, i: c_int) -> c_int;
    fn FPDFAnnot_GetSubtype(a: H) -> c_int;
    fn FPDFAnnot_AddInkStroke(a: H, p: *const PointF, n: usize) -> c_int;
    fn FPDFAnnot_GetInkListCount(a: H) -> u32;
    fn FPDFAnnot_GetInkListPath(a: H, i: u32, b: *mut PointF, n: u32) -> u32;
    fn FPDFAnnot_AppendObject(a: H, o: H) -> c_int;
    fn FPDFAnnot_SetColor(a: H, ty: c_int, r: u32, g: u32, b: u32, al: u32) -> c_int;
    fn FPDFAnnot_GetColor(a: H, ty: c_int, r: *mut u32, g: *mut u32, b: *mut u32, al: *mut u32) -> c_int;
    fn FPDFAnnot_AppendAttachmentPoints(a: H, q: *const Quad) -> c_int;
    fn FPDFAnnot_CountAttachmentPoints(a: H) -> usize;
    fn FPDFAnnot_GetAttachmentPoints(a: H, i: usize, q: *mut Quad) -> c_int;
    fn FPDFAnnot_SetRect(a: H, r: *const RectF) -> c_int;
    fn FPDFAnnot_GetRect(a: H, r: *mut RectF) -> c_int;
    fn FPDFAnnot_SetBorder(a: H, h: f32, v: f32, w: f32) -> c_int;
    fn FPDFAnnot_GetBorder(a: H, h: *mut f32, v: *mut f32, w: *mut f32) -> c_int;
    fn FPDFAnnot_HasKey(a: H, k: *const c_char) -> c_int;
    fn FPDFAnnot_SetStringValue(a: H, k: *const c_char, v: *const u16) -> c_int;
    fn FPDFAnnot_GetStringValue(a: H, k: *const c_char, b: *mut u16, n: u32) -> u32;
    fn FPDFAnnot_SetAP(a: H, mode: c_int, v: *const u16) -> c_int;
    fn FPDFAnnot_GetFlags(a: H) -> c_int;
    fn FPDFAnnot_SetFlags(a: H, f: c_int) -> c_int;
    fn FPDFAnnot_SetURI(a: H, u: *const c_char) -> c_int;
    fn FPDFAnnot_GetFormFieldFlags(f: H, a: H) -> c_int;
    fn FPDFAnnot_GetFormFieldName(f: H, a: H, b: *mut u16, n: u32) -> u32;
    fn FPDFAnnot_GetFormFieldType(f: H, a: H) -> c_int;
    fn FPDFAnnot_GetFormFieldValue(f: H, a: H, b: *mut u16, n: u32) -> u32;
    fn FPDFAnnot_GetOptionCount(f: H, a: H) -> c_int;
    fn FPDFAnnot_GetOptionLabel(f: H, a: H, i: c_int, b: *mut u16, n: u32) -> u32;
    fn FPDFAnnot_IsChecked(f: H, a: H) -> c_int;

    fn FPDFDOC_InitFormFillEnvironment(d: H, i: *mut FormInfo) -> H;
    fn FPDFDOC_ExitFormFillEnvironment(f: H);
    fn FORM_OnAfterLoadPage(p: H, f: H);
    fn FORM_OnBeforeClosePage(p: H, f: H);
    fn FORM_OnLButtonDown(f: H, p: H, m: c_int, x: f64, y: f64) -> c_int;
    fn FORM_OnLButtonUp(f: H, p: H, m: c_int, x: f64, y: f64) -> c_int;
    fn FORM_OnMouseMove(f: H, p: H, m: c_int, x: f64, y: f64) -> c_int;
    fn FORM_SetFocusedAnnot(f: H, a: H) -> c_int;
    fn FORM_SelectAllText(f: H, p: H) -> c_int;
    fn FORM_ReplaceSelection(f: H, p: H, s: *const u16);
    fn FORM_SetIndexSelected(f: H, p: H, i: c_int, sel: c_int) -> c_int;
    fn FORM_ForceToKillFocus(f: H) -> c_int;
    fn FPDF_SetFormFieldHighlightColor(f: H, ty: c_int, c: u32);
    fn FPDF_SetFormFieldHighlightAlpha(f: H, a: u8);
    fn FPDF_FFLDraw(f: H, b: H, p: H, x: c_int, y: c_int, w: c_int, h: c_int, rot: c_int, flags: c_int);
}

pub fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
/// Read a UTF-16LE string from a "(buffer, byte_len) -> needed bytes" style call.
pub fn read_wide(f: impl Fn(*mut u16, u32) -> u32) -> String {
    let n = f(std::ptr::null_mut(), 0);
    if n < 4 { return String::new(); }
    let mut b = vec![0u16; n as usize / 2 + 1];
    f(b.as_mut_ptr(), n);
    b.truncate(n as usize / 2);
    while b.last() == Some(&0) { b.pop(); }
    String::from_utf16_lossy(&b)
}
