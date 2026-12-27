use std::{
    collections::BTreeMap,
    fmt, fs,
    num::NonZeroUsize,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

pub(crate) const REVIEW_SCHEMA_VERSION: u32 = 1;
pub(crate) const MAX_SNIPPET_CHARS: usize = 240;
const DETACHED_HEAD_KEY: &str = "HEAD@detached";
const HEADS_REF_PREFIX: &str = "refs/heads/";

#[derive(Debug, Error, Eq, PartialEq)]
pub(crate) enum TypeError {
    #[error("worktree path must be an existing canonical absolute directory: {0}")]
    InvalidWorktreeRoot(String),
    #[error("branch key must be HEAD@detached or a full refs/heads/<branch> ref: {0}")]
    InvalidBranchKey(String),
    #[error("commit SHA must be 40 or 64 lowercase hex characters: {0}")]
    InvalidCommitSha(String),
    #[error("comment id must be non-empty lowercase hex: {0}")]
    InvalidCommentId(String),
    #[error("could not generate comment identifier: {0}")]
    CommentIdGeneration(String),
    #[error("comment body must not be empty or whitespace only")]
    EmptyCommentBody,
    #[error("line range {start}..={end} is invalid")]
    InvalidLineRange { start: usize, end: usize },
    #[error("line range {start}..={end} exceeds file line count {line_count}")]
    LineRangeOutOfBounds {
        start: usize,
        end: usize,
        line_count: usize,
    },
    #[error("published comment must carry a non-null snapshot_sha")]
    MissingPublishedSnapshotSha,
    #[error("draft comment must not carry a snapshot_sha")]
    UnexpectedDraftSnapshotSha,
    #[error("draft comment must not be marked resolved")]
    UnexpectedDraftResolved,
    #[error("file-anchored comment must not carry anchor_hash or snippet")]
    UnexpectedFileAnchorMetadata,
}

fn is_lowercase_hex(value: &str) -> bool {
    value
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct WorktreeRoot(PathBuf);

impl WorktreeRoot {
    pub(crate) fn new(path: PathBuf) -> Result<Self, TypeError> {
        let canonical = fs::canonicalize(&path)
            .map_err(|_| TypeError::InvalidWorktreeRoot(path.display().to_string()))?;
        if !canonical.is_absolute() || !canonical.is_dir() {
            return Err(TypeError::InvalidWorktreeRoot(
                canonical.display().to_string(),
            ));
        }
        Ok(Self(canonical))
    }

    pub(crate) fn as_path(&self) -> &Path {
        &self.0
    }
}

impl fmt::Display for WorktreeRoot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0.display())
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) enum BranchKey {
    Named(String),
    Detached,
}

impl BranchKey {
    pub(crate) fn named(full_ref: impl Into<String>) -> Result<Self, TypeError> {
        let full_ref = full_ref.into();
        match full_ref.strip_prefix(HEADS_REF_PREFIX) {
            Some(branch) if !branch.is_empty() => Ok(Self::Named(full_ref)),
            _ => Err(TypeError::InvalidBranchKey(full_ref)),
        }
    }

    pub(crate) fn detached() -> Self {
        Self::Detached
    }

    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::Named(full_ref) => full_ref.as_str(),
            Self::Detached => DETACHED_HEAD_KEY,
        }
    }
}

impl fmt::Display for BranchKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl Serialize for BranchKey {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for BranchKey {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(d)?;
        if raw == DETACHED_HEAD_KEY {
            Ok(Self::Detached)
        } else {
            Self::named(raw).map_err(serde::de::Error::custom)
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub(crate) struct SnapshotId(u64);

impl SnapshotId {
    pub(crate) fn new(value: u64) -> Self {
        Self(value)
    }

    pub(crate) fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize)]
pub(crate) struct CommitSha(String);

impl CommitSha {
    pub(crate) fn new(value: impl Into<String>) -> Result<Self, TypeError> {
        let value = value.into();
        if !matches!(value.len(), 40 | 64) || !is_lowercase_hex(&value) {
            return Err(TypeError::InvalidCommitSha(value));
        }
        Ok(Self(value))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn short(&self) -> &str {
        &self.0[..7]
    }
}

impl<'de> Deserialize<'de> for CommitSha {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::new(String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub(crate) struct CommentId(String);

impl CommentId {
    pub(crate) fn generate() -> Result<Self, TypeError> {
        use std::fmt::Write;
        let mut bytes = [0u8; 16];
        getrandom::getrandom(&mut bytes)
            .map_err(|e| TypeError::CommentIdGeneration(e.to_string()))?;
        let mut id = String::with_capacity(32);
        for byte in bytes {
            let _ = write!(id, "{byte:02x}");
        }
        Ok(Self(id))
    }

    pub(crate) fn new(value: impl Into<String>) -> Result<Self, TypeError> {
        let value = value.into();
        if value.is_empty() || !is_lowercase_hex(&value) {
            return Err(TypeError::InvalidCommentId(value));
        }
        Ok(Self(value))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for CommentId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::new(String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct CommentBody(String);

impl CommentBody {
    pub(crate) fn new(raw: &str) -> Result<Self, TypeError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(TypeError::EmptyCommentBody);
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for CommentBody {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Self::new(&String::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub(crate) struct SectionKey {
    pub(crate) heading_path: Vec<String>,
    pub(crate) occurrence: usize,
}

impl SectionKey {
    pub(crate) fn preamble() -> Self {
        Self {
            heading_path: Vec::new(),
            occurrence: 0,
        }
    }

    pub(crate) fn section_key_id(&self) -> String {
        serde_json::to_string(&(&self.heading_path, self.occurrence))
            .expect("section key tuple serialization cannot fail")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct LineRange {
    start_line: NonZeroUsize,
    end_line: NonZeroUsize,
}

impl LineRange {
    pub(crate) fn new(start: usize, end: usize) -> Result<Self, TypeError> {
        let (Some(start_line), Some(end_line)) = (NonZeroUsize::new(start), NonZeroUsize::new(end))
        else {
            return Err(TypeError::InvalidLineRange { start, end });
        };
        if start_line > end_line {
            return Err(TypeError::InvalidLineRange { start, end });
        }
        Ok(Self {
            start_line,
            end_line,
        })
    }

    pub(crate) fn check_bounds(&self, line_count: usize) -> Result<(), TypeError> {
        if self.end_line.get() > line_count {
            return Err(TypeError::LineRangeOutOfBounds {
                start: self.start_line.get(),
                end: self.end_line.get(),
                line_count,
            });
        }
        Ok(())
    }

    pub(crate) fn start_line(&self) -> NonZeroUsize {
        self.start_line
    }

    pub(crate) fn end_line(&self) -> NonZeroUsize {
        self.end_line
    }
}

impl<'de> Deserialize<'de> for LineRange {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Raw {
            start_line: usize,
            end_line: usize,
        }
        let raw = Raw::deserialize(d)?;
        Self::new(raw.start_line, raw.end_line).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Anchor {
    Section {
        path: String,
        #[serde(flatten)]
        key: SectionKey,
    },
    Lines {
        path: String,
        #[serde(flatten)]
        range: LineRange,
    },
    File {
        path: String,
    },
}

impl Anchor {
    pub(crate) fn path(&self) -> &str {
        match self {
            Self::Section { path, .. } | Self::Lines { path, .. } | Self::File { path } => path,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum CommentState {
    Draft,
    Published {
        snapshot_sha: CommitSha,
        resolved: bool,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub(crate) enum Severity {
    Blocker,
    Question,
    Nit,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ReviewComment {
    pub(crate) id: CommentId,
    pub(crate) created_at: String,
    pub(crate) severity: Severity,
    pub(crate) state: CommentState,
    pub(crate) body: CommentBody,
    pub(crate) anchor: Anchor,
    pub(crate) anchor_hash: Option<String>,
    pub(crate) snippet: Option<String>,
    pub(crate) orphaned: bool,
}

impl ReviewComment {
    pub(crate) fn snapshot_sha(&self) -> Option<&CommitSha> {
        match &self.state {
            CommentState::Draft => None,
            CommentState::Published { snapshot_sha, .. } => Some(snapshot_sha),
        }
    }

    pub(crate) fn is_resolved(&self) -> bool {
        match &self.state {
            CommentState::Draft => false,
            CommentState::Published { resolved, .. } => *resolved,
        }
    }
}

#[derive(Deserialize, Serialize)]
struct CommentWire {
    id: CommentId,
    created_at: String,
    severity: Severity,
    state: String,
    #[serde(default)]
    resolved: bool,
    body: CommentBody,
    anchor: Anchor,
    anchor_hash: Option<String>,
    snippet: Option<String>,
    snapshot_sha: Option<CommitSha>,
    orphaned: bool,
}

impl Serialize for ReviewComment {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (state, snapshot_sha, resolved) = match &self.state {
            CommentState::Draft => ("draft", None, false),
            CommentState::Published {
                snapshot_sha,
                resolved,
            } => ("published", Some(snapshot_sha.clone()), *resolved),
        };
        CommentWire {
            id: self.id.clone(),
            created_at: self.created_at.clone(),
            severity: self.severity,
            state: state.to_owned(),
            resolved,
            body: self.body.clone(),
            anchor: self.anchor.clone(),
            anchor_hash: self.anchor_hash.clone(),
            snippet: self.snippet.clone(),
            snapshot_sha,
            orphaned: self.orphaned,
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for ReviewComment {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let w = CommentWire::deserialize(d)?;
        let state = match (w.state.as_str(), w.snapshot_sha, w.resolved) {
            ("draft", None, false) => CommentState::Draft,
            ("draft", None, true) => {
                return Err(serde::de::Error::custom(TypeError::UnexpectedDraftResolved))
            }
            ("draft", Some(_), _) => {
                return Err(serde::de::Error::custom(
                    TypeError::UnexpectedDraftSnapshotSha,
                ))
            }
            ("published", Some(snapshot_sha), resolved) => CommentState::Published {
                snapshot_sha,
                resolved,
            },
            ("published", None, _) => {
                return Err(serde::de::Error::custom(
                    TypeError::MissingPublishedSnapshotSha,
                ))
            }
            (other, _, _) => {
                return Err(serde::de::Error::custom(format!(
                    "unknown comment state: {other}"
                )))
            }
        };
        if matches!(w.anchor, Anchor::File { .. })
            && (w.anchor_hash.is_some() || w.snippet.is_some())
        {
            return Err(serde::de::Error::custom(
                TypeError::UnexpectedFileAnchorMetadata,
            ));
        }
        Ok(Self {
            id: w.id,
            created_at: w.created_at,
            severity: w.severity,
            state,
            body: w.body,
            anchor: w.anchor,
            anchor_hash: w.anchor_hash,
            snippet: w.snippet,
            orphaned: w.orphaned,
        })
    }
}

#[derive(Debug, Error, Eq, PartialEq)]
pub(crate) enum RecordMutationError {
    #[error("Comment not found.")]
    NotFound,
    #[error("Published comments cannot be modified.")]
    AlreadyPublished,
    #[error("Only published comments can be resolved or reopened.")]
    NotPublished,
    #[error("Provide at least one of body or severity to update.")]
    EmptyUpdate,
    #[error("{0}")]
    InvalidBody(String),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct ReviewRecord {
    pub(crate) schema_version: u32,
    pub(crate) worktree: String,
    pub(crate) branch: BranchKey,
    pub(crate) sections: BTreeMap<String, BTreeMap<String, String>>,
    pub(crate) section_orders: BTreeMap<String, Vec<SectionKey>>,
    pub(crate) comments: Vec<ReviewComment>,
}

impl ReviewRecord {
    pub(crate) fn new(worktree: &WorktreeRoot, branch: BranchKey) -> Self {
        Self {
            schema_version: REVIEW_SCHEMA_VERSION,
            worktree: worktree.to_string(),
            branch,
            sections: BTreeMap::new(),
            section_orders: BTreeMap::new(),
            comments: Vec::new(),
        }
    }

    pub(crate) fn add_draft(&mut self, comment: ReviewComment) {
        self.comments.push(comment);
    }

    pub(crate) fn edit_draft(
        &mut self,
        id: &CommentId,
        raw_body: Option<&str>,
        severity: Option<Severity>,
    ) -> Result<ReviewComment, RecordMutationError> {
        let comment = self
            .comments
            .iter_mut()
            .find(|comment| &comment.id == id)
            .ok_or(RecordMutationError::NotFound)?;
        if !matches!(comment.state, CommentState::Draft) {
            return Err(RecordMutationError::AlreadyPublished);
        }
        let body = raw_body
            .map(CommentBody::new)
            .transpose()
            .map_err(|err| RecordMutationError::InvalidBody(err.to_string()))?;
        if body.is_none() && severity.is_none() {
            return Err(RecordMutationError::EmptyUpdate);
        }
        if let Some(body) = body {
            comment.body = body;
        }
        if let Some(severity) = severity {
            comment.severity = severity;
        }
        Ok(comment.clone())
    }

    pub(crate) fn delete_draft(&mut self, id: &CommentId) -> Result<(), RecordMutationError> {
        let index = self
            .comments
            .iter()
            .position(|comment| &comment.id == id)
            .ok_or(RecordMutationError::NotFound)?;
        if !matches!(self.comments[index].state, CommentState::Draft) {
            return Err(RecordMutationError::AlreadyPublished);
        }
        self.comments.remove(index);
        Ok(())
    }

    pub(crate) fn publish(
        &mut self,
        id: &CommentId,
        snapshot_sha: CommitSha,
    ) -> Result<(ReviewComment, bool), RecordMutationError> {
        let comment = self
            .comments
            .iter_mut()
            .find(|comment| &comment.id == id)
            .ok_or(RecordMutationError::NotFound)?;
        if matches!(comment.state, CommentState::Published { .. }) {
            return Ok((comment.clone(), false));
        }
        comment.state = CommentState::Published {
            snapshot_sha,
            resolved: false,
        };
        Ok((comment.clone(), true))
    }

    pub(crate) fn set_comment_resolved(
        &mut self,
        id: &CommentId,
        resolved: bool,
    ) -> Result<(ReviewComment, bool), RecordMutationError> {
        let comment = self
            .comments
            .iter_mut()
            .find(|comment| &comment.id == id)
            .ok_or(RecordMutationError::NotFound)?;
        match &mut comment.state {
            CommentState::Draft => Err(RecordMutationError::NotPublished),
            CommentState::Published {
                resolved: current, ..
            } => {
                if *current == resolved {
                    return Ok((comment.clone(), false));
                }
                *current = resolved;
                Ok((comment.clone(), true))
            }
        }
    }

    pub(crate) fn publish_all(&mut self, snapshot_sha: CommitSha) -> Vec<ReviewComment> {
        let mut published = Vec::new();
        for comment in &mut self.comments {
            if matches!(comment.state, CommentState::Draft) {
                comment.state = CommentState::Published {
                    snapshot_sha: snapshot_sha.clone(),
                    resolved: false,
                };
                published.push(comment.clone());
            }
        }
        published
    }

    pub(crate) fn mark_sections_reviewed(
        &mut self,
        path: &str,
        updates: Vec<(String, String)>,
        head_order: Option<Vec<SectionKey>>,
    ) -> bool {
        if updates.is_empty() {
            return false;
        }
        let file_reviewed = self.sections.entry(path.to_owned()).or_default();
        let mut changed = false;
        for (key_id, hash) in updates {
            match file_reviewed.get(&key_id) {
                Some(existing) if existing == &hash => {}
                _ => {
                    file_reviewed.insert(key_id, hash);
                    changed = true;
                }
            }
        }
        if changed {
            if let Some(order) = head_order {
                self.section_orders.insert(path.to_owned(), order);
            }
        }
        changed
    }

    pub(crate) fn unmark_sections_reviewed(
        &mut self,
        path: &str,
        keys: Option<&[String]>,
        head_order: Option<Vec<SectionKey>>,
    ) -> bool {
        let changed = match keys {
            None => self
                .sections
                .remove(path)
                .is_some_and(|removed| !removed.is_empty()),
            Some(key_ids) => {
                let Some(file_reviewed) = self.sections.get_mut(path) else {
                    return false;
                };
                let mut removed_any = false;
                for key_id in key_ids {
                    if file_reviewed.remove(key_id).is_some() {
                        removed_any = true;
                    }
                }
                if file_reviewed.is_empty() {
                    self.sections.remove(path);
                }
                removed_any
            }
        };
        if changed {
            if let Some(order) = head_order {
                self.section_orders.insert(path.to_owned(), order);
            }
        }
        changed
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum FileStatus {
    Added,
    Modified,
    Deleted,
    Renamed { old_path: String },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(crate) struct ChangedFile {
    pub(crate) path: String,
    pub(crate) status: FileStatus,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detached_head_and_branch_named_head_at_detached_then_stay_distinct() {
        let detached = BranchKey::detached();
        let named = BranchKey::named("refs/heads/HEAD@detached").unwrap();

        assert_eq!(detached.as_str(), "HEAD@detached");
        assert_eq!(named.as_str(), "refs/heads/HEAD@detached");
        assert_ne!(detached, named);
        assert_eq!(
            serde_json::to_string(&detached).unwrap(),
            "\"HEAD@detached\""
        );
        assert_eq!(
            serde_json::to_string(&named).unwrap(),
            "\"refs/heads/HEAD@detached\""
        );
        assert_eq!(
            serde_json::from_str::<BranchKey>("\"HEAD@detached\"").unwrap(),
            BranchKey::Detached
        );
        assert_eq!(
            serde_json::from_str::<BranchKey>("\"refs/heads/HEAD@detached\"").unwrap(),
            named
        );
        assert!(matches!(
            BranchKey::named("main"),
            Err(TypeError::InvalidBranchKey(_))
        ));
        assert!(matches!(
            BranchKey::named("refs/heads/"),
            Err(TypeError::InvalidBranchKey(_))
        ));
    }

    #[test]
    fn commit_sha_and_comment_invariants_then_validate_values() {
        let sha1 = CommitSha::new("a".repeat(40)).unwrap();
        assert_eq!(sha1.short(), "aaaaaaa");
        assert!(CommitSha::new("f".repeat(64)).is_ok());
        assert!(CommitSha::new("A".repeat(40)).is_err());
        assert!(CommitSha::new("a".repeat(39)).is_err());
        assert!(CommentBody::new("   \n\t ").is_err());
        assert_eq!(CommentBody::new("  clarify  ").unwrap().as_str(), "clarify");
        assert_eq!(CommentId::generate().unwrap().as_str().len(), 32);
        assert!(CommentId::new("UPPER").is_err());
    }

    const _: () = assert!(MAX_SNIPPET_CHARS == 240);

    #[test]
    fn section_key_and_line_range_then_enforce_canonical_and_bound_rules() {
        let preamble = SectionKey::preamble();
        let a = SectionKey {
            heading_path: vec!["a/b".into(), "c".into()],
            occurrence: 0,
        };
        let b = SectionKey {
            heading_path: vec!["a".into(), "b/c".into()],
            occurrence: 0,
        };
        assert_eq!(preamble.section_key_id(), "[[],0]");
        assert_ne!(a.section_key_id(), b.section_key_id());

        assert!(LineRange::new(0, 1).is_err());
        assert!(LineRange::new(5, 4).is_err());
        let range = LineRange::new(2, 4).unwrap();
        assert_eq!((range.start_line().get(), range.end_line().get()), (2, 4));
        assert!(range.check_bounds(4).is_ok());
        assert!(range.check_bounds(3).is_err());
        assert!(range.check_bounds(0).is_err());
    }

    #[test]
    fn review_comment_serialization_then_enforces_state_and_snapshot_sha_pairing() {
        use crate::review::test_support::CommentBuilder;

        let sha = CommitSha::new("0".repeat(40)).unwrap();
        let published = CommentBuilder::new("deadbeef")
            .severity(Severity::Blocker)
            .published(sha.as_str())
            .body("fix this")
            .lines("src/lib.rs", 1, 3)
            .anchor_hash("abc")
            .snippet("fn x()")
            .build();
        let json = serde_json::to_value(&published).unwrap();
        assert_eq!(json["state"], "published");
        assert_eq!(json["snapshot_sha"], sha.as_str());
        assert_eq!(json["severity"], "Blocker");
        let back: ReviewComment = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(back, published);
        assert_eq!(back.snapshot_sha(), Some(&sha));

        let mut broken = json;
        broken["snapshot_sha"] = serde_json::Value::Null;
        assert!(serde_json::from_value::<ReviewComment>(broken).is_err());
    }

    #[test]
    fn draft_comment_and_anchor_variants_then_enforce_metadata_and_round_trip() {
        use crate::review::test_support::CommentBuilder;

        let section = CommentBuilder::new("0123abcd")
            .severity(Severity::Question)
            .body("why?")
            .section("docs/a.md", &["Overview"], 0)
            .anchor_hash("sec-hash")
            .snippet("Overview")
            .build();
        let section_json = serde_json::to_value(&section).unwrap();
        assert_eq!(section_json["state"], "draft");
        assert!(section_json["snapshot_sha"].is_null());
        assert_eq!(
            serde_json::from_value::<ReviewComment>(section_json.clone()).unwrap(),
            section
        );
        assert_eq!(section.snapshot_sha(), None);

        let mut draft_with_sha = section_json;
        draft_with_sha["snapshot_sha"] = serde_json::Value::String("a".repeat(40));
        let err = serde_json::from_value::<ReviewComment>(draft_with_sha).unwrap_err();
        assert!(err
            .to_string()
            .contains(&TypeError::UnexpectedDraftSnapshotSha.to_string()));

        let file_comment = CommentBuilder::new("89ef0123")
            .severity(Severity::Nit)
            .body("file note")
            .file("docs/a.md")
            .build();
        let file_json = serde_json::to_value(&file_comment).unwrap();
        assert_eq!(
            serde_json::from_value::<ReviewComment>(file_json.clone()).unwrap(),
            file_comment
        );

        let mut file_with_hash = file_json.clone();
        file_with_hash["anchor_hash"] = serde_json::Value::String("hash".into());
        assert!(serde_json::from_value::<ReviewComment>(file_with_hash)
            .unwrap_err()
            .to_string()
            .contains(&TypeError::UnexpectedFileAnchorMetadata.to_string()));

        let mut file_with_snippet = file_json;
        file_with_snippet["snippet"] = serde_json::Value::String("text".into());
        assert!(serde_json::from_value::<ReviewComment>(file_with_snippet)
            .unwrap_err()
            .to_string()
            .contains(&TypeError::UnexpectedFileAnchorMetadata.to_string()));
    }

    #[test]
    fn severity_ordering_then_ranks_blocker_before_question_before_nit() {
        assert!(Severity::Blocker < Severity::Question);
        assert!(Severity::Question < Severity::Nit);
        assert!(Severity::Blocker < Severity::Nit);
    }

    #[test]
    fn worktree_root_and_snapshot_id_then_validate_and_order() {
        let root = WorktreeRoot::new(std::env::temp_dir()).unwrap();
        assert!(root.as_path().is_absolute());
        assert!(WorktreeRoot::new(root.as_path().join("definitely-missing-lens-dir")).is_err());
        assert!(SnapshotId::new(1) < SnapshotId::new(2));
        assert_eq!(SnapshotId::new(7).get(), 7);
    }

    #[test]
    fn mark_sections_reviewed_empty_or_unchanged_then_returns_false_without_creating_entry() {
        let root = WorktreeRoot::new(std::env::temp_dir()).unwrap();
        let branch = BranchKey::named("refs/heads/main").unwrap();
        let mut record = ReviewRecord::new(&root, branch);
        let order = vec![SectionKey {
            heading_path: vec!["One".into()],
            occurrence: 0,
        }];
        let key_id = order[0].section_key_id();

        assert!(!record.mark_sections_reviewed("docs/empty.md", Vec::new(), Some(Vec::new())));
        assert!(!record.sections.contains_key("docs/empty.md"));
        assert!(!record.section_orders.contains_key("docs/empty.md"));

        assert!(record.mark_sections_reviewed(
            "docs/spec.md",
            vec![(key_id.clone(), "hash-1".into())],
            Some(order.clone()),
        ));
        assert!(!record.mark_sections_reviewed(
            "docs/spec.md",
            vec![(key_id.clone(), "hash-1".into())],
            Some(order.clone()),
        ));
        assert!(record.mark_sections_reviewed(
            "docs/spec.md",
            vec![(key_id.clone(), "hash-2".into())],
            Some(order.clone()),
        ));
        assert_eq!(record.sections["docs/spec.md"][&key_id], "hash-2");
        assert_eq!(record.section_orders["docs/spec.md"], order);
    }

    #[test]
    fn unmark_sections_reviewed_then_prunes_empty_map_retains_order_and_reports_change() {
        let root = WorktreeRoot::new(std::env::temp_dir()).unwrap();
        let branch = BranchKey::named("refs/heads/main").unwrap();
        let mut record = ReviewRecord::new(&root, branch);
        let one = SectionKey {
            heading_path: vec!["One".into()],
            occurrence: 0,
        };
        let two = SectionKey {
            heading_path: vec!["Two".into()],
            occurrence: 0,
        };
        let order = vec![one.clone(), two.clone()];
        let one_id = one.section_key_id();
        let two_id = two.section_key_id();

        assert!(!record.unmark_sections_reviewed("docs/spec.md", None, None));
        assert!(!record.unmark_sections_reviewed(
            "docs/spec.md",
            Some(std::slice::from_ref(&one_id)),
            None
        ));

        assert!(record.mark_sections_reviewed(
            "docs/spec.md",
            vec![(one_id.clone(), "h1".into()), (two_id.clone(), "h2".into()),],
            Some(order.clone()),
        ));

        assert!(record.unmark_sections_reviewed(
            "docs/spec.md",
            Some(std::slice::from_ref(&one_id)),
            None
        ));
        assert!(!record.unmark_sections_reviewed(
            "docs/spec.md",
            Some(std::slice::from_ref(&one_id)),
            None
        ));
        assert!(record.sections.contains_key("docs/spec.md"));
        assert_eq!(record.sections["docs/spec.md"].len(), 1);
        assert_eq!(record.section_orders["docs/spec.md"], order);

        assert!(record.unmark_sections_reviewed(
            "docs/spec.md",
            Some(std::slice::from_ref(&two_id)),
            None
        ));
        assert!(!record.sections.contains_key("docs/spec.md"));
        assert_eq!(record.section_orders["docs/spec.md"], order);

        assert!(record.mark_sections_reviewed(
            "docs/spec.md",
            vec![(one_id.clone(), "h1".into()), (two_id.clone(), "h2".into()),],
            None,
        ));
        assert!(record.unmark_sections_reviewed("docs/spec.md", None, None));
        assert!(!record.unmark_sections_reviewed("docs/spec.md", None, None));
        assert!(!record.sections.contains_key("docs/spec.md"));
        assert_eq!(record.section_orders["docs/spec.md"], order);
    }

    #[test]
    fn legacy_comment_without_resolved_field_then_deserializes_as_false() {
        use crate::review::test_support::CommentBuilder;

        let sha = "a".repeat(40);
        let published = CommentBuilder::new("01ab")
            .published(&sha)
            .body("legacy published")
            .file("src/lib.rs")
            .build();
        let mut legacy_published_json = serde_json::to_value(&published).unwrap();
        legacy_published_json
            .as_object_mut()
            .unwrap()
            .remove("resolved");

        let parsed_published: ReviewComment =
            serde_json::from_value(legacy_published_json).unwrap();
        assert!(!parsed_published.is_resolved());
        assert_eq!(parsed_published, published);

        let draft = CommentBuilder::new("02cd")
            .body("legacy draft")
            .file("src/lib.rs")
            .build();
        let mut legacy_draft_json = serde_json::to_value(&draft).unwrap();
        legacy_draft_json
            .as_object_mut()
            .unwrap()
            .remove("resolved");

        let parsed_draft: ReviewComment = serde_json::from_value(legacy_draft_json).unwrap();
        assert!(!parsed_draft.is_resolved());
        assert_eq!(parsed_draft, draft);
    }

    #[test]
    fn corrupted_draft_marked_resolved_then_fails_with_unexpected_draft_resolved() {
        use crate::review::test_support::CommentBuilder;

        let draft = CommentBuilder::new("03ef")
            .body("bad draft")
            .file("src/lib.rs")
            .build();
        let mut json = serde_json::to_value(&draft).unwrap();
        assert_eq!(json["resolved"], false);
        json["resolved"] = serde_json::Value::Bool(true);

        let err = serde_json::from_value::<ReviewComment>(json).unwrap_err();
        assert!(
            err.to_string()
                .contains(&TypeError::UnexpectedDraftResolved.to_string()),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn set_comment_resolved_then_enforces_state_idempotency_and_field_immutability() {
        use crate::review::test_support::CommentBuilder;

        let root = WorktreeRoot::new(std::env::temp_dir()).unwrap();
        let branch = BranchKey::named("refs/heads/main").unwrap();
        let mut record = ReviewRecord::new(&root, branch);
        let sha1 = CommitSha::new("a".repeat(40)).unwrap();
        let sha2 = CommitSha::new("b".repeat(40)).unwrap();
        let draft = CommentBuilder::new("d001")
            .body("draft note")
            .file("src/lib.rs")
            .build();
        let published = CommentBuilder::new("a001")
            .severity(Severity::Question)
            .published(sha1.as_str())
            .body("published note")
            .lines("src/lib.rs", 2, 3)
            .anchor_hash("h1")
            .snippet("line 2\nline 3")
            .orphaned(true)
            .created_at("2026-12-26T10:00:00Z")
            .build();
        record.comments = vec![draft.clone(), published.clone()];

        assert_eq!(
            record.set_comment_resolved(&CommentId::new("deadbeef").unwrap(), true),
            Err(RecordMutationError::NotFound)
        );
        assert_eq!(
            record.set_comment_resolved(&draft.id, true),
            Err(RecordMutationError::NotPublished)
        );

        let (unchanged, changed_false) = record.set_comment_resolved(&published.id, false).unwrap();
        assert!(!changed_false);
        assert!(!unchanged.is_resolved());

        let (resolved, changed_true) = record.set_comment_resolved(&published.id, true).unwrap();
        assert!(changed_true);
        assert!(resolved.is_resolved());
        assert_eq!(resolved.snapshot_sha(), Some(&sha1));
        assert_eq!(resolved.snippet, published.snippet);
        assert_eq!(resolved.anchor, published.anchor);
        assert_eq!(resolved.body, published.body);
        assert_eq!(resolved.severity, published.severity);
        assert_eq!(resolved.created_at, published.created_at);
        assert!(resolved.orphaned);

        let (repeat_resolved, changed_repeat) =
            record.set_comment_resolved(&published.id, true).unwrap();
        assert!(!changed_repeat);
        assert!(repeat_resolved.is_resolved());

        let (republished, pub_changed) = record.publish(&published.id, sha2).unwrap();
        assert!(!pub_changed);
        assert!(republished.is_resolved());
        assert_eq!(republished.snapshot_sha(), Some(&sha1));

        let (reopened, changed_reopen) = record.set_comment_resolved(&published.id, false).unwrap();
        assert!(changed_reopen);
        assert!(!reopened.is_resolved());
        assert_eq!(reopened.snapshot_sha(), Some(&sha1));
    }
}
