// SPDX-License-Identifier: MPL-2.0
//! What a turn changed: its numbers, its patches, and the points kept for it.

use super::*;

// ---- Turn numbers ----

#[tokio::test]
async fn a_turns_numbers_cover_add_modify_delete_rename_mode_and_binary() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    write(&repo, "gone.txt", "bye\n");
    write(&repo, "moved.txt", "one\ntwo\nthree\nfour\nfive\nsix\n");
    write(&repo, "mode.sh", "echo\n");
    lab.commit(&repo, "base");
    let place = lab.place(&repo);
    let (pre, _, _, _) = ready(git::capture(&place, &pre_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    write(&repo, "tracked.txt", "a\nb\nc\n");
    fs::remove_file(repo.join("gone.txt")).unwrap();
    fs::rename(repo.join("moved.txt"), repo.join("renamed.txt")).unwrap();
    fs::set_permissions(repo.join("mode.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(repo.join("blob.bin"), b"\0\x01binary\0").unwrap();
    write(&repo, "with space.txt", "x\n");
    write(&repo, "-dash.txt", "x\n");
    write(&repo, "new\nline.txt", "x\n");
    fs::write(repo.join(std::ffi::OsStr::from_bytes(b"latin\xe9.txt")), "x\n").unwrap();
    let (post, _, _, _) = ready(git::capture(&place, &post_ref(THREAD, 1).unwrap(), PRE_BUDGET).await);
    let stats = turn_stats(&place, &pre, &post).await.unwrap();
    let rows: BTreeMap<&str, (FileStatus, Option<&str>, u32, u32, bool)> = stats
        .rows
        .iter()
        .map(|r| (r.path.as_str(), (r.status, r.from.as_deref(), r.adds, r.dels, r.binary)))
        .collect();
    assert_eq!(rows["tracked.txt"], (FileStatus::Modified, None, 2, 0, false));
    assert_eq!(rows["gone.txt"], (FileStatus::Deleted, None, 0, 1, false));
    assert_eq!(rows["renamed.txt"], (FileStatus::Renamed, Some("moved.txt"), 0, 0, false));
    assert_eq!(rows["mode.sh"], (FileStatus::Modified, None, 0, 0, false));
    assert_eq!(rows["blob.bin"], (FileStatus::Added, None, 0, 0, true));
    assert_eq!(rows["with space.txt"].0, FileStatus::Added);
    assert_eq!(rows["-dash.txt"].0, FileStatus::Added);
    assert_eq!(rows["new\nline.txt"].0, FileStatus::Added);
    assert_eq!(rows["latin\u{fffd}.txt"].0, FileStatus::Added);
    assert_eq!(stats.files, 9);
    assert!(!stats.more);
    // A mode change alone is a change of the file, nothing else.
    assert_eq!(lab.hash("echo\n"), lab.tree(&place, &post)["mode.sh"]);
}

// ---- Keeping and pruning (§U5.6) ----

#[tokio::test]
async fn deleting_refs_removes_those_and_no_others_and_a_gone_point_reads_gone() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    let place = lab.place(&repo);
    let files = listing(&repo.join(".git"));
    for thread in [THREAD, OTHER] {
        for turn in 1..=2 {
            ready(git::capture(&place, &pre_ref(thread, turn).unwrap(), PRE_BUDGET).await);
            write(&repo, "tracked.txt", &format!("{thread}{turn}\n"));
            ready(git::capture(&place, &post_ref(thread, turn).unwrap(), PRE_BUDGET).await);
        }
    }
    let mut both = vec![THREAD.to_owned(), OTHER.to_owned()];
    both.sort();
    assert_eq!(thread_ids(&place).await.unwrap(), both);
    assert_eq!(delete_refs(&place, &turn_refs(THREAD, 1).unwrap()).await.unwrap(), 2);
    assert!(matches!(
        turn_stats(&place, &pre_ref(THREAD, 1).unwrap(), &post_ref(THREAD, 1).unwrap()).await,
        Err(GitError::Gone)
    ));
    turn_stats(&place, &pre_ref(THREAD, 2).unwrap(), &post_ref(THREAD, 2).unwrap()).await.unwrap();
    assert_eq!(delete_refs(&place, &git::thread_refs(OTHER).unwrap()).await.unwrap(), 4);
    assert_eq!(thread_ids(&place).await.unwrap(), vec![THREAD.to_owned()]);
    assert_eq!(delete_refs(&place, &git::thread_refs(OTHER).unwrap()).await.unwrap(), 0);
    assert!(delete_refs(&place, "refs/heads/").await.is_err());
    git::gc(&place).await.unwrap();
    turn_stats(&place, &pre_ref(THREAD, 2).unwrap(), &post_ref(THREAD, 2).unwrap()).await.unwrap();
    // Prune and gc touch only G7's repository.
    assert_eq!(listing(&repo.join(".git")), files);
    assert!(git::store_bytes(&lab.checkpoints()) > 0);
    git::remove_repo(&place).await.unwrap();
    assert!(!place.repo().exists());
}

// ---- Never ----

#[test]
fn the_git_module_never_names_a_destructive_git_command() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/host/git");
    let dir = if dir.exists() {
        dir
    } else {
        Path::new(file!()).parent().unwrap().parent().unwrap().join("src/host/git")
    };
    let mut seen = 0;
    let mut paths: Vec<PathBuf> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).collect();
    while let Some(path) = paths.pop() {
        if path.is_dir() {
            paths.extend(fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        seen += 1;
        for word in [
            "\"clean\"",
            "\"reset\"",
            "\"checkout\"",
            "\"stash\"",
            "\"--force\"",
            "\"-f\"",
            "\"--staged\"",
            "\"--hard\"",
        ] {
            assert!(!text.contains(word), "{} names {word}", path.display());
        }
    }
    assert!(seen >= 2);
}

// ---- Diff (§U5.4) ----

#[tokio::test]
async fn a_patch_is_served_for_listed_paths_only_and_pages_reassemble() {
    let Some(lab) = Lab::new() else { return };
    let repo = lab.repo("u");
    write(&repo, "moved.txt", &"line\n".repeat(20));
    let six = "0123456789abcdef".repeat(4) + "\n";
    write(&repo, "wide.txt", &six.repeat(100_000));
    lab.commit(&repo, "base");
    let place = lab.place(&repo);
    let pre = pre_ref(THREAD, 1).unwrap();
    let post = post_ref(THREAD, 1).unwrap();
    ready(git::capture(&place, &pre, PRE_BUDGET).await);
    write(&repo, "tracked.txt", "a\nadded\n");
    fs::rename(repo.join("moved.txt"), repo.join("renamed.txt")).unwrap();
    write(&repo, "renamed.txt", &("line\n".repeat(20) + "more\n"));
    fs::write(repo.join("blob.bin"), b"\0\x01\x02binary").unwrap();
    // A whole 6.5 MiB file rewritten: a 13 MiB patch.
    write(&repo, "wide.txt", &six.to_uppercase().repeat(100_000));
    for name in ["with space.txt", "-dash.txt", "new\nline.txt"] {
        write(&repo, name, "x\n");
    }
    fs::write(repo.join(std::ffi::OsStr::from_bytes(b"latin\xe9.txt")), "x\n").unwrap();
    sparse(&repo, "big.bin", 11 * MIB);
    ready(git::capture(&place, &post, PRE_BUDGET).await);

    let p = patch(&place, &pre, &post, "tracked.txt").await.unwrap();
    assert!(p.text.contains("@@ -1 +1,2 @@\n a\n+added\n"), "{}", p.text);
    assert!(!p.binary && !p.truncated && !p.unrecorded);
    let p = patch(&place, &pre, &post, "renamed.txt").await.unwrap();
    assert!(p.text.contains("rename from moved.txt") && p.text.contains("+more"), "{}", p.text);
    assert!(patch(&place, &pre, &post, "blob.bin").await.unwrap().binary);
    assert!(patch(&place, &pre, &post, "big.bin").await.unwrap().unrecorded);
    for name in ["with space.txt", "-dash.txt", "new\nline.txt", "latin\u{fffd}.txt"] {
        assert!(patch(&place, &pre, &post, name).await.unwrap().text.contains("+x\n"), "{name}");
    }
    for refused in ["sub/s.txt", "nothing.txt", "../tracked.txt", "/etc/passwd", "build/out.bin"] {
        assert!(matches!(patch(&place, &pre, &post, refused).await, Err(GitError::NotFound)), "{refused}");
    }

    let wide = patch(&place, &pre, &post, "wide.txt").await.unwrap();
    assert!(wide.truncated && wide.text.len() <= MAX_PATCH_FILE && wide.text.ends_with('\n'));
    let (mut offset, mut whole, mut pages) = (0, String::new(), 0);
    loop {
        let (page, next) = wide.page(offset).unwrap();
        assert!(page.ends_with('\n'));
        whole.push_str(page);
        pages += 1;
        match next {
            Some(n) => offset = n,
            None => break,
        }
    }
    assert_eq!(whole, wide.text);
    assert!(pages >= 5);
}
