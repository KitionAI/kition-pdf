//! [`PdfSession`]: one PDF's KDM state, its [`PdfModel`] view and its blobs, for the engine's
//! command bridge.
//!
//! The engine keeps its own blob store so it can send and reclaim PDF data.
//! [`PdfSession::record`] writes an edit as one transaction and adopts the edited PDF.
//! After a merge, the session removes entries from the old file and reloads the view.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use kition_kit::kdm::{ActorId, DocId, KdmError, KdmState, ObjectId, Origin, Tx, UndoScope, Version};
use kition_kit::session::{BlobSource, Damage, KitModel, MemoryBlobs};
use kition_pdf_cos::Document;

use crate::blob_gc::{BlobIndex, Moved, StepBase};
use crate::read::{Bases, read_document};
use crate::validate::drop_stale;
use crate::write::{Written, base_max, rebase, write_changes, write_document};
use crate::{Ids, PdfModel, Result, kit_err, same_bytes};

/// One open PDF as a KDM state and the engine's view of it. See the module docs.
pub struct PdfSession {
    live: bool,
    kdm_state: KdmState,
    model: PdfModel,
    blobs: MemoryBlobs,
    /// Which blobs are still needed ([`crate::blob_gc`]); the rest are dropped after each change.
    index: BlobIndex,
    /// The hashes each record, import, undo and redo started referencing, with the version right
    /// after it, for [`PdfSession::blobs_since`] (Kition Photo's blob log: chronological, so
    /// `since` cleanly splits it into "already has" and "needs"; trimmed with the store).
    blob_log: Vec<(Version, Vec<String>)>,
    /// Overlay entries of an old epoch the repair dropped ([`PdfSession::dropped`]).
    dropped: u64,
    /// What the last record wrote (for tests and diagnostics).
    last: Written,
    /// What everything beside the KDM state was when the open undo group began ([`PdfSession::begin_group`]).
    group: Option<Box<Group>>,
}

/// The parts of a [`PdfSession`] an undo group's changes move with the KDM state.
struct Group {
    doc: Document,
    pristine: Document,
    ids: Ids,
    blobs: MemoryBlobs,
    index: BlobIndex,
    blob_log: Vec<(Version, Vec<String>)>,
    dropped: u64,
    last: Written,
}

impl std::fmt::Debug for PdfSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PdfSession").field("doc", &self.kdm_state.doc_id()).field("actor", &self.kdm_state.actor()).finish_non_exhaustive()
    }
}

/// `doc`'s base opened afresh: `doc` itself when it has no edits (freshly opened or rewritten).
fn pristine_of(doc: &Document, password: Option<&str>) -> Result<Document> {
    if !doc.is_modified() {
        return Ok(doc.clone());
    }
    Document::open_with_password(doc.bytes().clone(), password).map_err(kit_err)
}

enum WriteMode {
    Changes,
    Rebase,
    AnnotationText,
}

impl PdfSession {
    /// A new KDM state holding `doc` (opened from bytes; protected bases open with `password`),
    /// written in its creating transaction (not an undo step). The view is `doc` itself, with
    /// its own object numbers.
    pub fn create(doc: &Document, password: Option<&str>) -> Result<Self> {
        Self::create_as(doc, password, crate::identity::of(doc))
    }

    /// [`PdfSession::create`] under the document id `doc_id` (a file carries none,
    /// [`crate::identity`]).
    pub fn create_as(doc: &Document, password: Option<&str>, doc_id: DocId) -> Result<Self> {
        if doc.bytes().is_empty() {
            return Err(kit_err("a document made in memory has no base file to replicate; save it first"));
        }
        let pristine = pristine_of(doc, password)?;
        let actor = ActorId::random();
        let mut blobs = MemoryBlobs::default();
        let mut ids = Ids::new(actor.get());
        let (mut kdm_state, written) = KdmState::create_with(PdfModel::schema(), doc_id, actor, &Origin::system("create"), |tx| {
            write_document(tx, doc, &pristine, &mut ids, &mut blobs)
        })
        .map_err(kit_err)?;
        kdm_state.take_changed();
        let index = BlobIndex::build(&kdm_state);
        let mut bases = Bases::default();
        bases.insert(blobs_hash(&kdm_state), pristine.clone());
        let model = PdfModel::from_parts(doc.clone(), pristine, ids, bases, password.map(str::to_owned));
        Ok(Self { live: false, kdm_state, model, blobs, index, blob_log: Vec::new(), dropped: 0, last: written, group: None })
    }

    /// Opens a snapshot (or a full change export) of another KDM state as a new KDM state of a fresh
    /// actor. `blobs` must hold the blobs it references; a protected base opens with `password`.
    pub fn open_snapshot(bytes: &[u8], blobs: MemoryBlobs, password: Option<&str>) -> Result<Self> {
        let mut kdm_state = KdmState::load(PdfModel::schema(), bytes, ActorId::random()).map_err(kit_err)?;
        kdm_state.take_changed();
        let model = PdfModel::read(&kdm_state, &blobs, password)?;
        let index = BlobIndex::build(&kdm_state);
        let last = Written::default();
        let mut session = Self { live: false, kdm_state, model, blobs, index, blob_log: Vec::new(), dropped: 0, last, group: None };
        session.index.collect_garbage(&mut session.blobs);
        Ok(session)
    }

    /// A copy that shares nothing it can change, for a plan of what edits would do
    /// (`KitDocument::fork_for_premises`): the same state, version, view and object numbers, under an
    /// actor of its own and with no step to undo. The base and the stream data are shared, never
    /// copied: a PDF may be hundreds of megabytes.
    pub fn fork(&self) -> Result<Self> {
        let actor = ActorId::random();
        let kdm_state = self.kdm_state.fork(actor).map_err(kit_err)?;
        let index = BlobIndex::build(&kdm_state);
        Ok(Self {
            live: false,
            kdm_state,
            model: self.model.fork(actor),
            blobs: self.blobs.clone(),
            index,
            blob_log: Vec::new(),
            dropped: 0,
            last: Written::default(),
            group: None,
        })
    }

    /// The view: the document as of the last record, undo, redo or import.
    pub fn document(&self) -> &Document {
        &self.model.doc
    }

    pub fn model(&self) -> &PdfModel {
        &self.model
    }

    /// The password protected bases open with (a peer's rebase onto a protected file needs it).
    pub fn set_password(&mut self, password: Option<String>) {
        self.model.set_password(password);
    }

    /// The typed objects of the view, objects without a stored id named by their overlay keys
    /// (as the KDM state holds them).
    pub fn projection(&self) -> crate::projection::Projection {
        crate::projection::project_keyed(&self.model.doc, &crate::projection::keyer(self.model.ids()))
    }

    /// The overlay key of object `num` of the view (its number for an object of the base).
    pub fn key_of(&self, num: u32) -> String {
        self.model.ids().known_key(num).unwrap_or_else(|| num.to_string())
    }

    /// What the last record wrote: the overlay keys, and whether it was a rebase.
    pub fn last_written(&self) -> &Written {
        &self.last
    }

    /// How many entries this session dropped because they belong to another version of the file.
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Writes what differs between the view and `after` as one transaction of `origin`, then
    /// makes `after` the view: overlay entries, or a rebase when `after` sits on other bytes (a
    /// full rewrite). Answers how many undo steps that made: 1, or 0 when nothing replicated
    /// changed, `origin` is a `system`/`import` one (never an undo step) or the change joined the
    /// open group's step ([`PdfSession::begin_group`]). On failure nothing is written and the view
    /// is unchanged.
    pub fn record(&mut self, origin: &Origin, after: &Document) -> Result<u32> {
        let pristine_after = if same_bytes(self.model.doc.bytes(), after.bytes()) { None } else { Some(pristine_of(after, self.model.password())?) };
        self.write(origin, after, pristine_after, WriteMode::Changes)
    }

    /// Rebases the KDM state onto `doc`'s bytes (a new epoch) even when the view already sits on
    /// them: a signed file, whose bytes every peer must have exactly.
    pub fn rebase(&mut self, origin: &Origin, doc: &Document) -> Result<u32> {
        let pristine = pristine_of(doc, self.model.password())?;
        self.write(origin, doc, Some(pristine), WriteMode::Rebase)
    }

    /// Typing changes the projected text. Replaying a complete annotation dictionary here
    /// would restore the old frame after another editor moved or restyled it.
    pub fn record_annotation_text(&mut self, origin: &Origin, after: &Document) -> Result<u32> {
        self.write(origin, after, None, WriteMode::AnnotationText)
    }

    fn write(&mut self, origin: &Origin, after: &Document, pristine_after: Option<Document>, mode: WriteMode) -> Result<u32> {
        let mut ids = self.model.ids().clone();
        let version = self.kdm_state.version();
        let scope = UndoScope::of(origin.kind);
        let (step, epoch) = (scope.map(|scope| self.kdm_state.undo_step(scope)), epoch_of(&self.kdm_state));
        let (model, blobs) = (&self.model, &mut self.blobs);
        let result = self.kdm_state.transact(origin, |tx| match (&pristine_after, mode) {
            (_, WriteMode::AnnotationText) => {
                crate::projection::sync(tx, after, &ids)?;
                Ok(Written::default())
            }
            (Some(pristine), WriteMode::Rebase) => rebase(tx, after, pristine, &mut ids, blobs),
            _ => write_changes(tx, &model.doc, after, &model.pristine, pristine_after.as_ref(), &mut ids, blobs),
        });
        let changed = self.kdm_state.take_changed();
        let written = match result {
            Ok(written) => written,
            Err(error) => {
                self.index.collect_garbage(&mut self.blobs);
                return Err(kit_err(error));
            }
        };
        let moved = self.index.update(&self.kdm_state, &changed);
        if let Some(pristine) = &pristine_after {
            let hash = blobs_hash(&self.kdm_state);
            self.model.bases_mut().insert(hash, pristine.clone());
        }
        self.model.adopt(after.clone(), ids, pristine_after);
        self.last = written;
        let scope = scope.filter(|_| self.kdm_state.version() != version);
        self.log_added(moved.added.iter().cloned());
        let made = scope.is_some_and(|scope| Some(self.kdm_state.undo_step(scope)) != step);
        if let Some(scope) = scope {
            let rebased = !made && matches!(self.index.base(scope, true), Some(StepBase::Replaced(_)));
            let base = if rebased { Some(StepBase::Replaced(overlay_of(&self.kdm_state))) } else { self.replaced(&epoch) };
            let base = base.unwrap_or(StepBase::Of(epoch));
            if made {
                self.index.push_step(scope, moved, base);
            } else {
                self.index.join_step(scope, moved, base);
            }
        }
        self.index.collect_garbage(&mut self.blobs);
        Ok(u32::from(made))
    }

    /// The base of a step that replaced the one of `epoch`; `None` when the base is still that.
    fn replaced(&self, epoch: &Option<String>) -> Option<StepBase> {
        (epoch_of(&self.kdm_state) != *epoch).then(|| StepBase::Replaced(overlay_of(&self.kdm_state)))
    }

    /// Starts an undo group (`KdmState::begin_undo_group`): the changes of a scope until it ends are one step.
    /// Answers whether it did: not inside another.
    pub fn begin_group(&mut self) -> bool {
        if self.kdm_state.begin_undo_group().is_err() {
            return false;
        }
        self.group = Some(Box::new(Group {
            doc: self.model.doc.clone(),
            pristine: self.model.pristine().clone(),
            ids: self.model.ids().clone(),
            blobs: self.blobs.clone(),
            index: self.index.clone(),
            blob_log: self.blob_log.clone(),
            dropped: self.dropped,
            last: self.last.clone(),
        }));
        true
    }

    /// Whether an undo group is open.
    pub fn in_group(&self) -> bool {
        self.group.is_some()
    }

    /// Ends the open undo group, if there is one.
    pub fn end_group(&mut self) {
        if self.group.take().is_some() {
            self.kdm_state.end_undo_group();
        }
    }

    /// Takes the open undo group back as if it had never been opened, what could be redone before it included
    /// (`KdmState::cancel_undo_group`). Answers whether it did: `false`, the group ended with its changes left,
    /// when others' changes came in since it began.
    pub fn cancel_group(&mut self) -> bool {
        let Some(group) = self.group.take() else { return false };
        if self.kdm_state.cancel_undo_group().is_err() {
            self.kdm_state.end_undo_group();
            return false;
        }
        self.kdm_state.take_changed();
        let Group { doc, pristine, ids, blobs, index, blob_log, dropped, last } = *group;
        self.model.adopt(doc, ids, Some(pristine));
        (self.blobs, self.index, self.blob_log, self.dropped, self.last) = (blobs, index, blob_log, dropped, last);
        true
    }

    /// Takes `doc` as the view without writing anything: the file the view was just saved to
    /// (its bytes the base's with the view's edits appended, the same objects under the same
    /// numbers), so the next edit diffs against it and the next save appends to it. The KDM state
    /// keeps its base: an undo past the save still finds what it undoes.
    pub fn adopt_local(&mut self, doc: Document) {
        let ids = self.model.ids().clone();
        self.model.adopt(doc, ids, None);
    }

    /// When the saved `file` holds the view (see [`crate::held`]), the numbering of the view's
    /// added objects in it (view number → file number).
    pub fn holds(&self, file: &Arc<Vec<u8>>) -> Option<HashMap<u32, u32>> {
        let max = base_max(self.model.pristine());
        // A locally acknowledged view stores edits in its physical base, so its
        // overlay no longer describes all differences from the KDM state base. Rebuild
        // that logical overlay with cloned numbering; a failed read cannot hold a file.
        let mut bases = self.model.bases().clone();
        let mut ids = self.model.ids().clone();
        let (logical, _) = read_document(&self.kdm_state, &self.blobs, &mut bases, &mut ids, self.model.password()).ok()?;
        crate::held::match_saved(&logical, self.model.pristine(), max, file, self.model.password())
    }

    /// Takes the saved `file` (opened as `doc`) as the view, its added objects numbered as
    /// [`PdfSession::holds`] found them: the next save appends to it.
    pub fn adopt_file(&mut self, doc: Document, numbering: &HashMap<u32, u32>) {
        let mut ids = self.model.ids().clone();
        let added: Vec<(String, u32)> = ids.added().map(|(key, num)| (key.to_owned(), num)).collect();
        ids.clear_added();
        let first_free = doc.next_num();
        let mut next = first_free;
        for (key, num) in added {
            let num = match numbering.get(&num) {
                Some(found) => *found,
                None => {
                    // Not in the view (deleted since): a number nothing in the file uses.
                    let free = next;
                    next = next.saturating_add(1);
                    free
                }
            };
            ids.bind(&key, num);
        }
        // The file's next objects, this session's or another program's, may take the numbers of
        // the objects the view does not have, as after any read of the view.
        ids.retire_from(first_free);
        self.model.adopt(doc, ids, None);
    }

    /// Undoes this KDM state's last step of the person (never an import or a repair), repairs the
    /// result and reloads the view. Answers whether there was one, and the damage.
    pub fn undo(&mut self) -> Result<(bool, Damage)> {
        self.undo_in(UndoScope::Person)
    }

    pub fn redo(&mut self) -> Result<(bool, Damage)> {
        self.redo_in(UndoScope::Person)
    }

    /// [`PdfSession::undo`] in `scope` (KitModel M12a): the person's and the agents' steps on this
    /// KDM state are separate histories.
    pub fn undo_in(&mut self, scope: UndoScope) -> Result<(bool, Damage)> {
        self.step_in(scope, true).map(|(_, done, damage)| (done, damage))
    }

    pub fn redo_in(&mut self, scope: UndoScope) -> Result<(bool, Damage)> {
        self.step_in(scope, false).map(|(_, done, damage)| (done, damage))
    }

    /// One undo (`undo`) or redo in `scope`, answering how many steps it took off its stack (the
    /// steps the KDM state passed over, whose objects are gone since, and the one taken back:
    /// `UndoOutcome::steps`), whether one was taken back, and the damage. A step passed over
    /// leaves the stack for good; what it replayed joins the step taken back, one step on the
    /// other stack. Refused, changing nothing, when edits would be lost with it ([`PdfSession::stays`]).
    pub fn step_in(&mut self, scope: UndoScope, undo: bool) -> Result<(usize, bool, Damage)> {
        let can = if undo { self.can_undo_in(scope) } else { self.can_redo_in(scope) };
        if !can {
            return Ok((0, false, Damage::None));
        }
        if let Some(why) = self.stays(scope, undo) {
            return Err(kit_err(why));
        }
        self.group = None;
        let epoch = epoch_of(&self.kdm_state);
        // The steps of the other stack: one that only kept what others wrote since leaves none there.
        let other = |kdm_state: &KdmState| if undo { kdm_state.redo_depth(scope) as u64 } else { kdm_state.undo_step(scope) };
        let before = other(&self.kdm_state);
        let steps = if undo { self.kdm_state.undo_in(scope) } else { self.kdm_state.redo_in(scope) }.map_err(kit_err)?.steps();
        let done = other(&self.kdm_state) != before;
        let (damage, moved, _) = self.settle(None);
        if steps > 0 {
            self.log_added(moved.added.iter().cloned());
            let left = self.replaced(&epoch);
            self.index.stepped(scope, moved, steps, done, undo, left);
        }
        self.index.collect_garbage(&mut self.blobs);
        Ok((steps, done, damage?))
    }

    /// Why the next undo (`undo`) or redo of `scope` is not taken, if it is not: the edits of one base have no
    /// place in another. A full rewrite of the file stays as it is while the document has edits made since, by the
    /// other scope, a host or a collaborator ([`UNDER_LATER_EDITS`]), and an edit is not done again on another base
    /// than its own ([`OF_ANOTHER_BASE`]).
    pub fn stays(&self, scope: UndoScope, undo: bool) -> Option<&'static str> {
        match self.index.base(scope, undo)? {
            StepBase::Replaced(left) => (*left != overlay_of(&self.kdm_state)).then_some(UNDER_LATER_EDITS),
            StepBase::Of(epoch) => (!undo && *epoch != epoch_of(&self.kdm_state)).then_some(OF_ANOTHER_BASE),
        }
    }

    /// Whether the person has an undo step to take: one of this KDM state's, not trimmed by
    /// [`PdfSession::retain_steps`].
    pub fn can_undo(&self) -> bool {
        self.can_undo_in(UndoScope::Person)
    }

    pub fn can_redo(&self) -> bool {
        self.can_redo_in(UndoScope::Person)
    }

    pub fn can_undo_in(&self, scope: UndoScope) -> bool {
        self.kdm_state.can_undo_in(scope) && self.index.base(scope, true).is_some()
    }

    pub fn can_redo_in(&self, scope: UndoScope) -> bool {
        self.kdm_state.can_redo_in(scope) && self.index.base(scope, false).is_some()
    }

    /// Keeps only the newest `undo` undo steps and the next `redo` redo steps reachable (the
    /// engine history's own) and drops the blobs only older steps needed: the KDM state has no
    /// limit of its own, so this is what keeps a long session's bases and streams bounded.
    pub fn retain_steps(&mut self, undo: usize, redo: usize) {
        self.index.retain(undo, redo);
        self.index.collect_garbage(&mut self.blobs);
        let blobs = &self.blobs;
        self.blob_log.retain(|(_, hashes)| hashes.iter().any(|hash| blobs.0.contains_key(hash)));
    }

    /// Undo and redo steps reachable, as [`PdfSession::retain_steps`] left them.
    pub fn steps(&self) -> (usize, usize) {
        (self.index.undo_steps(), self.index.redo_steps())
    }

    /// Imports remote or stored changes (their blobs added first, [`PdfSession::add_blobs`]),
    /// repairs the merged state and reloads the view. An import whose repair or view load fails
    /// has still imported its changes: [`PdfSession::view_loaded`] tells whether the view
    /// followed.
    pub fn import_changes(&mut self, bytes: &[u8]) -> Result<Damage> {
        if let Some(request) = kition_kit::kdm::live_port::LiveRequest::from_import(bytes) {
            let starting = matches!(&request, kition_kit::kdm::live_port::LiveRequest::Start(_));
            // A batch can replay several local edits. Count their repairs only if the whole batch succeeds.
            let mut dropped = 0u64;
            let changed = request
                .apply(&mut self.kdm_state, |tx, changed| {
                    dropped = dropped.saturating_add(drop_stale(tx, changed)?);
                    Ok(())
                })
                .map_err(kit_err)?;
            self.dropped = self.dropped.saturating_add(dropped);
            self.live |= starting;
            self.kdm_state.take_changed();
            let moved = self.index.update(&self.kdm_state, &changed);
            self.log_added(moved.added);
            self.index.imported();
            self.index.collect_garbage(&mut self.blobs);
            let damage = self.refresh(&changed)?;
            if dropped > 0 {
                // Remove the dropped edits from the page and comment lists sent with our pending changes.
                self.sync_projection(&mut None)?;
            }
            return Ok(damage);
        }
        self.kdm_state.import_changes(bytes).map_err(kit_err)?;
        let (damage, moved, _) = self.settle(None);
        self.log_added(moved.added.iter().cloned());
        self.index.imported();
        self.index.collect_garbage(&mut self.blobs);
        damage
    }

    /// Takes a draft's changes (made on a fork of this KDM state) in as one transaction of `origin`
    /// (`KdmState::merge_changes_repaired`, the kit's repair inside it): one undo step of the
    /// person's unless `origin` is a `system` or `import` one, even for an agent's draft (M12a).
    /// Reloads the view as an import does; add the draft's blobs first
    /// ([`PdfSession::add_blobs`]). The projection sync the reloaded view needs joins the merge's
    /// step ([`PdfSession::settle`]), so one undo gives back the exact state before it. Answers
    /// the undo scope the step went to (`None`: no step, also when the merge with its repair left
    /// the document as it was) and the damage. A refused merge changes nothing.
    ///
    /// Refused too, before the KDM's rules are asked, is a draft whose edits the document could
    /// not keep ([`PdfSession::merged_state`]): one made against an older base than the
    /// document's (a full rewrite since: applying redactions, sanitizing, changing security,
    /// signing), and one that rewrote the file in full while the document was edited. The overlay
    /// entries either brings are of another base than the merged one, and the repair would delete
    /// them without a word.
    pub fn merge_changes(&mut self, bytes: &[u8], origin: &Origin) -> Result<(Option<UndoScope>, Damage)> {
        self.check_draft(bytes)?;
        let before = (self.kdm_state.version(), epoch_of(&self.kdm_state));
        let merged = self.kdm_state.merge_changes_repaired(bytes, origin, repair).map_err(kit_err)?;
        self.took_in(&before, merged.scope)
    }

    /// What merging a draft's changes would make of the replicated state, changing nothing: the
    /// merge with the kit's repair inside it (`KdmState::merged_state_repaired`), so it is the state
    /// [`PdfSession::merge_changes`] gives. Refuses what [`PdfSession::merge_changes`] refuses: a
    /// draft made against an older base than the document's ([`REWRITTEN_SINCE`]), checked first,
    /// then what the KDM's rules refuse, then a merge that would hold overlay entries of another
    /// base than its own ([`REWRITE_LOSES_EDITS`]).
    pub fn merged_state(&self, bytes: &[u8]) -> Result<serde_json::Value> {
        self.check_draft(bytes)?;
        self.kdm_state.merged_state_repaired(bytes, repair).map_err(kit_err)
    }

    /// What merging a draft's changes would change in the replicated state now (a draft's
    /// comparison, `compareChanges`), changing nothing: the merge with the kit's repair inside it
    /// (`KdmState::compare_changes_repaired`), so it is what accepting the draft gives. Refuses what
    /// [`PdfSession::merge_changes`] refuses.
    pub fn compare_changes(&self, bytes: &[u8]) -> Result<kition_kit::kdm::diff::StateDiff> {
        self.check_draft(bytes)?;
        self.kdm_state.compare_changes_repaired(bytes, repair).map_err(kit_err)
    }

    /// Refuses a draft the document could not keep: one made against an older base than the
    /// document's ([`REWRITTEN_SINCE`]), checked first, then what the KDM's rules refuse, then a
    /// merge that would hold overlay entries of another base than its own
    /// ([`REWRITE_LOSES_EDITS`]: the repair would delete them without a word, so the merge is
    /// read without it).
    fn check_draft(&self, bytes: &[u8]) -> Result<()> {
        if self.draft_base_epoch(bytes).is_some_and(|then| Some(then) != epoch_of(&self.kdm_state)) {
            return Err(kit_err(REWRITTEN_SINCE));
        }
        let merged = self.kdm_state.merged_state(bytes).map_err(kit_err)?;
        let stale = stale_in(&merged);
        if !stale.is_empty() {
            return Err(kit_err(format!("{REWRITE_LOSES_EDITS} (the overlay entries {})", stale.join(", "))));
        }
        Ok(())
    }

    /// The base (its epoch) a draft's `changes` were made against: the epoch at the version of
    /// this KDM state they follow. `None` when they are not changes of this KDM state's line, follow
    /// its current version, or follow one its log no longer holds: the KDM's merge then applies
    /// or refuses them by its own rules.
    fn draft_base_epoch(&self, changes: &[u8]) -> Option<String> {
        let value: serde_json::Value = serde_json::from_slice(changes).ok()?;
        let seq = value.get("after")?.get("seq")?.as_u64()?;
        let lineage = value.get("lineage")?.as_str()?.replace('-', "");
        let now = self.kdm_state.version().encode();
        let (line, at) = now.split_at_checked(16)?;
        let hex: String = line.iter().map(|byte| format!("{byte:02x}")).collect();
        if !hex.eq_ignore_ascii_case(&lineage) || seq >= u64::from_be_bytes(at.try_into().ok()?) {
            return None;
        }
        let version = Version::decode(&[line, &seq.to_be_bytes()].concat()).ok()?;
        epoch_of(&self.kdm_state.fork_at(&version, ActorId::random()).ok()?)
    }

    /// Writes the state `snapshot` holds (a snapshot or the content of this document, as a host's
    /// checkpoint keeps it) over the KDM state as one transaction of `origin`, by object id
    /// (`kition_kit::session::write_state`), so every object the two share keeps its id: one undo
    /// step of its scope unless `origin` is a `system` or `import` one. Nothing changes when the
    /// states are equal. Refuses another document's snapshot. Add the blobs it references first.
    /// The kit's repair runs inside the same transaction, and the projection sync joins its step;
    /// a restore that with its repair leaves the state as it was records nothing. Answers the
    /// undo scope the step went to (`None`: no step) and the damage.
    pub fn restore_state(&mut self, snapshot: &[u8], origin: &Origin) -> Result<(Option<UndoScope>, Damage)> {
        let schema = PdfModel::schema();
        let loaded = KdmState::load(Arc::clone(&schema), snapshot, ActorId::random()).map_err(kit_err)?;
        if loaded.doc_id() != self.kdm_state.doc_id() {
            return Err(kit_err(KdmError::WrongDocument { expected: self.kdm_state.doc_id().to_string(), found: loaded.doc_id().to_string() }));
        }
        let (now, then) = (kition_kit::session::state(&self.kdm_state)?, kition_kit::session::state(&loaded)?);
        if now == then {
            return Ok((None, Damage::None));
        }
        let before = (self.kdm_state.version(), epoch_of(&self.kdm_state));
        let result = self.kdm_state.transact_unless_unchanged(origin, |tx| {
            kition_kit::session::write_state(tx, &schema, &now, &then).map_err(crate::kdm_err)?;
            // The repair reads only the root (its epoch and overlay): asked about it, it finds
            // whatever the restore wrote there.
            drop_stale(tx, &BTreeSet::from([crate::root_id()]))
        });
        let changed = match result {
            Ok((dropped, true)) => {
                self.dropped = self.dropped.saturating_add(dropped);
                true
            }
            Ok((_, false)) => false,
            Err(error) => {
                self.kdm_state.take_changed();
                return Err(kit_err(error));
            }
        };
        self.took_in(&before, changed.then(|| UndoScope::of(origin.kind)).flatten())
    }

    /// After a merge or a restore wrote one transaction since `before` (the version and the epoch), recorded as a step of
    /// `step` (`None`: no step: it changed nothing, or its origin is a `system` or `import` one):
    /// repairs and reloads the view as an import does, the repair's and the projection's writes
    /// joining that step, and counts the step. Answers the scope the step is in (`None` when there
    /// is none, also when the follow-up writes left it changing nothing and the KDM state dropped
    /// it). A failed repair or view load is the error, as an import's is; the transaction stays
    /// ([`PdfSession::view_loaded`] tells whether the view followed).
    fn took_in(&mut self, before: &(Version, Option<String>), step: Option<UndoScope>) -> Result<(Option<UndoScope>, Damage)> {
        let wrote = self.kdm_state.version() != before.0;
        let (damage, moved, step) = self.settle(step.filter(|_| wrote));
        self.log_added(moved.added.iter().cloned());
        if let Some(scope) = step {
            let base = self.replaced(&before.1).unwrap_or_else(|| StepBase::Of(before.1.clone()));
            self.index.push_step(scope, moved, base);
        }
        self.index.imported();
        self.index.collect_garbage(&mut self.blobs);
        damage.map(|damage| (step, damage))
    }

    /// Whether the KDM state as it is now reads as a view (its base present and opening).
    pub fn view_loaded(&self) -> bool {
        let mut bases = self.model.bases().clone();
        let mut ids = self.model.ids().clone();
        read_document(&self.kdm_state, &self.blobs, &mut bases, &mut ids, self.model.password()).is_ok()
    }

    /// The blobs a peer at `since` needs to reach this session's current state (Kition Photo's
    /// `blobs_since`): the hashes logged for a version `since` does not include, still in the
    /// store. An empty `since` answers every blob the current state references (a creating
    /// transaction or a snapshot is never logged).
    pub fn blobs_since(&self, since: &Version) -> Vec<(String, Arc<[u8]>)> {
        if *since == Version::empty() {
            return self.index.referenced().into_iter().filter_map(|hash| self.blobs.0.get(&hash).cloned().map(|bytes| (hash, bytes))).collect();
        }
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for (version, hashes) in &self.blob_log {
            if since.includes(version) {
                continue;
            }
            for hash in hashes {
                if seen.insert(hash.clone())
                    && let Some(bytes) = self.blobs.0.get(hash)
                {
                    out.push((hash.clone(), bytes.clone()));
                }
            }
        }
        out
    }

    fn log_added(&mut self, added: impl IntoIterator<Item = String>) {
        let added: Vec<String> = added.into_iter().collect();
        if !added.is_empty() {
            self.blob_log.push((self.kdm_state.version(), added));
        }
    }

    pub fn is_live(&self) -> bool {
        self.live
    }

    /// Sessions allocate local COS numbers in edit order. A shared checkpoint allocates
    /// them in KDM state key order and uses the metadata in the ordered document.
    pub fn live_file(&self) -> Result<Vec<u8>> {
        let mut bases = self.model.bases().clone();
        let (doc, pristine) = read_document(&self.kdm_state, &self.blobs, &mut bases, &mut Ids::default(), self.model.password()).map_err(kit_err)?;
        if !doc.is_modified() && crate::write::same_trailer(doc.trailer(), pristine.trailer()) {
            return Ok(doc.bytes().as_ref().clone());
        }
        kition_pdf_cos::write_incremental(&doc, &kition_pdf_cos::SaveOptions::default()).map_err(kit_err)
    }

    pub fn export_changes(&self, since: &Version) -> Result<Vec<u8>> {
        self.kdm_state.export_changes(since).map_err(kit_err)
    }

    pub fn version(&self) -> Version {
        self.kdm_state.version()
    }

    pub fn snapshot(&self) -> Result<Vec<u8>> {
        self.kdm_state.snapshot().map_err(kit_err)
    }

    pub fn state_hash(&self) -> Result<String> {
        self.kdm_state.state_hash().map_err(kit_err)
    }

    pub fn doc_id(&self) -> DocId {
        self.kdm_state.doc_id()
    }

    pub fn kdm_state(&self) -> &KdmState {
        &self.kdm_state
    }

    /// The blobs the KDM state references or an undo, redo or pending import can still need.
    pub fn blobs(&self) -> &MemoryBlobs {
        &self.blobs
    }

    /// Adds blobs (from a peer, before importing its changes): kept until the next import.
    pub fn add_blobs(&mut self, blobs: &MemoryBlobs) {
        for (hash, bytes) in &blobs.0 {
            self.blobs.0.entry(hash.clone()).or_insert_with(|| bytes.clone());
        }
        self.index.protect(blobs.0.keys().cloned());
    }

    /// As `KitSession`'s: repairs what changed in a `system` transaction, then reloads the view;
    /// the view follows the KDM state even if the repair fails. Counts the stale entries the repair
    /// drops, and answers which blobs moved (the index is updated either way). With `step` (a
    /// merge or a restore just recorded a step of that scope) the repair and the projection sync
    /// join that step (`KdmState::transact_in_step`, data model 6.6 D9), so one undo of it gives
    /// back the exact state before it; else (an import, an undo, a redo, a change recording no
    /// step) they are `system` changes of their own, no undo step. Answers the step's scope after
    /// them too (`None` when there is none or they left it changing nothing).
    fn settle(&mut self, mut step: Option<UndoScope>) -> (Result<Damage>, Moved, Option<UndoScope>) {
        let mut changed = self.kdm_state.take_changed();
        let repaired = if changed.is_empty() {
            Ok(())
        } else {
            system_write(&mut self.kdm_state, &mut step, |tx| drop_stale(tx, &changed))
                .map(|dropped| self.dropped = self.dropped.saturating_add(dropped))
                .map_err(kit_err)
        };
        changed.extend(self.kdm_state.take_changed());
        let moved = self.index.update(&self.kdm_state, &changed);
        let damage = self.refresh(&changed).and_then(|damage| {
            repaired?;
            self.sync_projection(&mut step)?;
            Ok(damage)
        });
        (damage, moved, step)
    }

    /// Keep the typed objects in step with the PDF after a repair.
    fn sync_projection(&mut self, step: &mut Option<UndoScope>) -> Result<()> {
        let (doc, ids) = (&self.model.doc, self.model.ids());
        if crate::projection::differs(&self.kdm_state, doc, ids) {
            let result = system_write(&mut self.kdm_state, step, |tx| crate::projection::sync(tx, doc, ids));
            self.kdm_state.take_changed();
            result.map_err(kit_err)?;
        }
        Ok(())
    }

    fn refresh(&mut self, changed: &BTreeSet<ObjectId>) -> Result<Damage> {
        if changed.is_empty() {
            return Ok(Damage::None);
        }
        let blobs: &dyn BlobSource = &self.blobs;
        self.model.apply(&self.kdm_state, changed, blobs)
    }
}

/// Why a draft made against an older base than the document's is refused
/// ([`PdfSession::merged_state`]); the editor shows it.
pub const REWRITTEN_SINCE: &str = "the document was rewritten since this draft was made (applying redactions, sanitizing, changing its security or signing renumbers every object), so the draft's edits no longer fit it; make the draft again on the document as it is now";

/// Why a full rewrite is not taken back, or done again, under later edits ([`PdfSession::stays`]).
pub const UNDER_LATER_EDITS: &str = "this step writes the whole file anew, and the document was edited since: those edits would be lost with it; take them back first, or keep the document as it is";

/// Why an edit is not done again after a full rewrite, or after one was taken back ([`PdfSession::stays`]).
pub const OF_ANOTHER_BASE: &str = "the whole file was written anew since this step was taken back, or the file before that came back, and the step no longer fits it; make the change again";

/// Why a draft that rewrote the file in full while the document was edited is refused.
pub const REWRITE_LOSES_EDITS: &str = "the draft rewrites the whole file and the document was edited since the draft was made: merging would lose those edits; make the draft again on the document as it is now";

/// Repair a draft inside its merge so one Undo takes back the whole change.
fn repair(tx: &mut Tx<'_>, changed: &BTreeSet<ObjectId>) -> kition_kit::kdm::Result<()> {
    drop_stale(tx, changed).map(|_| ())
}

/// One `system` write of the repair after a change: into the undo step of `step` when there is
/// one (`KdmState::transact_in_step`; `step` becomes `None` when the step, with it, now changes
/// nothing and was dropped), else a change of its own (`KdmState::transact`, no undo step).
fn system_write<R>(
    kdm_state: &mut KdmState,
    step: &mut Option<UndoScope>,
    f: impl FnOnce(&mut Tx<'_>) -> kition_kit::kdm::Result<R>,
) -> kition_kit::kdm::Result<R> {
    let origin = Origin::system("repair");
    match *step {
        Some(scope) => {
            let (value, kept) = kdm_state.transact_in_step(scope, &origin, f)?;
            *step = kept;
            Ok(value)
        }
        None => kdm_state.transact(&origin, f),
    }
}

/// The epoch (which base the overlay is written against) of the KDM state's root, if it has one.
fn epoch_of(kdm_state: &KdmState) -> Option<String> {
    kdm_state.get(&crate::root_id(), "epoch").ok()?.as_str().map(str::to_owned)
}

/// A rewrite also replaces page rotations and comment text that changed without a new dictionary.
fn overlay_of(kdm_state: &KdmState) -> String {
    let mut entries = kdm_state.map_entries(&crate::root_id(), "overlay").unwrap_or_default();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let bodies: Vec<_> = kdm_state.objects_of_type("Annotation").into_iter().map(|id| (id.to_string(), kdm_state.text(&id, "body").ok())).collect();
    let rotations: Vec<_> = kdm_state.objects_of_type("Page").into_iter().map(|id| (id.to_string(), kdm_state.get(&id, "rotation").ok())).collect();
    kition_kit::session::sha256_hex(&serde_json::to_vec(&(epoch_of(kdm_state), entries, bodies, rotations)).unwrap_or_default())
}

/// The overlay keys of `state` (a replicated state as JSON) whose entries were written against
/// another base than the state's own: the ones the repair ([`crate::validate`]) deletes.
fn stale_in(state: &serde_json::Value) -> Vec<String> {
    let Some(pdf) = state.get("objects").and_then(|objects| objects.get(crate::root_id().as_str())) else { return Vec::new() };
    let epoch = pdf.get("epoch").and_then(serde_json::Value::as_str);
    let Some(overlay) = pdf.get("overlay").and_then(serde_json::Value::as_object) else { return Vec::new() };
    overlay.iter().filter(|(_, entry)| entry.get("epoch").and_then(serde_json::Value::as_str) != epoch).map(|(key, _)| key.clone()).collect()
}

/// The hash of the KDM state's current base blob (empty if unreadable).
fn blobs_hash(kdm_state: &KdmState) -> String {
    crate::read::base_of(kdm_state).ok().and_then(|base| base.blob.hash().map(str::to_owned)).unwrap_or_default()
}
