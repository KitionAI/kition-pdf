//! The command bridge to each document's KDM state (Kition phase 3g), the same design as
//! Kition Slide's, Photo's and Film's.
//!
//! A document's KDM state ([`kdm_model::PdfSession`], made lazily on the first edit or when a host
//! asks for it) is its shared source of truth; the editor's COS document is the engine's own view
//! of it. Every edit runs exactly as before ([`Session::apply`]); when it has succeeded, the
//! bridge writes what it changed as one transaction: the overlay entries it changed, or a rebase
//! for an edit that rewrites the file in full (applying redactions, changing security,
//! sanitizing), which [`Session::apply`] now writes and reopens at once ([`rewritten`]) so that
//! the KDM state, the view and the next save agree on one base.
//!
//! Undo is per person: each history step remembers how many KDM state undo steps it took
//! ([`Link::undo_steps`], beside the editor's snapshots); undo and redo step the KDM state that many
//! times and take the KDM state's view (with every collaborator's edit since) as the document,
//! not the engine's own snapshot. A step the KDM state holds nothing of (made before a reset) takes
//! the snapshot and writes it as a `system` change, so the KDM state always follows the document.
//!
//! Direct writes: saving incrementally ([`Session::mark_saved`]) keeps the KDM state's base (the
//! saved file is the base with the view's edits appended, the same objects under the same
//! numbers), so collaborators get nothing and an undo past the save still works; a save that
//! renumbered (not an extension of the base) is a `system` rebase, after which undo and redo step
//! back by the history's snapshots (the KDM state steps were written against the replaced base). A
//! signature ([`Session::mark_signed`]) is always a `system` rebase: every peer needs the signed
//! bytes.
//! Reverting writes the difference as a `system` change and clears the history, as the engine
//! does. Layer and hide-comments toggles, the renderer and the canvas backdrop are this person's
//! own: never written.
//!
//! A KDM state that refuses a write or an undo is left ([`Session::kdm_resets`]): the document keeps
//! working from its own history snapshots, and the next edit makes a fresh KDM state. Changes reach
//! a KDM state in one order (an import that does not follow on is refused), and a draft made
//! against an older base than the document's is refused ([`Session::merge_changes`]). So is an undo
//! or redo of a full rewrite under later edits, which are of the base it made
//! ([`kdm_model::PdfSession::stays`]). Edits of another base that reach a KDM state all the same are
//! dropped by the repair and counted ([`Session::kdm_dropped`]).

use std::sync::Arc;

use kdm_model::PdfSession;
use kdm_model::kition_kit::kdm::{DocId as KdmDocId, KdmState, Origin, OriginKind, UndoScope, Version};
use kdm_model::kition_kit::session::{Damage, MemoryBlobs, SavedState};
use kition_pdf_cos::{SaveOptions, write_full};
use kition_pdf_render::inspect;

use crate::{DocId, Document, EditError, Session};

/// The origin of the local person's edits (used when nothing else was set with
/// [`Session::apply_as`]/[`Session::set_origin`]).
pub fn local_person() -> Origin {
    Origin::person("person:local")
}

fn kdm_state_error(error: impl std::fmt::Display) -> EditError {
    EditError::KdmState(error.to_string())
}

/// `next`, an edit's result that must be written in full (redaction, security, sanitizing), as
/// that full rewrite opened again (with `password`, the strongest the new state knows): a new
/// base the KDM state can share. Stamped with `mod_date`, as a save would.
pub(crate) fn rewritten(
    next: &kition_pdf_cos::Document,
    mod_date: Option<String>,
    password: Option<&str>,
) -> Result<kition_pdf_cos::Document, EditError> {
    let opts = SaveOptions { mod_date, ..SaveOptions::default() };
    let bytes = crate::guard(|| write_full(next, &opts)).map_err(EditError::Write)?.map_err(|e| EditError::Write(e.to_string()))?;
    kition_pdf_cos::Document::open_with_password(Arc::new(bytes), password).map_err(|e| EditError::Reopen(e.to_string()))
}

/// One document's bridge state.
#[derive(Default)]
pub struct Link {
    /// The KDM state, made lazily; `None` again after a reset.
    pub(crate) kdm: Option<PdfSession>,
    /// The editor's document as last written to (or read from) the KDM state: what a lazily made
    /// KDM state starts from.
    pub(crate) synced: Option<kition_pdf_cos::Document>,
    pub(crate) resets: u64,
    /// Entries dropped by KDM states this document has left.
    pub(crate) dropped_before: u64,
    /// The KDM state undo steps each editor undo step took, oldest first (beside `Editor::undo`).
    pub(crate) undo_steps: Vec<u32>,
    /// The same for the redo steps (beside `Editor::redo`).
    pub(crate) redo_steps: Vec<u32>,
    /// What the KDM state holds when the document is its file, to tell an undo or redo that comes back to it by another
    /// way than the history counts ([`Document::back_at_file`]). Nothing before there is a KDM state and after a reset.
    saved: SavedState,
    /// The document id when there is no KDM state: the one the KDM state had before a reset (a KDM
    /// state made again keeps it). A file carries none (document-data A1).
    pub(crate) identity: Option<KdmDocId>,
    /// The bytes of the file the document was read from: the document has the id they name
    /// ([`kdm_model::identity::from_content`]), worked out when first asked for.
    source: Option<Arc<Vec<u8>>>,
    content_id: std::sync::OnceLock<KdmDocId>,
}

impl Link {
    pub(crate) fn new(cos: Option<&kition_pdf_cos::Document>) -> Self {
        Self { synced: cos.cloned(), source: cos.map(|cos| cos.bytes().clone()), ..Self::default() }
    }

    /// The link of a copy of the document ([`Session::fork`]), to a copy of its KDM state
    /// ([`PdfSession::fork`]). A document without one has no state a copy could start from.
    pub(crate) fn fork(&self) -> Result<Self, EditError> {
        let kdm = self.kdm.as_ref().ok_or_else(|| kdm_state_error("the document has no KDM state yet"))?;
        Ok(Self {
            kdm: Some(kdm.fork().map_err(kdm_state_error)?),
            synced: self.synced.clone(),
            identity: self.identity,
            source: self.source.clone(),
            content_id: self.content_id.clone(),
            ..Self::default()
        })
    }

    /// The id the document had, else the one the file's bytes name (the same file opened twice is
    /// the same document).
    fn file_identity(&self) -> Option<KdmDocId> {
        self.identity.or_else(|| self.source.as_ref().map(|bytes| *self.content_id.get_or_init(|| kdm_model::identity::from_content(bytes))))
    }

    /// The KDM state, made now from what it last saw if there is none yet.
    pub(crate) fn ensure(&mut self, password: Option<&str>) -> Option<&mut PdfSession> {
        if self.kdm.is_none() {
            let base = self.synced.as_ref()?;
            match PdfSession::create_as(base, password, self.file_identity().unwrap_or_default()) {
                Ok(kdm) => {
                    self.identity = Some(kdm.doc_id());
                    self.kdm = Some(kdm);
                }
                Err(error) => {
                    log::warn!("the document can't be held in a KDM state: {error}");
                    return None;
                }
            }
        }
        if let Some(kdm) = self.kdm.as_mut() {
            kdm.set_password(password.map(str::to_owned));
        }
        self.kdm.as_mut()
    }

    /// The document is what its file holds, and so is the KDM state.
    pub(crate) fn at_file(&mut self) {
        self.saved = self.kdm.as_ref().map_or_else(SavedState::default, |kdm| SavedState::opened(kdm.kdm_state()));
    }

    /// The file holds what the KDM state was at `state` (`None`: it had none).
    pub(crate) fn file_is(&mut self, state: Option<&KdmState>) {
        self.saved = state.map_or_else(SavedState::default, SavedState::opened);
    }

    /// Whether the KDM state, just stepped, holds what the file holds.
    fn stepped_to_file(&mut self) -> bool {
        let Some(kdm) = self.kdm.as_ref() else { return false };
        self.saved.stepped(kdm.kdm_state());
        !self.saved.unsaved()
    }

    /// Writes ids into the pages `next` made and, with `all`, into every page and comment
    /// without one ([`kdm_model::projection::stamp`]), each as the KDM state names it now.
    pub(crate) fn stamp(&self, next: &mut kition_pdf_cos::Document, before: &kition_pdf_cos::Document, all: bool) {
        match self.kdm.as_ref() {
            Some(kdm) => kdm_model::projection::stamp(next, before, all, &|num| kdm.key_of(num)),
            None => kdm_model::projection::stamp(next, before, all, &|num| num.to_string()),
        }
    }

    /// The typed objects of the document ([`kdm_model::projection`]), as its KDM state names them.
    pub(crate) fn projection(&self, cos: &kition_pdf_cos::Document) -> kdm_model::projection::Projection {
        match self.kdm.as_ref() {
            Some(kdm) => kdm_model::projection::project_keyed(cos, &|num| kdm.key_of(num)),
            None => kdm_model::projection::project(cos),
        }
    }

    /// Writes `after` on top of the KDM state (made now if there is none) as `origin`, and answers
    /// the undo steps that took (0 when the KDM state refused and was left).
    pub(crate) fn record(&mut self, origin: &Origin, after: &kition_pdf_cos::Document, password: Option<&str>) -> u32 {
        self.record_edit(origin, after, password, false)
    }

    pub(crate) fn record_edit(&mut self, origin: &Origin, after: &kition_pdf_cos::Document, password: Option<&str>, annotation_text: bool) -> u32 {
        let Some(kdm) = self.ensure(password) else {
            self.synced = Some(after.clone());
            return 0;
        };
        let result = if annotation_text && kdm.is_live() { kdm.record_annotation_text(origin, after) } else { kdm.record(origin, after) };
        match result {
            Ok(steps) => {
                self.synced = Some(after.clone());
                steps
            }
            Err(error) => {
                log::warn!("the document's KDM state refused an edit: {error}");
                self.detach(after);
                0
            }
        }
    }

    /// An edit pushed one editor undo step (the history now `undo_len` long, the oldest dropped
    /// past the limit) that took `steps` KDM state steps.
    pub(crate) fn pushed(&mut self, steps: u32, undo_len: usize) {
        self.undo_steps.push(steps);
        self.trim_undo(undo_len);
        self.trim();
    }

    /// Drops the oldest undo steps past the editor's `undo_len`.
    pub(crate) fn trim_undo(&mut self, undo_len: usize) {
        self.undo_steps.drain(..self.undo_steps.len().saturating_sub(undo_len));
    }

    /// The editor kept the redo steps `keep` marks (a new step clears only its own scope's).
    pub(crate) fn keep_redo(&mut self, keep: &[bool]) {
        let mut marks = keep.iter();
        self.redo_steps.retain(|_| marks.next().copied().unwrap_or(false));
    }

    /// A step under the other scope's later ones: the KDM state undoes (or redoes) its `steps`
    /// transactions of `scope` and answers its view, with the other scope's later edits and every
    /// collaborator's. `None`, changing nothing, when the KDM state does not hold them (then it is
    /// left only if it refused midway). The caller moves the step, then trims.
    pub(crate) fn replay(
        &mut self,
        steps: u32,
        undo: bool,
        scope: UndoScope,
        current: &kition_pdf_cos::Document,
    ) -> Option<(kition_pdf_cos::Document, u32)> {
        let kdm = self.kdm.as_mut()?;
        let (available, can) = if undo { (kdm.steps().0, kdm.can_undo_in(scope)) } else { (kdm.steps().1, kdm.can_redo_in(scope)) };
        if steps == 0 || !can || usize::try_from(steps).unwrap_or(usize::MAX) > available {
            return None;
        }
        let Some(moved) = take_steps(kdm, steps, undo, scope) else {
            self.detach(current);
            return None;
        };
        let view = kdm.document().clone();
        self.synced = Some(view.clone());
        Some((view, moved))
    }

    /// Why the KDM state does not take its next undo (`undo`) or redo of `scope`, of `steps` of its steps
    /// ([`PdfSession::stays`]).
    pub(crate) fn stays(&self, steps: u32, undo: bool, scope: UndoScope) -> Option<&'static str> {
        self.kdm.as_ref().filter(|_| steps > 0)?.stays(scope, undo)
    }

    /// Starts an undo group of the KDM state ([`PdfSession::begin_group`]): the changes until it ends can be taken
    /// back as if they had never been made. Answers whether it did.
    pub(crate) fn begin_group(&mut self) -> bool {
        self.kdm.as_mut().is_some_and(PdfSession::begin_group)
    }

    pub(crate) fn in_group(&self) -> bool {
        self.kdm.as_ref().is_some_and(PdfSession::in_group)
    }

    pub(crate) fn end_group(&mut self) {
        if let Some(kdm) = self.kdm.as_mut() {
            kdm.end_group();
        }
    }

    /// Takes the open group back; answers whether the KDM state is what it was before it.
    pub(crate) fn cancel_group(&mut self) -> bool {
        let Some(kdm) = self.kdm.as_mut().filter(|kdm| kdm.in_group()) else { return false };
        let cancelled = kdm.cancel_group();
        if cancelled {
            self.synced = Some(kdm.document().clone());
        }
        cancelled
    }

    /// The editor's history was cleared (a revert, a signature).
    pub(crate) fn cleared(&mut self) {
        self.undo_steps.clear();
        self.redo_steps.clear();
        self.trim();
    }

    /// Leaves the KDM state: every step's KDM state steps were the dropped KDM state's, and a fresh
    /// one never holds them.
    pub(crate) fn detach(&mut self, current: &kition_pdf_cos::Document) {
        if let Some(kdm) = self.kdm.take() {
            self.dropped_before = self.dropped_before.saturating_add(kdm.dropped());
            self.identity = Some(kdm.doc_id());
        }
        self.resets = self.resets.saturating_add(1);
        self.saved = SavedState::default();
        self.synced = Some(current.clone());
        self.undo_steps.iter_mut().chain(self.redo_steps.iter_mut()).for_each(|s| *s = 0);
    }

    /// Lets the KDM state forget the steps the history can no longer take, and their blobs.
    pub(crate) fn trim(&mut self) {
        let undo = self.undo_steps.iter().map(|s| *s as usize).sum();
        let redo = self.redo_steps.iter().map(|s| *s as usize).sum();
        if let Some(kdm) = self.kdm.as_mut() {
            kdm.retain_steps(undo, redo);
        }
    }

    /// Steps the KDM state `steps` times back (`undo`) or forward and answers its view; `None`
    /// when there is no KDM state, the step holds nothing of it, or it refused (then it is left).
    ///
    /// Answers the view and how many KDM state steps the history step now holds on the other stack:
    /// fewer than `steps` when the KDM state passed over some (their objects gone since), whose
    /// replays joined the ones it took back.
    pub(crate) fn step(
        &mut self,
        steps: u32,
        undo: bool,
        scope: UndoScope,
        current: &kition_pdf_cos::Document,
    ) -> Option<(kition_pdf_cos::Document, u32)> {
        if steps == 0 {
            return None;
        }
        let kdm = self.kdm.as_mut()?;
        let Some(moved) = take_steps(kdm, steps, undo, scope) else {
            self.detach(current);
            return None;
        };
        let view = kdm.document().clone();
        self.synced = Some(view.clone());
        Some((view, moved))
    }

    /// The KDM state stepped back to what `file`, the file last saved, holds: `file` becomes the
    /// view, as at the save, and is answered. `None`, changing nothing, when the view is not what
    /// the file holds.
    pub(crate) fn back_at(&mut self, file: &kition_pdf_cos::Document) -> Option<kition_pdf_cos::Document> {
        let kdm = self.kdm.as_mut()?;
        let numbering = kdm.holds(file.bytes())?;
        kdm.adopt_file(file.clone(), &numbering);
        let held = kdm.document().clone();
        self.synced = Some(held.clone());
        Some(held)
    }

    /// A save of the document to `saved` (the editor's document now): one appended to the base
    /// (`extends`) becomes the view without writing anything; another is a `system` rebase.
    pub(crate) fn saved(&mut self, saved: &kition_pdf_cos::Document, extends: bool, password: Option<&str>) {
        if let Some(kdm) = self.kdm.as_mut().filter(|kdm| kdm.is_live())
            && let Some(numbering) = kdm.holds(saved.bytes())
        {
            kdm.adopt_file(saved.clone(), &numbering);
            self.synced = Some(kdm.document().clone());
            return;
        }
        match self.kdm.as_mut() {
            None => self.synced = Some(saved.clone()),
            Some(kdm) if extends => {
                kdm.adopt_local(saved.clone());
                self.synced = Some(saved.clone());
            }
            Some(_) => {
                self.record(&Origin::system("save"), saved, password);
                // The rebase replaced the base this person's KDM state steps were written against:
                // stepping them back changes nothing the document shows, so the history steps
                // back by its own snapshots from here (as after a reset).
                self.undo_steps.iter_mut().chain(self.redo_steps.iter_mut()).for_each(|s| *s = 0);
            }
        }
    }

    /// A signed file saved (the editor's document now): a `system` rebase onto its bytes.
    pub(crate) fn signed(&mut self, signed: &kition_pdf_cos::Document, password: Option<&str>) {
        if let Some(kdm) = self.ensure(password) {
            if let Err(error) = kdm.rebase(&Origin::system("sign"), signed) {
                log::warn!("the document's KDM state refused the signed file: {error}");
                self.detach(signed);
                return;
            }
            self.synced = Some(signed.clone());
        } else {
            self.synced = Some(signed.clone());
        }
    }

    pub(crate) fn dropped(&self) -> u64 {
        self.dropped_before.saturating_add(self.kdm.as_ref().map_or(0, PdfSession::dropped))
    }
}

/// Takes `steps` of the KDM state's steps of `scope` off its undo (`undo`) or redo stack, one undo or
/// redo at a time; answers how many steps they made on the other stack (a step the KDM state passed
/// over joins the next one it takes back). `None` when the KDM state refused, ran out, or took more
/// than `steps` (a step of an older history step): the caller leaves it.
fn take_steps(kdm: &mut PdfSession, steps: u32, undo: bool, scope: UndoScope) -> Option<u32> {
    let wanted = usize::try_from(steps).ok()?;
    let (mut consumed, mut moved) = (0usize, 0u32);
    while consumed < wanted {
        let (taken, done, _) = kdm.step_in(scope, undo).ok()?;
        if taken == 0 {
            return None;
        }
        consumed += taken;
        moved += u32::from(done);
    }
    (consumed == wanted).then_some(moved)
}

/// The file a document came back to ([`Document::back_at_file`]).
pub(crate) struct AtFile {
    /// The file, opened as it was last saved.
    pub(crate) cos: kition_pdf_cos::Document,
    /// The passwords it is protected with.
    pub(crate) keys: crate::Keys,
    /// Which state of the history it is.
    pub(crate) state: u64,
}

impl Document {
    /// The document's KDM state, if it has made one.
    pub fn kdm(&self) -> Option<&PdfSession> {
        self.link.kdm.as_ref()
    }

    /// How many times the document left its KDM state (a write or undo the KDM state refused).
    pub fn kdm_resets(&self) -> u64 {
        self.link.resets
    }

    /// How many edits (overlay entries) were dropped because they were made against another base
    /// than the document's. See [`kdm_model::PdfSession::dropped`].
    pub fn kdm_dropped(&self) -> u64 {
        self.link.dropped()
    }

    /// The strongest password this state knows, its permissions password when that was given: what the KDM state opens
    /// protected bases with, and what opens the document's file again ([`Session::open_again`]).
    pub(crate) fn strongest_password(&self) -> Option<String> {
        self.editor.as_ref().and_then(|e| e.keys.reopen.clone().or_else(|| e.keys.render.clone())).or_else(|| self.password.clone())
    }

    /// Makes the KDM state now if there is none, before an edit is written to it: of what the file holds when nothing is
    /// unsaved.
    pub(crate) fn start_kdm(&mut self, password: Option<&str>) {
        if self.link.kdm.is_none() && self.link.ensure(password).is_some() && !self.dirty {
            self.link.at_file();
        }
    }

    /// The file, when the document came back to what it holds by another way than the state its history counts as the
    /// file's: the person took back a step under an agent's, and then the agent its own, or a collaborator's change took
    /// one back.
    pub(crate) fn back_at_file(&mut self) -> Option<AtFile> {
        let editor = self.editor.as_ref()?;
        let (file, state) = (editor.file.as_ref()?, editor.saved?);
        if !self.link.stepped_to_file() {
            return None;
        }
        let keys = editor.file_keys.clone();
        self.link.back_at(file).map(|cos| AtFile { cos, keys, state })
    }

    /// The document is its file again, as [`Document::back_at_file`] found it.
    pub(crate) fn is_file_again(&mut self, back: AtFile) -> Result<(), EditError> {
        if let Some(editor) = self.editor.as_mut() {
            (editor.cos, editor.keys, editor.edited, editor.state) = (back.cos, back.keys, None, back.state);
        }
        Session::adopt_keys(self);
        self.dirty = false;
        self.generation += 1;
        Session::refresh(self)
    }

    /// A host edit leaves both histories alone. Only a full rewrite replaces the file
    /// their steps refer to. Restoring an old snapshot could then remove protection.
    pub(crate) fn host_changed(&mut self, rewritten: bool) {
        if rewritten && let Some(editor) = self.editor.as_mut() {
            editor.undo.clear();
            editor.redo.clear();
            self.link.cleared();
        } else {
            self.link.trim();
        }
    }

    /// After an import: the editor's document follows the KDM state. The import is the change
    /// that made the content, applied `now` (the session clock's): its time is the `/ModDate` a
    /// save stamps.
    fn follow_kdm(&mut self, now: Option<i64>) -> Result<(), EditError> {
        let Some(view) = self.link.kdm.as_ref().map(|kdm| kdm.document().clone()) else { return Ok(()) };
        if let Some(editor) = self.editor.as_mut() {
            editor.cos = view.clone();
            editor.edited = now;
        }
        self.link.synced = Some(view);
        self.dirty = true;
        self.generation += 1;
        Session::refresh(self)
    }
}

impl Session {
    /// Who the running (or next) edit acts for: the origin of [`Session::apply_as`], or the local
    /// person.
    pub fn origin(&self) -> Origin {
        self.origin.clone().unwrap_or_else(local_person)
    }

    /// Sets who the following edits act for (`None`: the local person); answers the previous
    /// setting, to put back.
    pub fn set_origin(&mut self, origin: Option<Origin>) -> Option<Origin> {
        std::mem::replace(&mut self.origin, origin)
    }

    /// Apply an edit as `origin`. A host edit adds no undo step.
    pub fn apply_as(&mut self, id: DocId, edit: crate::Edit, origin: &Origin) -> Result<(), EditError> {
        let previous = self.set_origin(Some(origin.clone()));
        let result = self.apply(id, edit);
        self.set_origin(previous);
        result
    }

    /// [`Session::undo`] as `origin`: in its undo scope (an agent's undo takes back only the
    /// agents' steps; engine rule E14a).
    pub fn undo_as(&mut self, id: DocId, origin: &Origin) -> Result<String, EditError> {
        let previous = self.set_origin(Some(origin.clone()));
        let result = self.undo(id);
        self.set_origin(previous);
        result
    }

    pub fn redo_as(&mut self, id: DocId, origin: &Origin) -> Result<String, EditError> {
        let previous = self.set_origin(Some(origin.clone()));
        let result = self.redo(id);
        self.set_origin(previous);
        result
    }

    /// The document's KDM state, if it has made one (never makes one).
    pub fn kdm(&self, id: DocId) -> Option<&PdfSession> {
        self.get(id)?.kdm()
    }

    /// How many times the document left its KDM state. Hosts watch this: the next edit's fresh
    /// KDM state is a new KDM document collaborators must join from its snapshot.
    pub fn kdm_resets(&self, id: DocId) -> u64 {
        self.get(id).map_or(0, Document::kdm_resets)
    }

    /// How many edits (overlay entries) were dropped because they were made against another base
    /// than the document's ([`Document::kdm_dropped`]). The editor shows it.
    pub fn kdm_dropped(&self, id: DocId) -> u64 {
        self.get(id).map_or(0, Document::kdm_dropped)
    }

    /// The document's KDM identity, `None` before it has made a KDM state.
    pub fn doc_id(&self, id: DocId) -> Option<String> {
        Some(self.kdm(id)?.doc_id().to_string())
    }

    fn active_kdm(&mut self, id: DocId) -> Result<&mut PdfSession, EditError> {
        let doc = self.doc_mut(id)?;
        doc.check_editable()?;
        let password = doc.strongest_password();
        doc.start_kdm(password.as_deref());
        doc.link.ensure(password.as_deref()).ok_or_else(|| kdm_state_error("the document has no KDM state and none could be made"))
    }

    /// The document's KDM state version.
    pub fn version(&mut self, id: DocId) -> Result<Version, EditError> {
        Ok(self.active_kdm(id)?.version())
    }

    /// The document's KDM state as a snapshot, for a peer ([`Session::open_snapshot`]).
    pub fn snapshot(&mut self, id: DocId) -> Result<Vec<u8>, EditError> {
        self.active_kdm(id)?.snapshot().map_err(kdm_state_error)
    }

    /// SHA-256 of the document's replicated state: equal on KDM states that converged.
    pub fn state_hash(&mut self, id: DocId) -> Result<String, EditError> {
        self.active_kdm(id)?.state_hash().map_err(kdm_state_error)
    }

    /// The document's changes since `since` (`Version::empty()` for all of them).
    pub fn export_changes(&mut self, id: DocId, since: &Version) -> Result<Vec<u8>, EditError> {
        self.active_kdm(id)?.export_changes(since).map_err(kdm_state_error)
    }

    /// Every blob the document's KDM state references or can still bring back (the base PDF and
    /// stream data).
    pub fn blobs(&mut self, id: DocId) -> Result<MemoryBlobs, EditError> {
        Ok(self.active_kdm(id)?.blobs().clone())
    }

    /// Adds a peer's blobs (before importing its changes): kept until the next import.
    pub fn add_blobs(&mut self, id: DocId, blobs: &MemoryBlobs) -> Result<(), EditError> {
        self.active_kdm(id)?.add_blobs(blobs);
        Ok(())
    }

    /// The blobs a peer at `since` needs (`Version::empty()`: every blob the current state
    /// references), so a live change ships only its own stream data, never the base again.
    pub fn blobs_since(&mut self, id: DocId, since: &Version) -> Result<MemoryBlobs, EditError> {
        Ok(MemoryBlobs(self.active_kdm(id)?.blobs_since(since).into_iter().collect()))
    }

    /// Imports a collaborator's (or stored) changes into the document's KDM state (their blobs
    /// added first, [`Session::add_blobs`]). The document follows the KDM state; one whose view
    /// could not be read from it leaves it (a reset) rather than diff against it later.
    pub fn import_changes(&mut self, id: DocId, bytes: &[u8]) -> Result<Damage, EditError> {
        let now = self.now();
        let kdm = self.active_kdm(id)?;
        let before = kdm.version();
        let result = kdm.import_changes(bytes);
        let changed = match &result {
            Ok(damage) if kdm.is_live() => *damage != Damage::None,
            _ => kdm.version() != before,
        };
        let follow = result.is_ok() || (changed && kdm.view_loaded());
        let doc = self.doc_mut(id)?;
        if follow {
            if changed {
                // A collaborator's change: a state of its own, and so is every one an undo or redo comes to with it,
                // unless what it holds is what the file holds.
                if let Some(editor) = doc.editor.as_mut() {
                    editor.state = crate::fresh_state();
                    editor.undo.iter_mut().chain(&mut editor.redo).for_each(|step| step.6 = crate::fresh_state());
                }
                match doc.back_at_file() {
                    Some(back) => doc.is_file_again(back)?,
                    None => doc.follow_kdm(now)?,
                }
            }
        } else if changed && let Some(cos) = doc.editor.as_ref().map(|e| e.cos.clone()) {
            doc.link.detach(&cos);
        }
        doc.link.trim();
        result.map_err(kdm_state_error)
    }

    /// Takes a draft's changes (made on a KDM state forked from this one, `mergeChanges`) into the
    /// document as one undo step of the person who accepts it, even when an agent made the draft
    /// (KitModel M12a: the KDM records it in the person's history, and so does the document's):
    /// the document follows the KDM state, and the person's undo takes the whole draft back. Add the
    /// draft's blobs first ([`Session::add_blobs`]). A draft made against an older base than the
    /// document's (a full rewrite since) is refused, saying so ([`kdm_model::PdfSession::merged_state`]).
    /// A refused merge changes nothing.
    pub fn merge_changes(&mut self, id: DocId, bytes: &[u8], origin: &Origin) -> Result<(Option<UndoScope>, Damage), EditError> {
        self.take_in(id, "Merge Draft", |kdm| kdm.merge_changes(bytes, origin))
    }

    /// What merging a draft's changes would change in the document now (a `StateDiff`);
    /// nothing changes. The kit's repair runs on the merge as it does when the draft is accepted
    /// ([`kdm_model::PdfSession::compare_changes`]). Refuses what [`Session::merge_changes`] refuses.
    pub fn compare_changes(&mut self, id: DocId, bytes: &[u8]) -> Result<kdm_model::kition_kit::kdm::diff::StateDiff, EditError> {
        self.active_kdm(id)?.compare_changes(bytes).map_err(kdm_state_error)
    }

    /// Writes the state a snapshot holds (a checkpoint of this document, `kdmState/restore`) over
    /// the document by object id, as one undo step of `origin`'s scope (the KDM state records the
    /// restore as `origin`'s transaction), taken in as a merged draft is ([`Session::merge_changes`]). Add the blobs it references first. Nothing changes when the
    /// states are equal; another document's snapshot is refused.
    pub fn restore_state(&mut self, id: DocId, snapshot: &[u8], origin: &Origin) -> Result<(Option<UndoScope>, Damage), EditError> {
        self.take_in(id, "Restore Version", |kdm| kdm.restore_state(snapshot, origin))
    }

    /// One transaction `write` makes on the document's KDM state, taken into the document as a
    /// command's step: the document follows the KDM state, and its history gets the step (whose
    /// undo steps the KDM state back) when the transaction is one, in the scope the KDM state recorded
    /// it in (`write` answers it; `None`: no step). A merged draft is the person's whatever its
    /// origin (the KDM records it in the person's history, `DraftMerge::scope`, M12a), so the
    /// document's history puts it there too, or the person's Undo would not find it and an
    /// agent's would step the KDM state's person history. Answers that scope and the damage.
    fn take_in(
        &mut self,
        id: DocId,
        label: &str,
        write: impl FnOnce(&mut PdfSession) -> kdm_model::kition_kit::session::Result<(Option<UndoScope>, Damage)>,
    ) -> Result<(Option<UndoScope>, Damage), EditError> {
        let now = self.now();
        let kdm = self.active_kdm(id)?;
        let before = kdm.version();
        let result = write(&mut *kdm);
        let changed = kdm.version() != before;
        let follow = changed && (result.is_ok() || kdm.view_loaded());
        let doc = self.doc_mut(id)?;
        if follow {
            if let Some(history) = result.as_ref().ok().and_then(|(scope, _)| *scope)
                && let Some(editor) = doc.editor.as_mut()
            {
                let previous_state = std::mem::replace(&mut editor.state, crate::fresh_state());
                let entry = (
                    label.to_owned(),
                    editor.cos.clone(),
                    editor.keys.clone(),
                    crate::Scope::Full,
                    history,
                    editor.edited,
                    previous_state,
                    editor.state,
                );
                editor.undo.push(entry);
                editor.trim_undo();
                // A new step clears its own history's redo steps, never the other scope's.
                let keep: Vec<bool> = editor.redo.iter().map(|u| u.4 != history).collect();
                editor.redo.retain(|u| u.4 != history);
                let len = editor.undo.len();
                doc.link.keep_redo(&keep);
                doc.link.pushed(1, len);
            } else if let Some(editor) = doc.editor.as_mut() {
                // Even a change outside both histories makes earlier snapshots stale.
                editor.state = crate::fresh_state();
            }
            doc.follow_kdm(now)?;
        } else if changed && let Some(cos) = doc.editor.as_ref().map(|e| e.cos.clone()) {
            doc.link.detach(&cos);
        }
        doc.link.trim();
        result.map_err(kdm_state_error)
    }

    /// Opens another KDM state's snapshot (with the blobs it references) as a new document, a
    /// KDM state of the same KDM document under a fresh actor: clean, with an empty history.
    pub fn open_snapshot(&mut self, name: impl Into<String>, bytes: &[u8], blobs: MemoryBlobs, password: Option<&str>) -> Result<DocId, EditError> {
        let kdm = PdfSession::open_snapshot(bytes, blobs, password).map_err(kdm_state_error)?;
        let cos = kdm.document().clone();
        let id = self.open_cos(name.into(), cos, password)?;
        let doc = self.doc_mut(id)?;
        doc.link.synced = doc.editor.as_ref().map(|e| e.cos.clone());
        doc.link.kdm = Some(kdm);
        doc.link.at_file();
        // Who wrote each comment, as the KDM state holds it: the file the view was read from names no one.
        doc.keep_comment_ids();
        Ok(id)
    }

    /// [`Session::open_snapshot`] for a host that keeps a document's KDM state beside its saved
    /// file. The file is what the person saved: when it is the KDM state's view saved (the base
    /// with the view's edits appended) it becomes the view as it is, so the next save appends to
    /// it; otherwise the file wins, recorded onto the KDM state as one `import` rebase (not an undo
    /// step) under the KDM state's own identity, so collaborators get it as ordinary changes.
    /// Empty `file`: there is no file yet, only the KDM state. The document opens clean either way.
    /// The file wins in the comments too: [`Session::open_with_kdm_state_keeping`] keeps the
    /// KDM state's when the file is unchanged since.
    pub fn open_with_kdm_state(
        &mut self,
        name: impl Into<String>,
        file: &[u8],
        snapshot: &[u8],
        blobs: MemoryBlobs,
        password: Option<&str>,
    ) -> Result<DocId, EditError> {
        self.open_with_kdm_state_keeping(name, file, snapshot, blobs, password, false)
    }

    /// [`Session::open_with_kdm_state`], with `file_unchanged` (the frame's `fileUnchanged`): the
    /// file is as it was when the KDM state was stored, so what the KDM state holds beyond it is the
    /// document's and stays. A commenter's comments are such: a comment is an annotation, written
    /// to the KDM state alone, since a read-only document's file is never written (Kit UI protocol
    /// UI-R7); recording the file would delete them. The view is then the file with the
    /// KDM state's view written onto it as unsaved edits under the view's numbers
    /// ([`view_onto_file`]), so the next save appends to the file; nothing is recorded. A file
    /// the KDM state's view holds exactly opens as [`Session::open_with_kdm_state`] opens it, and a
    /// file changed since wins whole, its comments with it.
    pub fn open_with_kdm_state_keeping(
        &mut self,
        name: impl Into<String>,
        file: &[u8],
        snapshot: &[u8],
        blobs: MemoryBlobs,
        password: Option<&str>,
        file_unchanged: bool,
    ) -> Result<DocId, EditError> {
        let mut kdm = PdfSession::open_snapshot(snapshot, blobs, password).map_err(kdm_state_error)?;
        // The comments' user ids the KDM state's view holds, which no saved file does: a file that
        // holds the view all the same gets them back in the open document.
        let mut kept_ids = None;
        // The file wins: its comments hold no ids to take.
        let mut file_wins = false;
        let cos = if file.is_empty() {
            kdm.document().clone()
        } else {
            let file = Arc::new(file.to_vec());
            let opened = kition_pdf_cos::Document::open_with_password(file.clone(), password).map_err(|e| EditError::Reopen(e.to_string()))?;
            match kdm.holds(&file) {
                Some(numbering) if numbering.is_empty() && kdm_model::same_bytes(&file, kdm.document().bytes()) => kdm.document().clone(),
                Some(numbering) => {
                    let mut ids = kition_pdf_annot::CommentIds::default();
                    ids.harvest(kdm.document());
                    kept_ids = Some(ids);
                    kdm.adopt_file(opened, &numbering);
                    kdm.document().clone()
                }
                None if file_unchanged => match view_onto_file(kdm.document(), &opened) {
                    Some(view) => {
                        kdm.adopt_local(view);
                        kdm.document().clone()
                    }
                    // The KDM state's view as it is: the next save appends to its base instead.
                    None => kdm.document().clone(),
                },
                None => {
                    kdm.record(&Origin::system("import"), &opened).map_err(kdm_state_error)?;
                    file_wins = true;
                    opened
                }
            }
        };
        let id = self.open_cos(name.into(), cos, password)?;
        let doc = self.doc_mut(id)?;
        if let Some(ids) = kept_ids {
            if let Some(editor) = doc.editor.as_mut() {
                ids.restore_all_keys(&mut editor.cos);
            }
            doc.comment_ids = ids;
        } else if file_wins {
            doc.comment_ids = kition_pdf_annot::CommentIds::for_file();
        }
        doc.link.synced = doc.editor.as_ref().map(|e| e.cos.clone());
        doc.link.kdm = Some(kdm);
        doc.link.at_file();
        // Who wrote each comment, as the KDM state holds it: the file the view was read from names no one.
        doc.keep_comment_ids();
        Ok(id)
    }

    /// Opens the file `read` was opened from, with the strongest password it knows, as a new document.
    pub fn open_again(&mut self, read: &Document) -> Result<DocId, kition_pdf_render::OpenError> {
        self.open(read.name.clone(), None, read.bytes.clone(), read.strongest_password().as_deref())
    }

    /// Reads the document's file again after another program changed it, keeping this session:
    /// its undo histories, its KDM state's identities and blobs (kition-sdk
    /// `KitDocument::reconcile_reread`). `file` must extend the file the clean document holds
    /// (the other program appended an incremental update, which keeps every object number), or be
    /// an earlier revision of it put back (a backup, a checkout: the held file extends it): the
    /// objects and trailer entries that differ are written onto the KDM state as one
    /// `import` transaction, outside both undo histories, and the file becomes the document, so
    /// the next save appends to it. A later undo steps the KDM state back and keeps the update.
    ///
    /// Answers `false`, changing nothing, when there is nothing to keep (a document never
    /// edited, which the host then replaces with the file read afresh) or the session cannot be
    /// kept that way: unsaved edits, a file written anew or protected, or a history step the
    /// KDM state does not hold (undoing it would bring back a snapshot without the update). An
    /// error also changes nothing.
    pub fn reconcile_file(&mut self, id: DocId, file: Arc<Vec<u8>>) -> Result<bool, EditError> {
        let doc = self.doc_mut(id)?;
        let Some(editor) = doc.editor.as_ref() else { return Ok(false) };
        let current = &editor.cos;
        if doc.dirty || current.is_modified() || current.security().is_some() {
            return Ok(false);
        }
        // Never edited: nothing to keep, and the file read afresh names what the update added
        // by its object numbers, as any other reader of the file does.
        if doc.generation == 0 && editor.undo.is_empty() && editor.redo.is_empty() {
            return Ok(false);
        }
        if kdm_model::same_bytes(current.bytes(), &file) {
            return Ok(true);
        }
        let extended = file.starts_with(current.bytes());
        // An earlier revision of the held file, put back: its objects keep their numbers too. The
        // KDM state's base must be in it, since its identities name the base's objects.
        let earlier = !extended
            && current.bytes().starts_with(&file)
            && doc.link.kdm.as_ref().is_none_or(|kdm| file.starts_with(kdm.model().pristine().bytes()));
        if !extended && !earlier {
            return Ok(false);
        }
        let held = match doc.link.kdm.as_ref() {
            Some(_) => {
                editor.undo.len() == doc.link.undo_steps.len()
                    && editor.redo.len() == doc.link.redo_steps.len()
                    && doc.link.undo_steps.iter().chain(&doc.link.redo_steps).all(|steps| *steps > 0)
            }
            None => editor.undo.is_empty() && editor.redo.is_empty(),
        };
        if !held {
            return Ok(false);
        }
        // A file that can only be read is opened again, which says why: this one, and below.
        let mut opened = match kition_pdf_cos::Document::open_with_password(file, editor.keys.reopen.as_deref()) {
            Err(kition_pdf_cos::CosError::UnreadableObject { .. }) => return Ok(false),
            opened => opened.map_err(|e| EditError::Reopen(e.to_string()))?,
        };
        let continues = if extended {
            opened.revisions().starts_with(current.revisions())
        } else {
            // The bytes of a revision that ends inside another are no file of their own.
            current.revisions().starts_with(opened.revisions())
        };
        if opened.security().is_some() || !continues {
            return Ok(false);
        }
        // The histories still name the objects the earlier revision lacks: their numbers stay theirs.
        opened.raise_next_num(current.next_num());
        let Some(after) = file_difference(current, &opened) else { return Ok(false) };
        let staged = crate::Editor::new(opened.clone(), editor.keys.clone());
        let view = crate::PreparedView::new(doc, &staged, &doc.xfa_warnings)?;
        if crate::view_only(&opened, view.pages()).is_some() {
            return Ok(false);
        }
        if let Some(kdm) = doc.link.kdm.as_mut() {
            kdm.record(&Origin::new(OriginKind::Import, "file:reread"), &after).map_err(kdm_state_error)?;
            kdm.adopt_local(opened.clone());
        }
        doc.link.synced = Some(opened.clone());
        doc.link.at_file();
        if let Some(editor) = doc.editor.as_mut() {
            editor.cos = opened;
            editor.edited = None;
            editor.state = crate::fresh_state();
            editor.at_file();
        }
        view.install(doc);
        doc.dirty = false;
        doc.snapshotted = false;
        doc.generation += 1;
        Ok(true)
    }

    /// Registers `cos` (a KDM state's view) as a new open document, as opening a file does.
    fn open_cos(&mut self, name: String, cos: kition_pdf_cos::Document, password: Option<&str>) -> Result<DocId, EditError> {
        let bytes = if cos.is_modified() {
            Arc::new(kition_pdf_cos::write_incremental(&cos, &SaveOptions::default()).map_err(|e| EditError::Write(e.to_string()))?)
        } else {
            cos.bytes().clone()
        };
        let info = inspect(bytes.clone(), password).map_err(|e| EditError::Reopen(e.to_string()))?;
        let xfa = kition_pdf_xfa::existing_layout(&cos);
        let modified = cos.is_modified();
        let id = self
            .push_document(name, None, bytes, info, Ok(Ok(cos)), password.map(str::to_owned), password, xfa)
            .map_err(|e| EditError::Reopen(e.to_string()))?;
        // A view with edits no file holds yet: they reach this session now, as an import's do
        // ([`Document::follow_kdm`]), and that is the `/ModDate` a save stamps.
        if modified {
            let now = self.now();
            if let Some(editor) = self.doc_mut(id)?.editor.as_mut() {
                editor.edited = now;
            }
        }
        Ok(id)
    }
}

/// `view` (a clean document) with what `file` changed in it as edits: every object the update
/// appended to `view`'s bytes wrote or freed, when its value differs (its cross-reference and
/// object streams aside), and the trailer. `None` when an object of the update cannot be read.
/// The KDM state's `view` as unsaved edits on `file`, a file the view was saved to that lacks what
/// the KDM state took since (a commenter's comments, [`Session::open_with_kdm_state_keeping`]):
/// `file` with every object of `view` it does not hold under the same number set, every file
/// object the view does not have freed, and the view's trailer entries. The objects keep the
/// view's numbers, the ones the KDM state's numbering holds, so the document is the view and the
/// next save appends to the file. Only objects the view edited or the file's updates wrote are
/// compared: the others are both the base's. `None` for a protected file, or when the view
/// changed an object stream the file stores objects in (setting it would lose them).
fn view_onto_file(view: &kition_pdf_cos::Document, file: &kition_pdf_cos::Document) -> Option<kition_pdf_cos::Document> {
    use std::collections::BTreeSet;

    use kition_pdf_cos::{ObjRef, Object, XrefEntry};

    if file.security().is_some() || view.security().is_some() {
        return None;
    }
    let same_entry = |num: u32| {
        let entry = file.xref_entry(num);
        entry == view.xref_entry(num)
            && match entry {
                Some(XrefEntry::InStream { stream, .. }) => file.xref_entry(stream) == view.xref_entry(stream),
                _ => true,
            }
    };
    let in_view: BTreeSet<u32> = view.object_numbers().into_iter().collect();
    let in_file: BTreeSet<u32> = file.object_numbers().into_iter().collect();
    let edited: BTreeSet<u32> = view.overlay_entries().map(|(num, _, _)| num).collect();
    let containers: BTreeSet<u32> = in_file
        .iter()
        .filter_map(|num| match file.xref_entry(*num) {
            Some(XrefEntry::InStream { stream, .. }) => Some(stream),
            _ => None,
        })
        .collect();
    let mut onto = file.clone();
    for num in in_view.union(&in_file).copied().filter(|num| edited.contains(num) || !same_entry(*num)) {
        let live = in_view.contains(&num);
        if containers.contains(&num) {
            if live && edited.contains(&num) {
                return None;
            }
            continue;
        }
        if live {
            let object = view.try_get(num).ok()?;
            let generation = view.generation(num);
            let held = in_file.contains(&num) && file.generation(num) == generation && file.try_get(num).ok().is_some_and(|held| held == object);
            if !held {
                onto.set(ObjRef { num, generation }, (*object).clone());
            }
        } else {
            let held = file.try_get(num).ok()?;
            // The file's cross-reference and object streams are how it is stored, not content.
            if matches!(&*held, Object::Stream(stream) if matches!(stream.dict.name(b"Type"), Some(b"XRef" | b"ObjStm"))) {
                continue;
            }
            let generation = if view.is_edited(num) { view.generation(num) } else { file.generation(num).saturating_add(1) };
            onto.set_freed(num, generation);
        }
    }
    // The view's trailer entries, the file's storage ones (and its /ID, which a save stamped when
    // the view has none) kept.
    let storage: &[&[u8]] = &[b"Size", b"Prev", b"XRefStm"];
    let trailer = onto.trailer_mut();
    let dropped: Vec<Vec<u8>> = trailer
        .iter()
        .map(|(key, _)| key.clone())
        .filter(|key| !storage.contains(&key.as_slice()) && key.as_slice() != b"ID" && !view.trailer().contains(key))
        .collect();
    for key in dropped {
        trailer.remove(&key);
    }
    for (key, value) in view.trailer().iter().filter(|(key, _)| !storage.contains(&key.as_slice())) {
        trailer.set(key.clone(), value.clone());
    }
    onto.raise_next_num(view.next_num());
    Some(onto)
}

fn file_difference(view: &kition_pdf_cos::Document, file: &kition_pdf_cos::Document) -> Option<kition_pdf_cos::Document> {
    use std::collections::BTreeSet;

    use kition_pdf_cos::{ObjRef, Object, XrefEntry};

    let same_entry = |num: u32| {
        let entry = file.xref_entry(num);
        entry == view.xref_entry(num)
            && match entry {
                Some(XrefEntry::InStream { stream, .. }) => file.xref_entry(stream) == view.xref_entry(stream),
                _ => true,
            }
    };
    let live: BTreeSet<u32> = file.object_numbers().into_iter().collect();
    let was: BTreeSet<u32> = view.object_numbers().into_iter().collect();
    let mut after = view.clone();
    for num in live.union(&was).copied().filter(|num| !same_entry(*num)) {
        let generation = file.generation(num);
        if live.contains(&num) {
            let object = file.try_get(num).ok()?;
            // The update's own cross-reference and object streams are how it is stored, not
            // content: the next save writes its own.
            if matches!(&*object, Object::Stream(stream) if matches!(stream.dict.name(b"Type"), Some(b"XRef" | b"ObjStm"))) {
                continue;
            }
            let unchanged = was.contains(&num) && view.generation(num) == generation && view.try_get(num).ok().is_some_and(|old| old == object);
            if !unchanged {
                after.set(ObjRef { num, generation }, (*object).clone());
            }
        } else {
            after.set_freed(num, generation);
        }
    }
    *after.trailer_mut() = file.trailer().clone();
    after.raise_next_num(file.next_num());
    Some(after)
}
