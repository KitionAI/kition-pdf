//! Every command says what it does and every read command an agent is offered says what it answers
//! (kition_kit::testing::check_commands, KHP A1).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::path::Path;

use kition_kit::KitDocument;
use kition_pdf_kit::PdfDocument;

fn basic() -> PdfDocument {
    let path = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../conformance/basic.pdf"));
    PdfDocument::open("basic.pdf", &std::fs::read(path).unwrap()).unwrap()
}

/// Runs a read command on `basic.pdf` with its sample parameters (`command_samples.json`, `{}` when
/// it has none), after the sample's setup steps.
fn sample(id: &str) -> Result<serde_json::Value, String> {
    let samples: serde_json::Value = serde_json::from_str(include_str!("command_samples.json")).unwrap();
    let tmp = std::env::temp_dir().join(format!("kition-pdf-samples-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let fill = |value: &serde_json::Value| -> serde_json::Value {
        serde_json::from_str(&value.to_string().replace("$tmp", &tmp.to_string_lossy())).unwrap()
    };
    let mut doc = basic();
    let entry = &samples[id];
    if let Some(reason) = entry["skip"].as_str() {
        return Err(format!("skip: {reason}"));
    }
    for step in entry["setup"].as_array().into_iter().flatten() {
        doc.execute(step[0].as_str().unwrap(), fill(&step[1]))?;
    }
    doc.execute(id, entry.get("params").map_or(serde_json::json!({}), fill))
}

/// What each read command answers matches the output schema it declares (KHP A1).
#[test]
fn every_read_command_answers_what_its_output_schema_says() {
    let mut failures = Vec::new();
    for command in basic().commands().into_iter().filter(|c| c.schema.is_some() && !c.mutates) {
        let Some(schema) = command.output_schema else { continue };
        if let Err(error) = kition_kit::schema::validate_output(&schema) {
            failures.push(format!("{}: {error}", command.id));
            continue;
        }
        match sample(&command.id) {
            Ok(value) => {
                let wrapped = serde_json::json!({ "answer": schema });
                let params = serde_json::Map::from_iter([("answer".to_owned(), value)]);
                if let Err(error) = kition_kit::schema::check_params(&wrapped, &params) {
                    failures.push(format!("{}: {error}", command.id));
                }
            }
            Err(error) if error.starts_with("skip: ") => {}
            Err(error) => failures.push(format!("{}: the sample call failed: {error}", command.id)),
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn every_command_is_described_and_every_read_command_declares_its_output() {
    if let Err(problems) = kition_kit::testing::check_commands(&basic().commands(), kition_pdf_kit::NO_OUTPUT) {
        panic!("{} problems:\n{}", problems.len(), problems.join("\n"));
    }
}

/// Text recognition needs models the packages do not hold: without them no menu offers it, and
/// with them (a source build that fetched them) it is under Tools.
#[test]
fn text_recognition_is_in_a_menu_only_where_it_works() {
    let mut doc = basic();
    let available = doc.execute("ocr.status", serde_json::json!({})).unwrap()["available"].as_bool().unwrap();
    let recognition: Vec<_> = doc.commands().into_iter().filter(|command| command.id.starts_with("ocr.")).collect();
    assert_eq!(recognition.len(), 2, "ocr.recognize and ocr.status");
    assert!(recognition.iter().all(|command| command.menu.is_some() == available), "{recognition:?}");
}

/// The kinds of field `form.addField` names to an agent are those it takes.
#[test]
fn the_field_kinds_an_agent_reads_are_the_ones_it_may_give() {
    let commands = basic().agent_commands();
    let add = commands.iter().find(|command| command.id == "form.addField").unwrap();
    let kinds = add.schema.as_ref().unwrap()["kind"]["enum"].as_array().unwrap().clone();
    let (_, text) = add.description.split_once("kind: ").unwrap();
    let (named, _) = text.split_once(';').unwrap();
    assert_eq!(named.split(", ").map(|kind| serde_json::json!(kind)).collect::<Vec<_>>(), kinds, "{}", add.description);
}

/// `KITION_DUMP_COMMANDS=<file>`: writes the command list and what each read command answers on
/// `basic.pdf` with no parameters, for writing descriptions and output schemas.
#[test]
fn dump_commands() {
    let Ok(out) = std::env::var("KITION_DUMP_COMMANDS") else { return };
    let doc = basic();
    let mut list = Vec::new();
    for command in doc.commands() {
        let mut entry = serde_json::to_value(&command).unwrap();
        if command.schema.is_some() && !command.mutates {
            entry["sample"] = match sample(&command.id) {
                Ok(value) => value,
                Err(error) => serde_json::json!({ "error": error }),
            };
        }
        list.push(entry);
    }
    std::fs::write(out, serde_json::to_string_pretty(&list).unwrap()).unwrap();
}
