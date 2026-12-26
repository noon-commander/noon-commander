use std::collections::HashSet;

use super::*;

const KEEP: ModeChange = ModeChange { mask: 0, value: 0 };
const FILES: RecursiveChmod = RecursiveChmod {
    files: GROUP_READ,
    directories: KEEP,
    follow_symlinks: false,
    cross_filesystems: false,
};
const FOLLOW: RecursiveChmod = RecursiveChmod {
    follow_symlinks: true,
    ..FILES
};
const REMOVE_SEARCH: RecursiveChmod = RecursiveChmod {
    directories: ModeChange {
        mask: 0o111,
        value: 0,
    },
    ..FOLLOW
};

async fn walk(
    targets: Vec<ChmodTarget>,
    changes: RecursiveChmod,
    answer: impl FnMut(&Path, Step, &VfsError) -> Decision,
) -> (Outcome, HashSet<(u64, u64)>, Vec<Progress<PathBuf>>) {
    walk_with_owner(targets, changes, Ownership::default(), answer).await
}

async fn walk_with_owner(
    targets: Vec<ChmodTarget>,
    changes: RecursiveChmod,
    owner: Ownership,
    mut answer: impl FnMut(&Path, Step, &VfsError) -> Decision,
) -> (Outcome, HashSet<(u64, u64)>, Vec<Progress<PathBuf>>) {
    let (events, incoming) = mpsc::unbounded_channel();
    let job = tokio::spawn(async move {
        let mut reporter = Reporter::new(events, CancellationToken::new());
        chmod_recursive(targets, changes, owner, &mut reporter).await
    });
    let reports = listen(incoming, |path, step, error| answer(path, step, &error)).await;
    let (outcome, inodes) = job.await.unwrap();
    (outcome, inodes, reports)
}

fn unexpected(path: &Path, step: Step, error: &VfsError) -> Decision {
    panic!("{step:?} {path:?}: {error}")
}

#[tokio::test]
async fn ownership_includes_nested_links_or_their_targets_with_separate_permission_masks() {
    for follow_symlinks in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let path = |name: &str| tmp.path().join(name);
        fs::create_dir(path("dir")).unwrap();
        fs::set_permissions(path("dir"), fs::Permissions::from_mode(0o700)).unwrap();
        let dir = target(path("dir"));
        let inside = file(path("dir/file"), 0o600);
        fs::hard_link(&inside.path, path("dir/hard")).unwrap();
        let outside = file(path("outside"), 0o600);
        symlink("../outside", path("dir/link")).unwrap();
        symlink("../outside", path("dir/alias")).unwrap();
        symlink("missing", path("dir/broken")).unwrap();
        testing::mkfifo(&path("dir/pipe"));
        fs::set_permissions(path("dir/pipe"), fs::Permissions::from_mode(0o600)).unwrap();
        let owner = Ownership {
            uid: dir.metadata.uid,
            gid: dir.metadata.gid,
        };
        let changes = RecursiveChmod {
            directories: ModeChange {
                mask: 0o070,
                value: 0o050,
            },
            follow_symlinks,
            ..FILES
        };
        let (outcome, inodes, _) = walk_with_owner(vec![dir], changes, owner, unexpected).await;
        let counts = if follow_symlinks { (6, 1) } else { (7, 0) };
        assert_eq!((outcome.done, outcome.skipped), counts);
        assert_eq!(inodes.len(), if follow_symlinks { 4 } else { 6 });
        assert_eq!(target(path("dir/pipe")).metadata.permissions, Some(0o640));
        for name in ["dir/link", "dir/alias", "dir/broken"] {
            let link = target(path(name));
            assert_eq!(
                inodes.contains(&link.metadata.inode.unwrap()),
                !follow_symlinks
            );
        }
        assert_eq!(
            inodes.contains(&outside.metadata.inode.unwrap()),
            follow_symlinks
        );
        let expected = if follow_symlinks { 0o640 } else { 0o600 };
        assert_eq!(target(outside.path).metadata.permissions, Some(expected));
        assert_eq!(target(inside.path).metadata.permissions, Some(0o640));
        assert_eq!(target(path("dir")).metadata.permissions, Some(0o750));
    }
}

#[tokio::test]
async fn ownership_only_defers_a_parent_reached_by_a_link_until_the_root_is_done() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("dir");
    fs::create_dir(&dir).unwrap();
    symlink("..", dir.join("up")).unwrap();
    let root = target(dir.clone());
    let owner = Ownership {
        uid: root.metadata.uid,
        gid: None,
    };
    let changes = RecursiveChmod {
        files: KEEP,
        ..FOLLOW
    };
    let (outcome, inodes, reports) = walk_with_owner(vec![root], changes, owner, unexpected).await;
    assert_eq!((outcome.done, outcome.skipped, inodes.len()), (2, 1, 2));
    let last = reports.last().unwrap();
    assert_eq!(last.current, dir.join("up"));
    assert_eq!(last.items_done, 2);
}

#[tokio::test]
async fn a_late_alias_must_still_match_the_result_of_the_first_change() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir(path("dir")).unwrap();
    let first = file(path("first"), 0o600);
    fs::hard_link(&first.path, path("dir/alias")).unwrap();
    let missing = file(path("missing"), 0o600);
    fs::remove_file(&missing.path).unwrap();
    let owner = Ownership {
        uid: None,
        gid: first.metadata.gid,
    };
    let roots = vec![first, missing, target(path("dir"))];
    let (outcome, _, _) = walk_with_owner(roots, FILES, owner, |at, step, error| {
        assert_eq!(step, Step::SetAttributes);
        if at == path("missing") {
            assert_matches!(error, VfsError::NotFound(..));
            fs::set_permissions(path("first"), fs::Permissions::from_mode(0o644)).unwrap();
        } else {
            assert_eq!(at, path("dir/alias"));
            assert_matches!(error, VfsError::Changed(_));
        }
        Decision::Skip
    })
    .await;
    assert_eq!((outcome.done, outcome.skipped), (2, 2));
    assert_eq!(target(path("first")).metadata.permissions, Some(0o644));
}

#[tokio::test]
async fn a_followed_root_changes_files_and_sockets_before_directories_and_skips_nested_links() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir_all(path("dir/sub")).unwrap();
    fs::set_permissions(path("dir"), fs::Permissions::from_mode(0o1700)).unwrap();
    fs::set_permissions(path("dir/sub"), fs::Permissions::from_mode(0o700)).unwrap();
    let first = file(path("dir/sub/first"), 0o604);
    let second = file(path("dir/second"), 0o700);
    let outside = file(path("outside"), 0o600);
    symlink("dir", path("selected")).unwrap();
    symlink("..", path("dir/sub/loop")).unwrap();
    symlink("../outside", path("dir/link")).unwrap();
    let _listener = std::os::unix::net::UnixListener::bind(path("dir/socket")).unwrap();
    fs::set_permissions(path("dir/socket"), fs::Permissions::from_mode(0o600)).unwrap();

    let changes = RecursiveChmod {
        directories: ModeChange {
            mask: 0o111,
            value: 0,
        },
        ..FILES
    };
    let roots = vec![followed(path("selected"))];
    let (outcome, inodes, reports) = walk(roots, changes, unexpected).await;
    for (name, expected) in [("dir", 0o1600), ("dir/sub", 0o600)] {
        let mode = target(path(name)).metadata.permissions;
        fs::set_permissions(path(name), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(mode, Some(expected));
    }
    assert_eq!(target(first.path).metadata.permissions, Some(0o644));
    assert_eq!(target(second.path).metadata.permissions, Some(0o740));
    assert_eq!(target(path("dir/socket")).metadata.permissions, Some(0o640));
    assert_eq!(target(outside.path).metadata.permissions, Some(0o600));
    assert_eq!(
        (outcome.done, outcome.skipped, outcome.aborted),
        (5, 2, false)
    );
    assert_eq!(inodes.len(), 5);
    assert!(inodes.contains(&first.metadata.inode.unwrap()));
    assert!(!inodes.contains(&outside.metadata.inode.unwrap()));
    for report in &reports {
        assert_eq!(report.items_total, 0);
        assert_eq!(report.dirs.unwrap().total, 0);
    }
    let last = reports.last().unwrap();
    assert_eq!(last.current, path("selected"));
    assert_eq!((last.items_done, last.skipped, last.errors), (6, 2, 0));
    assert_eq!(last.dirs.unwrap().done, 1);
}

#[tokio::test]
async fn following_nested_links_visits_external_targets_including_fifos_once_and_skips_cycles() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    for dir in ["dir", "shared"] {
        fs::create_dir(path(dir)).unwrap();
        fs::set_permissions(path(dir), fs::Permissions::from_mode(0o700)).unwrap();
    }
    let outside = file(path("outside"), 0o600);
    let leaf = file(path("shared/leaf"), 0o700);
    symlink("outside", path("chain")).unwrap();
    symlink("../chain", path("dir/file")).unwrap();
    symlink("../shared", path("dir/relative")).unwrap();
    symlink(path("shared"), path("dir/absolute")).unwrap();
    symlink("../dir", path("shared/back")).unwrap();
    symlink("gone", path("dir/dangling")).unwrap();
    symlink("b", path("dir/a")).unwrap();
    symlink("a", path("dir/b")).unwrap();
    testing::mkfifo(&path("fifo"));
    fs::set_permissions(path("fifo"), fs::Permissions::from_mode(0o600)).unwrap();
    symlink("../fifo", path("dir/pipe")).unwrap();

    let changes = RecursiveChmod {
        directories: ModeChange {
            mask: 0o070,
            value: 0o050,
        },
        ..FOLLOW
    };
    let (outcome, inodes, reports) = walk(vec![target(path("dir"))], changes, unexpected).await;
    assert_eq!(
        (outcome.done, outcome.skipped, outcome.aborted),
        (6, 4, false)
    );
    assert_eq!(inodes.len(), 5);
    let pipe = target(path("fifo"));
    assert!(inodes.contains(&pipe.metadata.inode.unwrap()));
    assert_eq!(pipe.metadata.permissions, Some(0o640));
    assert!(inodes.contains(&outside.metadata.inode.unwrap()));
    assert!(inodes.contains(&leaf.metadata.inode.unwrap()));
    assert_eq!(
        reports
            .iter()
            .filter(|r| r.current.ends_with("leaf"))
            .count(),
        1
    );
    assert_eq!(reports.last().unwrap().errors, 0);
    assert_eq!(target(outside.path).metadata.permissions, Some(0o640));
    assert_eq!(target(leaf.path).metadata.permissions, Some(0o740));
    assert_eq!(target(path("shared")).metadata.permissions, Some(0o750));
    assert_eq!(target(path("dir")).metadata.permissions, Some(0o750));
}

#[tokio::test]
async fn retrying_an_inaccessible_nested_link_refuses_a_replacement() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir(path("dir")).unwrap();
    fs::create_dir(path("locked")).unwrap();
    file(path("locked/file"), 0o600);
    file(path("replacement"), 0o600);
    symlink("../locked/file", path("dir/link")).unwrap();
    fs::set_permissions(path("locked"), fs::Permissions::from_mode(0o600)).unwrap();
    if fs::metadata(path("dir/link")).is_ok() {
        // Root can search the directory anyway.
        return;
    }

    let mut steps = Vec::new();
    let (outcome, _, reports) = walk(vec![target(path("dir"))], FOLLOW, |at, step, error| {
        assert_eq!(at, path("dir/link"));
        steps.push(step);
        if step == Step::Inspect {
            assert_matches!(error, VfsError::PermissionDenied(..));
            fs::rename(at, path("original")).unwrap();
            symlink("../replacement", at).unwrap();
            Decision::Retry
        } else {
            assert_matches!(error, VfsError::Changed(_));
            Decision::Skip
        }
    })
    .await;
    fs::set_permissions(path("locked"), fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(steps, [Step::Inspect, Step::SetAttributes]);
    assert_eq!((outcome.done, outcome.skipped), (1, 1));
    assert_eq!(reports.last().unwrap().errors, 1);
    assert_eq!(
        target(path("locked/file")).metadata.permissions,
        Some(0o600)
    );
    assert_eq!(
        target(path("replacement")).metadata.permissions,
        Some(0o600)
    );
}

#[tokio::test]
async fn skipping_a_replaced_selected_link_also_protects_its_name_from_nested_links() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir(path("dir")).unwrap();
    file(path("old"), 0o600);
    symlink("old", path("selected")).unwrap();
    symlink("../selected", path("dir/link")).unwrap();
    let roots = vec![target(path("dir")), followed(path("selected"))];
    fs::rename(path("selected"), path("aside")).unwrap();
    let replacement = file(path("selected"), 0o600);

    let (outcome, inodes, _) = walk(roots, FOLLOW, |at, _, error| {
        assert_eq!(at, path("selected"));
        assert_matches!(error, VfsError::Changed(_));
        Decision::Skip
    })
    .await;
    assert_eq!((outcome.done, outcome.skipped), (1, 2));
    assert!(!inodes.contains(&replacement.metadata.inode.unwrap()));
    assert_eq!(target(replacement.path).metadata.permissions, Some(0o600));
}

#[tokio::test]
async fn a_nested_link_cannot_enter_a_replacement_before_its_selected_root_is_checked() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir(path("first")).unwrap();
    fs::create_dir(path("second")).unwrap();
    symlink("../second", path("first/link")).unwrap();
    let stale = file(path("stale"), 0o600);
    let roots = vec![target(path("first")), target(path("second")), stale];
    fs::rename(path("stale"), path("saved")).unwrap();

    let (outcome, inodes, _) = walk(roots, FOLLOW, |at, step, error| {
        if at == path("stale") {
            assert_matches!(error, VfsError::NotFound(..));
            fs::rename(path("second"), path("aside")).unwrap();
            fs::create_dir(path("second")).unwrap();
            file(path("second/leaf"), 0o600);
            return Decision::Skip;
        }
        assert_eq!(at, path("second"));
        assert_eq!(step, Step::SetAttributes);
        assert_matches!(error, VfsError::Changed(_));
        Decision::Skip
    })
    .await;
    assert_eq!((outcome.done, outcome.skipped), (1, 3));
    let leaf = target(path("second/leaf"));
    assert!(!inodes.contains(&leaf.metadata.inode.unwrap()));
    assert_eq!(leaf.metadata.permissions, Some(0o600));
}

#[tokio::test]
async fn a_queued_link_cannot_enter_a_replacement_moved_while_the_job_asked() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    for name in ["first", "second", "locked", "one", "two"] {
        fs::create_dir(path(name)).unwrap();
    }
    file(path("locked/file"), 0o600);
    fs::set_permissions(path("locked"), fs::Permissions::from_mode(0o600)).unwrap();
    if fs::metadata(path("locked/file")).is_ok() {
        return;
    }
    for name in ["one", "two"] {
        symlink(format!("../{name}"), path("first").join(name)).unwrap();
        symlink("../locked/file", path(name).join("blocked")).unwrap();
        file(path(name).join("leaf"), 0o600);
    }
    let roots = vec![target(path("first")), target(path("second"))];
    let owner = Ownership {
        uid: roots[0].metadata.uid,
        gid: None,
    };
    let (_, visited, _) = walk_with_owner(roots, FOLLOW, owner, |at, step, error| {
        if step == Step::Inspect {
            assert_matches!(error, VfsError::PermissionDenied(..));
            let other = if at == path("first/one/blocked") {
                "two"
            } else {
                "one"
            };
            fs::set_permissions(path("locked"), fs::Permissions::from_mode(0o700)).unwrap();
            fs::rename(path("second"), path("aside")).unwrap();
            fs::rename(path(other), path("second")).unwrap();
            symlink("second", path(other)).unwrap();
        } else {
            assert_eq!(at, path("second"));
            assert_matches!(error, VfsError::Changed(_));
        }
        Decision::Skip
    })
    .await;
    let replacement = target(path("second/leaf"));
    assert_eq!(replacement.metadata.permissions, Some(0o600));
    assert!(!visited.contains(&replacement.metadata.inode.unwrap()));
}

#[tokio::test]
async fn reaching_selected_names_through_their_parent_does_not_authorize_replacements() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir(path("first")).unwrap();
    fs::create_dir(path("second")).unwrap();
    symlink("..", path("first/up")).unwrap();
    let roots = vec![target(path("first")), target(path("second"))];
    fs::rename(path("second"), path("aside")).unwrap();
    fs::create_dir(path("second")).unwrap();
    let leaf = file(path("second/leaf"), 0o600);
    let neighbor = file(path("neighbor"), 0o600);
    let (outcome, inodes, _) = walk(roots, FOLLOW, |at, _, error| {
        assert_eq!(at, path("second"));
        assert_matches!(error, VfsError::Changed(_));
        Decision::Skip
    })
    .await;
    assert!(!outcome.aborted);
    assert!(!inodes.contains(&leaf.metadata.inode.unwrap()));
    assert_eq!(target(leaf.path).metadata.permissions, Some(0o600));
    assert_eq!(target(neighbor.path).metadata.permissions, Some(0o640));
}

#[tokio::test]
async fn finishing_one_alias_keeps_another_selected_name_protected_until_its_own_check() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir(path("shared")).unwrap();
    fs::create_dir(path("walk")).unwrap();
    symlink("shared", path("a")).unwrap();
    symlink("walk", path("b")).unwrap();
    symlink("shared", path("c")).unwrap();
    symlink("../c", path("walk/link")).unwrap();
    let roots = ["a", "b", "c"].map(|name| followed(path(name)));
    fs::rename(path("c"), path("aside")).unwrap();
    let replacement = file(path("c"), 0o600);
    let (outcome, inodes, _) = walk(roots.into(), FOLLOW, |at, _, error| {
        assert_eq!(at, path("c"));
        assert_matches!(error, VfsError::Changed(_));
        Decision::Skip
    })
    .await;
    assert_eq!((outcome.done, outcome.skipped), (2, 2));
    assert!(!inodes.contains(&replacement.metadata.inode.unwrap()));
    assert_eq!(target(replacement.path).metadata.permissions, Some(0o600));
}

#[tokio::test]
async fn a_deferred_directory_checks_every_selected_alias_before_changing_mode() {
    for replaced in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let path = |name: &str| tmp.path().join(name);
        fs::create_dir(path("d")).unwrap();
        fs::set_permissions(path("d"), fs::Permissions::from_mode(0o700)).unwrap();
        file(path("d/file"), 0o600);
        symlink("d", path("a")).unwrap();
        symlink("d", path("b")).unwrap();
        symlink("d/file", path("f")).unwrap();
        let roots = ["a", "b", "f"].map(|name| followed(path(name)));
        if replaced {
            fs::rename(path("b"), path("aside")).unwrap();
            symlink("d", path("b")).unwrap();
        }
        let mut errors = 0;
        let (outcome, _, _) = walk(roots.into(), REMOVE_SEARCH, |at, _, error| {
            assert_eq!(at, path("b"));
            assert_matches!(error, VfsError::Changed(_));
            errors += 1;
            Decision::Skip
        })
        .await;
        let mode = target(path("d")).metadata.permissions;
        fs::set_permissions(path("d"), fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(mode, Some(0o600));
        assert_eq!(errors, u64::from(replaced));
        assert_eq!((outcome.done, outcome.skipped), (4 - errors, errors));
    }
}

#[tokio::test]
async fn a_failed_deferred_change_counts_all_its_verified_names_as_skipped() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir(path("d")).unwrap();
    fs::set_permissions(path("d"), fs::Permissions::from_mode(0o700)).unwrap();
    file(path("d/file"), 0o600);
    for name in ["a", "b", "c"] {
        symlink("d", path(name)).unwrap();
    }
    symlink("d/file", path("f")).unwrap();
    let roots = ["a", "b", "c", "f"].map(|name| followed(path(name)));
    fs::rename(path("c"), path("aside")).unwrap();
    symlink("d", path("c")).unwrap();
    let mut failures = Vec::new();
    let (outcome, _, _) = walk(roots.into(), REMOVE_SEARCH, |at, _, error| {
        assert_matches!(error, VfsError::Changed(_));
        failures.push(at.to_owned());
        if at == path("c") {
            fs::set_permissions(path("d"), fs::Permissions::from_mode(0o750)).unwrap();
        }
        Decision::Skip
    })
    .await;
    assert_eq!(failures, [path("c"), path("a")]);
    assert_eq!(target(path("d")).metadata.permissions, Some(0o750));
    assert_eq!((outcome.done, outcome.skipped), (2, 3));
}

#[tokio::test]
async fn a_cycle_through_the_selected_link_keeps_its_parent_searchable_until_the_root_is_done() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    for name in ["top", "tree"] {
        fs::create_dir(path(name)).unwrap();
        fs::set_permissions(path(name), fs::Permissions::from_mode(0o700)).unwrap();
    }
    symlink("../tree", path("top/selected")).unwrap();
    symlink("../top", path("tree/back")).unwrap();
    let roots = vec![followed(path("top/selected"))];
    let (outcome, _, _) = walk(roots, REMOVE_SEARCH, |_, _, _| Decision::Abort).await;
    let modes = ["top", "tree"].map(|name| {
        let mode = target(path(name)).metadata.permissions;
        fs::set_permissions(path(name), fs::Permissions::from_mode(0o700)).unwrap();
        mode
    });
    assert!(!outcome.aborted);
    assert_eq!(modes, [Some(0o600); 2]);
}

#[tokio::test]
async fn links_back_to_the_root_do_not_hold_every_child_open_until_the_walk_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir(path("tree")).unwrap();
    for name in ["tree/first", "tree/second"] {
        fs::create_dir(path(name)).unwrap();
        symlink("..", path(name).join("up")).unwrap();
    }
    symlink("tree", path("pick")).unwrap();
    for root in [target(path("tree")), followed(path("pick"))] {
        let name = root.path.clone();
        let owner = Ownership {
            uid: root.metadata.uid,
            gid: None,
        };
        let (outcome, _, reports) = walk_with_owner(vec![root], FOLLOW, owner, unexpected).await;
        assert_eq!((outcome.done, outcome.skipped), (3, 2));
        assert_eq!(reports.iter().filter(|p| p.current == name).count(), 2);
        assert_eq!(reports.last().unwrap().current, name);
    }
}

#[tokio::test]
async fn a_link_chain_keeps_its_intermediate_directories_searchable_until_the_root_is_checked() {
    for next in ["gate/next", "gate/through/next"] {
        let tmp = tempfile::tempdir().unwrap();
        let path = |name: &str| tmp.path().join(name);
        for dir in ["gate", "tree", "middle"] {
            fs::create_dir(path(dir)).unwrap();
            fs::set_permissions(path(dir), fs::Permissions::from_mode(0o700)).unwrap();
        }
        symlink(next, path("pick")).unwrap();
        if next == "gate/through/next" {
            symlink("../middle", path("gate/through")).unwrap();
        }
        symlink("../tree", path(next)).unwrap();
        symlink("../gate", path("tree/back")).unwrap();
        let root = followed(path("pick"));
        let (outcome, _, _) = walk(vec![root], REMOVE_SEARCH, |_, _, _| Decision::Abort).await;
        let modes = ["tree", "gate", "middle"].map(|name| {
            let mode = target(path(name)).metadata.permissions;
            fs::set_permissions(path(name), fs::Permissions::from_mode(0o700)).unwrap();
            mode
        });
        assert!(!outcome.aborted, "{next}");
        let middle = if next == "gate/next" { 0o700 } else { 0o600 };
        assert_eq!(modes, [Some(0o600), Some(0o600), Some(middle)]);
    }
}

#[tokio::test]
async fn resolving_a_parent_component_still_needs_search_access_to_the_directory_before_it() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    for dir in ["outer", "outer/gate", "outer/tree"] {
        fs::create_dir(path(dir)).unwrap();
        fs::set_permissions(path(dir), fs::Permissions::from_mode(0o700)).unwrap();
    }
    symlink("outer/gate", path("bridge")).unwrap();
    symlink("bridge/../tree", path("pick")).unwrap();
    symlink("../gate", path("outer/tree/back")).unwrap();
    let root = followed(path("pick"));
    let (outcome, _, _) = walk(vec![root], REMOVE_SEARCH, |_, _, _| Decision::Skip).await;
    let modes = ["outer/gate", "outer/tree"].map(|name| {
        let mode = target(path(name)).metadata.permissions;
        fs::set_permissions(path(name), fs::Permissions::from_mode(0o700)).unwrap();
        mode
    });
    assert_eq!((outcome.done, outcome.skipped), (2, 0));
    assert_eq!(modes, [Some(0o600); 2]);
}

#[tokio::test]
async fn the_panel_path_can_also_pass_through_an_intermediate_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    for dir in ["gate", "work", "work/tree"] {
        fs::create_dir(path(dir)).unwrap();
        fs::set_permissions(path(dir), fs::Permissions::from_mode(0o700)).unwrap();
    }
    symlink("gate/../work", path("view")).unwrap();
    symlink("../../gate", path("work/tree/back")).unwrap();
    let root = target(path("view/tree"));
    let (outcome, _, _) = walk(vec![root], REMOVE_SEARCH, |_, _, _| Decision::Skip).await;
    let modes = ["gate", "work/tree"].map(|name| {
        let mode = target(path(name)).metadata.permissions;
        fs::set_permissions(path(name), fs::Permissions::from_mode(0o700)).unwrap();
        mode
    });
    assert_eq!((outcome.done, outcome.skipped), (2, 0));
    assert_eq!(modes, [Some(0o600); 2]);
}

#[tokio::test]
async fn sibling_links_share_search_access_until_both_branches_finish() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    let dirs = ["tree", "gate", "first", "second"];
    for dir in dirs {
        fs::create_dir(path(dir)).unwrap();
        fs::set_permissions(path(dir), fs::Permissions::from_mode(0o700)).unwrap();
    }
    for name in ["first", "second"] {
        symlink(format!("../gate/../{name}"), path("tree").join(name)).unwrap();
        symlink("../gate", path(name).join("back")).unwrap();
        file(path(name).join("file"), 0o600);
    }
    let root = target(path("tree"));
    let (outcome, _, _) = walk(vec![root], REMOVE_SEARCH, |_, _, _| Decision::Skip).await;
    let modes = dirs.map(|name| {
        let mode = target(path(name)).metadata.permissions;
        fs::set_permissions(path(name), fs::Permissions::from_mode(0o700)).unwrap();
        mode
    });
    assert_eq!((outcome.done, outcome.skipped), (6, 1));
    assert_eq!(modes, [Some(0o600); 4]);
    for name in ["first", "second"] {
        assert_eq!(
            target(path(name).join("file")).metadata.permissions,
            Some(0o640)
        );
    }
}

#[tokio::test]
async fn a_nested_link_releases_its_parent_before_visiting_the_next_link() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir(path("tree")).unwrap();
    for name in ["one", "two"] {
        let sub = path(name).join("sub");
        fs::create_dir_all(&sub).unwrap();
        symlink("..", sub.join("up")).unwrap();
        symlink(format!("../{name}/sub"), path("tree").join(name)).unwrap();
    }
    let root = target(path("tree"));
    let owner = Ownership {
        uid: root.metadata.uid,
        gid: None,
    };
    let (outcome, _, reports) = walk_with_owner(vec![root], FOLLOW, owner, unexpected).await;
    assert_eq!((outcome.done, outcome.skipped), (5, 2));
    assert_eq!(reports.last().unwrap().current, path("tree"));
    assert_eq!(reports.last().unwrap().items_done, 6);
}

#[tokio::test]
async fn a_link_up_the_tree_does_not_remove_search_permission_before_finishing_the_root() {
    let tmp = tempfile::tempdir().unwrap();
    let top = tmp.path().join("top");
    let parent = top.join("parent");
    let dir = parent.join("dir");
    fs::create_dir_all(&dir).unwrap();
    let paths = [&top, &parent, &dir];
    for path in paths {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    symlink("../..", dir.join("up")).unwrap();
    let (outcome, _, _) = walk(vec![target(dir.clone())], REMOVE_SEARCH, |_, _, _| {
        Decision::Abort
    })
    .await;
    let modes = paths.map(|path| {
        let mode = target(path.clone()).metadata.permissions;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        mode
    });
    assert!(!outcome.aborted);
    assert_eq!(modes, [Some(0o600); 3]);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_link_to_another_device_needs_both_follow_and_permission_to_cross() {
    let tmp = tempfile::tempdir().unwrap();
    let Ok(other) = tempfile::tempdir_in("/dev/shm") else {
        return;
    };
    let dir = target(tmp.path().to_owned());
    let leaf = file(other.path().join("leaf"), 0o600);
    if dir.metadata.inode.unwrap().0 == leaf.metadata.inode.unwrap().0 {
        return;
    }
    symlink(other.path(), tmp.path().join("link")).unwrap();
    let (outcome, _, _) = walk(vec![dir.clone()], FOLLOW, unexpected).await;
    assert_eq!((outcome.done, outcome.skipped), (1, 1));
    assert_eq!(target(leaf.path.clone()).metadata.permissions, Some(0o600));
    let changes = RecursiveChmod {
        cross_filesystems: true,
        ..FOLLOW
    };
    let (outcome, _, _) = walk(vec![dir], changes, unexpected).await;
    assert_eq!((outcome.done, outcome.skipped), (3, 0));
    assert_eq!(target(leaf.path).metadata.permissions, Some(0o640));
}

#[tokio::test]
async fn an_empty_mask_preserves_that_kind_without_stopping_the_walk() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("dir");
    fs::create_dir(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let leaf = file(dir.join("file"), 0o600);
    let (outcome, _, _) = walk(vec![target(dir.clone())], FILES, unexpected).await;
    assert_eq!(outcome.done, 2);
    assert_eq!(target(dir.clone()).metadata.permissions, Some(0o700));
    assert_eq!(target(leaf.path.clone()).metadata.permissions, Some(0o640));
    let directories = RecursiveChmod {
        files: KEEP,
        directories: GROUP_READ,
        ..FILES
    };
    let (outcome, _, _) = walk(vec![target(dir.clone())], directories, unexpected).await;
    assert_eq!(outcome.done, 2);
    assert_eq!(target(dir).metadata.permissions, Some(0o740));
    assert_eq!(target(leaf.path).metadata.permissions, Some(0o640));
}

#[tokio::test]
async fn overlapping_roots_check_each_name_but_walk_and_change_each_inode_once() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir(path("dir")).unwrap();
    fs::set_permissions(path("dir"), fs::Permissions::from_mode(0o700)).unwrap();
    file(path("dir/file"), 0o600);
    fs::hard_link(path("dir/file"), path("hard")).unwrap();
    symlink("dir", path("alias")).unwrap();
    let targets = vec![
        target(path("dir")),
        followed(path("alias")),
        target(path("hard")),
    ];
    let changes = RecursiveChmod {
        files: ModeChange {
            mask: 0o400,
            value: 0,
        },
        directories: ModeChange {
            mask: 0o100,
            value: 0,
        },
        ..FILES
    };
    let (outcome, inodes, reports) = walk(targets, changes, unexpected).await;
    let mode = target(path("dir")).metadata.permissions;
    fs::set_permissions(path("dir"), fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(mode, Some(0o600));
    assert_eq!(target(path("dir/file")).metadata.permissions, Some(0o200));
    assert_eq!((outcome.done, outcome.skipped, inodes.len()), (4, 0, 2));
    assert_eq!(reports[0].current, path("hard"));
    assert_eq!(reports[1].current, path("alias"));
    assert_eq!(reports.last().unwrap().current, path("dir"));
}

#[tokio::test]
async fn skipping_a_changed_selected_directory_keeps_its_contents_through_every_alias() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir_all(path("dir/sub")).unwrap();
    fs::set_permissions(path("dir/sub"), fs::Permissions::from_mode(0o700)).unwrap();
    let inner = file(path("dir/sub/file"), 0o600);
    symlink("dir/sub", path("link")).unwrap();
    let targets = vec![
        target(path("dir")),
        target(path("dir/sub")),
        followed(path("link")),
    ];
    fs::set_permissions(path("dir/sub"), fs::Permissions::from_mode(0o750)).unwrap();
    let (outcome, inodes, reports) = walk(targets, FILES, |at, step, error| {
        assert_eq!(at, path("link"));
        assert_eq!(step, Step::SetAttributes);
        assert_matches!(error, VfsError::Changed(_));
        Decision::Skip
    })
    .await;
    assert_eq!((outcome.done, outcome.skipped), (1, 3));
    let last = reports.last().unwrap();
    assert_eq!(last.errors, 1);
    assert_eq!(last.dirs.unwrap().done, 3);
    assert!(!inodes.contains(&inner.metadata.inode.unwrap()));
    assert_eq!(target(inner.path).metadata.permissions, Some(0o600));
}

#[tokio::test]
async fn a_skipped_link_protects_the_selected_inode_and_a_replacement_at_its_target_name() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir(path("dir")).unwrap();
    file(path("dir/file"), 0o600);
    symlink("dir/file", path("selected")).unwrap();
    let targets = vec![target(path("dir")), followed(path("selected"))];
    fs::hard_link(path("dir/file"), path("dir/other")).unwrap();
    fs::remove_file(path("dir/file")).unwrap();
    file(path("dir/file"), 0o600);
    let (outcome, _, _) = walk(targets, FILES, |at, _, error| {
        assert_eq!(at, path("selected"));
        assert_matches!(error, VfsError::Changed(_));
        Decision::Skip
    })
    .await;
    assert_eq!((outcome.done, outcome.skipped), (1, 3));
    for name in ["dir/file", "dir/other"] {
        assert_eq!(target(path(name)).metadata.permissions, Some(0o600));
    }
}

#[tokio::test]
async fn retry_checks_the_original_root_and_abort_returns_the_inodes_already_visited() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    for dir in ["retry", "abort", "later"] {
        fs::create_dir(path(dir)).unwrap();
    }
    let inner = file(path("retry/file"), 0o600);
    let later = file(path("later/file"), 0o600);
    let targets = ["retry", "abort", "later"].map(|name| target(path(name)));
    fs::rename(path("retry"), path("aside")).unwrap();
    fs::remove_dir(path("abort")).unwrap();
    let (outcome, inodes, _) = walk(targets.into(), FILES, |at, step, error| {
        assert_eq!(step, Step::List);
        assert_matches!(error, VfsError::NotFound(..));
        if at == path("retry") {
            fs::rename(path("aside"), at).unwrap();
            Decision::Retry
        } else {
            assert_eq!(at, path("abort"));
            Decision::Abort
        }
    })
    .await;
    assert!(outcome.aborted);
    assert_eq!(outcome.done, 2);
    assert!(inodes.contains(&inner.metadata.inode.unwrap()));
    assert!(!inodes.contains(&later.metadata.inode.unwrap()));
    assert_eq!(target(inner.path).metadata.permissions, Some(0o640));
    assert_eq!(target(later.path).metadata.permissions, Some(0o600));
}

#[tokio::test(start_paused = true)]
async fn cancellation_while_paused_prevents_the_walk() {
    let tmp = tempfile::tempdir().unwrap();
    let leaf = file(tmp.path().join("file"), 0o600);
    let (events, _incoming) = mpsc::unbounded_channel();
    let (_pause, paused) = watch::channel(true);
    let cancel = CancellationToken::new();
    let mut reporter = Reporter::new(events, cancel.clone()).paused_by(paused);
    let roots = vec![target(tmp.path().to_owned())];
    let mut job = std::pin::pin!(chmod_recursive(
        roots,
        FILES,
        Ownership::default(),
        &mut reporter
    ));
    assert!(
        tokio::time::timeout(Duration::from_secs(1), &mut job)
            .await
            .is_err()
    );
    cancel.cancel();
    let (outcome, inodes) = job.await;
    assert!(outcome.aborted);
    assert!(inodes.is_empty());
    assert_eq!(target(leaf.path).metadata.permissions, Some(0o600));
}

#[tokio::test]
async fn skipping_a_missing_link_target_keeps_a_replacement_created_during_the_question() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir(path("dir")).unwrap();
    file(path("dir/file"), 0o600);
    symlink("dir/file", path("selected")).unwrap();
    let targets = vec![target(path("dir")), followed(path("selected"))];
    fs::rename(path("dir/file"), path("aside")).unwrap();
    let (outcome, _, _) = walk(targets, FILES, |at, _, error| {
        assert_eq!(at, path("selected"));
        assert_matches!(error, VfsError::NotFound(..));
        file(path("dir/file"), 0o600);
        fs::hard_link(path("dir/file"), path("dir/other")).unwrap();
        Decision::Skip
    })
    .await;
    assert_eq!((outcome.done, outcome.skipped), (1, 3));
    assert_eq!(target(path("dir/file")).metadata.permissions, Some(0o600));
}

#[tokio::test]
async fn skipping_a_missing_link_respects_the_file_systems_name_comparison() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name);
    fs::create_dir(path("dir")).unwrap();
    file(path("dir/file"), 0o600);
    symlink("dir/file", path("selected")).unwrap();
    let targets = vec![target(path("dir")), followed(path("selected"))];
    fs::rename(path("dir/file"), path("aside")).unwrap();
    let (outcome, _, _) = walk(targets, FILES, |at, _, error| {
        assert_eq!(at, path("selected"));
        assert_matches!(error, VfsError::NotFound(..));
        file(path("dir/FILE"), 0o600);
        Decision::Skip
    })
    .await;
    assert!(!outcome.aborted);
    let expected = if path("dir/file").exists() {
        0o600
    } else {
        0o640
    };
    assert_eq!(
        target(path("dir/FILE")).metadata.permissions,
        Some(expected)
    );
}
