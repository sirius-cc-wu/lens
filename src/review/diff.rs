use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;

use super::{
    sections::{partition_markdown_sections, MarkdownSection},
    BaseObject, BaseUnavailableReason,
};

const CONTEXT_LINES: usize = 3;
const MAX_MYERS_EDIT_DISTANCE: usize = 2048;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DiffLineKind {
    Context,
    Added,
    Removed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct DiffLine {
    pub(crate) kind: DiffLineKind,
    pub(crate) old_line: Option<usize>,
    pub(crate) new_line: Option<usize>,
    pub(crate) text: String,
}

impl DiffLine {
    fn estimated_bytes(&self) -> usize {
        self.text.len() + 32
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct UnifiedHunk {
    pub(crate) old_start: usize,
    pub(crate) old_count: usize,
    pub(crate) new_start: usize,
    pub(crate) new_count: usize,
    pub(crate) lines: Vec<DiffLine>,
}

impl UnifiedHunk {
    fn estimated_bytes(&self) -> usize {
        self.lines
            .iter()
            .map(DiffLine::estimated_bytes)
            .sum::<usize>()
            + 40
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SectionBaseStatus {
    Unchanged,
    Added,
    Modified,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct MarkdownSectionComparison {
    pub(crate) base_status: SectionBaseStatus,
    pub(crate) hunks: Vec<UnifiedHunk>,
}

impl MarkdownSectionComparison {
    fn estimated_bytes(&self) -> usize {
        self.hunks
            .iter()
            .map(UnifiedHunk::estimated_bytes)
            .sum::<usize>()
            + 24
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct RemovedSection {
    pub(crate) key_id: String,
    pub(crate) heading_path: Vec<String>,
    pub(crate) occurrence: usize,
    pub(crate) title: String,
    pub(crate) markdown: String,
}

impl RemovedSection {
    fn estimated_bytes(&self) -> usize {
        self.key_id.len()
            + self.heading_path.iter().map(String::len).sum::<usize>()
            + self.title.len()
            + self.markdown.len()
            + 48
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BaseUnavailableWireReason {
    NonRegular,
    Oversized,
    Binary,
    GitError,
}

impl From<BaseUnavailableReason> for BaseUnavailableWireReason {
    fn from(reason: BaseUnavailableReason) -> Self {
        match reason {
            BaseUnavailableReason::NonRegular => Self::NonRegular,
            BaseUnavailableReason::Oversized => Self::Oversized,
            BaseUnavailableReason::Binary => Self::Binary,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum BaseComparison {
    Markdown {
        has_changes: bool,
        sections: BTreeMap<String, MarkdownSectionComparison>,
        removed_sections: Vec<RemovedSection>,
    },
    Source {
        has_changes: bool,
        hunks: Vec<UnifiedHunk>,
        changed_new_lines: Vec<usize>,
    },
    Unavailable {
        reason: BaseUnavailableWireReason,
        message: String,
    },
}

impl BaseComparison {
    pub(crate) fn estimated_bytes(&self) -> usize {
        match self {
            Self::Markdown {
                sections,
                removed_sections,
                ..
            } => {
                let sec_bytes: usize = sections
                    .iter()
                    .map(|(key, val)| key.len() + val.estimated_bytes())
                    .sum();
                let rem_bytes: usize = removed_sections
                    .iter()
                    .map(RemovedSection::estimated_bytes)
                    .sum();
                sec_bytes + rem_bytes + 48
            }
            Self::Source {
                hunks,
                changed_new_lines,
                ..
            } => {
                let hunk_bytes: usize = hunks.iter().map(UnifiedHunk::estimated_bytes).sum();
                hunk_bytes + changed_new_lines.len() * std::mem::size_of::<usize>() + 48
            }
            Self::Unavailable { message, .. } => message.len() + 32,
        }
    }
}

pub(crate) fn unavailable_base_comparison(
    reason: BaseUnavailableWireReason,
    message: impl Into<String>,
) -> BaseComparison {
    BaseComparison::Unavailable {
        reason,
        message: message.into(),
    }
}

fn unavailable_from_base_reason(reason: BaseUnavailableReason) -> BaseComparison {
    let message = match reason {
        BaseUnavailableReason::NonRegular => "Base entry is not a regular file.",
        BaseUnavailableReason::Oversized => "Base entry exceeds the 2 MB size limit.",
        BaseUnavailableReason::Binary => "Base entry is binary or invalid UTF-8.",
    };
    unavailable_base_comparison(reason.into(), message)
}

pub(crate) fn unchanged_source_comparison() -> BaseComparison {
    BaseComparison::Source {
        has_changes: false,
        hunks: Vec::new(),
        changed_new_lines: Vec::new(),
    }
}

fn collect_changed_new_lines(hunks: &[UnifiedHunk]) -> Vec<usize> {
    hunks
        .iter()
        .flat_map(|hunk| hunk.lines.iter())
        .filter(|line| line.kind == DiffLineKind::Added)
        .filter_map(|line| line.new_line)
        .collect()
}

pub(crate) fn compare_source_with_base(
    working_text: &str,
    base_object: &BaseObject,
) -> BaseComparison {
    match base_object {
        BaseObject::Unavailable(reason) => unavailable_from_base_reason(*reason),
        BaseObject::Absent => {
            let hunks = build_added_hunks(working_text);
            let changed_new_lines = collect_changed_new_lines(&hunks);
            BaseComparison::Source {
                has_changes: !hunks.is_empty(),
                hunks,
                changed_new_lines,
            }
        }
        BaseObject::Utf8Text(base_text) => {
            let hunks = build_unified_hunks(base_text, working_text, CONTEXT_LINES);
            let changed_new_lines = collect_changed_new_lines(&hunks);
            BaseComparison::Source {
                has_changes: !hunks.is_empty(),
                hunks,
                changed_new_lines,
            }
        }
    }
}

pub(crate) fn unchanged_markdown_comparison(sections: &[MarkdownSection]) -> BaseComparison {
    let mut map = BTreeMap::new();
    for section in sections {
        map.insert(
            section.key_id.clone(),
            MarkdownSectionComparison {
                base_status: SectionBaseStatus::Unchanged,
                hunks: Vec::new(),
            },
        );
    }
    BaseComparison::Markdown {
        has_changes: false,
        sections: map,
        removed_sections: Vec::new(),
    }
}

pub(crate) fn compare_markdown_with_base(
    working_text: &str,
    working_sections: &[MarkdownSection],
    base_object: &BaseObject,
) -> BaseComparison {
    match base_object {
        BaseObject::Unavailable(reason) => unavailable_from_base_reason(*reason),
        BaseObject::Absent => {
            let mut sections = BTreeMap::new();
            for wt_sec in working_sections {
                let slice = &working_text[wt_sec.byte_range.clone()];
                sections.insert(
                    wt_sec.key_id.clone(),
                    MarkdownSectionComparison {
                        base_status: SectionBaseStatus::Added,
                        hunks: build_added_hunks(slice),
                    },
                );
            }
            BaseComparison::Markdown {
                has_changes: !working_sections.is_empty(),
                sections,
                removed_sections: Vec::new(),
            }
        }
        BaseObject::Utf8Text(base_text) => {
            let base_sections = partition_markdown_sections(base_text);
            let base_by_key: HashMap<&str, &MarkdownSection> = base_sections
                .iter()
                .map(|sec| (sec.key_id.as_str(), sec))
                .collect();
            let mut working_keys = HashSet::with_capacity(working_sections.len());
            let mut sections = BTreeMap::new();
            let mut has_changes = false;

            for wt_sec in working_sections {
                working_keys.insert(wt_sec.key_id.as_str());
                let wt_slice = &working_text[wt_sec.byte_range.clone()];
                let comparison = match base_by_key.get(wt_sec.key_id.as_str()) {
                    None => {
                        has_changes = true;
                        MarkdownSectionComparison {
                            base_status: SectionBaseStatus::Added,
                            hunks: build_added_hunks(wt_slice),
                        }
                    }
                    Some(base_sec) if base_sec.hash == wt_sec.hash => MarkdownSectionComparison {
                        base_status: SectionBaseStatus::Unchanged,
                        hunks: Vec::new(),
                    },
                    Some(base_sec) => {
                        has_changes = true;
                        let base_slice = &base_text[base_sec.byte_range.clone()];
                        MarkdownSectionComparison {
                            base_status: SectionBaseStatus::Modified,
                            hunks: build_unified_hunks(base_slice, wt_slice, CONTEXT_LINES),
                        }
                    }
                };
                sections.insert(wt_sec.key_id.clone(), comparison);
            }

            let mut removed_sections = Vec::new();
            for base_sec in &base_sections {
                if !working_keys.contains(base_sec.key_id.as_str()) {
                    removed_sections.push(RemovedSection {
                        key_id: base_sec.key_id.clone(),
                        heading_path: base_sec.key.heading_path.clone(),
                        occurrence: base_sec.key.occurrence,
                        title: base_sec.title.clone(),
                        markdown: base_text[base_sec.byte_range.clone()].to_owned(),
                    });
                }
            }
            if !removed_sections.is_empty() {
                has_changes = true;
            }

            BaseComparison::Markdown {
                has_changes,
                sections,
                removed_sections,
            }
        }
    }
}

fn split_normalized_lines(normalized: &str) -> Vec<&str> {
    if normalized.is_empty() {
        return Vec::new();
    }
    let trimmed = normalized.strip_suffix('\n').unwrap_or(normalized);
    trimmed.split('\n').collect()
}

fn build_added_hunks(new_text: &str) -> Vec<UnifiedHunk> {
    let normalized = new_text.replace("\r\n", "\n");
    let lines = split_normalized_lines(&normalized);
    if lines.is_empty() {
        return Vec::new();
    }
    let diff_lines: Vec<DiffLine> = lines
        .iter()
        .enumerate()
        .map(|(idx, text)| DiffLine {
            kind: DiffLineKind::Added,
            old_line: None,
            new_line: Some(idx + 1),
            text: (*text).to_owned(),
        })
        .collect();
    vec![UnifiedHunk {
        old_start: 0,
        old_count: 0,
        new_start: 1,
        new_count: diff_lines.len(),
        lines: diff_lines,
    }]
}

#[derive(Clone, Copy, Debug)]
enum EditOp {
    Equal(usize, usize),
    Delete(usize),
    Insert(usize),
}

fn v_get(row: &[i32], d: usize, k: isize) -> i32 {
    row[((k + d as isize) / 2) as usize]
}

fn myers_edit_ops(old: &[&str], new: &[&str], max_distance: usize) -> Vec<EditOp> {
    let mut prefix = 0usize;
    let min_len = old.len().min(new.len());
    while prefix < min_len && old[prefix] == new[prefix] {
        prefix += 1;
    }

    let mut suffix = 0usize;
    let rem_min = (old.len() - prefix).min(new.len() - prefix);
    while suffix < rem_min && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix] {
        suffix += 1;
    }

    let mid_old = &old[prefix..old.len() - suffix];
    let mid_new = &new[prefix..new.len() - suffix];

    let mut ops = Vec::with_capacity(old.len() + new.len());
    for idx in 0..prefix {
        ops.push(EditOp::Equal(idx, idx));
    }

    let mid_ops = if mid_old.is_empty() && mid_new.is_empty() {
        Vec::new()
    } else if mid_old.is_empty() {
        (0..mid_new.len())
            .map(|ni| EditOp::Insert(prefix + ni))
            .collect()
    } else if mid_new.is_empty() {
        (0..mid_old.len())
            .map(|oi| EditOp::Delete(prefix + oi))
            .collect()
    } else {
        myers_core(mid_old, mid_new, prefix, max_distance)
    };
    ops.extend(mid_ops);

    let suffix_old_start = old.len() - suffix;
    let suffix_new_start = new.len() - suffix;
    for offset in 0..suffix {
        ops.push(EditOp::Equal(
            suffix_old_start + offset,
            suffix_new_start + offset,
        ));
    }
    ops
}

fn myers_core(old: &[&str], new: &[&str], offset: usize, max_distance: usize) -> Vec<EditOp> {
    let n = old.len();
    let m = new.len();
    let limit = max_distance.min(n.saturating_add(m));
    let mut trace: Vec<Vec<i32>> = Vec::new();
    let mut solved = false;

    for d in 0..=limit {
        let mut row = vec![0i32; d + 1];
        let d_signed = d as isize;
        for (slot, k) in (-d_signed..=d_signed).step_by(2).enumerate() {
            let mut x = if d == 0 {
                0i32
            } else {
                let prev = &trace[d - 1];
                if k == -d_signed
                    || (k != d_signed && v_get(prev, d - 1, k - 1) < v_get(prev, d - 1, k + 1))
                {
                    v_get(prev, d - 1, k + 1)
                } else {
                    v_get(prev, d - 1, k - 1) + 1
                }
            };
            let mut y = x - k as i32;
            while (x as usize) < n && (y as usize) < m && old[x as usize] == new[y as usize] {
                x += 1;
                y += 1;
            }
            row[slot] = x;
            if (x as usize) >= n && (y as usize) >= m {
                solved = true;
            }
        }
        trace.push(row);
        if solved {
            break;
        }
    }

    if !solved {
        let mut fallback = Vec::with_capacity(n + m);
        for oi in 0..n {
            fallback.push(EditOp::Delete(offset + oi));
        }
        for ni in 0..m {
            fallback.push(EditOp::Insert(offset + ni));
        }
        return fallback;
    }

    let mut reversed = Vec::with_capacity(n + m);
    let mut x = n as i32;
    let mut y = m as i32;
    for d in (0..trace.len()).rev() {
        let k = (x - y) as isize;
        if d == 0 {
            while x > 0 && y > 0 {
                x -= 1;
                y -= 1;
                reversed.push(EditOp::Equal(offset + x as usize, offset + y as usize));
            }
            break;
        }
        let d_signed = d as isize;
        let prev = &trace[d - 1];
        let prev_k = if k == -d_signed
            || (k != d_signed && v_get(prev, d - 1, k - 1) < v_get(prev, d - 1, k + 1))
        {
            k + 1
        } else {
            k - 1
        };
        let prev_x = v_get(prev, d - 1, prev_k);
        let prev_y = prev_x - prev_k as i32;
        while x > prev_x && y > prev_y {
            x -= 1;
            y -= 1;
            reversed.push(EditOp::Equal(offset + x as usize, offset + y as usize));
        }
        if x == prev_x {
            y -= 1;
            reversed.push(EditOp::Insert(offset + y as usize));
        } else {
            x -= 1;
            reversed.push(EditOp::Delete(offset + x as usize));
        }
        x = prev_x;
        y = prev_y;
    }
    reversed.reverse();
    reversed
}

fn build_unified_hunks_with_limit(
    old_text: &str,
    new_text: &str,
    context_lines: usize,
    max_distance: usize,
) -> Vec<UnifiedHunk> {
    let old_norm = old_text.replace("\r\n", "\n");
    let new_norm = new_text.replace("\r\n", "\n");
    let old_lines = split_normalized_lines(&old_norm);
    let new_lines = split_normalized_lines(&new_norm);
    let ops = myers_edit_ops(&old_lines, &new_lines, max_distance);

    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (idx, op) in ops.iter().enumerate() {
        if matches!(op, EditOp::Equal(_, _)) {
            continue;
        }
        let start = idx.saturating_sub(context_lines);
        let end = idx.saturating_add(context_lines + 1).min(ops.len());
        if let Some(last) = ranges.last_mut() {
            if start <= last.1 {
                last.1 = last.1.max(end);
                continue;
            }
        }
        ranges.push((start, end));
    }

    let mut hunks = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        let mut lines = Vec::with_capacity(end - start);
        let mut old_count = 0usize;
        let mut new_count = 0usize;
        let mut old_start = None;
        let mut new_start = None;

        for op in &ops[start..end] {
            match *op {
                EditOp::Equal(oi, ni) => {
                    old_start.get_or_insert(oi + 1);
                    new_start.get_or_insert(ni + 1);
                    old_count += 1;
                    new_count += 1;
                    lines.push(DiffLine {
                        kind: DiffLineKind::Context,
                        old_line: Some(oi + 1),
                        new_line: Some(ni + 1),
                        text: old_lines[oi].to_owned(),
                    });
                }
                EditOp::Delete(oi) => {
                    old_start.get_or_insert(oi + 1);
                    old_count += 1;
                    lines.push(DiffLine {
                        kind: DiffLineKind::Removed,
                        old_line: Some(oi + 1),
                        new_line: None,
                        text: old_lines[oi].to_owned(),
                    });
                }
                EditOp::Insert(ni) => {
                    new_start.get_or_insert(ni + 1);
                    new_count += 1;
                    lines.push(DiffLine {
                        kind: DiffLineKind::Added,
                        old_line: None,
                        new_line: Some(ni + 1),
                        text: new_lines[ni].to_owned(),
                    });
                }
            }
        }

        hunks.push(UnifiedHunk {
            old_start: old_start.unwrap_or(0),
            old_count,
            new_start: new_start.unwrap_or(0),
            new_count,
            lines,
        });
    }
    hunks
}

fn build_unified_hunks(old_text: &str, new_text: &str, context_lines: usize) -> Vec<UnifiedHunk> {
    build_unified_hunks_with_limit(old_text, new_text, context_lines, MAX_MYERS_EDIT_DISTANCE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unified_hunks_then_emits_three_context_lines_and_merges_adjacent_changes() {
        let old = (1..=14)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let new = old
            .replace("line 5\n", "line 5 edited\n")
            .replace("line 10\n", "line 10 edited\n");

        let hunks = build_unified_hunks(&old, &new, CONTEXT_LINES);
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].old_start, 2);
        assert_eq!(hunks[0].old_count, 12);
        assert_eq!(hunks[0].new_start, 2);
        assert_eq!(hunks[0].new_count, 12);

        let distant_new = old
            .replace("line 2\n", "line 2 edited\n")
            .replace("line 13\n", "line 13 edited\n");
        let split_hunks = build_unified_hunks(&old, &distant_new, CONTEXT_LINES);
        assert_eq!(split_hunks.len(), 2);
        assert_eq!(split_hunks[0].old_start, 1);
        assert_eq!(split_hunks[0].lines.len(), 6);
        assert_eq!(split_hunks[1].old_start, 10);
        assert_eq!(split_hunks[1].lines.len(), 6);
    }

    #[test]
    fn crlf_line_endings_then_normalize_to_lf_with_zero_hunks() {
        let old = "# Title\r\nAlpha\r\nBeta\r\n";
        let new = "# Title\nAlpha\nBeta\n";
        assert!(build_unified_hunks(old, new, CONTEXT_LINES).is_empty());
    }

    #[test]
    fn edit_distance_above_cap_then_falls_back_to_single_replacement_hunk() {
        let old = "a1\na2\na3\na4\na5\n";
        let new = "b1\nb2\nb3\nb4\nb5\n";
        let hunks = build_unified_hunks_with_limit(old, new, CONTEXT_LINES, 2);
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].old_start, 1);
        assert_eq!(hunks[0].old_count, 5);
        assert_eq!(hunks[0].new_start, 1);
        assert_eq!(hunks[0].new_count, 5);
        let removed = hunks[0]
            .lines
            .iter()
            .filter(|l| l.kind == DiffLineKind::Removed)
            .count();
        let added = hunks[0]
            .lines
            .iter()
            .filter(|l| l.kind == DiffLineKind::Added)
            .count();
        assert_eq!((removed, added), (5, 5));
    }

    #[test]
    fn whitespace_only_change_matching_section_hash_then_stays_unchanged() {
        let base = "# Alpha\nLine one.\nLine two.\n";
        let working = "# Alpha   \r\nLine one.\t \r\nLine two.  \r\n";
        let wt_sections = partition_markdown_sections(working);

        let comparison =
            compare_markdown_with_base(working, &wt_sections, &BaseObject::Utf8Text(base.into()));
        let BaseComparison::Markdown {
            has_changes,
            sections,
            removed_sections,
        } = comparison
        else {
            panic!("expected markdown comparison");
        };
        assert!(!has_changes);
        assert!(removed_sections.is_empty());
        let alpha = &sections[&wt_sections[0].key_id];
        assert_eq!(alpha.base_status, SectionBaseStatus::Unchanged);
        assert!(alpha.hunks.is_empty());
    }

    #[test]
    fn absent_base_object_then_marks_every_section_added_with_plus_lines() {
        let working = "# One\nBody one.\n# Two\nBody two.\n";
        let wt_sections = partition_markdown_sections(working);

        let comparison = compare_markdown_with_base(working, &wt_sections, &BaseObject::Absent);
        let BaseComparison::Markdown {
            has_changes,
            sections,
            removed_sections,
        } = comparison
        else {
            panic!("expected markdown comparison");
        };
        assert!(has_changes);
        assert!(removed_sections.is_empty());
        for sec in &wt_sections {
            let entry = &sections[&sec.key_id];
            assert_eq!(entry.base_status, SectionBaseStatus::Added);
            assert_eq!(entry.hunks.len(), 1);
            assert!(entry.hunks[0]
                .lines
                .iter()
                .all(|line| line.kind == DiffLineKind::Added && line.old_line.is_none()));
        }
    }

    #[test]
    fn modified_and_removed_sections_then_report_hunks_and_readonly_removed_markdown() {
        let base = "# One\nKeep.\n# Two\nOld body.\n# Three\nRemoved body.\n";
        let working = "# One\nKeep.\n# Two\nNew body.\n# Four\nAdded body.\n";
        let wt_sections = partition_markdown_sections(working);

        let comparison =
            compare_markdown_with_base(working, &wt_sections, &BaseObject::Utf8Text(base.into()));
        let BaseComparison::Markdown {
            has_changes,
            ref sections,
            ref removed_sections,
        } = comparison
        else {
            panic!("expected markdown comparison");
        };
        assert!(has_changes);
        assert_eq!(
            sections[&wt_sections[0].key_id].base_status,
            SectionBaseStatus::Unchanged
        );
        assert_eq!(
            sections[&wt_sections[1].key_id].base_status,
            SectionBaseStatus::Modified
        );
        assert_eq!(sections[&wt_sections[1].key_id].hunks.len(), 1);
        assert_eq!(
            sections[&wt_sections[2].key_id].base_status,
            SectionBaseStatus::Added
        );
        assert_eq!(removed_sections.len(), 1);
        assert_eq!(removed_sections[0].title, "Three");
        assert_eq!(removed_sections[0].markdown, "# Three\nRemoved body.\n");
        assert!(comparison.estimated_bytes() > 0);
    }

    #[test]
    fn unavailable_base_objects_then_map_to_wire_reasons_and_estimate_bytes() {
        let working = "# One\nBody.\n";
        let wt_sections = partition_markdown_sections(working);
        for (reason, expected) in [
            (
                BaseUnavailableReason::NonRegular,
                BaseUnavailableWireReason::NonRegular,
            ),
            (
                BaseUnavailableReason::Oversized,
                BaseUnavailableWireReason::Oversized,
            ),
            (
                BaseUnavailableReason::Binary,
                BaseUnavailableWireReason::Binary,
            ),
        ] {
            let cmp =
                compare_markdown_with_base(working, &wt_sections, &BaseObject::Unavailable(reason));
            assert!(matches!(
                cmp,
                BaseComparison::Unavailable { reason: actual, .. } if actual == expected
            ));
            assert!(cmp.estimated_bytes() > 0);
        }
    }

    #[test]
    fn modified_source_then_emits_three_context_lines_and_changed_new_lines() {
        let base = (1..=12)
            .map(|n| format!("line {n}"))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let working = base
            .replace("line 5\n", "line 5 updated\n")
            .replace("line 6\n", "line 6 updated\n");

        let comparison = compare_source_with_base(&working, &BaseObject::Utf8Text(base));
        let BaseComparison::Source {
            has_changes,
            ref hunks,
            ref changed_new_lines,
        } = comparison
        else {
            panic!("expected source comparison");
        };
        assert!(has_changes);
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].old_start, 2);
        assert_eq!(hunks[0].old_count, 8);
        assert_eq!(hunks[0].new_start, 2);
        assert_eq!(hunks[0].new_count, 8);
        assert_eq!(changed_new_lines, &vec![5, 6]);
        assert!(comparison.estimated_bytes() > 0);
    }

    #[test]
    fn pure_deletion_source_hunk_then_reports_changes_with_empty_changed_new_lines() {
        let base = "alpha\nbeta\ngamma\ndelta\n";
        let working = "alpha\ndelta\n";

        let comparison = compare_source_with_base(working, &BaseObject::Utf8Text(base.into()));
        let BaseComparison::Source {
            has_changes,
            hunks,
            changed_new_lines,
        } = comparison
        else {
            panic!("expected source comparison");
        };
        assert!(has_changes);
        assert_eq!(hunks.len(), 1);
        assert!(changed_new_lines.is_empty());
        assert!(hunks[0]
            .lines
            .iter()
            .any(|line| line.kind == DiffLineKind::Removed && line.new_line.is_none()));
    }

    #[test]
    fn added_source_object_then_marks_every_line_added_with_sequential_new_lines() {
        let working = "first\nsecond\nthird\n";

        let comparison = compare_source_with_base(working, &BaseObject::Absent);
        let BaseComparison::Source {
            has_changes,
            hunks,
            changed_new_lines,
        } = comparison
        else {
            panic!("expected source comparison");
        };
        assert!(has_changes);
        assert_eq!(hunks.len(), 1);
        assert_eq!(changed_new_lines, vec![1, 2, 3]);
        assert!(hunks[0]
            .lines
            .iter()
            .all(|line| line.kind == DiffLineKind::Added && line.old_line.is_none()));
    }

    #[test]
    fn empty_added_source_object_then_reports_no_changes() {
        let comparison = compare_source_with_base("", &BaseObject::Absent);
        assert_eq!(
            comparison,
            BaseComparison::Source {
                has_changes: false,
                hunks: Vec::new(),
                changed_new_lines: Vec::new(),
            }
        );
    }

    #[test]
    fn identical_and_crlf_source_text_then_report_no_changes() {
        let base = "one\r\ntwo\r\nthree\r\n";
        let working = "one\ntwo\nthree\n";

        let comparison = compare_source_with_base(working, &BaseObject::Utf8Text(base.into()));
        assert_eq!(comparison, unchanged_source_comparison());
        assert!(comparison.estimated_bytes() > 0);
    }

    #[test]
    fn unavailable_source_base_objects_then_map_to_wire_reasons_and_estimate_bytes() {
        for (reason, expected) in [
            (
                BaseUnavailableReason::NonRegular,
                BaseUnavailableWireReason::NonRegular,
            ),
            (
                BaseUnavailableReason::Oversized,
                BaseUnavailableWireReason::Oversized,
            ),
            (
                BaseUnavailableReason::Binary,
                BaseUnavailableWireReason::Binary,
            ),
        ] {
            let cmp = compare_source_with_base("fn main() {}\n", &BaseObject::Unavailable(reason));
            assert!(matches!(
                cmp,
                BaseComparison::Unavailable { reason: actual, .. } if actual == expected
            ));
            assert!(cmp.estimated_bytes() > 0);
        }
    }
}
