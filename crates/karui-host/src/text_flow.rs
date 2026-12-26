//! What flows from a node to its children besides GPUI's own text style: the inherited text
//! properties GPUI has no notion of (white-space collapsing, `text-transform`, the `text-align`
//! of inline rows, list markers), and what a parent's style does to its children (`divide-y`
//! borders, `fit-content` sizes that must not stretch).

use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{AlignContent, AlignItems, FlexDirection, StyleRefinement};
use karui_tree::{
    Color, ComputedStyle, Decl, Len, ListStyle, Node, NodeKind, PageState, Props, Tag, TextAlign, TextTransform, WhiteSpace,
};

use crate::view::Builder;

/// The inherited text properties a node's children see.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct TextFlow {
    pub(crate) align: Option<TextAlign>,
    pub(crate) white_space: Option<WhiteSpace>,
    pub(crate) transform: Option<TextTransform>,
    pub(crate) list: Option<ListStyle>,
}

impl TextFlow {
    /// What a node with `decl` passes on: its own values, else its parent's (`self`).
    pub(crate) fn child(&self, decl: &Decl) -> TextFlow {
        TextFlow {
            align: decl.text_align.or(self.align),
            white_space: decl.white_space.or(self.white_space),
            transform: decl.text_transform.or(self.transform),
            list: decl.list_style.or(self.list),
        }
    }

    /// [`TextFlow::child`] for element `tag`, with the browser's own `white-space` of `<pre>`
    /// (and `<textarea>`) when the decl sets none.
    pub(crate) fn for_element(&self, tag: &Tag, decl: &Decl) -> TextFlow {
        let mut flow = self.child(decl);
        if decl.white_space.is_none() && *tag == Tag::Textarea {
            flow.white_space = Some(WhiteSpace::PreWrap);
        }
        flow
    }

    /// The `justify-content` of the rows that line up inline children.
    pub(crate) fn justify(&self) -> Option<AlignContent> {
        match self.align {
            Some(TextAlign::Center) => Some(AlignContent::Center),
            Some(TextAlign::Right) => Some(AlignContent::FlexEnd),
            _ => None,
        }
    }
}

/// The list marker an `li` puts before its first text.
pub(crate) const DISC_MARKER: &str = "• ";

/// A text node's text as drawn: white space collapsed as `white-space` says (GPUI keeps every
/// space and breaks at every `\n`, which is `pre-wrap`), then `text-transform` applied. Borrows
/// when nothing changes.
pub fn shape_text(text: &str, white_space: Option<WhiteSpace>, transform: Option<TextTransform>) -> Cow<'_, str> {
    let collapsed = match white_space.unwrap_or(WhiteSpace::Normal) {
        WhiteSpace::Pre | WhiteSpace::PreWrap => Cow::Borrowed(text),
        WhiteSpace::Normal | WhiteSpace::Nowrap => collapse(text, false),
        WhiteSpace::PreLine => collapse(text, true),
    };
    match transform {
        Some(TextTransform::Uppercase) if collapsed.chars().any(char::is_lowercase) => {
            Cow::Owned(collapsed.to_uppercase())
        }
        Some(TextTransform::Lowercase) if collapsed.chars().any(char::is_uppercase) => {
            Cow::Owned(collapsed.to_lowercase())
        }
        _ => collapsed,
    }
}

/// CSS white-space collapsing: each run of spaces, tabs (and line breaks, unless `keep_breaks`)
/// becomes one space; with `keep_breaks`, the spaces around a line break go.
fn collapse(text: &str, keep_breaks: bool) -> Cow<'_, str> {
    let is_space = |c: char| matches!(c, ' ' | '\t' | '\r' | '\x0c') || (c == '\n' && !keep_breaks);
    let needs = || {
        let (mut prev_space, mut prev_break) = (false, false);
        for c in text.chars() {
            if is_space(c) {
                if c != ' ' || prev_space || prev_break {
                    return true;
                }
                (prev_space, prev_break) = (true, false);
            } else if c == '\n' {
                if prev_space {
                    return true;
                }
                (prev_space, prev_break) = (false, true);
            } else {
                (prev_space, prev_break) = (false, false);
            }
        }
        false
    };
    if !needs() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut pending_space = false;
    for c in text.chars() {
        if is_space(c) {
            pending_space = true;
        } else if c == '\n' {
            // pre-line: a break swallows the spaces on either side of it.
            out.push('\n');
            pending_space = false;
        } else {
            if pending_space && !out.ends_with('\n') {
                out.push(' ');
            }
            pending_space = false;
            out.push(c);
        }
    }
    if pending_space && !out.ends_with('\n') {
        out.push(' ');
    }
    Cow::Owned(out)
}

/// A node's style this frame: its classes' computed style, and its own decl when something
/// changes it per node (inline `style`, a parent's `divide-y`).
pub(crate) struct Styled {
    pub(crate) computed: Arc<ComputedStyle>,
    /// Boxed: few nodes have one, and every node's `Styled` is kept for the whole frame.
    own: Option<Box<Decl>>,
}

impl Styled {
    pub(crate) fn decl(&self) -> &Decl {
        self.own.as_deref().unwrap_or(&self.computed.decl)
    }
}

/// A parent's `divide-y`: the border's width and colour, and the parent's first shown element
/// child, which gets none.
pub(crate) type Divide = Option<(f32, Option<Color>, Option<u64>)>;

impl Builder<'_, '_> {
    /// Node `id`'s style: its classes in its state this frame (cached; see
    /// `StyleTable::computed`), a parent's divider, then the inline style. Resolved once per
    /// frame: nothing it reads changes while the frame is built.
    pub(crate) fn styled_decl(&mut self, id: u64, props: &Props) -> Rc<Styled> {
        if let Some(styled) = self.styled.get(&id) {
            return styled.clone();
        }
        let start = std::time::Instant::now();
        let styled = Rc::new(self.styled_decl_uncounted(id, props));
        self.styled.insert(id, styled.clone());
        self.counters.style += start.elapsed();
        self.counters.styles_computed += 1;
        styled
    }

    fn styled_decl_uncounted(&mut self, id: u64, props: &Props) -> Styled {
        let computed = self.computed_for(id, props);
        // The tag's own style (`pre`, `code`) under the classes.
        let mut own = match self.tree.node(id).map(|n| &n.kind) {
            Some(NodeKind::Element { tag, .. }) => crate::tags::defaults(tag).map(|base| {
                let mut decl = base.clone();
                decl.merge_from(&computed.decl);
                Box::new(decl)
            }),
            _ => None,
        };
        if let Some((width, color)) = self.divider_for(id) {
            let decl = own.get_or_insert_with(|| Box::new(computed.decl.clone()));
            // The child's own border wins over the parent's divider.
            decl.border_top_width = decl.border_top_width.or(Some(width));
            decl.border_color = decl.border_color.take().or(color);
        }
        if let Some(inline) = &props.style {
            own.get_or_insert_with(|| Box::new(computed.decl.clone())).merge_from(inline);
        }
        Styled { computed, own }
    }

    fn computed_for(&mut self, id: u64, props: &Props) -> Arc<ComputedStyle> {
        let tree = self.tree;
        let node = self.states.get(&id).copied().unwrap_or_default();
        let page = PageState { width: self.viewport_width, root_attrs: tree.root_attrs() };
        self.styles.computed(props.class_name.as_deref().unwrap_or(""), node, &page)
    }

    /// `divide-y` on `id`'s parent: the top border `id` gets, unless it is the parent's first
    /// shown element child.
    pub(crate) fn divider_for(&mut self, id: u64) -> Option<(f32, Option<Color>)> {
        let parent = self.tree.parent(id)?;
        let (width, color, first) = self.divide_of(parent)?;
        (first != Some(id)).then_some((width, color))
    }

    /// `parent`'s divider, resolved once per frame however many children ask.
    fn divide_of(&mut self, parent: u64) -> Divide {
        if let Some(divide) = self.divides.get(&parent) {
            return divide.clone();
        }
        let divide = self.divide_of_uncached(parent);
        self.divides.insert(parent, divide.clone());
        divide
    }

    fn divide_of_uncached(&mut self, parent: u64) -> Divide {
        let tree = self.tree;
        let Some(Node { kind: NodeKind::Element { props, .. }, .. }) = tree.node(parent) else { return None };
        props.class_name.as_ref()?;
        self.counters.divider_parent_lookups += 1;
        let decl = &self.computed_for(parent, props).decl;
        let width = decl.divide_y.filter(|w| *w > 0.0)?;
        let first = tree.children(parent).iter().copied().find(|&c| {
            matches!(tree.node(c), Some(Node { kind: NodeKind::Element { props, .. }, .. }) if !props.hidden)
        });
        Some((width, decl.divide_color.clone(), first))
    }
}

/// `fit-content`: the size is auto (see `style_map`), and on the parent's cross axis the box must
/// not stretch either. In a block parent a `w-fit` box still fills the width (taffy's block
/// layout takes no `justify-self` through GPUI).
pub(crate) fn fit_content(style: &mut StyleRefinement, decl: &Decl, parent_flex: Option<FlexDirection>) {
    let cross_fit = match parent_flex {
        Some(FlexDirection::Column | FlexDirection::ColumnReverse) => decl.width == Some(Len::Fit),
        Some(FlexDirection::Row | FlexDirection::RowReverse) => decl.height == Some(Len::Fit),
        None => false,
    };
    if cross_fit && style.align_self.is_none() {
        style.align_self = Some(AlignItems::FlexStart);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapse_keeps_single_spaces_borrowed() {
        assert!(matches!(shape_text("a b c", None, None), Cow::Borrowed(_)));
        assert_eq!(shape_text(" a ", None, None), " a ");
        assert_eq!(shape_text("a \n b", Some(WhiteSpace::PreLine), None), "a\nb");
    }
}
