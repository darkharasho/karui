# Cached pieces: when a size change shows

A piece is a page subtree drawn as a GPUI cached view (`crates/karui-host/src/piece.rs`). A cached
piece keeps the width it was last measured at. This note covers when a size change that comes from
outside the piece reaches the screen.

## Same frame

- **Window resize.** The window size is part of every piece's input (`page_state_gen`), so every
  piece is measured in the resize frame.
- **Predicted by the page update.** Before the frame is laid out, the touched nodes of each batch
  are checked (`Pieces::mark_predicted`). A touched node that is a piece root's tree parent
  re-measures that piece. A touched node, or an ancestor of it up to the piece it is in, that sits
  in a flex row or a grid re-measures the pieces beside it. Examples: a card added to or removed
  from a grid, a parent's class change, a sibling's text that grows.
- **Row height.** In a flex row or a grid, the cached box does not pin the measured height. It
  takes the root's own content height as a minimum and lets the row's stretch apply
  (`Record::content`). A row that grows or shrinks because of a sibling therefore resizes the
  piece in the same layout, and GPUI's cache key (its bounds) redraws it at the new size. This also
  covers changes inside a sibling piece, which do not re-measure the pieces beside it.

## One correction frame

- **Not predicted.** A width change from further up the tree, such as a side panel narrowing the
  grid with no window resize, touches no node near the piece. The frame is laid out with the old
  width. `Fixup` then compares each cached piece's parent with its last measured size, marks the
  stale pieces and asks for the next frame, which measures them. No other input is needed.
- **Content estimate.** The content height is the lowest child's bottom plus the root's bottom
  padding and border. It overestimates when children fill the root (a `flex` row root whose children
  stretch, a `flex-1` child, `mt-auto`, an absolute overlay). The box then keeps its measured height,
  and a shrink waits for a re-measure. That happens in the same frame when predicted. Otherwise it
  happens the next frame, when a sibling piece in the row changes size. If a box comes out shorter
  than measured, the next frame measures it once to check the content still fits. When it does not
  fit, the box keeps its measured height from then on.

Tests: `crates/karui-host/tests/pieces.rs`. The same-frame tests assert on the frame drawn by the
batch itself; `ancestor_width_change_not_from_the_window_relays_cached_piece_next_frame` covers the
correction frame.
