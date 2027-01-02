//! Form tools: list fields, fill them (several at once, one undo step), clear the form, and
//! prepare a form (add, change and delete fields).

use kition_pdf_engine::form_scripts::{self, CalcOp, Calculate, DateTime, Format, Validate};
use kition_pdf_engine::{Edit, FieldProps, FieldValue, FormField, FormFieldKind, NewField, field_flags};
use serde_json::{Value, json};

use crate::{Args, Automation, Result, ToolError, failed};

fn bad(m: impl Into<String>) -> ToolError {
    ToolError::InvalidArgs(m.into())
}

/// A field's flags as form.setProps takes them: the ones its kind has, each a boolean.
fn flags_json(f: &kition_pdf_engine::FormField) -> Value {
    use kition_pdf_engine::field_flags as ff;
    let on = |bit: u32| f.has(bit);
    let mut flags = serde_json::Map::new();
    match f.kind {
        FormFieldKind::Text => {
            for (name, value) in [
                ("scroll", !on(ff::DO_NOT_SCROLL)),
                ("richText", on(ff::RICH_TEXT)),
                ("password", on(ff::PASSWORD)),
                ("fileSelect", on(ff::FILE_SELECT)),
                ("spellCheck", !on(ff::DO_NOT_SPELL_CHECK)),
                ("comb", on(ff::COMB)),
            ] {
                flags.insert(name.into(), json!(value));
            }
        }
        FormFieldKind::Combo | FormFieldKind::List => {
            for (name, value) in [
                ("sort", on(ff::SORT)),
                ("editable", on(ff::EDIT)),
                ("multiSelect", on(ff::MULTI_SELECT)),
                ("spellCheck", !on(ff::DO_NOT_SPELL_CHECK)),
                ("commitImmediately", on(ff::COMMIT_ON_SEL_CHANGE)),
            ] {
                flags.insert(name.into(), json!(value));
            }
        }
        FormFieldKind::Radio => {
            flags.insert("radiosInUnison".into(), json!(on(ff::RADIOS_IN_UNISON)));
        }
        _ => {}
    }
    Value::Object(flags)
}

/// Choice options: each `{"value", "label"}` (the export value and the text shown), as
/// form.listFields reads them.
fn options_arg(v: Option<&Value>) -> Result<Option<Vec<(String, String)>>> {
    let Some(v) = v else { return Ok(None) };
    let list = v.as_array().ok_or_else(|| bad("options is a list of {\"value\", \"label\"}"))?;
    list.iter()
        .map(|item| {
            let option = item.as_object().ok_or_else(|| bad("options is a list of {\"value\", \"label\"}"))?;
            let text = |key: &str| option.get(key).and_then(Value::as_str).map(str::to_owned);
            if option.keys().any(|key| key != "value" && key != "label") {
                return Err(bad("an option has value and label only"));
            }
            match (text("value"), text("label")) {
                (Some(value), Some(label)) => Ok((value, label)),
                _ => Err(bad("each option has a value and a label (strings)")),
            }
        })
        .collect::<Result<Vec<_>>>()
        .map(Some)
}

/// A short form of a value received, for a refusal.
fn shown(v: &Value) -> String {
    let text = v.to_string();
    if text.chars().count() > 60 { format!("{}…", text.chars().take(60).collect::<String>()) } else { text }
}

/// Refuses a member of `object` (at `path`) that is not one of `members`.
fn only_members(object: &serde_json::Map<String, Value>, path: &str, what: &str, members: &[&str]) -> Result<()> {
    match object.keys().find(|key| !members.contains(&key.as_str())) {
        Some(key) => Err(bad(format!("`{path}.{key}` is not a member of {what}: its members are {}", members.join(", ")))),
        None => Ok(()),
    }
}

/// The members each format kind takes.
const FORMAT_KINDS: [(&str, &[&str]); 9] = [
    ("number", &["kind", "decimals", "separator", "negative", "currency", "currencyAfter"]),
    ("percent", &["kind", "decimals", "separator"]),
    ("date", &["kind", "pattern"]),
    ("time", &["kind", "pattern"]),
    ("zip", &["kind"]),
    ("zip4", &["kind"]),
    ("phone", &["kind"]),
    ("ssn", &["kind"]),
    ("mask", &["kind", "mask"]),
];

/// `{"kind": "number", "decimals": 2, "currency": "$"}`, `{"kind": "date", "pattern": "mm/dd/yyyy"}`,
/// `{"kind": "phone"}`, `{"kind": "mask", "mask": "AA-9999"}`; `null` removes the format. A member
/// the kind does not take, or a value in another form, is refused; a member left out (or null)
/// takes its default.
fn format_arg(v: &Value) -> Result<Format> {
    if v.is_null() {
        return Ok(Format::None);
    }
    let kinds = || FORMAT_KINDS.iter().map(|(kind, _)| *kind).collect::<Vec<_>>().join(", ");
    let o = v.as_object().ok_or_else(|| {
        bad(format!("`format`: got {}; send an object such as {{\"kind\": \"number\", \"decimals\": 2}}, or null for none", shown(v)))
    })?;
    let kind = match o.get("kind") {
        Some(Value::String(kind)) => kind.as_str(),
        None | Some(Value::Null) => return Err(bad(format!("`format.kind` is missing; give one of {}", kinds()))),
        Some(other) => return Err(bad(format!("`format.kind`: got {}; use one of {}", shown(other), kinds()))),
    };
    let members = FORMAT_KINDS
        .iter()
        .find(|(word, _)| *word == kind)
        .map(|(_, members)| *members)
        .ok_or_else(|| bad(format!("`format.kind`: unknown format {kind:?}; use one of {}", kinds())))?;
    only_members(o, "format", &format!("a {kind} format"), members)?;
    let given = |k: &str| o.get(k).filter(|v| !v.is_null());
    let num = |k: &str, d: u8, max: u8| -> Result<u8> {
        match given(k) {
            None => Ok(d),
            Some(v) => v
                .as_u64()
                .filter(|n| *n <= u64::from(max))
                .map(|n| n as u8)
                .ok_or_else(|| bad(format!("`format.{k}`: got {}; use a whole number from 0 to {max}", shown(v)))),
        }
    };
    let s = |k: &str| -> Result<Option<String>> {
        given(k).map(|v| v.as_str().map(str::to_owned).ok_or_else(|| bad(format!("`format.{k}`: got {}; use a string", shown(v))))).transpose()
    };
    Ok(match kind {
        "number" => Format::Number {
            decimals: num("decimals", 2, 255)?,
            sep: num("separator", 0, 4)?,
            neg: num("negative", 0, 3)?,
            currency: s("currency")?.unwrap_or_default(),
            prepend: !given("currencyAfter")
                .map(|v| v.as_bool().ok_or_else(|| bad(format!("`format.currencyAfter`: got {}; use true or false", shown(v)))))
                .transpose()?
                .unwrap_or(false),
        },
        "percent" => Format::Percent { decimals: num("decimals", 2, 255)?, sep: num("separator", 0, 4)? },
        "date" => Format::Date(s("pattern")?.map_or_else(|| Ok("mm/dd/yyyy".into()), date_pattern)?),
        "time" => Format::Time(s("pattern")?.map_or_else(|| Ok("HH:MM".into()), date_pattern)?),
        "zip" => Format::Special(0),
        "zip4" => Format::Special(1),
        "phone" => Format::Special(2),
        "ssn" => Format::Special(3),
        _ => Format::Mask(s("mask")?.ok_or_else(|| bad("`format.mask` is missing; a mask format needs one, such as \"AA-9999\""))?),
    })
}

/// The pattern of a date or time format, where `m` is the month and `M` the minute. In another program's letters
/// (`MM/dd/yyyy`, `HH:mm`) they are the other way round: the field would show the minute as the month, and lose the
/// month of the date it is filled with. The minute follows the hour or stands before the seconds.
fn date_pattern(pattern: String) -> Result<String> {
    let chars: Vec<char> = pattern.chars().collect();
    // Each code: its letter, where it starts and how many letters it has.
    let mut codes: Vec<(char, usize, usize)> = Vec::new();
    for (at, c) in chars.iter().copied().enumerate().filter(|(_, c)| "ymdhHMs".contains(*c)) {
        match codes.last_mut() {
            Some((last, start, len)) if *last == c && *start + *len == at => *len += 1,
            _ => codes.push((c, at, 1)),
        }
    }
    let letter = |i: usize| codes.get(i).map(|code| code.0);
    let months = codes.iter().filter(|code| matches!(code.0, 'm' | 'M')).count();
    let mut right = chars.clone();
    for (i, &(c, start, len)) in codes.iter().enumerate().filter(|(_, code)| matches!(code.0, 'm' | 'M')) {
        let after_hour = i.checked_sub(1).and_then(letter).is_some_and(|c| matches!(c, 'h' | 'H'));
        let meant = if len > 2 {
            'm' // a month's name
        } else if letter(i + 1) == Some('s') || after_hour && (months > 1 || !pattern.contains(['y', 'd'])) {
            'M'
        } else if after_hour {
            c // the one of a date that begins with its hour: a month or a minute
        } else {
            'm'
        };
        right.iter_mut().skip(start).take(len).for_each(|c| *c = meant);
    }
    let right: String = right.into_iter().collect();
    if right == pattern {
        return Ok(pattern);
    }
    Err(bad(format!(
        "`format.pattern`: {pattern:?} has the month and the minute in each other's letters: the month is m, the minute M; write {right:?}"
    )))
}

/// `{"border": {"rgb": "#FF0000"} | null (none), "fill": …, "width": 1-3, "style": "solid"|…, "textColor": …,
/// "font": "helvetica"|"times"|"courier"}`, changing only what is given.
fn look_arg(v: &Value) -> Result<kition_pdf_engine::FieldLookPatch> {
    use kition_pdf_engine::{BorderStyle, FieldFont, FieldLookPatch};
    let o = v.as_object().ok_or_else(|| bad("appearance must be an object"))?;
    for key in o.keys() {
        if !["border", "fill", "textColor", "width", "style", "font"].contains(&key.as_str()) {
            return Err(bad(format!("unknown appearance property {key:?}")));
        }
    }
    let colour = |k: &str| -> Result<Option<Option<[f64; 3]>>> {
        match o.get(k) {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(None)),
            Some(v) => Ok(Some(Some(crate::comments::rgb_value(&format!("appearance.{k}"), v)?))),
        }
    };
    let string =
        |k: &str| -> Result<Option<&str>> { o.get(k).map(|v| v.as_str().ok_or_else(|| bad(format!("appearance.{k} must be a string")))).transpose() };
    Ok(FieldLookPatch {
        border: colour("border")?,
        fill: colour("fill")?,
        text: colour("textColor")?.map(|c| c.unwrap_or([0.0; 3])),
        width: o
            .get("width")
            .map(|v| {
                v.as_f64()
                    .filter(|v| v.is_finite() && (0.0..=12.0).contains(v))
                    .ok_or_else(|| bad("appearance.width must be between 0 and 12 points"))
            })
            .transpose()?,
        style: string("style")?
            .map(|s| match s {
                "solid" => Ok(BorderStyle::Solid),
                "dashed" => Ok(BorderStyle::Dashed),
                "beveled" => Ok(BorderStyle::Beveled),
                "inset" => Ok(BorderStyle::Inset),
                "underline" => Ok(BorderStyle::Underline),
                x => Err(bad(format!("unknown style {x:?}"))),
            })
            .transpose()?,
        font: string("font")?
            .map(|s| match s {
                "helvetica" => Ok(FieldFont::Helvetica),
                "times" => Ok(FieldFont::Times),
                "courier" => Ok(FieldFont::Courier),
                x => Err(bad(format!("unknown font {x:?} (helvetica, times, courier)"))),
            })
            .transpose()?,
    })
}

/// `{"min": 0, "max": 100}`; `null` removes the validation. A bound left out or null is no
/// bound (form.listFields reads it as null).
fn validate_arg(v: &Value) -> Result<Validate> {
    if v.is_null() {
        return Ok(Validate::None);
    }
    let o = v.as_object().ok_or_else(|| bad(format!("`validate`: got {}; send {{\"min\": …, \"max\": …}}, or null for none", shown(v))))?;
    only_members(o, "validate", "validate", &["min", "max"])?;
    let bound = |k: &str| -> Result<Option<f64>> {
        match o.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_f64()
                .filter(|n| n.is_finite())
                .map(Some)
                .ok_or_else(|| bad(format!("`validate.{k}`: got {}; use a number, or leave it out for no bound", shown(v)))),
        }
    };
    let (min, max) = (bound("min")?, bound("max")?);
    if min.is_none() && max.is_none() {
        return Err(bad("validate needs min, max or both"));
    }
    Ok(Validate::Range { min, max })
}

/// A simple calculation's operation as form.setProps takes it and form.listFields reads it.
const OPERATIONS: [(&str, CalcOp); 5] =
    [("sum", CalcOp::Sum), ("product", CalcOp::Product), ("average", CalcOp::Average), ("minimum", CalcOp::Minimum), ("maximum", CalcOp::Maximum)];

fn operation_word(op: CalcOp) -> &'static str {
    OPERATIONS.iter().find(|(_, o)| *o == op).map_or("sum", |(word, _)| word)
}

/// `{"operation": "sum", "fields": ["a", "b"]}`, `{"notation": "Price * Qty"}`; `null` removes the
/// calculation. `is_field` says whether a name names a field of the document (or a field above
/// some).
fn calculate_arg(v: &Value, is_field: &dyn Fn(&str) -> bool) -> Result<Calculate> {
    if v.is_null() {
        return Ok(Calculate::None);
    }
    let forms = "{\"operation\": …, \"fields\": […]}, {\"notation\": …} or null for none";
    let o = v.as_object().ok_or_else(|| bad(format!("`calculate`: got {}; send {forms}", shown(v))))?;
    if o.contains_key("notation") {
        if o.len() > 1 {
            return Err(bad(format!(
                "`calculate` gives notation with {}; send {forms}",
                o.keys().filter(|k| *k != "notation").cloned().collect::<Vec<_>>().join(", ")
            )));
        }
        return match &o["notation"] {
            Value::String(n) => Ok(Calculate::Notation(n.clone())),
            other => Err(bad(format!("`calculate.notation`: got {}; use a string such as \"Price * Qty\"", shown(other)))),
        };
    }
    only_members(o, "calculate", "calculate", &["operation", "fields"])?;
    let given = o.get("operation").and_then(Value::as_str).unwrap_or("");
    let op = OPERATIONS
        .iter()
        .find(|(word, _)| *word == given)
        .map(|(_, op)| *op)
        .ok_or_else(|| bad(format!("calculate.operation: got {given:?}; use one of sum, product, average, minimum, maximum")))?;
    let fields = match o.get("fields") {
        None | Some(Value::Null) => return Err(bad("calculate needs fields")),
        Some(Value::Array(list)) => list,
        Some(other) => return Err(bad(format!("`calculate.fields`: got {}; use a list of field names such as [\"Price\", \"Qty\"]", shown(other)))),
    };
    let fields = fields
        .iter()
        .enumerate()
        .map(|(i, name)| match name.as_str() {
            Some(name) if is_field(name) => Ok(name.to_owned()),
            Some(name) => Err(bad(format!("`calculate.fields[{i}]`: {name:?} names no field; use the field names form.listFields reads"))),
            None => Err(bad(format!("`calculate.fields[{i}]`: got {}; use a field's name (a string)", shown(name)))),
        })
        .collect::<Result<Vec<_>>>()?;
    if fields.is_empty() {
        return Err(bad("calculate needs fields"));
    }
    Ok(Calculate::Simple { op, fields })
}

/// Whether `name` names a field of `form`, or a field above some (`group` of `group.a`), as an
/// action or a calculation may name it.
pub(crate) fn names_field(form: &[FormField], name: &str) -> bool {
    form.iter().any(|f| f.name == name || f.name.strip_prefix(name).is_some_and(|rest| rest.starts_with('.')))
}

fn format_json(f: &Format) -> Value {
    match f {
        Format::None => Value::Null,
        Format::Number { decimals, sep, currency, .. } => json!({ "kind": "number", "decimals": decimals, "separator": sep, "currency": currency }),
        Format::Percent { decimals, sep } => json!({ "kind": "percent", "decimals": decimals, "separator": sep }),
        Format::Date(p) => json!({ "kind": "date", "pattern": p }),
        Format::Time(p) => json!({ "kind": "time", "pattern": p }),
        Format::Special(n) => {
            let t = ["zip", "zip4", "phone", "ssn"][(*n).min(3) as usize];
            json!({ "kind": t })
        }
        Format::Mask(m) => json!({ "kind": "mask", "mask": m }),
    }
}

/// The font size a field's `/DA` sets (`size Tf`); 0 is auto (and what a `/DA` without one means).
fn da_size(da: &str) -> f64 {
    let tokens: Vec<&str> = da.split_whitespace().collect();
    tokens
        .iter()
        .rposition(|t| *t == "Tf")
        .and_then(|i| tokens.get(i.checked_sub(1)?))
        .and_then(|t| t.parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s >= 0.0)
        .map_or(0.0, |s| s.min(300.0))
}

/// Why `form.fill` did not take a field's value (the fields protocol's `rejected[].reason`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    /// The value is not of the field's value kind.
    WrongKind,
    /// The value is none of the field's options.
    NotAnOption,
    /// The field is read-only.
    Locked,
    /// The field takes no value (a push button, a signature field).
    NoValue,
    /// The text is longer than the field's maximum length.
    TooLong,
    /// The picture's attachment is not in the document's session.
    MissingAsset,
}

impl Rejection {
    pub fn word(self) -> &'static str {
        match self {
            Self::WrongKind => "wrongKind",
            Self::NotAnOption => "notAnOption",
            Self::Locked => "locked",
            Self::NoValue => "noValue",
            Self::TooLong => "tooLong",
            Self::MissingAsset => "missingAsset",
        }
    }
}

/// What `form.fill` did with its values (the fields protocol's receipt): the fields it wrote, the
/// keys that name no field, the fillable fields it was given no value for, the required fields
/// still without a value afterwards, and the values it refused, each with the reason. These are
/// the shared shapes of the doc and PDF kits; they belong in the SDK once it defines them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Receipt {
    pub entered: Vec<String>,
    pub unmatched: Vec<String>,
    pub omitted: Vec<String>,
    pub required_empty: Vec<String>,
    pub rejected: Vec<(String, Rejection)>,
}

impl Receipt {
    pub fn to_json(&self) -> Value {
        json!({
            "entered": self.entered,
            "unmatched": self.unmatched,
            "omitted": self.omitted,
            "requiredEmpty": self.required_empty,
            "rejected": self.rejected.iter().map(|(name, reason)| json!({ "name": name, "reason": reason.word() })).collect::<Vec<_>>(),
        })
    }
}

/// An ISO 8601 date (`2026-12-18`) as a date, or `None`.
fn iso_date(text: &str) -> Option<DateTime> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let digits = |r: std::ops::Range<usize>| text.get(r).filter(|t| t.bytes().all(|c| c.is_ascii_digit())).and_then(|t| t.parse::<u32>().ok());
    let (y, m, d) = (digits(0..4)?, digits(5..7)?, digits(8..10)?);
    // The format's own parser checks the day exists in its month.
    let date = form_scripts::parse_date(&format!("{y:04}-{m:02}-{d:02}"), "yyyy-mm-dd")?;
    (date.y == y as i32 && date.m == m && date.d == d).then_some(date)
}

/// A field's value as form.listFields reads it, by its value kind (none for a field that takes
/// none, or an image field, whose picture the file keeps as page content only).
fn value_json(f: &FormField) -> Option<Value> {
    Some(match f.value_kind()? {
        "boolean" => json!(!f.value.is_empty()),
        "choices" => json!(f.value),
        "choice" if f.kind == FormFieldKind::Radio => json!(f.value.first().map(|v| f.export_for_state(v))),
        "number" => json!(f.value.first().and_then(|v| form_scripts::make_number(v))),
        "date" => {
            let Format::Date(pattern) = &f.actions.format else { return None };
            let date = f.value.first().and_then(|v| form_scripts::parse_date(v, pattern));
            json!(date.map(|d| format!("{:04}-{:02}-{:02}", d.y, d.m, d.d)))
        }
        "image" => return None,
        _ => json!(f.value.first()),
    })
}

/// The option values a choice field takes: a radio group's export values, a combo or list box's.
fn option_values(f: &FormField) -> Vec<String> {
    match f.kind {
        FormFieldKind::Radio => (0..f.widgets.len()).filter_map(|i| f.export_of(i)).map(str::to_owned).collect(),
        _ => f.options.iter().map(|(value, _)| value.clone()).collect(),
    }
}

/// A text as field `f`'s format and range take it (the standard keystroke and validate rules).
fn checked_text(f: &FormField, t: &str) -> std::result::Result<String, Rejection> {
    if f.max_len.is_some_and(|max| t.chars().count() > max) {
        return Err(Rejection::TooLong);
    }
    let t = form_scripts::keystroke(&f.actions.format, &f.name, t).map_err(|_| Rejection::WrongKind)?;
    form_scripts::validate(&f.actions.validate, &t).map_err(|_| Rejection::WrongKind)?;
    Ok(t)
}

/// Whether `choice` is one of the options of field `f`, or `f` takes any.
fn takes(f: &FormField, choice: &str) -> bool {
    let options = option_values(f);
    options.iter().any(|o| o == choice)
        || (f.kind == FormFieldKind::Combo && f.has(field_flags::EDIT))
        || (options.is_empty() && f.kind != FormFieldKind::Radio)
}

/// Whether field `f` takes what another field of its name is given: they are one field.
fn takes_too(f: &FormField, edit: &Edit) -> std::result::Result<(), Rejection> {
    let Edit::SetFieldValue { value, .. } = edit else { return Ok(()) };
    match value {
        FieldValue::Text(t) => checked_text(f, t).map(|_| ()),
        FieldValue::Radio(Some(choice)) if !takes(f, choice) => Err(Rejection::NotAnOption),
        FieldValue::Choice(choices) if !choices.iter().all(|c| takes(f, c)) => Err(Rejection::NotAnOption),
        _ => Ok(()),
    }
}

/// What a value of `form.fill` writes into field `f`, or why the field does not take it.
/// `asset` answers the bytes of an attachment by its hash.
fn entry(f: &FormField, v: &Value, asset: &mut dyn FnMut(&str) -> Option<std::sync::Arc<[u8]>>) -> std::result::Result<Edit, Rejection> {
    let Some(kind) = f.value_kind() else { return Err(Rejection::NoValue) };
    if f.read_only() {
        return Err(Rejection::Locked);
    }
    let set = |value: FieldValue| Edit::SetFieldValue { name: f.name.clone(), value };
    let text = |t: String| checked_text(f, &t).map(|t| set(FieldValue::Text(t)));
    match (kind, v) {
        ("text", Value::String(t)) => text(t.clone()),
        ("number", Value::Number(n)) => text(n.as_f64().map(form_scripts::js_number).unwrap_or_else(|| n.to_string())),
        ("date", Value::String(t)) => {
            let Format::Date(pattern) = &f.actions.format else { return Err(Rejection::WrongKind) };
            let date = iso_date(t).ok_or(Rejection::WrongKind)?;
            text(form_scripts::format_date(date, pattern))
        }
        ("boolean", Value::Bool(on)) => Ok(set(FieldValue::Check(*on))),
        ("choice", Value::String(choice)) => {
            if !takes(f, choice) {
                return Err(Rejection::NotAnOption);
            }
            Ok(set(match f.kind {
                FormFieldKind::Radio => FieldValue::Radio(Some(choice.clone())),
                _ => FieldValue::Choice(vec![choice.clone()]),
            }))
        }
        ("choices", Value::Array(list)) => {
            let choices = list.iter().map(|c| c.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>().ok_or(Rejection::WrongKind)?;
            if !choices.iter().all(|c| takes(f, c)) {
                return Err(Rejection::NotAnOption);
            }
            Ok(set(FieldValue::Choice(choices)))
        }
        ("image", Value::Object(reference)) => {
            let hash = reference
                .get("asset")
                .and_then(Value::as_str)
                .and_then(kition_pdf_engine::kdm_model::kition_kit::kdm::asset::asset_hash_of)
                .filter(|_| reference.get("mime").and_then(Value::as_str).is_some_and(|mime| mime.starts_with("image/")))
                .ok_or(Rejection::WrongKind)?;
            let bytes = asset(hash).ok_or(Rejection::MissingAsset)?;
            Ok(Edit::SetFieldImage { name: f.name.clone(), image: std::sync::Arc::new(bytes.to_vec()) })
        }
        _ => Err(Rejection::WrongKind),
    }
}

impl Automation {
    pub(crate) fn form_fields(&self, a: &Args) -> Result<Value> {
        let doc = self.read_doc(a)?;
        let out: Vec<Value> = doc
            .form
            .iter()
            .map(|f| {
                let w = f.widgets.first();
                let view_rect = |w: &kition_pdf_engine::FormWidget| {
                    let p = doc.info.pages.get(w.page?)?;
                    let (a, b) = (p.user_to_view(w.rect[0] as f32, w.rect[1] as f32), p.user_to_view(w.rect[2] as f32, w.rect[3] as f32));
                    Some([a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])].map(|v| (v * 100.0).round() / 100.0))
                };
                let rect = w.and_then(view_rect);
                // Every widget where it is: a radio group's buttons, a field shown on several pages.
                let selected = f.value.first();
                let widgets: Vec<Value> = f
                    .widgets
                    .iter()
                    .enumerate()
                    .map(|(i, w)| {
                        let mut item = json!({
                            "page": w.page.map(|p| p + 1),
                            "frame": view_rect(w).map(crate::xywh_f32),
                            "rotation": (360 - w.rotation.rem_euclid(360)) % 360,
                            "tab": (w.tab != usize::MAX).then_some(w.tab),
                            "appearance": w.appearance,
                        });
                        if let Value::Object(m) = &mut item {
                            if w.hidden {
                                m.insert("hidden".into(), json!(true));
                            }
                            if matches!(f.kind, FormFieldKind::CheckBox | FormFieldKind::Radio) {
                                m.insert("export".into(), json!(f.export_of(i)));
                                m.insert("on".into(), json!(w.on_state.is_some() && w.on_state.as_ref() == selected));
                            }
                        }
                        item
                    })
                    .collect();
                let mut v = json!({
                    "name": f.name,
                    "kind": f.kind_word(),
                    "page": w.and_then(|w| w.page).map(|p| p + 1),
                    "frame": rect.map(crate::xywh_f32),
                    "rotation": w.map(|w| (360 - w.rotation.rem_euclid(360)) % 360).unwrap_or(0),
                    "readOnly": f.read_only(),
                    "required": f.has(field_flags::REQUIRED),
                    "fontSize": da_size(&f.da),
                    "align": match f.quadding {
                        1 => "center",
                        2 => "right",
                        _ => "left",
                    },
                    "widgets": widgets,
                });
                let mut more = serde_json::Map::new();
                let o = &mut more;
                if let Some(t) = &f.label {
                    o.insert("label".into(), json!(t));
                }
                // What it is filled with and its value in that kind (fields protocol).
                if let Some(kind) = f.value_kind() {
                    o.insert("valueKind".into(), json!(kind));
                }
                if let Some(value) = value_json(f) {
                    o.insert("value".into(), value);
                }
                // The field's flags as form.setProps writes them (`flags`), each a boolean.
                if let Value::Object(flags) = flags_json(f)
                    && !flags.is_empty()
                {
                    o.insert("flags".into(), Value::Object(flags));
                }
                if let Some(s) = doc.field_check_style(&f.name) {
                    o.insert("checkStyle".into(), json!(s.label().to_lowercase()));
                }
                if f.actions.format != Format::None {
                    o.insert("format".into(), format_json(&f.actions.format));
                    o.insert("display".into(), json!(f.value.first().map(|v| kition_pdf_engine::form_scripts::format_value(&f.actions.format, v))));
                }
                if let Validate::Range { min, max } = &f.actions.validate {
                    o.insert("validate".into(), json!({ "min": min, "max": max }));
                }
                match &f.actions.calculate {
                    Calculate::Simple { op, fields } => {
                        o.insert("calculate".into(), json!({ "operation": operation_word(*op), "fields": fields }));
                    }
                    Calculate::Notation(n) => {
                        o.insert("calculate".into(), json!({ "notation": n }));
                    }
                    Calculate::None => {}
                }
                if !f.actions.unsupported.is_empty() {
                    o.insert("unsupportedScripts".into(), json!(f.actions.unsupported));
                }
                match f.kind {
                    FormFieldKind::Radio => {
                        // A radio button's export value is both its value and the text it stands for.
                        o.insert("options".into(), option_values(f).iter().map(|e| json!({ "value": e, "label": e })).collect());
                    }
                    FormFieldKind::Combo | FormFieldKind::List => {
                        o.insert("options".into(), f.options.iter().map(|(e, d)| json!({ "value": e, "label": d })).collect());
                        o.insert("multiSelect".into(), json!(f.has(field_flags::MULTI_SELECT)));
                        o.insert("editable".into(), json!(f.has(field_flags::EDIT)));
                    }
                    FormFieldKind::Text => {
                        o.insert("multiline".into(), json!(f.has(field_flags::MULTILINE)));
                        if let Some(m) = f.max_len {
                            o.insert("maxLength".into(), json!(m));
                        }
                    }
                    _ => {}
                }
                if let Value::Object(m) = &mut v {
                    m.extend(more);
                }
                v
            })
            .collect();
        Ok(json!({ "count": out.len(), "fields": out }))
    }

    /// `form.fill { values }` (the fields protocol): each value written into the field its key
    /// names exactly, all in one undo step, and the receipt of what was done with each. A value a
    /// field does not take is refused with its reason, a key that names no field is unmatched,
    /// and neither stops the others; nothing is written when no value is taken.
    pub(crate) fn form_fill(&mut self, a: &Args) -> Result<Value> {
        let values = a
            .get("values")
            .and_then(Value::as_object)
            .ok_or_else(|| ToolError::InvalidArgs("values must be an object of field name → value".into()))?
            .clone();
        let id = self.doc(a)?.id;
        // The attachments of image values: the bytes the document's session holds by hash.
        let mut blobs: Option<kition_pdf_engine::MemoryBlobs> = None;
        let mut receipt = Receipt::default();
        let mut edits = Vec::new();
        let fields = self.doc(a)?.form.clone();
        for (name, v) in &values {
            let Some(f) = fields.iter().find(|f| &f.name == name) else {
                receipt.unmatched.push(name.clone());
                continue;
            };
            let session = &mut self.session;
            let mut asset = |hash: &str| blobs.get_or_insert_with(|| session.blobs(id).unwrap_or_default()).0.get(hash).cloned();
            // The other fields of this name, which take the value too (a page copied with its form
            // has them); a read-only one keeps its own, and the receipt says so.
            let (locked, others): (Vec<&FormField>, Vec<&FormField>) =
                fields.iter().filter(|o| o.name == f.name && o.kind == f.kind && o.obj != f.obj).partition(|o| o.read_only());
            match entry(f, v, &mut asset).and_then(|edit| others.iter().try_for_each(|o| takes_too(o, &edit)).map(|()| edit)) {
                Ok(edit) => {
                    edits.push(edit);
                    receipt.entered.push(name.clone());
                    if !locked.is_empty() {
                        receipt.rejected.push((name.clone(), Rejection::Locked));
                    }
                }
                Err(reason) => receipt.rejected.push((name.clone(), reason)),
            }
        }
        let mut seen = std::collections::HashSet::new();
        receipt.omitted = fields
            .iter()
            .filter(|f| f.value_kind().is_some() && !values.contains_key(&f.name) && seen.insert(&f.name))
            .map(|f| f.name.clone())
            .collect();
        let mut out = match edits.len() {
            0 => crate::summary(self.doc(a)?),
            1 => self.apply(a, edits.remove(0))?,
            _ => self.apply(a, Edit::Batch { label: "Fill in form".into(), edits })?,
        };
        let mut seen = std::collections::HashSet::new();
        receipt.required_empty = self
            .doc(a)?
            .form
            .iter()
            .filter(|f| {
                f.value_kind().is_some_and(|kind| kind != "image")
                    && f.has(field_flags::REQUIRED)
                    && f.value.iter().all(String::is_empty)
                    && seen.insert(f.name.clone())
            })
            .map(|f| f.name.clone())
            .collect();
        if let (Value::Object(out), Value::Object(receipt)) = (&mut out, receipt.to_json()) {
            out.extend(receipt);
        }
        Ok(out)
    }

    pub(crate) fn form_reset(&mut self, a: &Args) -> Result<Value> {
        let names = a.get("fields").map(|_| a.strs("fields").map(|v| v.into_iter().map(str::to_owned).collect::<Vec<_>>())).transpose()?;
        self.apply(a, Edit::ResetForm { names })
    }

    pub(crate) fn form_add_field(&mut self, a: &Args) -> Result<Value> {
        let page = self.page(a)?;
        let doc = self.doc(a)?;
        let options = || -> Result<Vec<(String, String)>> { Ok(options_arg(a.get("options"))?.unwrap_or_default()) };
        let kind = match a.str("kind")? {
            "text" => NewField::Text { multiline: a.opt_bool("multiline")?.unwrap_or(false) },
            "date" => NewField::Date,
            "checkbox" => NewField::CheckBox,
            "radio" => {
                // A radio button has no name of its own: what it is called is its group.
                let given = |key: &str| a.opt_str(key).map(|v| v.map(str::trim).filter(|v| !v.is_empty()));
                if let (Some(group), Some(name)) = (given("group")?, given("name")?)
                    && group != name
                {
                    return Err(bad(format!(
                        "a radio button takes its group's name: give `group` ({group:?}) without `name` ({name:?}); `export` is what tells it from the others of its group"
                    )));
                }
                NewField::Radio { group: a.opt_str("group")?.map(str::to_owned), export: a.opt_str("export")?.unwrap_or("Choice1").to_owned() }
            }
            "comboBox" => NewField::Combo { options: options()?, editable: a.opt_bool("editable")?.unwrap_or(false) },
            "listBox" => NewField::List { options: options()?, multi: a.opt_bool("multiSelect")?.unwrap_or(false) },
            "button" => NewField::Button { caption: a.opt_str("caption")?.unwrap_or("").to_owned() },
            "image" => NewField::Image,
            "signature" => NewField::Signature,
            t => {
                return Err(ToolError::InvalidArgs(format!(
                    "kind: unknown field kind {t:?}; use one of text, date, checkbox, radio, comboBox, listBox, button, image, signature"
                )));
            }
        };
        let r = a.need_frame("frame", "form.addField")?;
        // Top-left-origin points on the displayed page → user space.
        let p = &doc.info.pages[page];
        let (u0, u1) = (p.view_to_user(r[0] as f32, r[1] as f32), p.view_to_user(r[2] as f32, r[3] as f32));
        let rect = [u0[0].min(u1[0]) as f64, u0[1].min(u1[1]) as f64, u0[0].max(u1[0]) as f64, u0[1].max(u1[1]) as f64];
        if rect[2] - rect[0] < 1.0 || rect[3] - rect[1] < 1.0 {
            return Err(ToolError::InvalidArgs("frame: the width and height must be at least 1 pt".into()));
        }
        let before: Vec<String> = doc.form.iter().map(|f| f.name.clone()).collect();
        let name = a.opt_str("name")?.map(str::to_owned);
        let mut out = self.apply(a, Edit::AddField { page, rect, kind, name })?;
        let doc = self.doc(a)?;
        let added = doc
            .form
            .iter()
            .map(|f| &f.name)
            .find(|n| !before.contains(n))
            .or_else(|| a.opt_str("group").ok().flatten().and_then(|g| doc.form.iter().map(|f| &f.name).find(|n| *n == g)));
        out["field"] = json!(added);
        Ok(out)
    }

    pub(crate) fn form_set_props(&mut self, a: &Args) -> Result<Value> {
        let single = a.opt_str("field")?;
        let bulk = a.get("fields").is_some();
        if single.is_some() == bulk {
            return Err(bad("give either field or fields, not both"));
        }
        let names: Vec<String> = if bulk {
            let count = a.get("fields").and_then(Value::as_array).ok_or_else(|| bad("fields must be an array of field names"))?.len();
            if count == 0 || count > 1_000 {
                return Err(bad("fields must contain between 1 and 1000 names"));
            }
            let names = a.strs("fields")?;
            let mut seen = std::collections::HashSet::new();
            for name in &names {
                if !seen.insert(*name) {
                    return Err(bad(format!("field {name:?} is listed more than once")));
                }
            }
            for key in ["name", "frame", "rotation"] {
                if a.get(key).is_some() {
                    return Err(bad(format!("{key} applies to one field; use field instead of fields")));
                }
            }
            names.into_iter().map(str::to_owned).collect()
        } else {
            single.into_iter().map(str::to_owned).collect()
        };
        let mut edits = Vec::with_capacity(names.len());
        let mut new_name = None;
        for name in &names {
            // Merge appearance changes separately for each field: changing just the border
            // must not copy the first field's fill, font or text colour onto the others.
            let props = self.field_props_arg(a, name)?;
            if props == FieldProps::default() {
                return Err(bad("nothing to change"));
            }
            new_name = Some(props.name.clone().unwrap_or_else(|| name.clone()));
            edits.push(Edit::SetFieldProps { name: name.clone(), props: Box::new(props) });
        }
        let edit = if bulk {
            Edit::Batch { label: "Change field properties".into(), edits }
        } else {
            edits.pop().ok_or_else(|| bad("give a field name"))?
        };
        let mut out = self.apply(a, edit)?;
        if bulk {
            out["fields"] = json!(names);
        } else {
            out["field"] = json!(new_name);
        }
        Ok(out)
    }

    fn field_props_arg(&self, a: &Args, name: &str) -> Result<FieldProps> {
        let doc = self.doc(a)?;
        let f = doc.form.iter().find(|f| f.name == name).ok_or_else(|| failed(format!("there is no field named {name:?} (see form.listFields)")))?;
        // Position: top-left-origin points on the displayed page → user space.
        let rect = match a.frame("frame")? {
            None => None,
            Some(r) => {
                let page = f.widgets.first().and_then(|w| w.page).ok_or_else(|| failed(format!("{name} is not on a page")))?;
                let p = &doc.info.pages[page];
                let (u0, u1) = (p.view_to_user(r[0] as f32, r[1] as f32), p.view_to_user(r[2] as f32, r[3] as f32));
                Some((0, [u0[0].min(u1[0]) as f64, u0[1].min(u1[1]) as f64, u0[0].max(u1[0]) as f64, u0[1].max(u1[1]) as f64]))
            }
        };
        Ok(FieldProps {
            rect,
            name: a.opt_str("name")?.map(str::to_owned),
            label: a.opt_str("label")?.map(str::to_owned),
            read_only: a.opt_bool("readOnly")?,
            required: a.opt_bool("required")?,
            multiline: a.opt_bool("multiline")?,
            max_len: match a.opt_int("maxLength")? {
                None => None,
                Some(0) => Some(None),
                Some(n) if n > 0 => Some(Some(n as usize)),
                Some(_) => return Err(ToolError::InvalidArgs("maxLength must be 0 (no limit) or more".into())),
            },
            options: options_arg(a.get("options"))?,
            font_size: a.opt_num("fontSize")?,
            look: None,
            appearance: a.get("appearance").map(look_arg).transpose()?.filter(|p| *p != kition_pdf_engine::FieldLookPatch::default()),
            // `null` given (not left out) removes each.
            format: a.0.get("format").map(format_arg).transpose()?,
            validate: a.0.get("validate").map(validate_arg).transpose()?,
            calculate: a.0.get("calculate").map(|v| calculate_arg(v, &|n| names_field(&doc.form, n))).transpose()?,
            quadding: match a.opt_str("align")? {
                None => None,
                Some("left") => Some(0),
                Some("center") => Some(1),
                Some("right") => Some(2),
                Some(o) => return Err(bad(format!("align: got {o:?}; use one of left, center, right"))),
            },
            default_value: a.opt_str("default")?.map(|d| (!d.is_empty()).then(|| d.to_owned())),
            locked: a.opt_bool("locked")?,
            flags: match a.get("flags") {
                None => Vec::new(),
                Some(v) => {
                    use kition_pdf_engine::field_flags as ff;
                    let obj = v.as_object().ok_or_else(|| bad("flags must be an object of booleans"))?;
                    let mut out = Vec::new();
                    for (k, on) in obj {
                        let on = on.as_bool().ok_or_else(|| bad(format!("flags.{k} must be true or false")))?;
                        // "Scroll long text" and "Check spelling" are the
                        // inverse of their bits.
                        let (bit, inverted) = match k.as_str() {
                            "scroll" => (ff::DO_NOT_SCROLL, true),
                            "richText" => (ff::RICH_TEXT, false),
                            "password" => (ff::PASSWORD, false),
                            "fileSelect" => (ff::FILE_SELECT, false),
                            "spellCheck" => (ff::DO_NOT_SPELL_CHECK, true),
                            "comb" => (ff::COMB, false),
                            "sort" => (ff::SORT, false),
                            "editable" => (ff::EDIT, false),
                            "multiSelect" => (ff::MULTI_SELECT, false),
                            "commitImmediately" => (ff::COMMIT_ON_SEL_CHANGE, false),
                            "radiosInUnison" => (ff::RADIOS_IN_UNISON, false),
                            other => return Err(bad(format!("unknown flag {other:?}"))),
                        };
                        out.push((bit, on != inverted));
                    }
                    out
                }
            },
            rotation: match a.opt_int("rotation")? {
                None => None,
                // Clockwise, as the field reads it; the file stores `/MK /R` counter-clockwise.
                Some(r @ (0 | 90 | 180 | 270)) => Some((0, (360 - r) % 360)),
                Some(r) => return Err(ToolError::InvalidArgs(format!("rotation: got {r}; use 0, 90, 180 or 270 (degrees, clockwise)"))),
            },
            actions: None,
            check_style: match a.opt_str("checkStyle")? {
                None => None,
                Some(s) => Some(
                    kition_pdf_engine::CheckStyle::ALL
                        .into_iter()
                        .find(|c| c.label().eq_ignore_ascii_case(s))
                        .ok_or_else(|| bad(format!("unknown check style {s:?} (check, circle, cross, diamond, square, star)")))?,
                ),
            },
        })
    }

    pub(crate) fn form_tab_order(&mut self, a: &Args) -> Result<Value> {
        let n = self.doc(a)?.info.pages.len();
        let pages = match a.opt_ints("pages")? {
            Some(_) => self.pages(a, "pages")?,
            None => (0..n).collect(),
        };
        // Order tabs manually: move one field earlier or later on its page.
        if let Some(field) = a.opt_str("field")? {
            let earlier = match a.opt_str("move")?.unwrap_or("earlier") {
                "earlier" => true,
                "later" => false,
                m => return Err(bad(format!("move must be earlier or later, not {m:?}"))),
            };
            let mut out = self.apply(a, Edit::MoveInTabOrder { name: field.to_owned(), earlier })?;
            out["tabOrder"] = self.tab_sequence(a)?;
            return Ok(out);
        }
        let order = match a.str("order")? {
            "row" | "rows" => kition_pdf_engine::TabOrder::Row,
            "column" | "columns" => kition_pdf_engine::TabOrder::Column,
            "structure" => kition_pdf_engine::TabOrder::Structure,
            "annotations" | "unspecified" => kition_pdf_engine::TabOrder::Annotations,
            o => return Err(bad(format!("unknown order {o:?} (row, column, structure, annotations)"))),
        };
        let mut out = self.apply(a, Edit::SetTabOrder { pages, order })?;
        out["tabOrder"] = self.tab_sequence(a)?;
        Ok(out)
    }

    fn tab_sequence(&self, a: &Args) -> Result<Value> {
        let doc = self.doc(a)?;
        let mut seq: Vec<(usize, &str)> =
            doc.form.iter().flat_map(|f| f.widgets.iter().filter(|w| w.page.is_some()).map(move |w| (w.tab, f.name.as_str()))).collect();
        seq.sort();
        seq.dedup_by(|x, y| x.1 == y.1);
        Ok(json!(seq.iter().map(|x| x.1).collect::<Vec<_>>()))
    }

    pub(crate) fn form_delete_field(&mut self, a: &Args) -> Result<Value> {
        let name = a.str("field")?.to_owned();
        if !self.doc(a)?.form.iter().any(|f| f.name == name) {
            return Err(failed(format!("there is no field named {name:?} (see form.listFields)")));
        }
        self.apply(a, Edit::DeleteField { name })
    }

    pub(crate) fn doc_export_data(&mut self, a: &Args) -> Result<Value> {
        let id = self.doc(a)?.id;
        let path = self.resolve(a.str("path")?, true)?;
        let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let format =
            kition_pdf_engine::DataFormat::from_extension(&ext).ok_or_else(|| bad("the path must end in .xfdf, .fdf, .xml, .csv or .txt"))?;
        let (comments, fields) = match a.opt_str("what")?.unwrap_or("all") {
            "all" => (true, true),
            "comments" => (true, false),
            "fields" => (false, true),
            w => return Err(bad(format!("unknown what {w:?} (all, comments, fields)"))),
        };
        if comments && !matches!(format, kition_pdf_engine::DataFormat::Xfdf | kition_pdf_engine::DataFormat::Fdf) {
            return Err(bad("comments travel as .xfdf or .fdf; .xml, .csv and .txt hold form data (use what: fields)"));
        }
        let bytes = self.session.export_data(id, format, comments, fields).map_err(failed)?;
        crate::write_atomic(&path, &bytes)?;
        Ok(json!({ "path": path.to_string_lossy(), "bytes": bytes.len() }))
    }

    pub(crate) fn doc_import_data(&mut self, a: &Args) -> Result<Value> {
        let path = self.resolve(a.str("path")?, false)?;
        let bytes = crate::read_file(&path)?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let before = (self.doc(a)?.info.annotations.len(), self.doc(a)?.form.iter().filter(|f| !f.value.is_empty()).count());
        let mut out = self.apply(a, Edit::ImportData { name, bytes: std::sync::Arc::new(bytes) })?;
        let doc = self.doc(a)?;
        out["comments"] = json!(doc.info.annotations.len() as i64 - before.0 as i64);
        out["filledFields"] = json!(doc.form.iter().filter(|f| !f.value.is_empty()).count());
        Ok(out)
    }
}
