//! The fonts installed where the host runs reach a PDF (engine contract E9b): through a host that
//! lends them (`KitManager::with_fonts`), an agent's `page.addText` writes Chinese in the font it
//! names, by its Chinese name and out of a collection, in the first call.
//!
//! Case: `regressions/issue-host-fonts`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;

use kition_fontbook::testing::{TestFont, collection};
use kition_kit::fonts::{FontFamilyEntry, FontUse};
use kition_kit_host::fonts::{FontFace, FontSource};
use kition_kits::tools::{self, CallOptions};
use kition_kits::{KitDefinition, KitManager};
use serde_json::{Value, json};

const TITLE: &str = "中文标题 Q1";

/// "Test Song", installed under its Chinese name too, the second face of a collection; and "Gone
/// Hei", whose file is not there any more.
struct Installed(PathBuf);

impl FontSource for Installed {
    fn families(&self) -> Vec<FontFamilyEntry> {
        let entry = |name: &str, local: &str| FontFamilyEntry { font_family: name.into(), local_names: vec![local.into()] };
        vec![entry("Test Song", "测试宋体"), entry("Gone Hei", "失踪黑体")]
    }

    fn faces(&self, wanted: &FontUse) -> Vec<FontFace> {
        let face = |file: &str, family: &str, index: u32| FontFace {
            path: self.0.join(file),
            font_family: family.into(),
            weight: 400,
            italic: false,
            index,
        };
        match wanted.font_family.as_str() {
            "Test Song" | "测试宋体" => vec![face("song.ttc", "Test Song", 1)],
            "Gone Hei" => vec![face("gone.ttf", "Gone Hei", 0)],
            _ => Vec::new(),
        }
    }
}

async fn call(kits: &KitManager, tool: &str, input: Value) -> Result<Value, String> {
    tools::call_as(kits, tool, &input, CallOptions::default(), "author").await.unwrap().map(|answer| answer.output).map_err(|error| error.message)
}

/// Adds the title to the document's first page in `family`.
async fn add_title(kits: &KitManager, family: &str) -> Result<Value, String> {
    let seen = call(kits, "pdf_inspect", json!({ "path": "notice.pdf" })).await?;
    let answer = seen.to_string();
    let page = answer.split('"').find(|text| text.starts_with("page:")).unwrap_or_else(|| panic!("a page's id in {answer}"));
    let step = json!({ "command": "page.addText", "params": { "page": page, "at": [72, 72], "width": 400, "text": TITLE, "fontFamily": family } });
    call(kits, "pdf_run", json!({ "path": "notice.pdf", "basis": seen["revision"], "steps": [step] })).await
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_writes_chinese_in_a_font_the_host_lends() {
    let folder = tempfile::tempdir().unwrap();
    let (workspace, installed) = (folder.path().join("work"), folder.path().join("fonts"));
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::create_dir_all(&installed).unwrap();
    std::fs::write(
        installed.join("song.ttc"),
        collection(&[TestFont::new("Test Hei").chars(TITLE), TestFont::new("Test Song").named("测试宋体").chars(TITLE).advance(1000)]),
    )
    .unwrap();
    let kits = || {
        let kit = KitDefinition::from_manifest_text(include_str!("../../../kit.json")).unwrap();
        KitManager::new(Some(workspace.clone()), vec![(kit, Some(PathBuf::from(env!("CARGO_BIN_EXE_kition-pdf"))))])
    };

    // A host that lends no fonts: the family is unknown, and nothing is written.
    let alone = kits();
    call(&alone, "pdf_create", json!({ "path": "notice.pdf" })).await.unwrap();
    let refused = add_title(&alone, "测试宋体").await.unwrap_err();
    assert!(refused.contains("unknown font family"), "{refused}");
    drop(alone);

    let lending = kits().with_fonts(Arc::new(Installed(installed)));
    let ran = add_title(&lending, "测试宋体").await.unwrap();
    assert_eq!(ran["saved"], true, "{ran}");
    let pdf = std::fs::read(workspace.join("notice.pdf")).unwrap();
    let holds = |name: &str| pdf.windows(name.len()).any(|window| window == name.as_bytes());
    assert!(holds("/TestSong-Regular") && !holds("/TestHei"), "the page names the font lent");
    let check = call(&lending, "pdf_check", json!({ "path": "notice.pdf" })).await.unwrap();
    assert!(!check.to_string().contains("font"), "nothing is wrong with its fonts: {check}");
    let text = call(&lending, "pdf_inspect", json!({ "path": "notice.pdf" })).await.unwrap();
    assert!(text.to_string().contains(TITLE), "the text reads back: {text}");

    let gone = add_title(&lending, "Gone Hei").await.unwrap_err();
    assert!(gone.contains("is installed but could not be read"), "{gone}");
}
