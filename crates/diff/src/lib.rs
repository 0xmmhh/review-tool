//! Diff slice: unified-diff parsing, stable [`HunkId`], token-level
//! highlight spans, gap expansion, function context, approval collapse.
//!
//! Contract: `HunkId = sha1(path | old_start,count | new_start,count | norm_lines)`
//! where `norm_lines` trims trailing whitespace, so approvals survive re-fetch.

mod context;
mod expand;
mod hunk;
pub mod intraline;
pub mod lang;
pub mod rematch;
pub mod scope;
pub use context::hunk_context;
pub use expand::{
    Gap, HunkContext, NEAR_CONTEXT_LINES, ScopeRow, change_starts, expand_gap, function_context,
};
pub use hunk::{
    FileStatus, Hunk, HunkCollapse, HunkId, Line, LineKind, Side, Span, diff_spans, hunk_id,
    parse_unified_diff,
};
pub use intraline::{PAIR_THRESHOLD, intra_line_spans, pair_lines, similarity};
pub use lang::{Lang, ParsedFile, StyledSpan};
pub use rematch::{Rematch, content_key, rematch};
pub use scope::{Scope, ScopeKind, enclosing_scope};
