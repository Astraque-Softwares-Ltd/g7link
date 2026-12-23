// SPDX-License-Identifier: MPL-2.0

use super::{serve::listed, *};

#[test]
fn folders_come_first_then_names_whatever_their_case() {
    let entry = |name: &str, is_dir| StorageEntry { name: name.into(), size: 1, modified: 0, is_dir };
    let names = |offset| {
        let all = vec![
            entry("b.txt", false),
            entry("Zoo", true),
            entry("A.txt", false),
            entry("art", true),
            entry("a.txt", false),
        ];
        listed(all, offset).into_iter().map(|e| e.name).collect::<Vec<_>>()
    };
    assert_eq!(names(0), ["art", "Zoo", "A.txt", "a.txt", "b.txt"]);
    assert_eq!(names(3), ["a.txt", "b.txt"]);
    assert!(names(9).is_empty());
}
