//! Shared command/inspection/preview entry points, using the existing confined tool path.
use serde_json::{Value, json};

use crate::{Args, Automation, Content, Result, ToolError, encode_png, failed, info, tools};
use base64::Engine as _;
use kition_pdf_engine::{Document, Edit};
use kition_pdf_render::{RenderRequest, RequestKind};

/// The metadata `file.properties` reads and sets: its key there and the document information
/// dictionary's.
const METADATA: &[(&str, &str)] = &[("title", "Title"), ("author", "Author"), ("subject", "Subject"), ("keywords", "Keywords")];

/// The most steps one `command_batch` or `edit.batch` runs.
pub(crate) const MAX_BATCH_STEPS: usize = 1000;

/// Works out a step's parameters when its turn comes ([`Automation::call_batch`]): the batch's
/// automation as the steps before left it, the step's place (from 0) and the parameters it was
/// checked with.
pub type StepParams<'a> = dyn FnMut(&mut Automation, usize, Value) -> std::result::Result<Value, String> + 'a;

/// Tools that cannot be a step of `edit.batch`: the history's own, batches, and tools that open,
/// list, close or save documents.
const BATCH_REFUSED: &[&str] = &[
    "edit.batch",
    "edit_undo",
    "edit_redo",
    "command_run",
    "command_batch",
    "command_list",
    "doc_open",
    "doc_list",
    "doc_close",
    "doc_save",
    "doc_open_revision",
];

/// Adds `warnings` to those an answer has.
pub(crate) fn warn(content: &mut Vec<Content>, warnings: Vec<String>) {
    if warnings.is_empty() {
        return;
    }
    if let Some(object) = content.iter_mut().find_map(|c| match c {
        Content::Json(v) => v.as_object_mut(),
        _ => None,
    }) {
        let mut all = match object.remove("warnings") {
            Some(Value::Array(old)) => old,
            Some(old) => vec![old],
            None => Vec::new(),
        };
        all.extend(warnings.into_iter().map(Value::String));
        object.insert("warnings".into(), Value::Array(all));
    } else {
        content.push(Content::Json(json!({"warnings":warnings})));
    }
}

impl Automation {
    pub(crate) fn command_run(&mut self, args: &Args) -> Result<Vec<Content>> {
        let id = args.str("id")?;
        let tool = tools::tool_for_command(id).ok_or_else(|| failed(format!("command {id:?} has no headless tool; see command_list")))?;
        let def = tools::find(tool).ok_or_else(|| failed("command tool is unavailable"))?;
        let mut params = match args.get("params") {
            None | Some(Value::Null) => serde_json::Map::new(),
            Some(Value::Object(params)) => params.clone(),
            Some(_) => return Err(ToolError::InvalidArgs("params must be an object".into())),
        };
        let props = def.input_schema.get("properties").and_then(Value::as_object).ok_or_else(|| failed("tool has no parameter schema"))?;
        let accepted = props.keys().map(String::as_str).collect::<Vec<_>>().join(", ");
        let mut warnings = Vec::new();
        params.retain(|key, _| {
            if props.contains_key(key) {
                return true;
            }
            warnings.push(format!("unknown param {key:?} for {id} (accepted: {accepted})"));
            false
        });
        // This preserves the task tool's validation, atomic writes and root confinement.
        let mut content = self.call(tool, &Value::Object(params))?;
        warn(&mut content, warnings);
        Ok(content)
    }

    /// `edit.batch`: runs `steps` (each a command and its parameters) on one document as one undo
    /// step named `label`, all or nothing: a step that fails takes back every step before it and
    /// leaves no undo step. Each step runs as its own tool does (its checks, its confinement); a
    /// step names no other document, and undo, redo, batches and file handling are refused.
    ///
    /// Each step's parameters are `params_of`'s, asked just before it runs: a page number or a
    /// place told from an id before the batch began may be another thing's by then.
    pub(crate) fn edit_batch(&mut self, args: &Args, params_of: &mut StepParams<'_>) -> Result<Value> {
        let doc = self.doc(args)?.id;
        let steps = args.get("steps").and_then(Value::as_array).ok_or_else(|| ToolError::InvalidArgs("steps must be an array".into()))?;
        if steps.is_empty() || steps.len() > MAX_BATCH_STEPS {
            return Err(ToolError::InvalidArgs(format!("a batch has 1 to {MAX_BATCH_STEPS} steps ({} given)", steps.len())));
        }
        let label = args.opt_str("label")?.map(str::trim).filter(|label| !label.is_empty());
        // Check every step before applying any edit.
        let mut calls = Vec::with_capacity(steps.len());
        for (index, step) in steps.iter().enumerate() {
            let a = Args(step);
            let command = step
                .get("command")
                .and_then(Value::as_str)
                .ok_or_else(|| ToolError::InvalidArgs(format!("step {}: command must be a string", index + 1)))?;
            let tool = tools::find(command).map(|def| def.name).or_else(|| tools::tool_for_command(command));
            let tool = tool.ok_or_else(|| ToolError::InvalidArgs(format!("step {}: unknown command {command:?}", index + 1)))?;
            if BATCH_REFUSED.contains(&tool) {
                return Err(ToolError::InvalidArgs(format!(
                    "step {}: {command} cannot be a step of a batch (undo, redo, batches and files are not)",
                    index + 1
                )));
            }
            let params = match a.get("params") {
                None | Some(Value::Null) => serde_json::Map::new(),
                Some(Value::Object(params)) => params.clone(),
                Some(_) => return Err(ToolError::InvalidArgs(format!("step {}: params must be an object", index + 1))),
            };
            if params.get("doc").is_some_and(|other| other.as_u64() != Some(doc.0)) {
                return Err(ToolError::InvalidArgs(format!("step {}: every step runs on the batch's document", index + 1)));
            }
            calls.push((command, tool, Value::Object(params)));
        }
        let start = self.session.begin_step(doc).map_err(failed)?;
        let mut results = Vec::with_capacity(calls.len());
        for (index, (command, tool, params)) in calls.into_iter().enumerate() {
            let ran = params_of(self, index, params).map_err(failed).and_then(|mut params| {
                if let Some(params) = params.as_object_mut() {
                    params.insert("doc".into(), json!(doc.0));
                }
                self.call(tool, &params)
            });
            match ran {
                Ok(content) => results.push(content.into_iter().find_map(|c| match c {
                    Content::Json(v) => Some(v),
                    _ => None,
                })),
                Err(error) => {
                    self.session.abandon_step(start).map_err(failed)?;
                    return Err(failed(format!("step {} ({command}) failed, so the batch changed nothing: {error}", index + 1)));
                }
            }
        }
        self.session.end_step(&start, label).map_err(failed)?;
        let document = self.doc(args)?;
        Ok(json!({ "steps": results, "document": crate::summary(document) }))
    }

    pub(crate) fn command_batch(&mut self, args: &Args) -> Result<Value> {
        let steps = args.get("steps").and_then(Value::as_array).ok_or_else(|| ToolError::InvalidArgs("steps must be an array".into()))?;
        if steps.len() > MAX_BATCH_STEPS {
            return Err(ToolError::InvalidArgs(format!("a batch has at most {MAX_BATCH_STEPS} steps ({} given); split it", steps.len())));
        }
        // Check every envelope before applying any edit.
        for step in steps {
            let a = Args(step);
            a.str("id")?;
            if a.get("params").is_some_and(|p| !p.is_object() && !p.is_null()) {
                return Err(ToolError::InvalidArgs("step params must be an object".into()));
            }
        }
        let stop = args.opt_bool("stopOnError")?.unwrap_or(true);
        let (mut completed, mut failed, mut results) = (0usize, 0usize, Vec::new());
        for step in steps {
            match self.command_run(&Args(step)) {
                Ok(content) => {
                    completed += 1;
                    let result = content.into_iter().find_map(|c| match c {
                        Content::Json(v) => Some(v),
                        _ => None,
                    });
                    results.push(json!({"ok":true,"result":result}));
                }
                Err(e) => {
                    failed += 1;
                    results.push(json!({"ok":false,"error":e.to_string()}));
                    if stop {
                        break;
                    }
                }
            }
        }
        Ok(json!({"completed":completed,"failed":failed,"results":results}))
    }

    /// `file.properties`: the document's facts and metadata with everything `file.inspect` tells of
    /// it; with `set`, first changes the metadata it names as one undo step.
    pub(crate) fn file_properties(&mut self, args: &Args) -> Result<Value> {
        let doc = self.doc(args)?;
        if let Some(set) = args.get("set") {
            let set = set.as_object().ok_or_else(|| ToolError::InvalidArgs("set must be an object of metadata strings".into()))?;
            let current = metadata(doc);
            let mut edits = Vec::new();
            for (key, value) in set {
                let Some((_, entry)) = METADATA.iter().find(|(name, _)| name == key) else {
                    return Err(ToolError::InvalidArgs(format!(
                        "file.properties: set has no metadata {key:?}; a person may change title, author, subject and keywords"
                    )));
                };
                let value = value.as_str().ok_or_else(|| ToolError::InvalidArgs(format!("file.properties: set.{key} must be a string")))?;
                if current[key.as_str()].as_str() != Some(value) {
                    edits.push(Edit::SetInfo { key: (*entry).into(), value: value.into() });
                }
            }
            match edits.len() {
                0 => {}
                1 => {
                    self.apply(args, edits.remove(0))?;
                }
                _ => {
                    self.apply(args, Edit::Batch { label: "Change document properties".into(), edits })?;
                }
            }
        }
        let doc = self.doc(args)?;
        let mut out = info(doc);
        out["facts"] = facts(doc);
        out["metadata"] = metadata(doc);
        Ok(out)
    }

    /// `file.print`: the PDF to print as the host's print dialog takes it, in base64: the working
    /// file with every edit as Save writes it, or with `pages` (a list of page numbers, as every
    /// command takes pages) only those pages, in that order. The document is not saved and does not
    /// change.
    pub(crate) fn file_print(&self, args: &Args) -> Result<Value> {
        let id = self.doc(args)?.id;
        let bytes = match args.opt_ints("pages")? {
            None => self.session.save_bytes(id).map_err(failed)?,
            Some(_) => {
                let pages = self.pages(args, "pages")?;
                self.session.extract(id, &pages).map_err(failed)?
            }
        };
        Ok(json!({ "data": base64::engine::general_purpose::STANDARD.encode(bytes.as_slice()), "extension": "pdf" }))
    }

    pub(crate) fn doc_inspect(&self, args: &Args) -> Result<Value> {
        if args.opt_int("doc")?.is_some() {
            return Ok(info(self.doc(args)?));
        }
        Ok(json!({"documents":self.session.docs().iter().map(info).collect::<Vec<_>>()}))
    }

    pub(crate) fn render_preview(&mut self, args: &Args) -> Result<Content> {
        let id = if args.opt_int("doc")?.is_some() {
            self.doc(args)?.id
        } else {
            match self.session.docs() {
                [doc] => doc.id,
                _ => return Err(failed("give doc from doc_list (a single open document is selected automatically)")),
            }
        };
        let page = args.opt_int("page")?.unwrap_or(1);
        let max = args.opt_int("maxSize")?.unwrap_or(1024);
        if !(1..=4096).contains(&max) {
            return Err(ToolError::InvalidArgs("maxSize must be between 1 and 4096".into()));
        }
        let page = usize::try_from(page).ok().and_then(|p| p.checked_sub(1)).ok_or_else(|| failed("page must be at least 1"))?;
        let doc = self.session.get(id).ok_or_else(|| failed("no such document"))?;
        let size = doc.info.pages.get(page).ok_or_else(|| failed("page is out of range"))?;
        let side = size.width.max(size.height);
        if !side.is_finite() || side <= 0.0 {
            return Err(failed("page has invalid dimensions"));
        }
        let scale = (max as f32 / side).min(1.0);
        let out = self.renderer(id)?.render(RenderRequest { page, kind: RequestKind::Pixels, tile: None, scale, tag: 0 });
        if let Some(error) = out.error {
            return Err(failed(error));
        }
        let data = encode_png(out.width, out.height, &out.rgba)?;
        Ok(Content::Png { data, width: out.width, height: out.height })
    }
}

/// The metadata a person may change (`file.properties`), empty strings when absent.
fn metadata(doc: &Document) -> Value {
    let i = &doc.info;
    let text = |value: &Option<String>| value.clone().unwrap_or_default();
    json!({ "title": text(&i.title), "author": text(&i.author), "subject": text(&i.subject), "keywords": text(&i.keywords) })
}

/// The document's facts for a person (`file.properties`), each `{ label, value }`: the file, its
/// first page's size, whether it is tagged and secured, what made it, and what it holds.
fn facts(doc: &Document) -> Value {
    let i = &doc.info;
    let mut facts = vec![("File size", file_size(i.file_size)), ("PDF version", i.pdf_version.clone()), ("Pages", i.pages.len().to_string())];
    if let Some(page) = i.pages.first() {
        let mm = |points: f32| f64::from(points) * 25.4 / 72.0;
        facts.push((
            "Page size",
            format!(
                "{} × {} pt ({} × {} mm)",
                number(f64::from(page.width)),
                number(f64::from(page.height)),
                number(mm(page.width)),
                number(mm(page.height))
            ),
        ));
    }
    facts.push(("Tagged", if i.tagged { "Yes" } else { "No" }.into()));
    facts.push(("Security", if i.encrypted { "Encrypted" } else { "None" }.into()));
    for (label, value) in [("Producer", &i.producer), ("Creator", &i.creator)] {
        if let Some(value) = value.as_deref().map(str::trim).filter(|value| !value.is_empty()) {
            facts.push((label, value.to_owned()));
        }
    }
    let comments = i.annotations.iter().filter(|a| !matches!(a.subtype.as_str(), "Link" | "Widget" | "Popup") && a.in_reply_to.is_none()).count();
    fn bookmarks(items: &[kition_pdf_render::OutlineItem]) -> usize {
        items.iter().map(|item| 1 + bookmarks(&item.children)).sum()
    }
    let held = [
        ("Comments", comments),
        ("Form fields", i.fields.len()),
        ("Links", i.links.len()),
        ("Bookmarks", bookmarks(&i.outline)),
        ("Layers", i.layers.len()),
        ("Attachments", i.attachments.len()),
        ("Fonts", i.fonts.len()),
    ];
    for (label, n) in held.into_iter().filter(|(_, n)| *n > 0) {
        let more = if label == "Bookmarks" && i.outline_more { "+" } else { "" };
        facts.push((label, format!("{n}{more}")));
    }
    if i.has_javascript {
        facts.push(("JavaScript", "Yes".into()));
    }
    if let Some(xfa) = i.xfa {
        facts.push((
            "XFA form",
            match xfa {
                kition_pdf_render::Xfa::Static => "Static",
                kition_pdf_render::Xfa::Dynamic => "Dynamic",
            }
            .into(),
        ));
    }
    Value::Array(facts.into_iter().map(|(label, value)| json!({ "label": label, "value": value })).collect())
}

/// A size in bytes as a person reads it: "812 bytes", "48.2 KB (49,357 bytes)".
fn file_size(bytes: usize) -> String {
    let grouped = {
        let digits = bytes.to_string();
        let mut out = String::new();
        for (n, c) in digits.chars().enumerate() {
            if n > 0 && (digits.len() - n).is_multiple_of(3) {
                out.push(',');
            }
            out.push(c);
        }
        out
    };
    let size = bytes as f64;
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{:.1} KB ({grouped} bytes)", size / 1024.0),
        _ => format!("{:.1} MB ({grouped} bytes)", size / 1_048_576.0),
    }
}

/// A length with at most one decimal, without a trailing ".0".
fn number(value: f64) -> String {
    let text = format!("{:.1}", value);
    text.strip_suffix(".0").map_or(text.clone(), str::to_owned)
}
