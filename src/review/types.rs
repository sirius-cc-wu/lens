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
#[path = "types_tests.rs"]
mod tests;
