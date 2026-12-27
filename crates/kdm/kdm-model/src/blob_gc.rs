//! Which blobs a [`crate::PdfSession`] still needs, so the rest can be dropped (copied from
//! Kition Photo's `kdm-model` through Kition Slide's, same owner and licence; only
//! [`object_blobs`] is PDF's own).
//!
//! A blob is kept while the KDM state's current state references it, while an undo or redo step
//! this session can still take might bring it back, or while it waits to be imported (blobs a
//! peer sent before its changes). Everything else (an old base after a rebase whose undo step
//! was trimmed from history, the stream data of an image deleted for good) is garbage: without
//! this a long session keeps every base and stream it ever held.
//!
//! The current state's references are counted per object, updated from the objects each
//! transaction, undo, redo or import changed, so nothing rescans the whole document. Each undo
//! step keeps the blobs its transaction displaced (to undo it) and added (to redo it after an
//! undo, even if a collaborator overwrote them meanwhile); a redo step keeps the same for the undo
//! that made it. The person's steps and the agents' are two histories (KitModel M12a), as in the
//! KDM state: a new step of one leaves what the other can redo.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

use kition_kit::kdm::asset::{asset_hash_of, is_asset_ref_value};
use kition_kit::kdm::{KdmState, ObjectId, UndoScope};
use kition_kit::session::MemoryBlobs;
use serde_json::Value;

/// The blob hashes one KDM state operation stopped and started referencing.
#[derive(Default)]
pub(crate) struct Moved {
    pub displaced: HashSet<String>,
    pub added: HashSet<String>,
}

impl Moved {
    fn all(self) -> HashSet<String> {
        let mut all = self.displaced;
        all.extend(self.added);
        all
    }
}

/// The base a step's overlay entries are written against.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum StepBase {
    /// The step's own, of this epoch.
    Of(Option<String>),
    /// The step replaces the base (a full rewrite, or what takes one back) and left the overlay so
    /// (`session::overlay_of`): entries made since are written against the base it left.
    Replaced(String),
}

/// An undo or redo step.
#[derive(Clone)]
struct Step {
    scope: UndoScope,
    /// The blobs it can bring back.
    blobs: HashSet<String>,
    base: StepBase,
}

#[derive(Clone, Default)]
pub(crate) struct BlobIndex {
    by_object: HashMap<ObjectId, Vec<String>>,
    refs: HashMap<String, u32>,
    /// The steps that can be undone, oldest first.
    undo: VecDeque<Step>,
    /// The steps that can be redone, the next redo last.
    redo: Vec<Step>,
    /// Blobs added for changes not imported yet.
    pending: HashSet<String>,
}

/// The hash of every asset reference (`{"asset": "kition-asset:<sha256>", "mime": …}`, a blob
/// reference, `KitModel` M30) inside `value`.
fn collect(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            if is_asset_ref_value(value)
                && let Some(hash) = map.get("asset").and_then(Value::as_str).and_then(asset_hash_of)
            {
                out.push(hash.to_owned());
            }
            for item in map.values() {
                collect(item, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect(item, out)),
        _ => {}
    }
}

/// The blobs object `id` references (none if it no longer exists): the `Pdf` object's `base`
/// and the stream data of its overlay entries, the only blob references of `kit.pdf`'s schema.
fn object_blobs(kdm_state: &KdmState, id: &ObjectId) -> Vec<String> {
    let mut out = Vec::new();
    if kdm_state.exists(id) && matches!(kdm_state.object_type(id).as_deref(), Ok("Pdf")) {
        if let Ok(value) = kdm_state.get(id, "base") {
            collect(&value, &mut out);
        }
        if let Ok(entries) = kdm_state.map_entries(id, "overlay") {
            for (_, value) in entries {
                collect(&value, &mut out);
            }
        }
    }
    out
}

impl BlobIndex {
    /// Indexes every object of a freshly loaded or created KDM state.
    pub fn build(kdm_state: &KdmState) -> Self {
        let mut index = Self::default();
        let all: BTreeSet<ObjectId> = kdm_state.objects_of_type("Pdf").into_iter().collect();
        index.update(kdm_state, &all);
        index
    }

    /// Re-reads the references of the `changed` objects.
    ///
    /// An object's field can list the same hash more than once (two tiles sharing one default
    /// pixel): `before` and `now` are counted as multisets, and only a hash's *net* change in
    /// how many times this one object lists it touches `refs`. Without that, a hash an object
    /// keeps listing (one tile painted while another of the same object is untouched) would
    /// drop to a transient zero and look "gained" again from nothing, even though nothing about
    /// it changed; that falsely marked it `Moved::added` for every later change to the object,
    /// not just the one that actually first added it.
    pub fn update(&mut self, kdm_state: &KdmState, changed: &BTreeSet<ObjectId>) -> Moved {
        let mut dropped = Vec::new();
        let mut gained = Vec::new();
        for id in changed {
            let now = object_blobs(kdm_state, id);
            let before = if now.is_empty() { self.by_object.remove(id) } else { self.by_object.insert(id.clone(), now.clone()) }.unwrap_or_default();
            let mut before_counts: HashMap<&str, i64> = HashMap::new();
            for hash in &before {
                *before_counts.entry(hash.as_str()).or_insert(0) += 1;
            }
            let mut now_counts: HashMap<&str, i64> = HashMap::new();
            for hash in &now {
                *now_counts.entry(hash.as_str()).or_insert(0) += 1;
            }
            let mut hashes: BTreeSet<&str> = before_counts.keys().copied().collect();
            hashes.extend(now_counts.keys().copied());
            for hash in hashes {
                let delta = now_counts.get(hash).copied().unwrap_or(0) - before_counts.get(hash).copied().unwrap_or(0);
                if delta > 0 {
                    let count = self.refs.entry(hash.to_owned()).or_insert(0);
                    if *count == 0 {
                        gained.push(hash.to_owned());
                    }
                    *count += u32::try_from(delta).unwrap_or(u32::MAX);
                } else if delta < 0
                    && let Some(count) = self.refs.get_mut(hash)
                {
                    *count = count.saturating_sub(u32::try_from(-delta).unwrap_or(u32::MAX));
                    if *count == 0 {
                        self.refs.remove(hash);
                        dropped.push(hash.to_owned());
                    }
                }
            }
        }
        let mut moved = Moved::default();
        for hash in dropped {
            if !self.refs.contains_key(&hash) {
                moved.displaced.insert(hash);
            }
        }
        for hash in gained {
            if !moved.displaced.remove(&hash) {
                moved.added.insert(hash);
            }
        }
        moved
    }

    /// A transaction that became a new undo step of `scope`. What `scope` had undone can't be redone any more.
    pub fn push_step(&mut self, scope: UndoScope, moved: Moved, base: StepBase) {
        self.undo.push_back(Step { scope, blobs: moved.all(), base });
        self.redo.retain(|step| step.scope != scope);
    }

    /// A transaction that joined the last undo step of `scope`, which has `base` with it.
    pub fn join_step(&mut self, scope: UndoScope, moved: Moved, base: StepBase) {
        match self.undo.iter_mut().rev().find(|step| step.scope == scope) {
            Some(step) => {
                step.blobs.extend(moved.all());
                step.base = base;
            }
            None => self.push_step(scope, moved, base),
        }
    }

    /// The base of `scope`'s next undo (`undo`) or redo step; `None` when it has none here.
    pub fn base(&self, scope: UndoScope, undo: bool) -> Option<&StepBase> {
        let of = |step: &&Step| step.scope == scope;
        if undo { self.undo.iter().rev().find(of) } else { self.redo.iter().rev().find(of) }.map(|step| &step.base)
    }

    /// An undo (`undo`) or redo took `steps` steps of `scope` off its stack; with `done`, they became one
    /// step of the other stack (steps passed over join the one taken back). `left`: it replaced the base.
    pub fn stepped(&mut self, scope: UndoScope, moved: Moved, steps: usize, done: bool, undo: bool, left: Option<StepBase>) {
        let mut step = Step { scope, blobs: moved.all(), base: StepBase::Of(None) };
        for _ in 0..steps {
            let popped = if undo {
                self.undo.iter().rposition(|step| step.scope == scope).and_then(|at| self.undo.remove(at))
            } else {
                self.redo.iter().rposition(|step| step.scope == scope).map(|at| self.redo.remove(at))
            };
            if let Some(popped) = popped {
                step.blobs.extend(popped.blobs);
                step.base = popped.base;
            }
        }
        step.base = left.unwrap_or(step.base);
        if done {
            if undo {
                self.redo.push(step);
            } else {
                self.undo.push_back(step);
            }
        }
    }

    pub fn undo_steps(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_steps(&self) -> usize {
        self.redo.len()
    }

    /// Every hash the current state references (not the extra copies undo, redo or a pending
    /// import keep around): what a peer starting from nothing needs.
    pub fn referenced(&self) -> Vec<String> {
        self.refs.keys().cloned().collect()
    }

    /// Keeps only the newest `undo` undo steps and the next `redo` redo steps: the older ones
    /// can no longer be taken, so their blobs can go.
    pub fn retain(&mut self, undo: usize, redo: usize) {
        while self.undo.len() > undo {
            self.undo.pop_front();
        }
        if self.redo.len() > redo {
            self.redo.drain(..self.redo.len() - redo);
        }
    }

    pub fn protect(&mut self, hashes: impl IntoIterator<Item = String>) {
        self.pending.extend(hashes);
    }

    pub fn imported(&mut self) {
        self.pending.clear();
    }

    /// Drops every blob nothing above needs.
    pub fn collect_garbage(&self, blobs: &mut MemoryBlobs) {
        blobs.0.retain(|hash, _| {
            self.refs.contains_key(hash)
                || self.pending.contains(hash)
                || self.undo.iter().any(|step| step.blobs.contains(hash))
                || self.redo.iter().any(|step| step.blobs.contains(hash))
        });
    }
}
