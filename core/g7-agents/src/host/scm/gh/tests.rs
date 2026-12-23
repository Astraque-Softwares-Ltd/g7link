// SPDX-License-Identifier: MPL-2.0

mod answers;
mod argv;

use super::*;
use serde_json::json;

use super::answers::{GhAuthor, GhComment, GhReview, comment, iso_ms};
use super::detail::{canonical_repo, repo_host};
use super::diff::{offered, same_halves, side, unquote};

fn hosts() -> Vec<String> {
    vec!["github.com".to_owned()]
}
