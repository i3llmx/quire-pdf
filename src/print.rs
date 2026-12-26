//! Printing through the standard Windows dialog.
use crate::engine::{Rendered, Res};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::*;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::core::HSTRING;

pub struct Printer { dc: HDC, pub pages: Vec<usize>, w: i32, h: i32, pub dpi: i32 }
unsafe impl Send for Printer {} // the DC is handed over, never shared

/// Show the dialog. `None` means the user cancelled.
pub fn choose(owner: isize, count: usize, current: usize) -> Res<Option<Printer>> {
    unsafe {
        let mut d = PRINTDLGW { lStructSize: size_of::<PRINTDLGW>() as u32, hwndOwner: HWND(owner as *mut _), Flags: PD_RETURNDC | PD_NOSELECTION | PD_USEDEVMODECOPIESANDCOLLATE,
            nFromPage: current as u16 + 1, nToPage: current as u16 + 1, nMinPage: 1, nMaxPage: count.min(65535) as u16, nCopies: 1, ..Default::default() };
        if !PrintDlgW(&mut d).as_bool() { return if CommDlgExtendedError().0 == 0 { Ok(None) } else { Err("Windows couldn't open the print dialog. Check that a printer is installed.".into()) }; }
        let dc = d.hDC;
        let pages = if d.Flags.0 & PD_PAGENUMS.0 != 0 { (d.nFromPage.max(1) as usize - 1..d.nToPage as usize).filter(|p| *p < count).collect() } else { (0..count).collect() };
        Ok(Some(Printer { dc, pages, w: GetDeviceCaps(Some(dc), HORZRES), h: GetDeviceCaps(Some(dc), VERTRES), dpi: GetDeviceCaps(Some(dc), LOGPIXELSX) }))
    }
}
impl Printer {
    pub fn begin(&self, name: &str) -> Res<()> {
        let n = HSTRING::from(name);
        let i = DOCINFOW { cbSize: size_of::<DOCINFOW>() as i32, lpszDocName: windows::core::PCWSTR(n.as_ptr()), ..Default::default() };
        if unsafe { StartDocW(self.dc, &i) } <= 0 { return Err("The printer didn't accept the job.".into()); }
        Ok(())
    }
    /// Draw one page, turned to match the paper and scaled to fit without enlarging past actual size.
    pub fn page(&self, r: Rendered, dpi: f32) -> Res<()> {
        let (mut w, mut h) = (r.size[0], r.size[1]);
        let mut px: Vec<u32> = r.pixels.iter().map(|c| (c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32).collect();
        if (w > h) != (self.w > self.h) {
            let mut t = vec![0; px.len()];
            for y in 0..h { for x in 0..w { t[x * h + (h - 1 - y)] = px[y * w + x]; } }
            (px, w, h) = (t, h, w);
        }
        let k = (self.dpi as f32 / dpi).min(self.w as f32 / w as f32).min(self.h as f32 / h as f32);
        let (dw, dh) = ((w as f32 * k) as i32, (h as f32 * k) as i32);
        unsafe {
            StartPage(self.dc);
            SetStretchBltMode(self.dc, HALFTONE);
            let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            StretchDIBits(self.dc, (self.w - dw) / 2, (self.h - dh) / 2, dw, dh, 0, 0, w as i32, h as i32, Some(px.as_ptr() as *const _), &bi, DIB_RGB_COLORS, SRCCOPY);
            if EndPage(self.dc) <= 0 { return Err("The printer stopped responding.".into()); }
        }
        Ok(())
    }
    pub fn finish(self, ok: bool) { unsafe { if ok { EndDoc(self.dc); } else { AbortDoc(self.dc); } } }
}
impl Drop for Printer { fn drop(&mut self) { unsafe { let _ = DeleteDC(self.dc); } } }
