//! Accessibility tools: the full check, the accessibility report, and the automatic fixes.

use kition_pdf_engine::DocId;
use kition_pdf_engine::a11y::{Category, Options, Report, Rule, Status};
use serde_json::{Value, json};

use crate::{Args, Automation, Result, ToolError, child, failed, unused, warned, write_atomic};

fn status_id(s: Status) -> &'static str {
    match s {
        Status::Passed => "passed",
        Status::Failed => "failed",
        Status::Manual => "manual",
        Status::Skipped => "skipped",
    }
}

fn category_id(c: Category) -> &'static str {
    match c {
        Category::Document => "document",
        Category::PageContent => "pageContent",
        Category::Forms => "forms",
        Category::AlternateText => "alternateText",
        Category::Tables => "tables",
        Category::Lists => "lists",
        Category::Headings => "headings",
    }
}

pub(crate) fn report_json(r: &Report) -> Value {
    let results: Vec<Value> = r
        .results
        .iter()
        .map(|x| {
            let findings: Vec<Value> = x.findings.iter().map(|f| json!({ "page": f.page.map(|p| p + 1), "message": f.message })).collect();
            json!({ "rule": x.rule.id(), "name": x.rule.name(), "category": category_id(x.rule.category()), "status": status_id(x.status), "findings": findings })
        })
        .collect();
    json!({
        "passed": r.count(Status::Passed),
        "failed": r.count(Status::Failed),
        "manual": r.count(Status::Manual),
        "skipped": r.count(Status::Skipped),
        "results": results,
    })
}

impl Automation {
    fn a11y_options(&self, a: &Args) -> Result<Options> {
        let mut o = Options::default();
        if a.opt_bool("all")?.unwrap_or(false) {
            o.rules = Rule::ALL.into_iter().collect();
        }
        if a.get("rules").is_some() {
            o.rules = a
                .strs("rules")?
                .iter()
                .map(|id| Rule::from_id(id).ok_or_else(|| ToolError::InvalidArgs(format!("unknown rule {id:?}"))))
                .collect::<Result<_>>()?;
        }
        if a.get("categories").is_some() {
            let cats: Vec<&str> = a.strs("categories")?;
            for c in &cats {
                if !Category::ALL.iter().any(|k| category_id(*k) == *c) {
                    return Err(ToolError::InvalidArgs(format!("unknown category {c:?}")));
                }
            }
            o.rules.retain(|r| cats.contains(&category_id(r.category())));
        }
        if a.opt_ints("pages")?.is_some() {
            o.pages = Some(self.pages(a, "pages")?);
        }
        Ok(o)
    }

    pub(crate) fn a11y_check(&self, a: &Args) -> Result<Value> {
        let o = self.a11y_options(a)?;
        let r = self.read_doc(a)?.accessibility_check(&o).ok_or_else(|| failed("the document can't be read for checking"))?;
        Ok(report_json(&r))
    }

    pub(crate) fn a11y_report(&self, a: &Args) -> Result<Value> {
        let o = self.a11y_options(a)?;
        let doc = self.read_doc(a)?;
        let r = doc.accessibility_check(&o).ok_or_else(|| failed("the document can't be read for checking"))?;
        let path = self.resolve(a.str("path")?, true)?;
        let (y, m, d) = self.session.today();
        let html = kition_pdf_engine::a11y::report_html(&r, &doc.name, &format!("{y}-{m:02}-{d:02}"));
        write_atomic(&path, html.as_bytes())?;
        let mut out = report_json(&r);
        out["path"] = json!(path.to_string_lossy());
        Ok(out)
    }

    pub(crate) fn a11y_fix(&mut self, a: &Args) -> Result<Value> {
        let id = a.str("rule")?;
        let rule = Rule::from_id(id).ok_or_else(|| ToolError::InvalidArgs(format!("unknown rule {id:?}")))?;
        let edit = self.doc(a)?.accessibility_fix(rule, a.opt_str("value")?).map_err(failed)?;
        let doc = self.doc(a)?.id;
        self.session.apply(doc, edit).map_err(failed)?;
        let r =
            self.doc(a)?.accessibility_check(&Options { rules: [rule].into(), pages: None }).ok_or_else(|| failed("the document can't be read"))?;
        Ok(json!({ "rule": id, "status": status_id(r.results.iter().find(|x| x.rule == rule).map_or(Status::Skipped, |x| x.status)) }))
    }

    pub(crate) fn accessibility_figures(&self, a: &Args) -> Result<Value> {
        let doc = self.read_doc(a)?;
        let list: Vec<Value> = doc
            .figures()
            .iter()
            .map(|f| {
                // Top-left-origin points on the displayed page.
                let rect = f.page.zip(f.bbox).and_then(|(p, b)| {
                    let info = doc.info.pages.get(p)?;
                    let (u, v) = (info.user_to_view(b[0] as f32, b[1] as f32), info.user_to_view(b[2] as f32, b[3] as f32));
                    Some(crate::xywh_f32([u[0].min(v[0]), u[1].min(v[1]), u[0].max(v[0]), u[1].max(v[1])]))
                });
                json!({ "figure": f.obj.num, "page": f.page.map(|p| p + 1), "alt": f.alt, "area": rect })
            })
            .collect();
        Ok(json!({ "count": list.len(), "figures": list }))
    }

    pub(crate) fn accessibility_set_alt(&mut self, a: &Args) -> Result<Value> {
        let figure = u32::try_from(a.int("figure")?)
            .map_err(|_| ToolError::InvalidArgs("figure must be a figure number from accessibility.listFigures".into()))?;
        let edit = if a.opt_bool("decorative")?.unwrap_or(false) {
            kition_pdf_engine::Edit::MarkDecorative { figure }
        } else {
            kition_pdf_engine::Edit::SetAltText { figure, alt: a.opt_str("alt")?.map(str::to_owned) }
        };
        let id = self.doc(a)?.id;
        self.session.apply(id, edit).map_err(failed)?;
        self.accessibility_figures(a)
    }
}

impl Automation {
    fn ocr_settings(&self, a: &Args) -> Result<kition_pdf_engine::ocr::OcrSettings> {
        let mut settings = kition_pdf_engine::ocr::OcrSettings::default();
        if let Some(d) = a.opt_num("dpi")? {
            settings.dpi = d.clamp(72.0, 600.0) as f32;
        }
        if let Some(l) = a.opt_str("language")? {
            if !kition_pdf_engine::ocr::LANGUAGES.iter().any(|x| x.0 == l) {
                return Err(ToolError::InvalidArgs(format!("unsupported language {l:?}")));
            }
            settings.language = l.into();
        }
        if let Some(s) = a.opt_bool("skipTextPages")? {
            settings.skip_text_pages = s;
        }
        Ok(settings)
    }

    pub(crate) fn ocr_recognize_files(&mut self, a: &Args) -> Result<Value> {
        let settings = self.ocr_settings(a)?;
        let folder = self.resolve(a.str("folder")?, true)?;
        // A path that leaves the root refuses the whole call before any work starts, like the
        // other tools (the write check passes missing files, which stay per-file errors below).
        let paths = a.strs("paths")?;
        for p in &paths {
            self.resolve(p, true)?;
        }
        crate::make_dir(&folder)?;
        let ocr = kition_pdf_engine::ocr::engine().map_err(failed)?;
        let mut out = Vec::new();
        for p in paths {
            let name = std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "document.pdf".into());
            let result =
                self.resolve(p, false).map_err(|e| e.to_string()).and_then(|src| crate::read_file(&src).map_err(|e| e.to_string())).and_then(
                    |bytes| kition_pdf_engine::ocr::recognize_file(&name, std::sync::Arc::new(bytes), None, settings.clone(), &ocr, |_, _| true),
                );
            out.push(match result {
                Ok(r) => {
                    let target = child(&folder, &name);
                    write_atomic(&target, &r.bytes)?;
                    let skipped: Vec<usize> = r.pages.iter().filter(|p| p.skipped.is_some()).map(|p| p.page + 1).collect();
                    json!({ "path": p, "output": target.to_string_lossy(), "words": r.words(), "skipped_pages": skipped })
                }
                Err(e) => json!({ "path": p, "error": e }),
            });
        }
        Ok(json!({ "files": out }))
    }

    pub(crate) fn ocr_recognize(&mut self, a: &Args) -> Result<Value> {
        let settings = self.ocr_settings(a)?;
        let pages = if a.opt_ints("pages")?.is_some() { self.pages(a, "pages")? } else { Vec::new() };
        let id = self.doc(a)?.id;
        let found = self.session.recognize_text(id, &pages, settings).map_err(failed)?;
        let list: Vec<Value> = found
            .iter()
            .map(|p| match &p.skipped {
                Some(why) => json!({ "page": p.page + 1, "skipped": why }),
                None => json!({ "page": p.page + 1, "words": p.words.len(), "text": p.text() }),
            })
            .collect();
        Ok(json!({ "words": found.iter().map(|p| p.words.len()).sum::<usize>(), "pages": list }))
    }

    pub(crate) fn ocr_status(&self) -> Result<Value> {
        use kition_pdf_engine::ocr;
        let dirs: Vec<String> = ocr::Models::search_dirs().iter().map(|d| d.to_string_lossy().into_owned()).collect();
        let langs: Vec<Value> = ocr::LANGUAGES.iter().map(|(c, n)| json!({ "code": c, "name": n })).collect();
        Ok(json!({ "available": ocr::available(), "searchDirs": dirs, "languages": langs }))
    }
}

impl Automation {
    pub(crate) fn form_merge_data(&mut self, a: &Args) -> Result<Value> {
        let mut files = Vec::new();
        for p in a.strs("paths")? {
            let path = self.resolve(p, false)?;
            files.push((p.to_string(), crate::read_file(&path)?));
        }
        let csv = kition_pdf_engine::merge_data_files(&files).map_err(failed)?;
        let target = self.resolve(a.str("path")?, true)?;
        write_atomic(&target, csv.as_bytes())?;
        let columns = csv.lines().next().map_or(0, |h| h.split(',').count());
        Ok(json!({ "path": target.to_string_lossy(), "rows": files.len(), "columns": columns }))
    }

    pub(crate) fn doc_export_office(&self, a: &Args) -> Result<Value> {
        let path = self.resolve(a.str("path")?, true)?;
        let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let format = kition_pdf_engine::compare::OfficeFormat::from_extension(&ext)
            .ok_or_else(|| ToolError::InvalidArgs(format!("unsupported extension {ext:?} (docx, html or rtf)")))?;
        let file = self.doc(a)?.exported(format, None).map_err(failed)?;
        write_atomic(&path, &file.bytes)?;
        Ok(warned(json!({ "path": path.to_string_lossy(), "bytes": file.bytes.len(), "format": format.extension() }), file.warnings))
    }

    fn pdfa_level(&self, a: &Args) -> Result<kition_pdf_engine::pdfa::Level> {
        let l = a.opt_str("level")?.unwrap_or("2b");
        kition_pdf_engine::pdfa::Level::from_id(l).ok_or_else(|| ToolError::InvalidArgs(format!("unknown PDF/A level {l:?} (2b or 3b)")))
    }

    pub(crate) fn pdfa_verify(&self, a: &Args) -> Result<Value> {
        let level = self.pdfa_level(a)?;
        let doc = self.read_doc(a)?;
        let issues: Vec<Value> = doc
            .pdfa_verify(level)
            .iter()
            .map(|i| json!({ "clause": i.clause, "message": i.message, "page": i.page.map(|p| p + 1), "fixable": i.fixable }))
            .collect();
        let d = doc.standards();
        Ok(json!({
            "level": level.label(),
            "compliant": issues.is_empty(),
            "issues": issues,
            "declared": { "pdfa": d.pdfa.map(|(p, c)| format!("PDF/A-{p}{}", c.to_lowercase())), "pdfua": d.pdfua, "outputIntents": d.output_intents },
        }))
    }

    pub(crate) fn pdfa_convert(&mut self, a: &Args) -> Result<Value> {
        let level = self.pdfa_level(a)?;
        let id = self.doc(a)?.id;
        self.session.apply(id, kition_pdf_engine::Edit::ConvertPdfA { level }).map_err(failed)?;
        self.pdfa_verify(a)
    }

    pub(crate) fn action_list(&self) -> Result<Value> {
        use kition_pdf_engine::actions::{Step, builtin};
        let step_json = |s: &Step| json!({ "step": s.id(), "arg": s.arg() });
        let actions: Vec<Value> = builtin()
            .iter()
            .map(|a| json!({ "name": a.name, "description": a.description, "steps": a.steps.iter().map(step_json).collect::<Vec<_>>() }))
            .collect();
        let steps: Vec<Value> = Step::all().iter().map(|s| json!({ "step": s.id(), "label": s.label(), "takesArg": s.arg().is_some() })).collect();
        Ok(json!({ "actions": actions, "steps": steps }))
    }

    pub(crate) fn action_run(&mut self, a: &Args) -> Result<Value> {
        use kition_pdf_engine::actions::{Action, Step, builtin, run_on};
        let action = if let Some(name) = a.opt_str("action")? {
            builtin()
                .into_iter()
                .find(|x| x.name.eq_ignore_ascii_case(name))
                .ok_or_else(|| ToolError::InvalidArgs(format!("no built-in action {name:?}")))?
        } else {
            let items = a.get("steps").and_then(Value::as_array).ok_or_else(|| ToolError::InvalidArgs("give action or steps".into()))?;
            let steps = items
                .iter()
                .enumerate()
                .map(|(i, it)| {
                    let bad = |m: String| ToolError::InvalidArgs(m);
                    let o = it.as_object().ok_or_else(|| bad(format!("`steps[{i}]`: got {it}; send {{\"step\": …, \"arg\": …}}")))?;
                    if let Some(member) = o.keys().find(|k| *k != "step" && *k != "arg") {
                        return Err(bad(format!("`steps[{i}].{member}` is not a member of a step: its members are step and arg")));
                    }
                    let id = match o.get("step") {
                        Some(Value::String(id)) => id.as_str(),
                        other => {
                            return Err(bad(format!("`steps[{i}].step`: got {}; use a step id from action.list", other.unwrap_or(&Value::Null))));
                        }
                    };
                    let arg = match o.get("arg") {
                        None | Some(Value::Null) => "",
                        Some(Value::String(arg)) => arg.as_str(),
                        Some(other) => return Err(bad(format!("`steps[{i}].arg`: got {other}; use a string"))),
                    };
                    Step::from_id(id, arg).ok_or_else(|| ToolError::InvalidArgs(format!("unknown step {id:?}")))
                })
                .collect::<Result<Vec<_>>>()?;
            Action { name: "Custom".into(), description: String::new(), steps, builtin: false }
        };
        let folder = self.resolve(a.str("folder")?, true)?;
        crate::make_dir(&folder)?;
        let mut out = Vec::new();
        for p in a.strs("paths")? {
            let name = std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "document.pdf".into());
            let result = self
                .resolve(p, false)
                .map_err(|e| e.to_string())
                .and_then(|src| crate::read_file(&src).map_err(|e| e.to_string()))
                .and_then(|bytes| run_on(&action, &name, std::sync::Arc::new(bytes), |_, _| {}));
            out.push(match result {
                Ok(r) => {
                    let target = child(&folder, &name);
                    let target = if crate::file_exists(&target) {
                        let stem =
                            std::path::Path::new(&name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "document".into());
                        unused(&folder, &stem)
                    } else {
                        target
                    };
                    if crate::file_exists(&target) {
                        return Err(failed(format!("{}: no unused output name available", target.display())));
                    }
                    write_atomic(&target, &r.bytes)?;
                    json!({ "path": p, "output": target.to_string_lossy(), "log": r.log })
                }
                Err(e) => json!({ "path": p, "error": e }),
            });
        }
        Ok(json!({ "action": action.name, "files": out }))
    }

    fn compare_ids(&self, a: &Args) -> Result<(DocId, DocId)> {
        let new = self.doc(a)?.id;
        let other = a.int("other")?;
        let old = u64::try_from(other)
            .ok()
            .and_then(|o| self.session.get(DocId(o)))
            .map(|d| d.id)
            .ok_or_else(|| ToolError::InvalidArgs(format!("no open document {other}")))?;
        if old == new {
            return Err(ToolError::InvalidArgs("`other` is the document itself: name an older version of it".into()));
        }
        Ok((old, new))
    }

    /// Runs `compare` on the older version of the document and the document: `other`, one that is
    /// open, or the file `path`, which is open for the comparison alone.
    fn with_older<T>(&mut self, a: &Args, compare: impl FnOnce(&mut Self, DocId, DocId) -> Result<T>) -> Result<T> {
        let Some(path) = a.opt_str("path")? else {
            if a.get("other").is_none() {
                return Err(ToolError::InvalidArgs("name the older version: `other`, an open document, or `path`, its PDF file".into()));
            }
            let (old, new) = self.compare_ids(a)?;
            return compare(self, old, new);
        };
        if a.get("other").is_some() {
            return Err(ToolError::InvalidArgs("name the older version once: `other` or `path`".into()));
        }
        let new = self.doc(a)?.id;
        let file = self.resolve(path, false)?;
        let bytes = std::sync::Arc::new(crate::read_file(&file)?);
        let old = self.session.open(path, None, bytes, None).map_err(|e| failed(format!("{path}: {e}")))?;
        let answer = compare(self, old, new);
        self.session.close(old);
        answer
    }

    pub(crate) fn doc_compare(&mut self, a: &Args) -> Result<Value> {
        self.with_older(a, |auto, old, new| auto.compared(a, old, new))
    }

    fn compared(&self, a: &Args, old: DocId, new: DocId) -> Result<Value> {
        use kition_pdf_engine::compare::Kind;
        let c = self.session.compare(old, new).map_err(failed)?;
        let limit = a.opt_int("limit")?.unwrap_or(500).max(1) as usize;
        // User-space rectangles as displayed-page areas, rounded to 1/100 pt.
        let area = |id: DocId, page: usize, r: &[f64; 4]| match self.session.get(id).and_then(|d| d.info.pages.get(page)) {
            Some(info) => crate::xywh_f32(crate::comments::rect_to_view(info, r.map(|v| v as f32))),
            None => crate::xywh_rounded(*r),
        };
        let side = |id, s: &kition_pdf_engine::compare::Side| json!({ "text": s.text, "page": s.page + 1, "areas": s.rects.iter().map(|r| area(id, s.page, r)).collect::<Vec<_>>() });
        let list: Vec<Value> = c
            .changes
            .iter()
            .take(limit)
            .map(|ch| json!({ "kind": ch.kind.label().to_lowercase(), "old": side(old, &ch.old), "new": side(new, &ch.new) }))
            .collect();
        let visual: Vec<Value> = if a.opt_bool("visual")?.unwrap_or(false) {
            self.session
                .compare_visual(old, new, 72.0)
                .map_err(failed)?
                .iter()
                .map(|(p, r)| json!({ "page": p + 1, "area": area(new, *p, r) }))
                .collect()
        } else {
            Vec::new()
        };
        Ok(json!({
            "visual": visual,
            "identical": c.identical(),
            "replaced": c.count(Kind::Replaced),
            "inserted": c.count(Kind::Inserted),
            "deleted": c.count(Kind::Deleted),
            "oldWords": c.old_words,
            "newWords": c.new_words,
            "changes": list,
        }))
    }

    pub(crate) fn doc_compare_report(&self, a: &Args) -> Result<Value> {
        let (old, new) = self.compare_ids(a)?;
        let bytes = self.session.compare_report(old, new).map_err(failed)?;
        let path = self.resolve(a.str("path")?, true)?;
        write_atomic(&path, &bytes)?;
        Ok(json!({ "path": path.to_string_lossy(), "bytes": bytes.len() }))
    }

    pub(crate) fn doc_compare_mark(&mut self, a: &Args) -> Result<Value> {
        let n = self.with_older(a, |auto, old, new| auto.session.mark_differences(old, new).map_err(failed))?;
        Ok(json!({ "comments": n }))
    }

    pub(crate) fn form_detect_fields(&mut self, a: &Args) -> Result<Value> {
        let pages = if a.opt_ints("pages")?.is_some() { self.pages(a, "pages")? } else { Vec::new() };
        let id = self.read_doc(a)?.id;
        let found = self.session.detect_fields(id, &pages);
        let doc = self.doc(a)?;
        let list: Vec<Value> = found
            .iter()
            .map(|(p, c)| {
                let kind = match c.kind {
                    kition_pdf_engine::detect::Kind::Text => "text",
                    kition_pdf_engine::detect::Kind::CheckBox => "checkbox",
                };
                // Points from the top-left of the displayed page, as form.addField takes its frame.
                let frame = match doc.info.pages.get(*p) {
                    Some(info) => crate::xywh_f32(crate::comments::rect_to_view(info, c.rect.map(|v| v as f32))),
                    None => crate::xywh_rounded(c.rect),
                };
                json!({ "page": p + 1, "kind": kind, "name": c.name, "frame": frame })
            })
            .collect();
        if a.opt_bool("add")?.unwrap_or(true) && !found.is_empty() {
            self.session.auto_detect_fields(id, &pages).map_err(failed)?;
        }
        Ok(json!({ "fields": list }))
    }

    pub(crate) fn form_actions(&self, a: &Args) -> Result<Value> {
        use kition_pdf_engine::FieldAction as A;
        let list: Vec<Value> = self
            .doc(a)?
            .field_actions(a.str("field")?)
            .iter()
            .map(|(t, act)| {
                let mut v = match act {
                    // Kition keeps a script the file holds as it is and does not run it.
                    A::JavaScript(_) => json!({ "script": "not run" }),
                    A::Uri(u) => json!({ "url": u }),
                    A::Reset(f) => json!({ "reset": f }),
                    A::Named(n) => json!({ "menu": n }),
                    A::GoTo(p) => json!({ "page": p + 1 }),
                    A::ShowHide { fields, hide: true } => json!({ "hide": fields }),
                    A::ShowHide { fields, hide: false } => json!({ "show": fields }),
                    A::Submit(u) => json!({ "submit": u }),
                    A::Other(s) => json!({ "other": s }),
                };
                v["trigger"] = json!(t.id());
                v
            })
            .collect();
        Ok(json!({ "field": a.str("field")?, "actions": list }))
    }

    pub(crate) fn form_set_actions(&mut self, a: &Args) -> Result<Value> {
        use kition_pdf_engine::{FieldAction as A, FieldTrigger as T};
        /// What an item may do, one per item.
        const DOES: [&str; 7] = ["url", "reset", "menu", "page", "show", "hide", "submit"];
        let items = a.get("actions").and_then(Value::as_array).ok_or_else(|| ToolError::InvalidArgs("actions must be an array".into()))?;
        let bad = |m: String| ToolError::InvalidArgs(m);
        let triggers = || T::ALL.iter().map(|t| t.id()).collect::<Vec<_>>().join(", ");
        let doc = self.doc(a)?;
        let mut acts: Vec<(T, A)> = Vec::new();
        for (i, it) in items.iter().enumerate() {
            let at = format!("actions[{i}]");
            let o = it.as_object().ok_or_else(|| {
                bad(format!("`{at}`: got {it}; send an object with a trigger and one action, such as {{\"trigger\": \"mouseUp\", \"reset\": []}}"))
            })?;
            if o.contains_key("javascript") || o.contains_key("script") {
                return Err(bad(kition_pdf_engine::SCRIPT_REFUSED.into()));
            }
            if let Some(key) = o.keys().find(|k| *k != "trigger" && !DOES.contains(&k.as_str())) {
                return Err(bad(format!("`{at}.{key}` is not a member of an action: its members are trigger and one of {}", DOES.join(", "))));
            }
            let tid = match o.get("trigger") {
                Some(Value::String(tid)) => tid.as_str(),
                None => return Err(bad(format!("`{at}.trigger` is missing; give one of {}", triggers()))),
                Some(other) => return Err(bad(format!("`{at}.trigger`: got {other}; use one of {}", triggers()))),
            };
            let t = T::from_id(tid).ok_or_else(|| bad(format!("`{at}.trigger`: unknown trigger {tid:?}; use one of {}", triggers())))?;
            if acts.iter().any(|(seen, _)| *seen == t) {
                return Err(bad(format!("`{at}.trigger`: {tid} has an action already; give each trigger one item")));
            }
            let given: Vec<&str> = DOES.iter().copied().filter(|k| o.contains_key(*k)).collect();
            let does = match given.as_slice() {
                [one] => *one,
                [] => return Err(bad(format!("`{at}`: {tid}: give one action ({})", DOES.join(", ")))),
                more => return Err(bad(format!("`{at}` gives {}; give one action per item (one item per trigger)", more.join(" and ")))),
            };
            let v = &o[does];
            let text = |what: &str| v.as_str().map(str::to_owned).ok_or_else(|| bad(format!("`{at}.{does}`: got {v}; use {what}")));
            let names = || -> Result<Vec<String>> {
                let all = if does == "reset" { " ([] for every field)" } else { "" };
                let list = v.as_array().ok_or_else(|| bad(format!("`{at}.{does}`: got {v}; use a list of field names such as [\"Name\"]{all}")))?;
                list.iter()
                    .enumerate()
                    .map(|(j, name)| match name.as_str() {
                        Some(name) if crate::forms::names_field(&doc.form, name) => Ok(name.to_owned()),
                        Some(name) => Err(bad(format!("`{at}.{does}[{j}]`: {name:?} names no field; use the field names form.listFields reads"))),
                        None => Err(bad(format!("`{at}.{does}[{j}]`: got {name}; use a field's name (a string)"))),
                    })
                    .collect()
            };
            let act = match does {
                "url" => A::Uri(text("a URL (a string)")?),
                "reset" => A::Reset(names()?),
                "menu" => A::Named(text("a menu item such as \"Print\" (a string)")?),
                "page" => A::GoTo(
                    v.as_u64()
                        .filter(|p| *p >= 1)
                        .map(|p| (p - 1) as usize)
                        .ok_or_else(|| bad(format!("`{at}.page`: got {v}; use a page number from 1")))?,
                ),
                "show" => A::ShowHide { fields: names()?, hide: false },
                "hide" => A::ShowHide { fields: names()?, hide: true },
                _ => A::Submit(text("a URL (a string)")?),
            };
            acts.push((t, act));
        }
        let name = a.str("field")?.to_string();
        let edit = kition_pdf_engine::Edit::SetFieldProps {
            name,
            props: Box::new(kition_pdf_engine::FieldProps { actions: Some(acts), ..Default::default() }),
        };
        let id = self.doc(a)?.id;
        self.session.apply(id, edit).map_err(failed)?;
        self.form_actions(a)
    }
}
