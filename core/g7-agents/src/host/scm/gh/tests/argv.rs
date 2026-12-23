// SPDX-License-Identifier: MPL-2.0
//! The arguments of every `gh` call.

use super::*;

#[test]
fn every_ask_is_a_row_of_the_list() {
    let asks = [
        Ask::Version,
        Ask::Auth,
        Ask::OfBranch { branch: "feat/x".into() },
        Ask::Create { branch: "feat/x".into(), base: Some("main".into()), title: "-T".into(), draft: true },
        Ask::SearchMine,
        Ask::SearchReview,
        Ask::OpenHere,
        Ask::RepoView,
        Ask::Ready { number: 3 },
        Ask::Merge { number: 3, method: Method::Rebase, head: "a".repeat(40) },
        Ask::View { repo: "o/r".into(), number: 7 },
        Ask::Diff { repo: "ghe.example.test/o/r".into(), number: 7 },
    ];
    for ask in &asks {
        assert!(ask.sound());
        let args: Vec<String> = gh_argv(ask).iter().map(|a| a.to_string_lossy().into_owned()).collect();
        for never in
            ["api", "--admin", "--auto", "--delete-branch", "--fill", "--web", "--editor", "--show-token"]
        {
            assert!(!args.iter().any(|a| a == never), "{ask:?}");
        }
    }
    let create: Vec<String> = gh_argv(&asks[3]).iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(
        create,
        ["pr", "create", "--head", "feat/x", "--base", "main", "--title=-T", "--body-file", "-", "--draft"]
    );
    assert!(!Ask::OfBranch { branch: "--web".into() }.sound());
    assert!(!Ask::Ready { number: 0 }.sound());
    assert!(!Ask::Merge { number: 3, method: Method::Squash, head: "--admin".into() }.sound());
    let merge: Vec<String> = gh_argv(&asks[9]).iter().map(|a| a.to_string_lossy().into_owned()).collect();
    let head = "a".repeat(40);
    assert_eq!(merge, ["pr", "merge", "3", "--rebase", "--match-head-commit", head.as_str()]);
    let view: Vec<String> = gh_argv(&asks[10]).iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(view, ["pr", "view", "7", "--repo", "o/r", "--json", DETAIL_FIELDS]);
    let diff: Vec<String> = gh_argv(&asks[11]).iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!(diff, ["pr", "diff", "7", "--repo", "ghe.example.test/o/r", "--color", "never"]);
    assert_eq!((asks[10].limit(), asks[10].cap()), (CALL_LIMIT, MAX_GH_OUT));
    assert_eq!((asks[11].limit(), asks[11].cap()), (Duration::from_secs(30), 4 << 20));
}

/// `SCM_NEVER` as `tests/forbidden_strings.rs` lists it, unquoted.
fn scm_never() -> Vec<String> {
    const HEAD: &str = "const SCM_NEVER: [&str; ";
    let text = include_str!("../../../../../tests/forbidden_strings.rs");
    let block = &text[text.find(HEAD).unwrap()..];
    let declared: usize = block[HEAD.len()..].split(']').next().unwrap().parse().unwrap();
    let block = &block[..block.find("];").unwrap()];
    let words: Vec<String> = block
        .lines()
        .skip(1)
        .filter_map(|l| l.trim().strip_prefix("\"\\\"")?.strip_suffix("\\\"\",").map(str::to_owned))
        .collect();
    assert_eq!(words.len(), declared, "every word of SCM_NEVER was read");
    words
}

#[test]
fn a_read_names_its_repository() {
    let never = scm_never();
    assert!(never.len() >= 83 && never.iter().any(|w| w == "-R") && never.iter().any(|w| w == "api"));
    for (ask, verb) in [
        (Ask::View { repo: "fictional/repo".into(), number: 212 }, "view"),
        (Ask::Diff { repo: "fictional/repo".into(), number: 212 }, "diff"),
    ] {
        assert!(ask.sound());
        let args: Vec<String> = gh_argv(&ask).iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args[..3], ["pr", verb, "212"]);
        assert_eq!(args[3..5], ["--repo", "fictional/repo"]);
        for word in &never {
            assert!(!args.iter().any(|a| a == word), "{word} in {args:?}");
        }
    }
    assert!(DETAIL_FIELDS.starts_with(PR_FIELDS), "the card's fields, then the detail's");
    for repo in ["-x/y", "a/b/c/d", "../x", "x/..", ".x/y", "o/", "/r", "o//r", "o", "", "o/r b", "o/r\0"] {
        assert!(!repo_ok(repo), "{repo}");
        assert!(!Ask::View { repo: repo.into(), number: 1 }.sound(), "{repo}");
        assert!(!Ask::Diff { repo: repo.into(), number: 1 }.sound(), "{repo}");
    }
    assert!(!repo_ok(&format!("o/{}", "r".repeat(101))));
    assert!(repo_ok(&format!("o/{}", "r".repeat(100))));
    assert!(!Ask::View { repo: "o/r".into(), number: 0 }.sound());
    assert!(!Ask::Diff { repo: "o/r".into(), number: 0 }.sound());
    assert_eq!(canonical_repo("GitHub.com/o/r").as_deref(), Some("o/r"));
    assert_eq!(canonical_repo("GHE.Example.test/o/r").as_deref(), Some("ghe.example.test/o/r"));
    assert_eq!(canonical_repo("o.x/r_y-z").as_deref(), Some("o.x/r_y-z"));
    assert_eq!((repo_host("o/r"), repo_host("ghe.test/o/r")), ("github.com", "ghe.test"));
}
