use super::*;

const FIRST: &str = "knvszvmwztnsnzsqpyprnlvmukuoxpoz";
const SECOND: &str = "kxyzabcdefghijklmnopqrstuvwyzabc";

fn fixture() -> (tempfile::TempDir, Git) {
    let dir = tempfile::tempdir().unwrap();
    let git = Git::open(dir.path(), "Queue".into(), "queue@example.test".into()).unwrap();
    (dir, git)
}

fn commit_file(
    git: &Git,
    parent: Option<&str>,
    path: &str,
    text: &str,
    id: Option<&str>,
) -> String {
    if let Some(parent) = parent {
        git.text(&["read-tree", parent]).unwrap();
    } else {
        git.text(&["read-tree", "--empty"]).unwrap();
    }
    let blob = git
        .checked(&["hash-object", "-w", "--stdin"], Some(text.as_bytes()))
        .unwrap();
    git.text(&[
        "update-index",
        "--add",
        "--cacheinfo",
        &format!(
            "100644,{},{}",
            std::str::from_utf8(&blob).unwrap().trim(),
            path
        ),
    ])
    .unwrap();
    let tree = git.text(&["write-tree"]).unwrap();
    let mut raw = format!("tree {tree}\n");
    if let Some(parent) = parent {
        raw.push_str(&format!("parent {parent}\n"));
    }
    raw.push_str("author Writer <writer@example.test> 1234567890 +0200\ncommitter Old <old@example.test> 1234567890 +0200\n");
    if let Some(id) = id {
        raw.push_str(&format!("change-id {id}\nencoding ISO-8859-1\ngpgsig fake\n second line\ngpgsig-sha256 fake\n another line\n"));
    }
    let mut raw = raw.into_bytes();
    raw.extend_from_slice(b"\nmessage \xe9\n\nlast line");
    git.store(&raw).unwrap()
}

fn pull(head: &str) -> Pull<'_> {
    Pull {
        number: 42,
        title: "Feature",
        body: "Body",
        branch: "feature",
        base: "main",
        head,
        author_name: "Poster",
        author_email: "poster@example.test",
    }
}

fn applied(git: &Git, strategy: Strategy, tip: &str, head: &str) -> String {
    match git.apply(strategy, tip, &pull(head)).unwrap() {
        Applied::Commit(sha) => sha,
        rejected => panic!("{rejected:?}"),
    }
}

#[test]
fn replay_preserves_two_change_ids_and_raw_author_message_and_other_headers() {
    let (_tmp, git) = fixture();
    let base = commit_file(&git, None, "root", "base", None);
    let tip = commit_file(&git, Some(&base), "tip", "tip", None);
    let first = commit_file(&git, Some(&base), "pr", "first", Some(FIRST));
    let second = commit_file(&git, Some(&first), "pr", "second", Some(SECOND));
    for strategy in [Strategy::Rebase, Strategy::RebaseMerge] {
        let sha = applied(&git, strategy, &tip, &second);
        let head = if strategy == Strategy::RebaseMerge {
            let merge = git.raw(&sha).unwrap();
            let (headers, message) = parse_commit(&merge).unwrap();
            assert!(headers.contains(&format!("parent {tip}").as_bytes()));
            assert!(!headers.iter().any(|h| h.starts_with(b"change-id ")));
            assert_eq!(
                message,
                b"Merge pull request 'Feature' (#42) from feature into main\n"
            );
            git.text(&["rev-parse", &format!("{sha}^2")]).unwrap()
        } else {
            sha
        };
        let parent = git.text(&["rev-parse", &format!("{head}^")]).unwrap();
        assert_eq!(
            git.text(&["rev-parse", &format!("{parent}^")]).unwrap(),
            tip
        );
        assert_eq!(
            git.text(&["show", &format!("{head}:pr")]).unwrap(),
            "second"
        );
        assert_eq!(git.text(&["show", &format!("{head}:tip")]).unwrap(), "tip");
        for (old, new, id) in [(&first, &parent, FIRST), (&second, &head, SECOND)] {
            let bytes = git.raw(new).unwrap();
            let original = git.raw(old).unwrap();
            let (headers, message) = parse_commit(&bytes).unwrap();
            let (original_headers, original_message) = parse_commit(&original).unwrap();
            assert_eq!(message, original_message);
            assert!(headers.contains(&format!("change-id {id}").as_bytes()));
            assert!(headers.contains(&b"encoding ISO-8859-1".as_slice()));
            assert!(
                headers.contains(
                    original_headers
                        .iter()
                        .find(|h| h.starts_with(b"author "))
                        .unwrap()
                )
            );
            assert!(!headers.iter().any(|h| h.starts_with(b"gpgsig")));
            assert!(
                headers
                    .iter()
                    .any(|h| h.starts_with(b"committer Queue <queue@example.test> "))
            );
        }
    }
}

fn tree_oid(git: &Git, sha: &str) -> String {
    git.text(&["rev-parse", &format!("{sha}^{{tree}}")])
        .unwrap()
}

#[test]
fn rebase_strategies_queue_pr_with_main_update_merge() {
    let (_tmp, git) = fixture();
    let base = commit_file(&git, None, "root", "base", None);
    let main = commit_file(&git, Some(&base), "main", "new main", None);
    let a = commit_file(&git, Some(&base), "a", "A", Some(FIRST));
    let b = commit_file(&git, Some(&base), "b", "B", Some(SECOND));
    let updated_b = commit_file(&git, Some(&main), "b", "B", None);
    let merge = git
        .commit(
            &tree_oid(&git, &updated_b),
            &[&b, &main],
            "Merge branch 'main' into feature\n",
            None,
        )
        .unwrap();
    let expected_a = commit_file(&git, Some(&main), "a", "A", None);
    let expected_b = commit_file(&git, Some(&expected_a), "b", "B", None);

    for strategy in [Strategy::Rebase, Strategy::RebaseMerge] {
        let mut tip = main.clone();
        for (original, head, expected) in [(&a, &a, &expected_a), (&b, &merge, &expected_b)] {
            let result = applied(&git, strategy, &tip, head);
            let replay = if strategy == Strategy::RebaseMerge {
                let replay = git.text(&["rev-parse", &format!("{result}^2")]).unwrap();
                assert_eq!(
                    git.text(&["rev-list", "--parents", "-1", &result]).unwrap(),
                    format!("{result} {tip} {replay}")
                );
                assert_eq!(tree_oid(&git, &result), tree_oid(&git, expected));
                replay
            } else {
                result.clone()
            };
            assert_eq!(
                git.text(&["rev-list", "--parents", &format!("{tip}..{replay}")])
                    .unwrap(),
                format!("{replay} {tip}")
            );
            assert_eq!(tree_oid(&git, &replay), tree_oid(&git, expected));
            let old = git.raw(original).unwrap();
            let new = git.raw(&replay).unwrap();
            let (original_headers, original_message) = parse_commit(&old).unwrap();
            let (headers, message) = parse_commit(&new).unwrap();
            assert_eq!(message, original_message);
            for prefix in [b"author ".as_slice(), b"change-id "] {
                let expected = original_headers
                    .iter()
                    .find(|h| h.starts_with(prefix))
                    .unwrap();
                assert!(headers.contains(expected));
            }
            tip = result;
        }
    }
}

fn assert_merge_rejected(git: &Git, tip: &str, merge: &str) {
    for strategy in [Strategy::Rebase, Strategy::RebaseMerge] {
        let result = git.apply(strategy, tip, &pull(merge)).unwrap();
        assert!(
            matches!(&result, Applied::Rejected(reason) if reason.contains(&format!("cannot rebase merge commit {merge}"))),
            "{strategy:?}: {result:?}"
        );
    }
}

#[test]
fn rebase_strategies_reject_merge_with_extra_edit() {
    let (_tmp, git) = fixture();
    let base = commit_file(&git, None, "root", "base", None);
    let main = commit_file(&git, Some(&base), "main", "new main", None);
    let pr = commit_file(&git, Some(&base), "pr", "feature", Some(FIRST));
    let updated = commit_file(&git, Some(&main), "pr", "feature", None);
    let edited = commit_file(&git, Some(&updated), "extra", "merge edit", None);
    let merge = git
        .commit(
            &tree_oid(&git, &edited),
            &[&pr, &main],
            "Edited merge\n",
            None,
        )
        .unwrap();
    assert_merge_rejected(&git, &main, &merge);
}

#[test]
fn rebase_strategies_reject_merge_with_conflict_resolution() {
    let (_tmp, git) = fixture();
    let base = commit_file(&git, None, "root", "base", None);
    let main = commit_file(&git, Some(&base), "root", "main", None);
    let pr = commit_file(&git, Some(&base), "root", "feature", Some(FIRST));
    let resolved = commit_file(&git, Some(&main), "root", "resolved", None);
    let merge = git
        .commit(
            &tree_oid(&git, &resolved),
            &[&pr, &main],
            "Resolved merge\n",
            None,
        )
        .unwrap();
    // The revert lets the PR commit replay, isolating the conflict in the original merge.
    let tip = commit_file(&git, Some(&main), "root", "base", None);
    assert_merge_rejected(&git, &tip, &merge);
}

#[test]
fn squash_uses_oldest_id_and_poster_and_merge_keeps_original_parents() {
    let (_tmp, git) = fixture();
    let base = commit_file(&git, None, "root", "base", None);
    let tip = commit_file(&git, Some(&base), "tip", "tip", None);
    let first = commit_file(&git, Some(&base), "pr", "first", Some(FIRST));
    let second = commit_file(&git, Some(&first), "pr", "second", Some(SECOND));
    for head in [&first, &second] {
        let sha = applied(&git, Strategy::Squash, &tip, head);
        let bytes = git.raw(&sha).unwrap();
        let (headers, message) = parse_commit(&bytes).unwrap();
        let ids: Vec<_> = headers
            .iter()
            .filter(|h| h.starts_with(b"change-id "))
            .copied()
            .collect();
        assert_eq!(ids, [format!("change-id {FIRST}").as_bytes()]);
        assert!(
            headers
                .iter()
                .any(|h| h.starts_with(b"author Poster <poster@example.test> "))
        );
        assert_eq!(message, b"Feature (#42)\n\nBody\n");
        assert_eq!(git.text(&["rev-parse", &format!("{sha}^")]).unwrap(), tip);
        assert_eq!(
            git.text(&["show", &format!("{sha}:pr")]).unwrap(),
            if head == &first { "first" } else { "second" }
        );
    }
    let no_id = commit_file(&git, Some(&base), "pr", "no id", None);
    let sha = applied(&git, Strategy::Squash, &tip, &no_id);
    assert!(
        !parse_commit(&git.raw(&sha).unwrap())
            .unwrap()
            .0
            .iter()
            .any(|h| h.starts_with(b"change-id "))
    );
    let sha = applied(&git, Strategy::Merge, &tip, &second);
    assert_eq!(
        git.text(&["rev-list", "--parents", "-1", &sha]).unwrap(),
        format!("{sha} {tip} {second}")
    );
    assert!(
        !parse_commit(&git.raw(&sha).unwrap())
            .unwrap()
            .0
            .iter()
            .any(|h| h.starts_with(b"change-id "))
    );
}

#[test]
fn all_strategies_reject_conflicts() {
    let (_tmp, git) = fixture();
    let base = commit_file(&git, None, "root", "base", None);
    let tip = commit_file(&git, Some(&base), "root", "tip", None);
    let head = commit_file(&git, Some(&base), "root", "feature", Some(FIRST));
    for strategy in [
        Strategy::Merge,
        Strategy::Rebase,
        Strategy::RebaseMerge,
        Strategy::Squash,
    ] {
        assert!(
            matches!(git.apply(strategy, &tip, &pull(&head)).unwrap(), Applied::Rejected(reason) if reason.contains("conflict"))
        );
    }
}
