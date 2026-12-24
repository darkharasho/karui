//! `title` tooltips: GPUI's own tooltip, after its 500 ms hover delay. It is drawn in the text
//! style of the node (the root's, with what the node's own classes set) on the page's
//! `--color-raised` (a dark neutral when the page has none). A node with no title shows nothing;
//! a disabled button's title still shows, as in a browser.

use gpui::prelude::*;
use gpui::{AnyView, Hsla, SharedString, TextStyleRefinement, Window, div, px, rgb};

use crate::style_map::{base_refinement, color};
use crate::view::Builder;

/// The page variable the tooltip's background comes from.
const RAISED: &str = "--color-raised";
const LINE: &str = "--color-line";

struct Tip {
    text: SharedString,
    style: TextStyleRefinement,
    background: Hsla,
    border: Option<Hsla>,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let mut tip = div().px(px(8.0)).py(px(4.0)).max_w(px(320.0)).rounded(px(6.0)).bg(self.background);
        if let Some(border) = self.border {
            tip = tip.border_1().border_color(border);
        }
        let mut text = self.style.clone();
        text.color.get_or_insert_with(gpui::white);
        tip.style().text = text;
        tip.child(self.text.clone())
    }
}

impl Builder<'_, '_> {
    /// Gives `el` the tooltip of its `title`, if it has one. `own` is the node's own text style.
    pub(crate) fn title_tooltip(
        &mut self,
        el: gpui::Stateful<gpui::Div>,
        id: u64,
        title: Option<&str>,
        own: &TextStyleRefinement,
    ) -> gpui::Stateful<gpui::Div> {
        let Some(title) = title.filter(|t| !t.trim().is_empty()) else { return el };
        let mut style = base_refinement(self.styles.root(), &self.ctx).text;
        style.refine(own);
        let var = |name: &str| self.ctx.vars.get(name).map(|c| color(*c));
        let background = var(RAISED).unwrap_or_else(|| rgb(0x1f1f23).into());
        let border = var(LINE);
        let text = SharedString::from(title.to_owned());
        let shown = self.shared.tooltips.clone();
        el.tooltip(move |_, cx| {
            shown.borrow_mut().push(id);
            let tip = Tip { text: text.clone(), style: style.clone(), background, border };
            AnyView::from(cx.new(|_| tip))
        })
    }
}
