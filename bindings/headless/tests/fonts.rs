//! `kition-pdf` draws with the fonts the kit brings (KHP A39), wherever it runs and with no environment
//! variable naming a font folder: they are files the kit's lock lists, beside the executable or in the
//! machine's folder for all kits, and the executable holds none of them. An agent's Chinese, Japanese
//! and Arabic text is written in the faces its editor writes it in.
//!
//! Case: `regressions/issue-package-fonts`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use kition_kits::tools::{self, CallOptions};
use kition_kits::{KitDefinition, KitManager};
use serde_json::{Value, json};

const PROGRAM: &str = env!("CARGO_BIN_EXE_kition-pdf");

async fn call(kits: &KitManager, tool: &str, input: Value) -> Value {
    let answer = tools::call_as(kits, tool, &input, CallOptions::default(), "agent-fonts").await.unwrap_or_else(|| panic!("{tool} is no tool"));
    answer.map(|output| output.output).unwrap_or_else(|error| panic!("{tool} {input}: {}", error.structured()))
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_writes_chinese_japanese_and_arabic() {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let kit = KitDefinition::from_manifest_text(include_str!("../../../kit.json")).unwrap();
    // A kit's process is started with an empty environment.
    let kits = KitManager::new(Some(root.clone()), vec![(kit, Some(PathBuf::from(PROGRAM)))]);
    call(&kits, "pdf_create", json!({ "path": "notice.pdf" })).await;
    let seen = call(&kits, "pdf_inspect", json!({ "path": "notice.pdf" })).await;
    let answer = seen.to_string();
    let page = answer.split('"').find(|text| text.starts_with("page:")).unwrap_or_else(|| panic!("a page's id in {answer}"));
    let mut steps: Vec<Value> = ["图书馆", "日本語のテキスト", "مرحبا"]
        .iter()
        .enumerate()
        .map(|(at, text)| json!({ "command": "page.addText", "params": { "page": page, "at": [72, 72 + 60 * at], "width": 400, "text": text } }))
        .collect();
    let area = json!({ "x": 72, "y": 400, "width": 200, "height": 40 });
    steps.push(json!({ "command": "comment.add", "params": { "page": page, "kind": "textBox", "frame": area, "body": "中文文本框" } }));
    steps.push(json!({ "command": "file.setHeaderFooter", "params": { "headerCenter": "页眉" } }));
    steps.push(json!({ "command": "file.setWatermark", "params": { "text": "机密" } }));
    steps.push(json!({ "command": "measure.distance", "params": { "page": page, "points": [[72, 500], [400, 500]], "label": "临街" } }));
    call(&kits, "pdf_run", json!({ "path": "notice.pdf", "basis": seen["revision"], "steps": steps })).await;
    kits.shutdown().await;
    let pdf = std::fs::read(root.join("notice.pdf")).unwrap();
    for name in ["/DroidSansFallback-Regular", "/BIZUDPGothic-Regular", "/NotoSansArabic"] {
        assert!(pdf.windows(name.len()).any(|window| window == name.as_bytes()), "no text in {name}");
    }
    // Each of the five Chinese texts has its glyphs: one that came without the font is `?` in Helvetica.
    let chinese = b"/FontName /DroidSansFallback-Regular";
    assert_eq!(pdf.windows(chinese.len()).filter(|window| window == chinese).count(), 5);
}

#[test]
fn the_executable_holds_no_font() {
    let program = std::fs::read(PROGRAM).unwrap();
    let files = kition_resources::RepositoryFiles::of(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
    for path in files.paths() {
        let font = files.read(path).unwrap();
        // A stretch from its middle, where outlines are: no other file has the same.
        let part = &font[font.len() / 2..font.len() / 2 + 64];
        assert!(!program.windows(part.len()).any(|window| window == part), "{path} is compiled in");
    }
}
