use quire_mobile::*;
use serde_json::json;

/// One test on purpose: PDFium belongs to a single thread, as in the app.
#[test]
fn a_session_through_the_bridge() {
    start(&quire::engine::dll_path()).unwrap();
    let pdf = include_bytes!("../../tests/fixtures/sample.pdf");
    assert_eq!(open(b"junk".to_vec(), "").unwrap_err(), "This file isn't a PDF, or it is too damaged to open.");
    let id = open(pdf.to_vec(), "").unwrap();
    let c = |op: &str, a: serde_json::Value| call(id, op, &a, &[]).unwrap_or_else(|e| panic!("{op}: {e}"));
    let i = c("info", json!({}));
    assert_eq!(i["sizes"].as_array().unwrap().len(), 3);
    let mut px = vec![0u8; 200 * 260 * 4];
    render(id, 0, [200, 260], [0, 0, 200, 260], false, &mut px).unwrap();
    assert!(px.chunks(4).any(|p| p[0] < 100) && px.chunks(4).all(|p| p[3] == 255));
    // find a word, long-press it, highlight it, then touch the highlight
    let h = c("search", json!({"page": 0, "q": "Tuesday"}));
    let r = &h[0]["rects"][0];
    let (x, y) = (r[0].as_f64().unwrap() + 5., r[1].as_f64().unwrap() + 5.);
    let s = c("select", json!({"page": 0, "x": x, "y": y, "x2": x, "y2": y, "word": true}));
    assert_eq!(s["text"], "Tuesday");
    let i = c("mark", json!({"page": 0, "kind": "highlight", "from": s["from"], "to": s["to"], "color": "#ffd147"}));
    assert!(i["modified"] == true && i["undo"] == "highlight");
    let t = c("tap", json!({"page": 0, "x": x, "y": y}));
    assert_eq!((t["type"].as_str(), t["kind"].as_str()), (Some("annot"), Some("Highlight")));
    c("annot_delete", json!({"page": 0, "idx": t["idx"]}));
    // edit the paragraph under the finger
    let t = c("tap", json!({"page": 0, "x": x, "y": y}));
    assert_eq!(t["kind"], "text");
    let old = t["text"].as_str().unwrap();
    c("block", json!({"page": 0, "idx": t["idx"], "old": old, "text": old.replace("Tuesday", "Friday")}));
    assert_eq!(c("search", json!({"page": 0, "q": "on Friday and"})).as_array().unwrap().len(), 1);
    c("ink", json!({"page": 1, "strokes": [[[50, 300], [90, 340], [120, 300]]], "color": "#1c5ac8", "width": 3}));
    c("sign", json!({"page": 1, "x": 200, "y": 400, "w": 150, "h": 50, "strokes": [[[0.0, 0.5], [0.5, 0.1], [1.0, 0.9]]], "color": "#122054"}));
    c("sign", json!({"page": 1, "x": 200, "y": 500, "w": 150, "h": 50, "text": "Amira T", "color": "#122054"}));
    c("note", json!({"page": 1, "x": 300, "y": 100, "text": "Check"}));
    c("text", json!({"page": 1, "x": 60, "y": 600, "text": "Typed مرحبا", "size": 18}));
    assert_eq!(c("comments", json!({"page": 1})).as_array().unwrap().len(), 4);
    c("move", json!({"pages": [2], "dest": 0}));
    assert_eq!(c("search", json!({"page": 0, "q": "Appendix"})).as_array().unwrap().len(), 1);
    c("rotate", json!({"pages": [0], "turns": 1}));
    call(id, "insert", &json!({"at": 1}), pdf).unwrap();
    assert_eq!(c("undo", json!({}))["sizes"].as_array().unwrap().len(), 3);
    // redaction, passwords, and getting files out
    let r = c("search", json!({"page": 1, "q": "4417-9920"}))[0]["rects"][0].clone();
    c("redact", json!({"areas": [{"page": 1, "x": r[0], "y": r[1], "w": r[2], "h": r[3]}]}));
    assert!(c("search", json!({"page": 1, "q": "4417"})).as_array().unwrap().is_empty());
    assert!(c("protect", json!({"password": "s3cret"}))["locked"] == true);
    let locked = export(id, "pdf").unwrap();
    assert_eq!(open(locked.clone(), "").unwrap_err(), "password");
    assert!(open(locked, "s3cret").is_ok());
    c("unprotect", json!({}));
    assert!(c("saved", json!({}))["modified"] == false);
    for w in ["docx", "txt", "small", "1-2"] { assert!(export(id, w).unwrap().len() > 100, "{w}"); }
    assert!(call(id, "nonsense", &json!({}), &[]).is_err());
    close(id);
    assert!(call(id, "info", &json!({}), &[]).is_err());
}
