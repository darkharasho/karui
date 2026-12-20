# Task 5 report: karui-tree

Commit c95702f `feat(tree): op decoding, node tree, props and style table`; pushed to m1-spike.

## Implemented
crates/karui-tree (edition 2024): ops.rs (decode_batch, Op), tree.rs (Tree, Node, Tag, Applied, ROOT/BODY), props.rs (Props, EventMask), decl.rs (Decl and enums, JSON contract), table.rs (StyleTable, ResolvedStyle), lib.rs (TreeError). CI step added for both OSes (Linux under nice -n 19, -j 4).

Atomicity: apply keeps a journal of before-images of every node touched, and restores them on the first error (no whole-tree clone). Containers 0 and 1 are element nodes with no parent; count_reachable excludes them.

Controller rulings, each with a test: move on a/i (append_of_attached_child_moves_it, insert_of_attached_child_moves_it); `__hidden` (hidden_pseudo_prop_is_stored_and_silent); text hide/unhide (text_hide_unhide_is_a_plain_text_update); unknown props (unknown_prop_keys_never_fail_the_batch; ignored silently, no warning channel); sparse ids (sparse_ids_are_fine); style replaced (style_replaces_whole_inline_style); clear (clear_empties_a_container_and_frees_children); atomicity (failed_batch_leaves_tree_unchanged, which mutates, moves, removes and clears before failing).

## Tests
`cargo test -j 4 -p karui-tree`: 20 tree + 8 table passed, output clean. CI run 50660918709: linux and windows both success.
TDD: tests were written together with the implementation in one pass; I did not capture a separate RED run.

## Deviations / concerns
- Props has an extra field `hidden: bool` (for `__hidden`); not in the brief's field list.
- Malformed `style` (a bad Decl) fails the whole batch (TreeError::Invalid); `Props::merge` (infallible, as in the brief) ignores it, `Props::try_merge` reports it.
- Unknown prop keys are ignored with no warning at all (brief allows).
- `loading="lazy"` maps to `lazy`; `type` to input_type; numbers for value/src/svg attrs are stringified.
- clippy warns `large_enum_variant` on NodeKind (Props is ~670 bytes); kept as the brief specifies the shape.
- Removed ids in `Applied.removed` include nodes created and removed in the same batch.
