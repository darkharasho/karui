//! The KarUI node tree. `@karui/react-dom` sends one JSON batch of ops per React commit;
//! this crate decodes and applies them atomically, and resolves Tailwind classes to decls.

mod color;
mod decl;
mod ops;
mod props;
mod table;
mod tree;

pub use color::{Color, MixColor, MixSpace, VarColor, Vars, mix, parse_css_color};
pub use decl::*;
pub use ops::{Op, decode_batch};
pub use props::{EventMask, Props};
pub use table::{ComputedStyle, NodeState, PageState, ResolvedStyle, ScrollbarStyle, StyleTable, VariantKey};
pub use tree::{Applied, BODY, Cascade, Node, NodeKind, ROOT, Tag, Tree};

#[derive(Debug, thiserror::Error)]
pub enum TreeError {
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("malformed op {index}: {reason}")]
    BadOp { index: usize, reason: String },
    #[error("op {index}: node {id} does not exist")]
    UnknownNode { index: usize, id: u64 },
    #[error("op {index}: node id {id} is already in use")]
    DuplicateId { index: usize, id: u64 },
    #[error("op {index}: {reason}")]
    Invalid { index: usize, reason: String },
    #[error("invalid style table: {0}")]
    Table(String),
}
