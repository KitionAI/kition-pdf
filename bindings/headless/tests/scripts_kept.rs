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

/// `/AA` of the field named `name`: its calculate and format scripts.
fn field_aa(pdf: &lopdf::Document, name: &str) -> Option<Dictionary> {
    let field = pdf.objects.values().find(|o| o.as_dict().is_ok_and(|d| d.get(b"T").ok().and_then(|t| t.as_str().ok()) == Some(name.as_bytes())))?;
    let aa = field.as_dict().ok()?.get(b"AA").ok()?;
    match aa {
        Object::Reference(r) => pdf.get_dictionary(*r).ok().cloned(),
        o => o.as_dict().ok().cloned(),
    }
}

/// The source of each script in `aa`, by event key.
fn aa_scripts(pdf: &lopdf::Document, aa: &Dictionary) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = aa
        .iter()
        .map(|(key, action)| {
            let action = match action {
                Object::Reference(r) => pdf.get_object(*r).unwrap(),
                o => o,
            };
            let js = action.as_dict().unwrap().get(b"JS").unwrap().as_str().unwrap().to_vec();
            (String::from_utf8_lossy(key).into_owned(), String::from_utf8(js).unwrap())
        })
        .collect();
    out.sort();
    out
}

/// No script a field holds is run: a calculate script that writes to another field and calls out
/// does nothing, while the standard sum and number format the file holds as built-in calls are
/// performed by the kit itself. Every script is intact after a fill, a save and a reopen, and the
/// check says once that the document holds scripts Kition does not run.
#[test]
fn field_scripts_never_run_and_standard_rules_are_performed_natively() {
    const HOSTILE: &str = "getField(\"sink\").value = \"written\"; app.launchURL(\"https://example.com/\"); event.value = 99;";
    let mut doc = PdfDocument::create(FILE, 240, 300).unwrap();
    for (name, y) in [("a", 20), ("b", 60), ("total", 100), ("other", 140), ("sink", 180)] {
        run(&mut doc, "form.addField", json!({ "page": 1, "kind": "text", "frame": { "x": 20, "y": y, "width": 120, "height": 22 }, "name": name }));
    }
    let made = doc.save(None).unwrap();
    let mut pdf = lopdf::Document::load_mem(&made).unwrap();
    let field = |pdf: &lopdf::Document, name: &str| {
        pdf.objects
            .iter()
            .find(|(_, o)| o.as_dict().is_ok_and(|d| d.get(b"T").ok().and_then(|t| t.as_str().ok()) == Some(name.as_bytes())))
            .map(|(id, _)| *id)
            .unwrap()
    };
    let (total, other) = (field(&pdf, "total"), field(&pdf, "other"));
    let mut aa = Dictionary::new();
    aa.set("C", script("AFSimple_Calculate(\"SUM\", new Array (\"a\", \"b\"));"));
    aa.set("F", script("AFNumber_Format(2, 0, 0, 0, \"$\", true);"));
    pdf.get_dictionary_mut(total).unwrap().set("AA", Object::Dictionary(aa));
    let mut aa = Dictionary::new();
    aa.set("C", script(HOSTILE));
    pdf.get_dictionary_mut(other).unwrap().set("AA", Object::Dictionary(aa));
    let mut original = Vec::new();
    pdf.save_to(&mut original).unwrap();
    let held = |bytes: &[u8]| {
        let pdf = lopdf::Document::load_mem(bytes).unwrap();
        (aa_scripts(&pdf, &field_aa(&pdf, "total").unwrap()), aa_scripts(&pdf, &field_aa(&pdf, "other").unwrap()))
    };
    let scripts_before = held(&original);
    assert_eq!(scripts_before.1, [("C".to_string(), HOSTILE.to_string())]);

    let mut doc = PdfDocument::open(FILE, &original).unwrap();
    let once = |doc: &PdfDocument| doc.check().iter().filter(|d| d.code == "pdf.scripts-not-run").count();
    assert_eq!(once(&doc), 1, "{:?}", doc.check());
    run(&mut doc, "form.fill", json!({ "values": { "a": "12", "b": "30" } }));
    let fields = run(&mut doc, "form.listFields", json!({}));
    let get = |name: &str| fields["fields"].as_array().unwrap().iter().find(|f| f["name"] == name).cloned().unwrap();
    assert_eq!(get("total")["value"], json!(42.0), "a number field reads its value as a number: {fields}");
    assert_eq!(get("total")["display"], "$42.00", "{fields}");
    assert!(get("other")["value"].is_null(), "the calculate script did not run: {fields}");
    assert!(get("sink")["value"].is_null(), "nothing wrote to sink: {fields}");
    assert_eq!(get("other")["unsupportedScripts"], json!(["calculate"]), "{fields}");

    let saved = doc.save(None).unwrap();
    assert_eq!(held(&saved), scripts_before);
    let mut reopened = PdfDocument::open(FILE, &saved).unwrap();
    assert_eq!(once(&reopened), 1);
    let fields = run(&mut reopened, "form.listFields", json!({}));
    let get = |name: &str| fields["fields"].as_array().unwrap().iter().find(|f| f["name"] == name).cloned().unwrap();
    assert_eq!((get("total")["value"].clone(), get("sink")["value"].clone()), (json!(42.0), Value::Null));
    assert_eq!(held(&reopened.save(None).unwrap()), scripts_before);
}

/// A form whose only scripts are the standard rules the kit performs itself is not reported as
/// holding scripts that do not run, whether its actions are written in the field or as objects of
/// their own; one more script, or a rule with another action after it, is.
#[test]
fn a_form_with_standard_rules_alone_holds_no_script_that_is_not_run() {
    const SUM: &str = "AFSimple_Calculate(\"SUM\", new Array (\"a\", \"b\"));";
    let made = {
        let mut doc = PdfDocument::create(FILE, 240, 300).unwrap();
        for (name, y) in [("a", 20), ("b", 60), ("total", 100)] {
            run(
                &mut doc,
                "form.addField",
                json!({ "page": 1, "kind": "text", "frame": { "x": 20, "y": y, "width": 120, "height": 22 }, "name": name }),
            );
        }
        doc.save(None).unwrap()
    };
    let form = |own_objects: bool, change: &dyn Fn(&mut Dictionary)| {
        let mut pdf = lopdf::Document::load_mem(&made).unwrap();
        let total = pdf
            .objects
            .iter()
            .find(|(_, o)| o.as_dict().is_ok_and(|d| d.get(b"T").ok().and_then(|t| t.as_str().ok()) == Some(&b"total"[..])))
            .map(|(id, _)| *id)
            .unwrap();
        let mut aa = Dictionary::new();
        aa.set("C", script(SUM));
        aa.set("F", script("AFNumber_Format(2, 0, 0, 0, \"$\", true);"));
        aa.set("K", script("AFNumber_Keystroke(2, 0, 0, 0, \"$\", true);"));
        aa.set("V", script("AFRange_Validate(true, 0, true, 100);"));
        change(&mut aa);
        let aa = if own_objects {
            let mut apart = Dictionary::new();
            for (key, action) in aa.iter() {
                apart.set(key.clone(), Object::Reference(pdf.add_object(action.clone())));
            }
            Object::Reference(pdf.add_object(Object::Dictionary(apart)))
        } else {
            Object::Dictionary(aa)
        };
        pdf.get_dictionary_mut(total).unwrap().set("AA", aa);
        let mut bytes = Vec::new();
        pdf.save_to(&mut bytes).unwrap();
        PdfDocument::open(FILE, &bytes).unwrap()
    };
    let reported = |doc: &PdfDocument| doc.check().iter().filter(|d| d.code == "pdf.scripts-not-run").count();
    for own_objects in [false, true] {
        let mut doc = form(own_objects, &|_| {});
        assert_eq!(reported(&doc), 0, "{:?}", doc.check());
        run(&mut doc, "form.fill", json!({ "values": { "a": "12", "b": "30" } }));
        let fields = run(&mut doc, "form.listFields", json!({}));
        let total = fields["fields"].as_array().unwrap().iter().find(|f| f["name"] == "total").cloned().unwrap();
        assert_eq!(total["display"], "$42.00", "the kit performs the rules: {fields}");
        let other = form(own_objects, &|aa| aa.set("V", script("event.rc = event.value > 3;")));
        assert_eq!(reported(&other), 1, "a check of its own");
        let lone = form(own_objects, &|aa| {
            aa.remove(b"F");
        });
        assert_eq!(reported(&lone), 1, "a keystroke check without the format it goes with is not performed");
        let followed = form(own_objects, &|aa| {
            let mut sum = script(SUM);
            sum.as_dict_mut().unwrap().set("Next", script("app.alert(1);"));
            aa.set("C", sum);
        });
        assert_eq!(reported(&followed), 1, "an action after the sum");
    }
}
