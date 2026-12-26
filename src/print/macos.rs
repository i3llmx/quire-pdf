//! PDFKit's print panel, given the document exactly as it would be saved.
use crate::engine::Res;
use dispatch2::DispatchQueue;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::NSPrintInfo;
use objc2_foundation::{NSData, NSString};
use objc2_pdf_kit::{PDFDocument, PDFPrintScalingMode};

/// Queued rather than run here: the panel spins its own event loop, which can't start inside ours.
pub fn show(pdf: Vec<u8>, name: String, on_error: impl FnOnce(String) + Send + 'static) {
    DispatchQueue::main().exec_async(move || if let Err(e) = panel(&pdf, &name) { on_error(e) });
}
fn panel(pdf: &[u8], name: &str) -> Res<()> {
    let mtm = MainThreadMarker::new().ok_or("Printing must start from the main window.")?;
    unsafe {
        let d = PDFDocument::initWithData(PDFDocument::alloc(), &NSData::with_bytes(pdf)).ok_or("macOS couldn't prepare this document for printing.")?;
        let op = d.printOperationForPrintInfo_scalingMode_autoRotate(Some(&NSPrintInfo::sharedPrintInfo()), PDFPrintScalingMode::PageScaleDownToFit, true, mtm).ok_or("macOS couldn't open the print panel.")?;
        op.setJobTitle(Some(&NSString::from_str(name)));
        op.runOperation();
    }
    Ok(())
}
