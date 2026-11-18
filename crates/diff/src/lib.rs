//! Diff slice: unified-diff parsing, stable [`HunkId`], token-level
//! highlight spans, gap expansion, function context, approval collapse.
//!
//! Contract: `HunkId = sha1(path | old_start,count | new_start,count | norm_lines)`
//! where `norm_lines` trims trailing whitespace, so approvals survive re-fetch.

mod hunk;
mod expand;
pub use hunk::{
    FileStatus, Hunk, HunkCollapse, HunkId, Line, LineKind, Side, Span, diff_spans, hunk_id,
    parse_unified_diff,
};
pub use expand::{Gap, HunkContext, ScopeRow, NEAR_CONTEXT_LINES, expand_gap, function_context};
