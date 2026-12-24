//! `title` tooltips: GPUI's own tooltip, after its 500 ms hover delay. It is drawn in the text
//! style the node has (inherited size, colour, weight and family, as the node's text is drawn)
//! on the page's `--color-raised` (a dark neutral when the page has none). A node with no title
//! shows nothing; a disabled button's title still shows, as in a browser.
//!
//! The node's text style is read at paint time, from inside the node, by a zero-size probe
//! child: GPUI has the ancestors' styles on its stack then, and the tooltip (a window-level
//! view) would not inherit them.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, AnyView, Hsla, SharedString, TextStyle, TextStyleRefinement, Window, canvas, div, px, rgb};

use crate::style_map::color;
use crate::view::Builder;

/// The page variables the tooltip's background and border come from.
const RAISED: &str = "--color-raised";
const LINE: &str = "--color-line";
/// How many shown tooltips `Shared::tooltips` remembers (for tests).
const KEEP: usize = 32;

struct Tip {
    text: SharedString,
    style: TextStyle,
    background: Hsla,
    border: Option<Hsla>,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let mut tip = div().px(px(8.0)).py(px(4.0)).max_w(px(320.0)).rounded(px(6.0)).bg(self.background);
        if let Some(border) = self.border {
            tip = tip.border_1().border_color(border);
        }
        let s = &self.style;
        tip.style().text = TextStyleRefinement {
            color: Some(s.color),
            font_family: Some(s.font_family.clone()),
            font_size: Some(s.font_size),
            font_weight: Some(s.font_weight),
            font_style: Some(s.font_style),
            ..Default::default()
        };
        tip.child(self.text.clone())
    }
}

impl Builder<'_, '_> {
    /// Gives `el` the tooltip of its `title`, if it has one. The returned probe is a child to
    /// add after the node's others.
    pub(crate) fn title_tooltip(
        &mut self,
        el: gpui::Stateful<gpui::Div>,
        id: u64,
        title: Option<&str>,
    ) -> (gpui::Stateful<gpui::Div>, Option<AnyElement>) {
        let Some(title) = title.filter(|t| !t.trim().is_empty()) else { return (el, None) };
        let var = |name: &str| self.ctx.vars.get(name).map(|c| color(*c));
        let background = var(RAISED).unwrap_or_else(|| rgb(0x1f1f23).into());
        let border = var(LINE);
        let text = SharedString::from(title.to_owned());
        let style: Rc<RefCell<Option<TextStyle>>> = Rc::default();
        let probe = {
            let style = style.clone();
            canvas(|_, _, _| (), move |_, _, window, _| *style.borrow_mut() = Some(window.text_style()))
                .absolute()
                .size_0()
                .into_any_element()
        };
        let shown = self.shared.tooltips.clone();
        let el = el.tooltip(move |window, cx| {
            let style = style.borrow().clone().unwrap_or_else(|| window.text_style());
            let mut shown = shown.borrow_mut();
            shown.push((id, f32::from(style.font_size.to_pixels(window.rem_size()))));
            if shown.len() > KEEP {
                shown.remove(0);
            }
            let tip = Tip { text: text.clone(), style, background, border };
            AnyView::from(cx.new(|_| tip))
        });
        (el, Some(probe))
    }
}
