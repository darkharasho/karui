# Cached pieces: when a size change shows

## Where pieces are (Task 11)

By default (`PiecePolicy::Auto`) each element child of an element with 24 or more element children
is a piece (`piece::is_piece_root`, Task 8's checkpoint): HML's game cards, about 97% of the nodes
a frame used to build. Text children don't count towards the 24. A text field, a scroll container,
a hidden node and a fixed box are built in place, and a list inside a piece makes its own items
pieces. A list that falls under 24 items builds them in place from the next frame on; pieces the
last frame did not place are dropped. Test builds can set `KARUI_PIECES=none` or `auto`.

Each node's style is resolved once per frame: the root's builder and the pieces rendered in the
same draw share it (`view::StyleMemo`).

A piece whose bounds moved is replayed at its new origin when what of it shows is the same relative
to it (Task 12, vendored GPUI: `vendor-gpui.md`). A wheel step renders only the items cut by the
scroller's edge or coming into or leaving view, and a grid moved up by a search renders no card
that stays fully in view. That holds when the grid moves by a fraction of a device pixel too: a
cached box, and a measured piece's root, is snapped to device pixels from its parent's snapped
origin, so its snapped size doesn't change with the fraction (Task 12b,
`Window::snap_layout_to_parent`). The nodes of a replayed piece are put at its new origin by `Fixup`, which
also asks for a frame when a lazy image in it came into or left its range (its own recorder did not
run). The first key typed after mouse input re-renders every piece once: the input modality is a
page-wide input (`:focus-visible`).

A node with a running animation or transition is a piece root too, under any policy but `none`
(Task 13), unless it can't be one (a text field, a scroll container, a fixed box …). Its animation
frames render only that piece. A frame that changes only paint (opacity, colour, a transform that
GPUI draws) asks for a paint-only frame (`Window::request_paint_frame`), so GPUI replays the rest
of the window around it (`vendor-gpui.md`); one that changes layout (width, an offset keyframe)
asks for an animation frame and measures the piece. A node becomes a piece only while no mouse
button is down (`Window::karui_pointer_pressed`), and goes back inline only after 500 ms without a
run (`animate::DEMOTE_AFTER`) with the pointer off it and no button down. Either change gives its
elements new GPUI ids, which would drop a click pressed but not yet released; GPUI also reports a
hovered element as hovered again, so `mouseenter`/`mouseleave` go to the page once per hover by
node id (`Shared::entered`). That set holds only nodes hovered now: each root frame, once laid
out (after the fixup), drops the ones it didn't draw or that aren't under the pointer, with no `mouseleave` (a leave GPUI still sends for them later goes
through, `Shared::left_unsent`), and a new page empties it. A node under `display: none`
doesn't animate. Pieces placed by fixed boxes (an animated dialog panel) count as kept for the
frame's prunes (`keep_pieces` runs again after the overlay).

A piece that has never rendered (a node that has just started to animate, say) builds its nodes
later in the draw than the root's prunes. `keep_pieces` walks the subtrees of those pieces, so
their focus handles, fields, scroll offsets and images outlive the prunes. The list of them is
cached with the kept set, so a frame that reuses every piece does no work for it.

`Fixup` runs in two passes. The first runs once the tree is prepainted. GPUI prepaints a raised box
(fixed, or positioned with a z-index: a dialog) after the tree, so a reused piece inside one is not
drawn yet and the pass skips it. The second pass runs at the start of the paint, after every
prepaint, over the skipped pieces: it puts their nodes into the drawn set (Tab order reads it) and
into `last_bounds`. Then it checks the scrollbars of every box (see "A scrollbar that may go" below).

The page gets the frame's layout, the events that wait for it (`toggle`, `scroll`) and the check of
what is hovered once a frame, together (`view::LaidOut`): after the first pass, or, in a frame with a
raised box, after the second. Nothing in a raised box is laid out before that, cached or not: until M5
Task 3b the page read zeros for all of it and heard no `scroll` from it. A positioned icon is prepainted
late too, but holds no nodes, so it doesn't count (`Window::karui_has_deferred_draws`).

A piece is a page subtree drawn as a GPUI cached view (`crates/karui-host/src/piece.rs`). A cached
piece keeps the width it was last measured at. This note covers when a size change that comes from
outside the piece reaches the screen.

## Same frame

- **Window resize.** A resize measures in its own frame every piece whose size can follow the
  window: one whose root's size is not its own (`piece::fixed_size`: a px width, a px or content
  height, no percentage minimum, maximum or padding, not flexed, not sized by its insets), and one
  where a length read the window size (`vw`, `vh`). A piece whose root has its own size keeps its
  measured size; GPUI's refresh on resize draws it again at that size. A width that crosses a
  breakpoint some class uses (`max-w:`, `min-w:`, see `StyleTable::width_band`) changes every
  piece's input (`page_state_gen`), so every piece is measured then.
- **Predicted by the page update.** Before the frame is laid out, the touched nodes of each batch
  are checked (`Pieces::mark_predicted`). A touched node that is a piece root's tree parent
  re-measures that piece. A touched node, or an ancestor of it up to the piece it is in, that sits
  in a flex row or a grid re-measures the pieces beside it. Examples: a card added to or removed
  from a grid, a parent's class change, a sibling's text that grows.
- **Row height.** In a flex row or a grid, the cached box does not pin the measured height. It
  takes the root's intrinsic height as a minimum and lets the row's stretch apply
  (`Record::content`). A row that grows or shrinks because of a sibling therefore resizes the
  piece in the same layout, and GPUI's cache key (its bounds) redraws it at the new size. This also
  covers changes inside a sibling piece, which do not re-measure the pieces beside it.
- **A sibling's own height and width, not its box.** A measured piece whose size changed re-measures
  the pieces beside it in the next frame (`begin_frame`, `resized_parents`). Two changes count. A
  width change of more than a pixel counts, and it marks every sibling: in a flex row, or a grid
  with content-sized columns, the siblings get new widths and so new wrapped heights. A change in
  its own height counts too: above half a pixel in the probe's unsnapped intrinsic height
  (`Record::own`), or, for a piece without a probe, above a pixel in its box. A box that changed
  only because the row stretched it, or because it snapped to whole pixels at a new place, doesn't
  count. Before Task 11's review it did: in HML's search, filtered cards that moved between rows
  came out a pixel taller or shorter, and each such card re-measured every card in the grid. They
  flipped back and forth, hundreds of re-renders per key.
- **The cached box takes the unsnapped size.** Each measured piece's root is wrapped in a `Probe`.
  The probe records the root's size before snapping (`Window::unsnapped_layout_size`,
  `Record::exact`), and the cached box takes it through GPUI's exact lengths (`exact_width`,
  `exact_height`, `exact_min_height`; see `docs/notes/vendor-gpui.md`). A box snapped to device
  pixels would move the layout after it by a fraction of a pixel. In HML that put every card
  below on another pixel, and each one rendered again, one frame after a card was measured.
  GPUI lays the cached piece's content out at that unsnapped size too, as it was measured: at the
  snapped size a title that just fit could wrap, and the piece flipped between measured and
  cached every few frames.
- **The intrinsic height is measured, not guessed.** When such a piece is measured, a `Probe`
  wraps its root. After the root's subtree is prepainted, the probe lays the subtree out again on
  its own: the root keeps the width it was drawn at (also a flex or grid root, which Taffy would
  otherwise shrink to its content), its height is unconstrained (`MinContent`) and the row's stretch
  is ignored (`Window::measure_subtree`, a vendored GPUI addition, see `vendor-gpui.md`). That
  covers what a guess from the children's bottoms got wrong, such as `flex-1` and `mt-auto`
  children, a flex row root, `absolute inset-0` children and the last child's margin.

## One correction frame

- **Not predicted.** A width change from further up the tree, such as a side panel narrowing the
  grid with no window resize, touches no node near the piece. The frame is laid out with the old
  width. `Fixup` then compares each cached piece's parent with its last measured size, marks the
  stale pieces and asks for the next frame, which measures them. No other input is needed.
- **A scrollbar that comes or goes** changes the space of the pieces its box holds: "size" above is
  the parent's box less its scrollbars (`piece::inner_size`). In the frame in between, a piece that is
  too wide only because of the new scrollbar makes no sideways one (`exact_width` in
  `vendor-gpui.md`).
- **A scrollbar that may go.** A cached piece has the height it was measured at beside the scrollbar,
  and that can be too much (its content wraps there) or too little (a cover as high as it is wide)
  for the box without one. So GPUI keeps an `auto` scrollbar while its box holds a cached piece, and
  only a frame that measures the box's pieces settles it (`piece::Gutters`):
  - A page update inside the box measures them in its own frame, if the content was less than four
    times the box before it.
  - After any other change (the box or its content has another size, one piece was measured alone),
    `Fixup` asks for the frame, so the old scrollbar shows for one frame. That includes a page update
    in the box that shortens content of four times the box or more. `Fixup` checks this in its second
    pass, when raised boxes are drawn too. It remembers the sizes at which the scrollbar turned out
    to be needed, so it asks once.
  - Neither happens while the content is four times the box or more: a long list scrolls and takes
    updates with its pieces cached. The limit is chosen for cost and is not exact. Items of a fixed
    size take at most three lines beside a scrollbar for one without. Items whose height follows
    their width can grow more: two square pieces in a 312 px wide auto-fill grid are 148 px high in
    one row and 620 px in two. So can boxes that wrap inside boxes that wrap. In a box of less than a
    quarter of that height, a scrollbar that isn't needed stays until the content gets shorter or the
    box higher.

No other case takes a correction frame. A piece whose root has its own size is never re-laid for
its parent's width, in either case. A piece whose root has an explicit height (or a percentage
minimum height) keeps its measured height in the cached box. That height belongs to the piece, not
the row.

Tests: `crates/karui-host/tests/pieces.rs`. The same-frame tests assert on the frame drawn by the
batch itself; `ancestor_width_change_not_from_the_window_relays_cached_piece_next_frame` covers the
correction frame.

## Style inputs from outside a piece

Every style input that comes from outside a piece draws it again when it changes (Task 10):

- **Theme variables, root attributes, page listeners:** a batch's `Cascade` marks every piece, and
  `vars_gen` / `page_state_gen` are in each piece's input.
- **Breakpoints:** see "Window resize" above.
- **Auto-fill grids:** Taffy works out an auto-fill grid's column count in the layout
  (`Style::grid_cols_auto_fill`, `vendor-gpui.md`), so a resize reflows a grid of cached pieces
  in its own frame; the cards, whose width follows their track, are measured in it.
- **Node states** (`has-*`, `peer-*`, `group-focus-*`, `last`, open, disabled):
  `variants::state_changes` diffs the frame's states with the last ones and marks the pieces that
  built the changed nodes. A control's shown state follows its props before the state pass, so a
  page that checks a box restyles `has-[:checked]` in the same frame.
- **Inherited text style** (colour, font, line height): GPUI's view cache already redraws a piece
  whose inherited text style changed, but at its cached size. The builder tracks the text style
  each node inherits (`Inherited::text_style`, only while pieces are in use), so it is part of the
  piece's input and a larger inherited font measures the piece again.
- **`group-hover:` with the group outside the piece:** a replayed piece's listener follows the
  group's hitbox of the frame it was drawn in, which is gone once the group draws again. A piece
  records the outside groups its `group-hover:` styles follow (`Record::groups`); each `group`
  node, while pieces are in use, has a hover listener that marks those pieces and draws the view.
- **`hover:`, `active:`, `focus:` inside a piece:** GPUI notifies the piece's own view; focus moves
  redraw the window keeping cached views (`Window::redraw_keeping_cached_views`, Task 11 in
  vendor-gpui.md), so only the pieces whose state changed render again.
