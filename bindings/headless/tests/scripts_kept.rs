//! A document's scripts are carried, not run or written: a PDF whose document, open action and
//! button hold scripts opens, lists the button's script as not run, takes other edits, refuses a
//! script and a change of the trigger that holds one, and saves and reopens with every script as
//! it was. The commands that ran or edited scripts are gone.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_pdf_kit::PdfDocument;
use lopdf::{Dictionary, Object, StringFormat};
use serde_json::{Value, json};

const FILE: &str = "Scripts.pdf";

fn run(doc: &mut PdfDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn script(js: &str) -> Object {
    let mut d = Dictionary::new();
    d.set("S", Object::Name(b"JavaScript".to_vec()));
    d.set("JS", Object::String(js.as_bytes().to_vec(), StringFormat::Literal));
    Object::Dictionary(d)
}

/// A form made by the kit (a button `go` and a text field `name`), to which another program adds
/// a document script `init`, an open action script and the button's Mouse Up script.
fn with_scripts() -> Vec<u8> {
    let mut doc = PdfDocument::create(FILE, 240, 200).unwrap();
    for (kind, name, y) in [("button", "go", 20), ("text", "name", 60)] {
        run(&mut doc, "form.addField", json!({ "page": 1, "kind": kind, "frame": { "x": 20, "y": y, "width": 120, "height": 22 }, "name": name }));
    }
    let made = doc.save(None).unwrap();
    let mut pdf = lopdf::Document::load_mem(&made).unwrap();
    let init = pdf.add_object(script("function greet() { app.alert('hi'); }"));
    let catalog = pdf.trailer.get(b"Root").unwrap().as_reference().unwrap();
    let mut tree = Dictionary::new();
    tree.set("Names", Object::Array(vec![Object::String(b"init".to_vec(), StringFormat::Literal), Object::Reference(init)]));
    let mut names = Dictionary::new();
    names.set("JavaScript", Object::Dictionary(tree));
    let catalog = pdf.get_dictionary_mut(catalog).unwrap();
    catalog.set("Names", Object::Dictionary(names));
    catalog.set("OpenAction", script("this.print();"));
    let go = pdf
        .objects
        .iter()
        .find(|(_, o)| o.as_dict().is_ok_and(|d| d.get(b"T").ok().and_then(|t| t.as_str().ok()) == Some(&b"go"[..])))
        .map(|(id, _)| *id)
        .unwrap();
    pdf.get_dictionary_mut(go).unwrap().set("A", script("greet();"));
    let mut bytes = Vec::new();
    pdf.save_to(&mut bytes).unwrap();
    bytes
}

/// Every script the file holds, by where it is: the document's by name, the open action, and each
/// field's Mouse Up.
fn scripts(bytes: &[u8]) -> Vec<(String, String)> {
    let pdf = lopdf::Document::load_mem(bytes).unwrap();
    let text = |o: &Object| -> String {
        let o = match o {
            Object::Reference(r) => pdf.get_object(*r).unwrap(),
            o => o,
        };
        let d = o.as_dict().unwrap();
        assert_eq!(d.get(b"S").unwrap().as_name().unwrap(), b"JavaScript");
        String::from_utf8(d.get(b"JS").unwrap().as_str().unwrap().to_vec()).unwrap()
    };
    let resolve = |o: &Object| -> Object {
        match o {
            Object::Reference(r) => pdf.get_object(*r).unwrap().clone(),
            o => o.clone(),
        }
    };
    let mut out = Vec::new();
    let catalog = pdf.catalog().unwrap();
    if let Ok(names) = catalog.get(b"Names") {
        let names = resolve(names);
        let tree = resolve(names.as_dict().unwrap().get(b"JavaScript").unwrap());
        let pairs = resolve(tree.as_dict().unwrap().get(b"Names").unwrap());
        for pair in pairs.as_array().unwrap().chunks(2) {
            let name = String::from_utf8(pair[0].as_str().unwrap().to_vec()).unwrap();
            out.push((format!("document {name}"), text(&pair[1])));
        }
    }
    if let Ok(open) = catalog.get(b"OpenAction") {
        out.push(("open".into(), text(open)));
    }
    for o in pdf.objects.values() {
        if let Ok(d) = o.as_dict()
            && let Ok(t) = d.get(b"T").and_then(Object::as_str)
            && let Ok(a) = d.get(b"A")
        {
            out.push((format!("field {} mouseUp", String::from_utf8_lossy(t)), text(a)));
        }
    }
    out.sort();
    out
}

#[test]
fn a_documents_scripts_are_kept_through_edits_and_saves_and_never_run_or_written() {
    let original = with_scripts();
    let held = scripts(&original);
    assert_eq!(
        held,
        [
            ("document init".to_string(), "function greet() { app.alert('hi'); }".to_string()),
            ("field go mouseUp".to_string(), "greet();".to_string()),
            ("open".to_string(), "this.print();".to_string()),
        ]
    );
    let mut doc = PdfDocument::open(FILE, &original).unwrap();
    // The commands that ran or edited scripts are unknown.
    for (command, params) in [
        ("script.run", json!({ "script": "1" })),
        ("script.list", json!({})),
        ("script.set", json!({ "name": "init", "script": "1" })),
        ("script.enabled", json!({ "enabled": false })),
        ("form.setScript", json!({ "field": "name", "event": "calculate", "script": "1" })),
    ] {
        assert!(doc.execute(command, params).is_err(), "{command} is gone");
    }
    // The button's script is listed, not run; other edits go on around it.
    let not_run = json!([{ "trigger": "mouseUp", "script": "not run" }]);
    assert_eq!(run(&mut doc, "form.listActions", json!({ "field": "go" }))["actions"], not_run);
    run(&mut doc, "form.fill", json!({ "values": { "name": "Ada" } }));
    let set = run(&mut doc, "form.setActions", json!({ "field": "go", "actions": [{ "trigger": "onFocus", "page": 1 }] }));
    assert_eq!(set["actions"], json!([{ "trigger": "mouseUp", "script": "not run" }, { "trigger": "onFocus", "page": 1 }]));
    // A script given, or another action for the trigger that holds one, is refused.
    let given = json!({ "field": "go", "actions": [{ "trigger": "mouseDown", "javascript": "app.alert(1);" }] });
    assert!(doc.execute("form.setActions", given).unwrap_err().to_string().contains("Kition does not write scripts"));
    let replaced = json!({ "field": "go", "actions": [{ "trigger": "mouseUp", "url": "https://example.org" }] });
    assert!(doc.execute("form.setActions", replaced).unwrap_err().to_string().contains("mouseUp holds a script"));
    // Saved and reopened, every script is as it was.
    let saved = doc.save(None).unwrap();
    assert_eq!(scripts(&saved), held);
    let mut reopened = PdfDocument::open(FILE, &saved).unwrap();
    let fields = run(&mut reopened, "form.listFields", json!({}));
    assert!(fields["fields"].as_array().unwrap().iter().any(|f| f["name"] == "name" && f["value"] == "Ada"), "{fields}");
    assert_eq!(run(&mut reopened, "form.listActions", json!({ "field": "go" }))["actions"][0], not_run[0]);
    let again = reopened.save(None).unwrap();
    assert_eq!(scripts(&again), held);
}
