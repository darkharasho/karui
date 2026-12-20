### Task 5: `karui-tree`: ops, node tree, props, style table

**Files:**
- Create: `crates/karui-tree/Cargo.toml` (deps `serde`, `serde_json`, `thiserror`; edition 2024), `src/lib.rs`, `src/ops.rs`, `src/tree.rs`, `src/props.rs`, `src/decl.rs`, `src/table.rs`
- Test: `crates/karui-tree/tests/tree.rs`, `crates/karui-tree/tests/table.rs`

**Interfaces:**
- Consumes: the op encoding from Task 4.
- Produces:
  - `pub enum Op { Create { id: u64, tag: String, props: serde_json::Map<String, Value> }, Text { id: u64, text: String }, SetProps { id: u64, set: Map, unset: Vec<String> }, SetText { id: u64, text: String }, Append { parent: u64, child: u64 }, Insert { parent: u64, child: u64, before: u64 }, Remove { parent: u64, child: u64 }, Clear { container: u64 } }`
  - `pub fn decode_batch(json: &str) -> Result<Vec<Op>, TreeError>`
  - `pub const ROOT: u64 = 0; pub const BODY: u64 = 1;`
  - `pub struct Tree`, with:
    - `new() -> Tree`
    - `apply(&mut self, ops: Vec<Op>) -> Result<Applied, TreeError>`: atomic (spec §5.3). It validates the whole batch first (referenced ids exist or are created earlier in the batch, created ids are fresh) and mutates only if every op is valid; on `Err` the tree is unchanged.
    - `node(&self, id: u64) -> Option<&Node>`
    - `children(&self, id: u64) -> &[u64]`
    - `parent(&self, id: u64) -> Option<u64>`
    - `count_reachable(&self, tag: Tag) -> usize`
  - `pub struct Applied { pub focus: Option<u64>, pub blur: Option<u64>, pub select: Option<u64>, pub removed: Vec<u64> }` (pulled from the `__focus`/`__blur`/`__select` pseudo-props; these are never stored)
  - `pub struct Node { pub kind: NodeKind, pub parent: Option<u64>, pub children: Vec<u64> }`
  - `pub enum NodeKind { Element { tag: Tag, props: Props }, Text(String) }`
  - `pub enum Tag { Div, Span, P, H1, H2, H3, Header, Main, Section, Ul, Li, Label, Button, Input, Img, Svg, Path, Rect, Circle, Dialog, Unknown(String) }`. `Tag::parse(&str)` maps every block or inline tag in that list. Spike rendering treats every non-svg, non-input, non-img element as a `div`, styled by its classes only. The spike has no user-agent stylesheet.
  - `pub struct Props`:
    - fields: `class_name: Option<Arc<str>>`, `style: Option<Decl>`, `src: Option<String>`, `value: Option<String>`, `placeholder: Option<String>`, `input_type: Option<String>`, `disabled: bool`, `auto_focus: bool`, `title: Option<String>`, `lazy: bool`, `events: EventMask`, `svg: BTreeMap<String, String>`
    - `svg` holds `viewBox d fill fillRule stroke strokeWidth strokeLinejoin strokeLinecap strokeOpacity rx width height cx cy r x y`.
    - `pub fn merge(&mut self, set: &Map, unset: &[String])`
  - `pub struct EventMask(u32)` with consts `CLICK, CONTEXT_MENU, MOUSE_DOWN, MOUSE_UP, MOUSE_ENTER, MOUSE_LEAVE, CHANGE, KEY_DOWN, ERROR, LOAD, FOCUS, BLUR`.
  - `pub struct Decl`: every field `Option`, `#[serde(rename_all = "camelCase", deny_unknown_fields)]`. This is the contract with Task 6.
    - Every enum below has `#[serde(rename_all = "camelCase")]`, and struct variants also `rename_all_fields = "camelCase"`. JSON forms: Display `"flex"|"grid"|"block"|"none"`; Position `"relative"|"absolute"|"fixed"`; Align `"start"|"center"|"end"|"stretch"|"between"`; Overflow `"visible"|"hidden"|"scroll"`; Cursor `"default"|"pointer"|"notAllowed"|"text"`; AppRegion `"drag"|"noDrag"`; text align `"left"|"center"|"right"`; flex direction `"row"|"column"`; `background` `{"color":[r,g,b,a]}` or `{"linear":{"angle":n,"from":[..],"to":[..]}}`; `gridCols` `{"repeat":n}` or `{"autoFill":{"minPx":n}}`.
    - Layout and box: `display: Display{Flex,Grid,Block,None}`, `position: Position{Relative,Absolute,Fixed}`, `top/right/bottom/left: Len`, `flex_direction: {Row,Column}`, `flex_wrap: bool`, `flex_grow: f32`, `flex_shrink: f32`, `align_items` and `align_self` and `justify_content: Align{Start,Center,End,Stretch,Between}`, `column_gap/row_gap: Len`, `grid_cols: GridCols{Repeat(u16) | AutoFill{min_px: f32}}`, `width/height/min_width/min_height/max_width/max_height: Len`, `aspect_ratio: f32`, `margin_top/right/bottom/left`, `padding_top/right/bottom/left: Len`, `overflow_x/overflow_y: Overflow{Visible,Hidden,Scroll}`, `border_top/right/bottom/left_width: f32`, `border_color: Rgba`, `radius: f32`
    - Paint and effects: `background: Background{Color(Rgba) | Linear{angle: f32, from: Rgba, to: Rgba}}`, `shadow: Vec<Shadow{x,y,blur,spread: f32, color: Rgba}>`, `ring_width: f32`, `ring_color: Rgba`, `opacity: f32`
    - Text: `color: Rgba`, `font_family: Vec<String>`, `font_size: f32`, `font_weight: u16`, `line_height: Len`, `leading: Len`, `text_align: {Left,Center,Right}`, `nowrap: bool`, `truncate: bool`, `line_clamp: u32`, `underline: bool`
    - Interaction and misc: `cursor: {Default,Pointer,NotAllowed,Text}`, `pointer_events_none: bool`, `visibility_hidden: bool`, `grayscale: f32`, `object_fit_cover: bool`, `z_index: i32`, `translate_y_pct: f32`, `app_region: {Drag,NoDrag}`, `select_text: bool`
  - `pub enum Len { Px(f32), Pct(f32), Auto }` with JSON forms `{"px":n}`, `{"pct":n}` and `"auto"`.
  - `pub struct Rgba(pub [f32; 4])`, sRGB with components 0–1, serialised as `[r,g,b,a]`.
  - `pub struct StyleTable`:
    - `from_json(&str) -> Result<StyleTable, TreeError>`
    - `resolve(&mut self, class_name: &str) -> Arc<ResolvedStyle>` (cached per whole string)
    - `pub fn take_unknown(&mut self) -> Vec<String>` (each unknown class is returned once)
    - `pub fn root(&self) -> &Decl` (the table's `root` decl, empty if absent)
  - Table JSON: `{"classes": {"<candidate>": {"variant": "<v>", "order": <u32>, "decl": Decl}}, "root": Decl}`. `root` holds the `body`/`#root` base rules of the app's CSS (Task 6), applied to containers 0 and 1 and inherited as the text style.
    - `variant` is one of `base, hover, group-hover, focus, focus-visible, active, disabled, disabled-hover, placeholder`.
    - The class `group` is a base entry with an empty decl plus `"group": true`.
  - `pub struct ResolvedStyle { pub base: Decl, pub hover: Option<Decl>, pub group_hover: Option<Decl>, pub focus: Option<Decl>, pub focus_visible: Option<Decl>, pub active: Option<Decl>, pub disabled: Option<Decl>, pub disabled_hover: Option<Decl>, pub placeholder: Option<Decl>, pub is_group: bool }`
  - Within each variant, decls merge field by field in ascending `order` (Tailwind's CSS order), not in className order.

- [ ] **Step 1: Write the failing tests.**
  - `tree.rs`:
    - `applies_create_append` (feed the exact batch from Task 4's `first_render_is_one_batch`, then assert root → div 4 → span 3 → text 2 "hi")
    - `remove_frees_subtree` (`node(2)` and `node(3)` are `None` after `["r",0,4]`)
    - `insert_before_orders_children`
    - `set_props_merges_and_unsets`
    - `focus_pseudo_prop_is_reported_not_stored`
    - `count_reachable_ignores_detached`
    - `unknown_tag_parses_as_unknown` (`Tag::parse("marquee") == Tag::Unknown("marquee")`; the rendering half is Task 11's `unknown_tag_renders_as_div`)
    - `bad_parent_is_error_not_panic` (a batch that creates a node and then appends to id 999 returns `Err`, and the tree is unchanged: the created node doesn't exist)
  - `table.rs`:
    - `order_beats_class_order`: classes `px-3` (order 10, padding left/right 12) and `pl-0` (order 20, padding left 0), given as `"pl-0 px-3"`, resolve to padding left 0 and right 12.
    - `variants_split`: `"bg-raised hover:bg-line"` gives `base.background` raised and `hover.background` line.
    - `group_flag`: `"group flex"` gives `is_group`.
    - `unknown_class_is_ignored_once`: `"flex nope"` resolves `display=Flex`; `take_unknown()` returns `["nope"]` once and empty on the next call.
    - `resolve_is_cached` (`Arc::ptr_eq` across two calls).
- [ ] **Step 2: Run them and see them fail.** Run: `timeout 1800 nice -n 19 taskset -c 0-3 cargo test -j 4 -p karui-tree`. Expected: compile errors.
- [ ] **Step 3: Implement** `ops.rs`, `tree.rs`, `props.rs`, `decl.rs` and `table.rs` to the interfaces above.
- [ ] **Step 4: Run the tests and see them pass.** Same command as Step 2. Expected: 13 passed.
- [ ] **Step 5: Commit.** Add the CI step `cargo test --release -p karui-tree`. Message: `feat(tree): op decoding, node tree, props and style table`.

