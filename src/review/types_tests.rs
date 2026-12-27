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

    let parsed_published: ReviewComment = serde_json::from_value(legacy_published_json).unwrap();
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
