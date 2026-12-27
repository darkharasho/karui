//! The `karui-markdown` element: its `source` as GitHub-flavoured Markdown (tables, task lists,
//! strikethrough, autolinks), drawn natively. No HTML engine is involved.
//!
//! Two stages. [`parse`] turns the source into a [`Doc`] once per source (pulldown-cmark, as
//! sai-rs's renderer does); each frame then builds GPUI elements from the doc with a fixed
//! stylesheet that matches HML's `.md` block and takes the page's theme variables
//! (`--color-fg`, `--color-muted`, `--color-line`, `--color-ember`, plus HML's `--color-teal`,
//! `--color-raised` and `--color-ink`), with HML's values as fallbacks. It is not CSS.
//!
//! READMEs carry raw HTML. Only the allow-list of spec §5.4 means anything: `img`, `br`,
//! `table`/`thead`/`tbody`/`tr`/`th`/`td`, `details`/`summary`, `center`, the `align` attribute,
//! `a`, `b`/`i`/`em`/`strong`/`code`/`pre`, `hr` and `sub`/`sup`. Any other tag is dropped and its
//! text kept (`<script>x</script>` shows `x`); of the attributes only `src`, `alt`, `width`,
//! `height`, `href`, `align` and `open` are read, so `style`, `class` and handlers do nothing.
//!
//! - Text is selectable: the element is a selection block by default (see `selection`).
//! - A link click sends `{"type":"linkclick","target":id,"href":…}` to the page (`onLinkClick`)
//!   and never navigates. Only `http:`, `https:`, `mailto:` and relative targets are links (see
//!   [`safe_href`]); any other link is plain text.
//! - Images load through the window's image loader (see `images`): only `http(s):` and `data:`
//!   sources, lazily, fitted within 4096 px a side and the block's width, never enlarged, and
//!   with no referrer (the loader sends none). Other sources show their alt text.
//! - `base` (and `linkBase` for links, else `base`): an `http(s):` URL that relative image sources
//!   and link targets resolve against, by standard URL resolution. The result is checked as if
//!   it had been written (images http(s) only, links by [`safe_href`]); a base that is not
//!   http(s) is ignored, and without one relative sources stay as they are.
//! - `<details>` toggles on a click on its summary; the state is the element's own, the page
//!   hears nothing.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::*;
use gpui::{
    AnyElement, Bounds, ClickEvent, Div, ElementId, FontStyle, FontWeight, Hsla, Pixels, Point, SharedString,
    StrikethroughStyle, TextAlign, TextLayout, TextRun, UnderlineStyle, div, px, relative,
};
use karui_tree::{Decl, EventMask, NodeKind, Props};
use pulldown_cmark::{Alignment, Event, HeadingLevel, Options, Parser, Tag as MdTag, TagEnd};
use serde_json::json;

use crate::selection::RunsFor;
use crate::style_map::color;
use crate::view::{Builder, WindowView};

/// Largest decode a Markdown image gets on either side (px).
pub const IMAGE_CAP_PX: u32 = 4096;

/// The bit that marks a made-up image id (a Markdown image is no node of the tree).
const IMAGE_BIT: u64 = 1 << 62;

/// The made-up id of image `index` of Markdown node `node`, for the image pipeline and the
/// bounds store.
pub(crate) fn image_id(node: u64, index: usize) -> u64 {
    IMAGE_BIT | ((node & ((1 << 40) - 1)) << 20) | (index as u64 & ((1 << 20) - 1))
}

/// Whether `id` is a Markdown image's made-up id.
pub(crate) fn is_image_id(id: u64) -> bool {
    id & IMAGE_BIT != 0
}

// ---------------------------------------------------------------------------------------------
// The document model.

/// Inline styling of a run of text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub code: bool,
    pub link: bool,
}

/// A run of text: what a paragraph, heading or code block draws as one wrapped text.
#[derive(Debug, Clone)]
pub struct Text {
    pub text: SharedString,
    /// Styles covering the whole text, in order.
    pub spans: Rc<[(Range<usize>, Style)]>,
    /// Link targets, by byte range.
    pub links: Rc<[(Range<usize>, String)]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub src: String,
    pub alt: String,
    /// The `width` / `height` attributes (px), when given.
    pub width: Option<f32>,
    pub height: Option<f32>,
    /// The link around it.
    pub link: Option<String>,
    /// Its number in the document (images are numbered in order).
    pub index: usize,
}

/// A piece of a paragraph: text, or a row of images (badges sit side by side).
#[derive(Debug, Clone)]
pub enum Seg {
    Text(Text),
    Images(Vec<Image>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

#[derive(Debug, Clone)]
pub struct Item {
    /// A task-list item's checkbox.
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, Default)]
pub struct Cell {
    pub header: bool,
    pub align: Option<Align>,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone)]
pub enum Block {
    Para { segs: Vec<Seg>, heading: Option<u8> },
    Code(Text),
    Quote(Vec<Block>),
    List { start: Option<u64>, items: Vec<Item> },
    Table { rows: Vec<Vec<Cell>> },
    Rule,
    Details { index: usize, open: bool, summary: Vec<Block>, body: Vec<Block> },
    Align { align: Align, blocks: Vec<Block> },
}

/// A parsed Markdown source.
#[derive(Debug, Clone, Default)]
pub struct Doc {
    pub blocks: Vec<Block>,
}

// ---------------------------------------------------------------------------------------------
// Parsing.

/// A paragraph's text being built.
#[derive(Default)]
struct TextBuf {
    s: String,
    spans: Vec<(Range<usize>, Style)>,
    links: Vec<(Range<usize>, String)>,
}

impl TextBuf {
    fn push(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        let start = self.s.len();
        self.s.push_str(text);
        match self.spans.last_mut() {
            Some((r, s)) if *s == style && r.end == start => r.end = self.s.len(),
            _ => self.spans.push((start..self.s.len(), style)),
        }
    }

    fn push_link(&mut self, text: &str, style: Style, href: String) {
        let start = self.s.len();
        self.push(text, Style { link: true, ..style });
        match self.links.last_mut() {
            Some((r, h)) if r.end == start && *h == href => r.end = self.s.len(),
            _ => self.links.push((start..self.s.len(), href)),
        }
    }

    /// The text, trimmed (`code` keeps its white space), with spans covering all of it.
    fn finish(self, trim: bool) -> Option<Text> {
        let (from, to) = if trim {
            let start = self.s.len() - self.s.trim_start().len();
            (start, start + self.s.trim().len())
        } else {
            (0, self.s.len())
        };
        if from >= to {
            return None;
        }
        let clip = |r: &Range<usize>| r.start.max(from) - from..r.end.min(to).max(from) - from;
        let mut spans: Vec<(Range<usize>, Style)> = Vec::new();
        let mut at = 0;
        for (r, style) in &self.spans {
            let r = clip(r);
            if r.is_empty() {
                continue;
            }
            if r.start > at {
                spans.push((at..r.start, Style::default()));
            }
            spans.push((r.clone(), *style));
            at = r.end;
        }
        if at < to - from {
            spans.push((at..to - from, Style::default()));
        }
        let links = self.links.iter().map(|(r, h)| (clip(r), h.clone())).filter(|(r, _)| !r.is_empty()).collect::<Vec<_>>();
        Some(Text { text: SharedString::from(self.s[from..to].to_owned()), spans: spans.into(), links: links.into() })
    }
}

enum Frame {
    Root,
    Quote,
    List { start: Option<u64>, items: Vec<Item> },
    Item { task: Option<bool> },
    Heading(u8),
    Table { rows: Vec<Vec<Cell>>, aligns: Vec<Align>, head: bool },
    Row { header: bool, cells: Vec<Cell> },
    Cell { header: bool, align: Option<Align> },
    Details { index: usize, open: bool, summary: Vec<Block> },
    Summary,
    /// `center`, or a dropped block tag (`p`, `div`, `h1`…) with an `align` attribute: the tag
    /// name closes it.
    Align { align: Align, tag: &'static str },
}

/// Dropped tags that end a line (their text still shows, on its own line).
const BLOCK_TAGS: [&str; 24] = [
    "p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "ul", "ol", "li", "blockquote", "section", "article", "header",
    "footer", "nav", "dl", "dt", "dd", "figure", "figcaption", "main", "aside",
];

/// Text inside these dropped tags is never text (comments are skipped elsewhere).
fn block_tag(name: &str) -> Option<&'static str> {
    BLOCK_TAGS.iter().copied().find(|t| *t == name)
}

struct DocBuilder {
    stack: Vec<(Frame, Vec<Block>)>,
    segs: Vec<Seg>,
    text: TextBuf,
    bold: u32,
    italic: u32,
    strike: u32,
    code: u32,
    /// Inline styles opened by HTML tags (`<b>`…): reset where a block ends, so an unclosed tag
    /// does not style the rest of the document.
    html_bold: u32,
    html_italic: u32,
    html_code: u32,
    /// The links being read, innermost last: each one's target (empty when it is none, or
    /// unsafe) and whether an HTML `<a>` opened it (a Markdown link otherwise).
    links: Vec<(String, bool)>,
    /// A fenced/indented code block or a `<pre>` being read: its text so far.
    pre: Option<String>,
    /// The `<pre>` (rather than a Markdown code block) is the one being read.
    html_pre: bool,
    /// A Markdown image being read: its alt text collects here.
    image: Option<Image>,
    pending_task: Option<bool>,
    /// The start of an HTML tag or comment cut off at the end of an HTML chunk (see `html`).
    pending_html: String,
    /// What `pending_html` is: a comment, or a tag with its quote state where the scan stopped.
    pending: Pending,
    images: usize,
    details: usize,
    /// Where relative image sources and link targets resolve to (see [`Bases`]).
    bases: Bases,
}

/// The `base` and `linkBase` props, parsed: only `http(s):` URLs count, anything else is ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Bases {
    pub images: Option<String>,
    pub links: Option<String>,
}

impl Bases {
    /// `base` serves images, and links too unless `link_base` is given.
    pub fn new(base: Option<&str>, link_base: Option<&str>) -> Bases {
        let web = |b: Option<&str>| b.map(str::trim).filter(|b| web_url(b).is_some()).map(str::to_owned);
        let images = web(base);
        let links = web(link_base).or_else(|| images.clone());
        Bases { images, links }
    }
}

fn web_url(s: &str) -> Option<url::Url> {
    url::Url::parse(s).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
}

/// `target` resolved against `base` when it is a relative reference (`a/b.png`, `../a`, `/a`,
/// `?q`); `None` when it is absolute (has a scheme), fragment-only (`#h`: that is the page shown, not the base), protocol-relative (`//host`, `\\host`:
/// that names another host) or `base` is no web URL. The caller still applies its own check
/// (`loadable`, [`safe_href`]) to the result.
fn resolve_relative(base: Option<&str>, target: &str) -> Option<String> {
    let base = web_url(base?)?;
    let target: String = target.trim().chars().filter(|c| !c.is_control()).collect();
    let mut lead = target.chars();
    if target.starts_with('#') || matches!((lead.next(), lead.next()), (Some('/' | '\\'), Some('/' | '\\'))) {
        return None;
    }
    match url::Url::parse(&target) {
        Err(url::ParseError::RelativeUrlWithoutBase) => base.join(&target).ok().map(String::from),
        _ => None,
    }
}

/// Parses `source` as GitHub-flavoured Markdown with the README HTML allow-list.
pub fn parse(source: &str) -> Doc {
    parse_with_bases(source, &Bases::default())
}

/// [`parse`], resolving relative image sources and link targets against `bases`. A resolved
/// source is still held to the same checks as a given one: images load only over http(s), a
/// link only if [`safe_href`] allows it.
pub fn parse_with_bases(source: &str, bases: &Bases) -> Doc {
    let mut b = DocBuilder {
        bases: bases.clone(),
        stack: vec![(Frame::Root, Vec::new())],
        segs: Vec::new(),
        text: TextBuf::default(),
        bold: 0,
        italic: 0,
        strike: 0,
        code: 0,
        html_bold: 0,
        html_italic: 0,
        html_code: 0,
        links: Vec::new(),
        pre: None,
        html_pre: false,
        image: None,
        pending_task: None,
        pending_html: String::new(),
        pending: Pending::Tag(None),
        images: 0,
        details: 0,
    };
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for event in Parser::new_ext(source, options) {
        b.event(event);
    }
    b.drop_pending_html();
    b.end_pre();
    while b.stack.len() > 1 {
        b.pop();
    }
    b.flush();
    let (_, blocks) = b.stack.pop().expect("the root");
    Doc { blocks }
}

impl DocBuilder {
    fn style(&self) -> Style {
        Style {
            bold: self.bold + self.html_bold > 0,
            italic: self.italic + self.html_italic > 0,
            strike: self.strike > 0,
            code: self.code + self.html_code > 0,
            link: self.link().is_some(),
        }
    }

    /// The target of the link being read (an `<a>` without `href`, or with an unsafe one, is
    /// none).
    fn link(&self) -> Option<String> {
        self.links.last().map(|(h, _)| h).filter(|h| !h.is_empty()).cloned()
    }

    /// Where a block ends: inline HTML left open (`<a>`, `<b>`…) ends with it, and so does an
    /// HTML tag or comment cut off in it.
    fn end_inline_html(&mut self) {
        self.drop_pending_html();
        if let Some(at) = self.links.iter().position(|(_, html)| *html) {
            self.links.truncate(at);
        }
        (self.html_bold, self.html_italic, self.html_code) = (0, 0, 0);
    }

    /// Forgets an HTML tag or comment that never ended (a broken tag is no text).
    fn drop_pending_html(&mut self) {
        self.pending_html.clear();
        self.pending = Pending::Tag(None);
    }

    fn blocks(&mut self) -> &mut Vec<Block> {
        &mut self.stack.last_mut().expect("the root").1
    }

    /// Text into the paragraph, links in it as the current link (or found bare URLs).
    fn push_text(&mut self, s: &str) {
        let style = self.style();
        if let Some(pre) = &mut self.pre {
            pre.push_str(s);
            return;
        }
        if let Some(href) = self.link() {
            self.text.push_link(s, style, href);
            return;
        }
        if style.code {
            self.text.push(s, style);
            return;
        }
        let mut rest = s;
        while let Some(r) = find_url(rest) {
            self.text.push(&rest[..r.start], style);
            self.text.push_link(&rest[r.clone()], style, rest[r.clone()].to_owned());
            rest = &rest[r.end..];
        }
        self.text.push(rest, style);
    }

    /// The text so far becomes a segment of the paragraph.
    fn end_text(&mut self) {
        let text = std::mem::take(&mut self.text);
        if let Some(text) = text.finish(true) {
            self.segs.push(Seg::Text(text));
        }
    }

    fn add_image(&mut self, image: Image) {
        self.end_text();
        match self.segs.last_mut() {
            Some(Seg::Images(row)) => row.push(image),
            _ => self.segs.push(Seg::Images(vec![image])),
        }
    }

    /// A link's target: `href` if [`safe_href`] allows it, resolved against the link base when
    /// relative (and still allowed then); empty when it is no link.
    fn link_target(&self, href: &str) -> String {
        let Some(safe) = safe_href(href) else { return String::new() };
        resolve_relative(self.bases.links.as_deref(), &safe).and_then(|r| safe_href(&r)).unwrap_or(safe)
    }

    fn next_image(&mut self, src: String, alt: String, width: Option<f32>, height: Option<f32>) -> Image {
        let index = self.images;
        self.images += 1;
        let src = resolve_relative(self.bases.images.as_deref(), &src).filter(|r| loadable(r)).unwrap_or(src);
        Image { src, alt, width, height, link: self.link(), index }
    }

    /// The paragraph so far becomes a block (a heading inside a heading frame).
    fn flush(&mut self) {
        self.end_text();
        if self.segs.is_empty() {
            self.pending_task = None;
            return;
        }
        let segs = std::mem::take(&mut self.segs);
        let heading = match self.stack.last() {
            Some((Frame::Heading(level), _)) => Some(*level),
            _ => None,
        };
        self.blocks().push(Block::Para { segs, heading });
    }

    fn push(&mut self, frame: Frame) {
        self.flush();
        self.stack.push((frame, Vec::new()));
    }

    /// Closes the innermost frame into its parent.
    fn pop(&mut self) {
        self.flush();
        if self.stack.len() <= 1 {
            return;
        }
        let (frame, blocks) = self.stack.pop().expect("a frame");
        match frame {
            Frame::Root => unreachable!("the root is never popped"),
            Frame::Quote => self.blocks().push(Block::Quote(blocks)),
            Frame::List { start, items } => self.blocks().push(Block::List { start, items }),
            Frame::Item { task } => {
                let item = Item { task, blocks };
                match self.stack.last_mut() {
                    Some((Frame::List { items, .. }, _)) => items.push(item),
                    _ => self.blocks().push(Block::List { start: None, items: vec![item] }),
                }
            }
            Frame::Heading(_) => self.blocks().extend(blocks),
            Frame::Table { rows, .. } => {
                if !rows.is_empty() {
                    self.blocks().push(Block::Table { rows });
                }
            }
            Frame::Row { cells, .. } => match self.stack.last_mut() {
                Some((Frame::Table { rows, .. }, _)) => rows.push(cells),
                // A row outside a table: its cells' content as blocks.
                _ => {
                    let blocks: Vec<Block> = cells.into_iter().flat_map(|c| c.blocks).collect();
                    self.blocks().extend(blocks);
                }
            },
            Frame::Cell { header, align } => {
                let cell = Cell { header, align, blocks };
                match self.stack.last_mut() {
                    Some((Frame::Row { cells, .. }, _)) => cells.push(cell),
                    Some((Frame::Table { rows, .. }, _)) => rows.push(vec![cell]),
                    _ => self.blocks().extend(cell.blocks),
                }
            }
            Frame::Details { index, open, summary } => {
                self.blocks().push(Block::Details { index, open, summary, body: blocks });
            }
            Frame::Summary => match self.stack.last_mut() {
                Some((Frame::Details { summary, .. }, _)) => summary.extend(blocks),
                _ => self.blocks().extend(blocks),
            },
            Frame::Align { align, .. } => self.blocks().push(Block::Align { align, blocks }),
        }
    }

    /// Closes frames up to and including the innermost one `matches` picks; nothing when there
    /// is none.
    fn close(&mut self, matches: impl Fn(&Frame) -> bool) {
        let Some(at) = self.stack.iter().rposition(|(f, _)| matches(f)) else { return };
        if at == 0 {
            return;
        }
        while self.stack.len() > at {
            self.pop();
        }
    }

    fn end_pre(&mut self) {
        let Some(code) = self.pre.take() else { return };
        self.html_pre = false;
        let code = code.strip_suffix('\n').unwrap_or(&code).to_owned();
        let mut buf = TextBuf::default();
        buf.push(&code, Style::default());
        if let Some(text) = buf.finish(false) {
            self.flush();
            self.blocks().push(Block::Code(text));
        }
    }

    fn event(&mut self, event: Event<'_>) {
        // A Markdown code block takes text verbatim until it ends.
        if self.pre.is_some() && !self.html_pre {
            match event {
                Event::Text(s) => self.pre.as_mut().expect("in code").push_str(&s),
                Event::End(TagEnd::CodeBlock) => self.end_pre(),
                _ => {}
            }
            return;
        }
        if let Some(image) = &mut self.image {
            match event {
                Event::Text(s) | Event::Code(s) => image.alt.push_str(&s),
                Event::End(TagEnd::Image) => {
                    let image = self.image.take().expect("an image");
                    self.add_image(image);
                }
                _ => {}
            }
            return;
        }
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(end) => self.end(end),
            Event::Text(s) => self.push_text(&s),
            Event::Code(s) => {
                let style = Style { code: true, ..self.style() };
                match self.link() {
                    Some(href) => self.text.push_link(&s, style, href),
                    None => self.text.push(&s, style),
                }
            }
            Event::SoftBreak => self.push_text(" "),
            Event::HardBreak => self.push_text("\n"),
            Event::TaskListMarker(done) => {
                if let Some((Frame::Item { task }, _)) = self.stack.last_mut() {
                    *task = Some(done);
                }
            }
            Event::Rule => {
                self.flush();
                self.blocks().push(Block::Rule);
            }
            Event::Html(s) | Event::InlineHtml(s) => self.html(&s),
            _ => {}
        }
    }

    fn start(&mut self, tag: MdTag<'_>) {
        match tag {
            MdTag::Paragraph => self.flush(),
            MdTag::Heading { level, .. } => self.push(Frame::Heading(heading_level(level))),
            MdTag::BlockQuote(_) => self.push(Frame::Quote),
            MdTag::CodeBlock(_) => {
                self.flush();
                self.pre = Some(String::new());
                self.html_pre = false;
            }
            MdTag::List(start) => self.push(Frame::List { start, items: Vec::new() }),
            MdTag::Item => self.push(Frame::Item { task: None }),
            MdTag::Table(aligns) => {
                let aligns = aligns
                    .iter()
                    .map(|a| match a {
                        Alignment::Center => Align::Center,
                        Alignment::Right => Align::End,
                        _ => Align::Start,
                    })
                    .collect();
                self.push(Frame::Table { rows: Vec::new(), aligns, head: false });
            }
            MdTag::TableHead => self.push(Frame::Row { header: true, cells: Vec::new() }),
            MdTag::TableRow => self.push(Frame::Row { header: false, cells: Vec::new() }),
            MdTag::TableCell => {
                let header = matches!(self.stack.last(), Some((Frame::Row { header: true, .. }, _)));
                let column = match self.stack.last() {
                    Some((Frame::Row { cells, .. }, _)) => cells.len(),
                    _ => 0,
                };
                let align = self.stack.iter().rev().find_map(|(f, _)| match f {
                    Frame::Table { aligns, .. } => Some(aligns.get(column).copied().unwrap_or_default()),
                    _ => None,
                });
                self.push(Frame::Cell { header, align: align.filter(|a| *a != Align::Start) });
            }
            MdTag::Emphasis => self.italic += 1,
            MdTag::Strong => self.bold += 1,
            MdTag::Strikethrough => self.strike += 1,
            MdTag::Link { dest_url, .. } => self.links.push((self.link_target(&dest_url), false)),
            MdTag::Image { dest_url, .. } => {
                let image = self.next_image(dest_url.to_string(), String::new(), None, None);
                self.image = Some(image);
            }
            _ => {}
        }
    }

    fn end(&mut self, end: TagEnd) {
        if matches!(
            end,
            TagEnd::Paragraph | TagEnd::HtmlBlock | TagEnd::Heading(_) | TagEnd::TableCell | TagEnd::Item
        ) {
            self.end_inline_html();
        }
        match end {
            TagEnd::Paragraph => self.flush(),
            TagEnd::Heading(_) => self.close(|f| matches!(f, Frame::Heading(_))),
            TagEnd::BlockQuote(_) => self.close(|f| matches!(f, Frame::Quote)),
            TagEnd::List(_) => self.close(|f| matches!(f, Frame::List { .. })),
            TagEnd::Item => self.close(|f| matches!(f, Frame::Item { .. })),
            TagEnd::Table => self.close(|f| matches!(f, Frame::Table { .. })),
            TagEnd::TableHead | TagEnd::TableRow => self.close(|f| matches!(f, Frame::Row { .. })),
            TagEnd::TableCell => self.close(|f| matches!(f, Frame::Cell { .. })),
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                // The innermost Markdown link, with any `<a>` left open inside it.
                if let Some(at) = self.links.iter().rposition(|(_, html)| !*html) {
                    self.links.truncate(at);
                }
            }
            _ => {}
        }
    }

    // Raw HTML ---------------------------------------------------------------------------------

    /// A chunk of raw HTML (a line of an HTML block, or an inline tag). A tag or comment cut off
    /// at its end waits in `pending_html` for the next chunk; the scan resumes where it stopped,
    /// so a long comment or a tag with a stray quote costs its length once, not once per line.
    fn html(&mut self, chunk: &str) {
        if self.pending_html.is_empty() {
            self.html_from(chunk);
            return;
        }
        let scanned = self.pending_html.len();
        self.pending_html.push_str(chunk);
        let rest = match self.pending {
            Pending::Comment => {
                // `-->` may straddle the chunks: look from two bytes back.
                let mut from = scanned.saturating_sub(2);
                while !self.pending_html.is_char_boundary(from) {
                    from -= 1;
                }
                let Some(end) = self.pending_html[from..].find("-->") else { return };
                self.pending_html[from + end + 3..].to_owned()
            }
            Pending::Tag(quote) => match tag_scan(&self.pending_html, scanned, quote) {
                Ok(end) => {
                    let tag = self.pending_html[..=end].to_owned();
                    let rest = self.pending_html[end + 1..].to_owned();
                    self.drop_pending_html();
                    self.html_tag(&tag);
                    rest
                }
                Err(quote) => {
                    self.pending = Pending::Tag(quote);
                    return;
                }
            },
        };
        self.drop_pending_html();
        self.html_from(&rest);
    }

    /// [`DocBuilder::html`] of a chunk with nothing pending before it.
    fn html_from(&mut self, chunk: &str) {
        let mut rest = chunk;
        while !rest.is_empty() {
            let Some(open) = rest.find('<') else {
                self.html_text(rest);
                break;
            };
            self.html_text(&rest[..open]);
            rest = &rest[open..];
            if let Some(after) = rest.strip_prefix("<!--") {
                match after.find("-->") {
                    Some(end) => rest = &after[end + 3..],
                    None => {
                        self.pending_html = rest.to_owned();
                        self.pending = Pending::Comment;
                        return;
                    }
                }
                continue;
            }
            let starts_tag = rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!');
            if !starts_tag {
                self.html_text("<");
                rest = &rest[1..];
                continue;
            }
            match tag_scan(rest, 1, None) {
                Ok(end) => {
                    self.html_tag(&rest[..=end]);
                    rest = &rest[end + 1..];
                }
                Err(quote) => {
                    self.pending_html = rest.to_owned();
                    self.pending = Pending::Tag(quote);
                    return;
                }
            }
        }
    }

    /// Text between tags: entities decoded, white space collapsed as HTML does (kept in `pre`).
    fn html_text(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        let decoded = decode_entities(s);
        if self.pre.is_some() {
            self.push_text(&decoded);
            return;
        }
        let mut collapsed = String::with_capacity(decoded.len());
        let mut space = self.text.s.is_empty() || self.text.s.ends_with([' ', '\n']);
        for c in decoded.chars() {
            if c.is_whitespace() && c != '\u{a0}' {
                if !space {
                    collapsed.push(' ');
                    space = true;
                }
            } else {
                collapsed.push(c);
                space = false;
            }
        }
        if !collapsed.is_empty() {
            self.push_text(&collapsed);
        }
    }

    fn html_tag(&mut self, tag: &str) {
        let inner = tag.trim_start_matches('<').trim_end_matches('>').trim();
        if inner.starts_with('!') || inner.starts_with('?') {
            return;
        }
        let closing = inner.starts_with('/');
        let inner = inner.trim_start_matches('/').trim_end_matches('/').trim();
        let name_end = inner.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(inner.len());
        let name = inner[..name_end].to_ascii_lowercase();
        let attrs = &inner[name_end..];
        // Inside `<pre>`, only its end means anything.
        if self.html_pre {
            if closing && name == "pre" {
                self.end_pre();
            } else if name == "br" {
                self.push_text("\n");
            }
            return;
        }
        let on = !closing;
        let count = |n: &mut u32| if on { *n += 1 } else { *n = n.saturating_sub(1) };
        match name.as_str() {
            "br" => {
                let style = self.style();
                self.text.push("\n", style);
            }
            "b" | "strong" => count(&mut self.html_bold),
            "i" | "em" => count(&mut self.html_italic),
            "code" => count(&mut self.html_code),
            "sub" | "sup" => {}
            "a" if on => {
                let href = html_attr(attrs, "href").map(|h| self.link_target(&h)).unwrap_or_default();
                self.links.push((href, true));
            }
            // A stray `</a>` never closes a Markdown link around it.
            "a" => {
                if self.links.last().is_some_and(|(_, html)| *html) {
                    self.links.pop();
                }
            }
            "img" if on => {
                let Some(src) = html_attr(attrs, "src") else { return };
                let alt = html_attr(attrs, "alt").unwrap_or_default();
                let size = |name| html_attr(attrs, name).and_then(|v| leading_number(&v));
                let image = self.next_image(src, alt, size("width"), size("height"));
                self.add_image(image);
            }
            "hr" if on => {
                self.flush();
                self.blocks().push(Block::Rule);
            }
            "pre" if on => {
                self.flush();
                self.pre = Some(String::new());
                self.html_pre = true;
            }
            "table" if on => self.push(Frame::Table { rows: Vec::new(), aligns: Vec::new(), head: false }),
            "table" => self.close(|f| matches!(f, Frame::Table { .. })),
            "thead" | "tbody" => {
                let head = on && name == "thead";
                if let Some((Frame::Table { head: h, .. }, _)) =
                    self.stack.iter_mut().rev().find(|(f, _)| matches!(f, Frame::Table { .. }))
                {
                    *h = head;
                }
            }
            "tr" if on => {
                self.close(|f| matches!(f, Frame::Row { .. }) );
                let header = matches!(
                    self.stack.iter().rev().find(|(f, _)| matches!(f, Frame::Table { .. })),
                    Some((Frame::Table { head: true, .. }, _))
                );
                self.push(Frame::Row { header, cells: Vec::new() });
            }
            "tr" => self.close(|f| matches!(f, Frame::Row { .. })),
            "th" | "td" if on => {
                self.close(|f| matches!(f, Frame::Cell { .. }));
                if !matches!(self.stack.last(), Some((Frame::Row { .. }, _))) && self.in_table() {
                    self.push(Frame::Row { header: false, cells: Vec::new() });
                }
                let align = html_attr(attrs, "align").and_then(|a| align_of(&a));
                self.push(Frame::Cell { header: name == "th", align });
            }
            "th" | "td" => self.close(|f| matches!(f, Frame::Cell { .. })),
            "details" if on => {
                let index = self.details;
                self.details += 1;
                let open = has_attr(attrs, "open");
                self.push(Frame::Details { index, open, summary: Vec::new() });
            }
            "details" => self.close(|f| matches!(f, Frame::Details { .. })),
            "summary" if on => self.push(Frame::Summary),
            "summary" => self.close(|f| matches!(f, Frame::Summary)),
            "center" if on => self.push(Frame::Align { align: Align::Center, tag: "center" }),
            "center" => self.close(|f| matches!(f, Frame::Align { tag: "center", .. })),
            other => {
                // Not on the allow-list: the tag goes, its text stays. A block tag still ends the
                // line, and its `align` attribute is honoured.
                let Some(block) = block_tag(other) else { return };
                if on {
                    match html_attr(attrs, "align").and_then(|a| align_of(&a)) {
                        Some(align) => self.push(Frame::Align { align, tag: block }),
                        None => self.flush(),
                    }
                } else if self.stack.iter().any(|(f, _)| matches!(f, Frame::Align { tag, .. } if *tag == block)) {
                    self.close(|f| matches!(f, Frame::Align { tag, .. } if *tag == block));
                } else {
                    self.flush();
                }
            }
        }
    }

    fn in_table(&self) -> bool {
        self.stack.iter().any(|(f, _)| matches!(f, Frame::Table { .. }))
    }
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn align_of(value: &str) -> Option<Align> {
    match value.trim().to_ascii_lowercase().as_str() {
        "center" | "middle" => Some(Align::Center),
        "right" => Some(Align::End),
        "left" => Some(Align::Start),
        _ => None,
    }
}

/// What a cut-off HTML chunk was in the middle of.
#[derive(Clone, Copy)]
enum Pending {
    Comment,
    /// A tag, and the quote its scan was inside.
    Tag(Option<char>),
}

/// Scans the tag starting at `s[0]` from byte `from` (a char boundary), inside quote `quote`:
/// the index of the `>` that ends it (quoted values may hold `>`), or the quote state where `s`
/// ran out.
fn tag_scan(s: &str, from: usize, mut quote: Option<char>) -> Result<usize, Option<char>> {
    for (i, c) in s[from..].char_indices() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '>') => return Ok(from + i),
            _ => {}
        }
    }
    Err(quote)
}

/// `href` when it is safe to offer as a link: `http:`, `https:` or `mailto:`, or relative (a
/// path, `?query` or `#fragment`, left for the page to resolve). Anything else (`javascript:`,
/// `data:`, `file:`, `vbscript:`, an app's own scheme) is none. The scheme is read as a browser
/// reads it: case-insensitively, with surrounding white space and control characters, and tabs
/// and line breaks inside, ignored. Also none:
/// - an `&` before the first `/`, `?` or `#`: an entity left undecoded (`javascript&colon;`, or
///   `&#58` with no semicolon) could hide a scheme;
/// - a protocol-relative target (`//host`, `\\host`, `/\host`, `\/host`): resolved against a
///   `file:` page it is a UNC path on Windows.
///
/// The link is the trimmed `href` with control characters (tabs, line breaks) inside removed;
/// spaces stay (`mailto:a@b.c?subject=hello world`).
pub fn safe_href(href: &str) -> Option<String> {
    let trimmed = href.trim_matches(|c: char| c.is_whitespace() || c.is_control());
    if trimmed.is_empty() {
        return None;
    }
    let cleaned: String = trimmed.chars().filter(|c| !c.is_control()).collect();
    // What the scheme and the leading slashes are read from: no white space at all.
    let squeezed: String = cleaned.chars().filter(|c| !c.is_whitespace()).collect();
    let mut lead = squeezed.chars();
    if matches!((lead.next(), lead.next()), (Some('/' | '\\'), Some('/' | '\\'))) {
        return None;
    }
    let first_sep = squeezed.find(|c: char| matches!(c, '/' | '?' | '#')).unwrap_or(squeezed.len());
    if squeezed[..first_sep].contains('&') {
        return None;
    }
    match squeezed.find(|c: char| matches!(c, ':' | '/' | '?' | '#')) {
        Some(i) if squeezed[i..].starts_with(':') => {
            let scheme = squeezed[..i].to_ascii_lowercase();
            matches!(scheme.as_str(), "http" | "https" | "mailto").then_some(cleaned)
        }
        _ => Some(cleaned),
    }
}

/// The number a `width="120"` / `height="40px"` attribute starts with (a percentage is no size).
fn leading_number(v: &str) -> Option<f32> {
    let v = v.trim();
    if v.ends_with('%') {
        return None;
    }
    let digits: String = v.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    digits.parse().ok().filter(|n: &f32| *n > 0.0)
}

/// An HTML tag's attributes in order, as (lower-case name, value): a quoted value is read whole,
/// so a name inside one (`title=" href=x"`) is no attribute.
fn parse_attrs(attrs: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    let mut rest = attrs;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
        if rest.is_empty() {
            return out;
        }
        let name_end = rest.find(|c: char| c.is_whitespace() || matches!(c, '=' | '/' | '>')).unwrap_or(rest.len());
        if name_end == 0 {
            // A stray `=` or `>`: skip it.
            rest = &rest[rest.chars().next().map_or(1, char::len_utf8)..];
            continue;
        }
        let name = rest[..name_end].to_ascii_lowercase();
        rest = rest[name_end..].trim_start();
        let Some(after) = rest.strip_prefix('=') else {
            out.push((name, None));
            continue;
        };
        rest = after.trim_start();
        let value = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => {
                let body = &rest[1..];
                let end = body.find(q).unwrap_or(body.len());
                rest = body.get(end + 1..).unwrap_or("");
                &body[..end]
            }
            _ => {
                let end = rest.find(|c: char| c.is_whitespace() || c == '>').unwrap_or(rest.len());
                let value = &rest[..end];
                rest = &rest[end..];
                value
            }
        };
        out.push((name, Some(decode_entities(value))));
    }
}

/// Whether the attribute text has attribute `name` (bare or with a value).
fn has_attr(attrs: &str, name: &str) -> bool {
    parse_attrs(attrs).iter().any(|(n, _)| n == name)
}

/// The value of attribute `name` in an HTML tag's attribute text (the first one wins, as in a
/// browser).
fn html_attr(attrs: &str, name: &str) -> Option<String> {
    parse_attrs(attrs).into_iter().find(|(n, _)| n == name).and_then(|(_, v)| v)
}

/// Decodes the HTML entities READMEs and page titles use: the named basics and numeric ones.
pub(crate) fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest[1..].find(';').map(|i| i + 1).filter(|&i| i <= 10);
        let decoded = end.and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" | "#39" => '\'',
                "nbsp" => '\u{a0}',
                "copy" => '©',
                "reg" => '®',
                "mdash" => '—',
                "ndash" => '–',
                "hellip" => '…',
                _ => {
                    let n = name.strip_prefix('#')?;
                    let code = match n.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => n.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, end))
        });
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The first `http://` or `https://` URL in `s`, without trailing punctuation (a closing bracket
/// stays if the URL opened one). From sai-rs: GFM's bare-URL autolinks.
pub fn find_url(s: &str) -> Option<Range<usize>> {
    let start = [s.find("https://"), s.find("http://")].into_iter().flatten().min()?;
    let tail = &s[start..];
    let mut end = tail
        .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`' | '\''))
        .unwrap_or(tail.len());
    loop {
        let url = &tail[..end];
        let Some(last) = url.chars().last() else { break };
        let unbalanced = |open: char, close: char| last == close && url.matches(open).count() < url.matches(close).count();
        if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | '*' | '_')
            || unbalanced('(', ')')
            || unbalanced('[', ']')
            || unbalanced('{', '}')
        {
            end -= last.len_utf8();
        } else {
            break;
        }
    }
    let scheme = if tail.starts_with("https://") { 8 } else { 7 };
    (end > scheme).then(|| start..start + end)
}

/// Whether a Markdown image source is one the element loads: the web, or inline data.
pub fn loadable(src: &str) -> bool {
    let lower = src.trim_start().get(..8).unwrap_or(src).to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("data:")
}

// ---------------------------------------------------------------------------------------------
// Drawing.

/// The stylesheet's colours and sizes for one frame.
#[derive(Clone)]
struct Theme {
    fg: Hsla,
    body: Hsla,
    muted: Hsla,
    line: Hsla,
    accent: Hsla,
    link: Hsla,
    raised: Hsla,
    ink: Hsla,
    /// The font size (px) the element inherits: what the `em`s are of.
    size: f32,
    mono: SharedString,
}

impl Theme {
    fn em(&self, v: f32) -> Pixels {
        px(self.size * v)
    }
}

/// One text drawn this frame: what link clicks and tests look at.
struct DrawnText {
    text: SharedString,
    spans: Rc<[(Range<usize>, Style)]>,
    links: Rc<[(Range<usize>, String)]>,
    layout: TextLayout,
    bounds: Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
}

struct DrawnImage {
    id: u64,
    src: String,
    link: Option<String>,
}

/// A Markdown element as drawn in the last frame.
#[derive(Default)]
pub(crate) struct Drawn {
    texts: Vec<DrawnText>,
    images: Vec<DrawnImage>,
}

impl Drawn {
    /// The link under `pos`: in a text, or around an image (whose bounds are in `bounds`).
    fn link_at(&self, pos: Point<Pixels>, bounds: &HashMap<u64, Bounds<Pixels>>) -> Option<String> {
        for text in &self.texts {
            if text.links.is_empty() || !text.bounds.get().is_some_and(|b| b.contains(&pos)) {
                continue;
            }
            let Ok(index) = text.layout.index_for_position(pos) else { continue };
            if let Some((_, href)) = text.links.iter().find(|(r, _)| r.contains(&index)) {
                return Some(href.clone());
            }
        }
        self.images
            .iter()
            .filter(|i| i.link.is_some())
            .find(|i| bounds.get(&i.id).is_some_and(|b| b.contains(&pos)))
            .and_then(|i| i.link.clone())
    }
}

/// What the view keeps about its Markdown elements between frames.
#[derive(Default)]
pub(crate) struct MarkdownState {
    /// Each element's parsed source.
    docs: HashMap<u64, (Arc<str>, Bases, Rc<Doc>)>,
    /// `<details>` the user toggled, by (element, details number): open or not.
    open: HashMap<(u64, usize), bool>,
    drawn: HashMap<u64, Rc<RefCell<Drawn>>>,
    seen: HashSet<u64>,
    /// The reused pieces' nodes, which count as drawn (see `piece`).
    kept: crate::piece::Kept,
}

impl MarkdownState {
    pub(crate) fn begin_frame(&mut self) {
        self.seen.clear();
    }

    /// These nodes count as drawn this frame (a reused piece's, see `piece`).
    pub(crate) fn keep(&mut self, ids: &crate::piece::Kept) {
        self.kept = ids.clone();
    }

    /// Forgets the elements the frame did not draw.
    pub(crate) fn end_frame(&mut self) {
        let kept = std::mem::take(&mut self.kept);
        let seen = |id: &u64| self.seen.contains(id) || kept.contains(id);
        self.docs.retain(|id, _| seen(id));
        self.drawn.retain(|id, _| seen(id));
        self.open.retain(|(id, _), _| seen(id));
    }

    /// Element `id`'s document for `source`, parsed once per source.
    fn doc(&mut self, id: u64, source: &Arc<str>, bases: &Bases) -> Rc<Doc> {
        self.seen.insert(id);
        if let Some((have, have_bases, doc)) = self.docs.get(&id)
            && have_bases == bases
            && (Arc::ptr_eq(have, source) || **have == **source)
        {
            return doc.clone();
        }
        // A new document: its details start as it says.
        self.open.retain(|(node, _), _| *node != id);
        let doc = Rc::new(parse_with_bases(source, bases));
        self.docs.insert(id, (source.clone(), bases.clone(), doc.clone()));
        doc
    }

    fn toggle(&mut self, id: u64, index: usize, default: bool) {
        let open = self.open.entry((id, index)).or_insert(default);
        *open = !*open;
    }
}

/// A run of a drawn Markdown text, for tests: its text and how it is styled. `link` runs take
/// the link colour; the others the block's colour.
#[derive(Debug, Clone, PartialEq)]
pub struct RunInfo {
    pub text: String,
    pub style: Style,
    pub color: Option<Hsla>,
}

/// While a document is built into elements.
struct Md {
    id: u64,
    theme: Theme,
    drawn: Drawn,
    scale: f32,
    /// The alignment around the blocks being built.
    align: Align,
    /// A link click goes to the page.
    clickable: bool,
}

/// The runs of a text, made from the style it inherits.
fn runs_for(spans: Rc<[(Range<usize>, Style)]>, theme: &Theme, code_bg: Option<Hsla>) -> RunsFor {
    let (link, mono) = (theme.link, theme.mono.clone());
    Rc::new(move |base: &gpui::TextStyle| {
        let font = base.font();
        spans
            .iter()
            .map(|(range, style)| {
                let mut f = font.clone();
                if style.bold {
                    f.weight = FontWeight::BOLD;
                }
                if style.italic {
                    f.style = FontStyle::Italic;
                }
                if style.code {
                    f.family = mono.clone();
                }
                TextRun {
                    len: range.len(),
                    font: f,
                    color: if style.link { link } else { base.color },
                    background_color: if style.code { code_bg } else { None },
                    underline: style.link.then_some(UnderlineStyle { color: Some(link), thickness: px(1.), wavy: false }),
                    strikethrough: style.strike.then_some(StrikethroughStyle { color: Some(base.color), thickness: px(1.) }),
                }
            })
            .collect()
    })
}

/// A theme colour: the page's variable, else HML's value.
fn theme_color(vars: &karui_tree::Vars, name: &str, fallback: &str) -> Hsla {
    let rgba = vars.get(name).copied().or_else(|| karui_tree::parse_css_color(fallback)).unwrap_or(karui_tree::Rgba([0.0, 0.0, 0.0, 1.0]));
    color(rgba)
}

/// A block's margins (em, top and bottom), as HML's `.md` sets them.
fn margins(block: &Block) -> (f32, f32) {
    match block {
        Block::Para { heading: Some(_), .. } => (1.2, 0.5),
        Block::Rule => (1.2, 1.2),
        _ => (0.7, 0.7),
    }
}

impl Builder<'_, '_> {
    /// The drawing inside a `karui-markdown` node's box.
    pub(crate) fn markdown_child(&mut self, id: u64, props: &Props, decl: &Decl) -> AnyElement {
        let empty: Arc<str> = Arc::from("");
        let source = props.source.as_ref().unwrap_or(&empty);
        let bases = Bases::new(props.base.as_deref(), props.link_base.as_deref());
        let doc = self.interact.markdown.doc(id, source, &bases);
        let vars = self.ctx.vars.clone();
        let fonts = &self.ctx.font_fallback;
        let mono = crate::tags::MONOSPACE
            .iter()
            .find(|f| fonts.iter().any(|have| have == *f))
            .map_or(SharedString::new_static("monospace"), |f| SharedString::new_static(f));
        let fg = theme_color(&vars, "--color-fg", "#e3ece9");
        let theme = Theme {
            fg,
            body: Hsla { a: fg.a * 0.9, ..fg },
            muted: theme_color(&vars, "--color-muted", "#8ba49e"),
            line: theme_color(&vars, "--color-line", "#29404a"),
            accent: theme_color(&vars, "--color-ember", "#ff9a3c"),
            link: theme_color(&vars, "--color-teal", "#5fd4c0"),
            raised: theme_color(&vars, "--color-raised", "#1c2e35"),
            ink: theme_color(&vars, "--color-ink", "#0f191d"),
            size: self.inherited_font_size(id, decl),
            mono,
        };
        let inset = |l: &Option<karui_tree::Len>| crate::style_map::px_of(*l).unwrap_or(0.0);
        let width = self.last_bounds.borrow().get(&id).map(|b| {
            f32::from(b.size.width)
                - inset(&decl.padding_left)
                - inset(&decl.padding_right)
                - decl.border_left_width.unwrap_or(0.0)
                - decl.border_right_width.unwrap_or(0.0)
        });
        let clickable = !self.pointer_none && !self.inert;
        let mut md = Md { id, theme, drawn: Drawn::default(), scale: self.window.scale_factor(), align: Align::Start, clickable };
        let body = self.md_blocks(&mut md, &doc.blocks, width);
        let Md { theme, drawn, clickable, .. } = md;
        let drawn = Rc::new(RefCell::new(drawn));
        self.interact.markdown.drawn.insert(id, drawn.clone());

        let mut el = div().id(ElementId::Name(format!("karui-md-{id}").into())).w_full().text_color(theme.body).child(body);
        let wants = matches!(self.tree.node(id).map(|n| &n.kind), Some(NodeKind::Element { props, .. }) if props.events.contains(EventMask::LINK_CLICK));
        if clickable {
            let (sink, bounds) = (self.sink.clone(), self.last_bounds.clone());
            el = el.on_click(move |event, _, _| {
                let ClickEvent::Mouse(click) = event else { return };
                let (down, up) = (click.down.position, click.up.position);
                // A drag (a selection) is no click.
                if (f32::from(down.x - up.x)).abs() > 4.0 || (f32::from(down.y - up.y)).abs() > 4.0 {
                    return;
                }
                let href = drawn.borrow().link_at(up, &bounds.borrow());
                if let Some(href) = href
                    && wants
                {
                    sink(json!({"type": "linkclick", "target": id, "href": href}).to_string());
                }
            });
        }
        el.into_any_element()
    }

    /// The font size (px) node `id` draws its text in: its own, its nearest ancestor's, or the
    /// page's (16 when nothing says).
    fn inherited_font_size(&mut self, id: u64, own: &Decl) -> f32 {
        if let Some(size) = own.font_size {
            return size;
        }
        let tree = self.tree;
        let mut at = tree.parent(id);
        while let Some(parent) = at {
            if let Some(NodeKind::Element { props, .. }) = tree.node(parent).map(|n| &n.kind) {
                let mut decl = props.class_name.as_deref().map(|c| self.styles.resolve(c).base.clone()).unwrap_or_default();
                if let Some(inline) = &props.style {
                    decl.merge_from(inline);
                }
                if let Some(size) = decl.font_size {
                    return size;
                }
            }
            at = tree.parent(parent);
        }
        self.styles.root().font_size.unwrap_or(16.0)
    }

    /// Blocks in a column, with HML's margins between them (collapsed, none at the ends).
    fn md_blocks(&mut self, md: &mut Md, blocks: &[Block], width: Option<f32>) -> Div {
        let mut col = div().flex().flex_col();
        let mut last_bottom: Option<f32> = None;
        for block in blocks {
            let (top, bottom) = margins(block);
            let el = self.md_block(md, block, width);
            let gap = last_bottom.map_or(0.0, |b| b.max(top));
            col = col.child(div().mt(md.theme.em(gap)).child(el));
            last_bottom = Some(bottom);
        }
        col
    }

    fn md_block(&mut self, md: &mut Md, block: &Block, width: Option<f32>) -> AnyElement {
        let t = md.theme.clone();
        match block {
            Block::Para { segs, heading } => {
                let mut col = div().flex().flex_col();
                for seg in segs {
                    col = col.child(match seg {
                        Seg::Text(text) => self.md_text(md, text, Some(t.raised)),
                        Seg::Images(images) => self.md_images(md, images, width),
                    });
                }
                match heading {
                    None => col.into_any_element(),
                    Some(level) => {
                        let scale = match level {
                            1 => 1.45,
                            2 => 1.25,
                            3 => 1.1,
                            _ => 1.0,
                        };
                        let mut h = col
                            .text_size(px(t.size * scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(relative(1.25))
                            .text_color(t.fg);
                        if *level == 2 {
                            h = h.pb(px(t.size * scale * 0.25)).border_b_1().border_color(t.line);
                        }
                        h.into_any_element()
                    }
                }
            }
            Block::Code(text) => {
                let n = md.drawn.texts.len();
                let code = self.md_text(md, text, None);
                div()
                    .id(ElementId::Name(format!("karui-md-{}-code-{n}", md.id).into()))
                    .overflow_x_scroll()
                    .bg(t.ink)
                    .border_1()
                    .border_color(t.line)
                    .rounded(px(6.))
                    .px(t.em(0.9))
                    .py(t.em(0.7))
                    .child(div().whitespace_nowrap().font_family(t.mono.clone()).child(code))
                    .into_any_element()
            }
            Block::Quote(blocks) => {
                let inner = width.map(|w| w - 3.0 - t.size * 0.9);
                div()
                    .border_l(px(3.))
                    .border_color(t.line)
                    .pl(t.em(0.9))
                    .text_color(t.muted)
                    .child(self.md_blocks(md, blocks, inner))
                    .into_any_element()
            }
            Block::List { start, items } => {
                let inner = width.map(|w| w - t.size * 1.4);
                let mut col = div().flex().flex_col();
                for (i, item) in items.iter().enumerate() {
                    let marker: AnyElement = match (item.task, start) {
                        (Some(done), _) => {
                            let size = t.em(0.85);
                            div()
                                .mt(t.em(0.3))
                                .size(size)
                                .flex()
                                .items_center()
                                .justify_center()
                                .border_1()
                                .rounded(px(3.))
                                .border_color(if done { t.accent } else { t.line })
                                .when(done, |d| d.bg(t.accent).text_color(t.ink).text_size(t.em(0.65)).child("✓"))
                                .into_any_element()
                        }
                        (None, Some(first)) => format!("{}.", first + i as u64).into_any_element(),
                        (None, None) => "•".into_any_element(),
                    };
                    let row = div()
                        .flex()
                        .when(i > 0, |d| d.mt(t.em(0.2)))
                        .child(div().flex_none().w(t.em(1.4)).pr(t.em(0.35)).flex().justify_end().child(marker))
                        .child(div().flex_1().min_w(px(0.)).child(self.md_blocks(md, &item.blocks, inner)));
                    col = col.child(row);
                }
                col.into_any_element()
            }
            Block::Table { rows } => {
                let cols = rows.iter().map(Vec::len).max().unwrap_or(1).max(1);
                let cell_width = width.map(|w| w / cols as f32 - t.size * 1.2 - 1.0);
                let mut table = div().flex().flex_col().border_t_1().border_l_1().border_color(t.line);
                for row in rows {
                    let header = !row.is_empty() && row.iter().all(|c| c.header);
                    let mut r = div().flex().when(header, |d| d.bg(t.raised).text_color(t.fg));
                    for c in 0..cols {
                        let cell = row.get(c);
                        let align = cell.and_then(|c| c.align).or(cell.filter(|c| c.header).map(|_| Align::Center));
                        let saved = std::mem::replace(&mut md.align, align.unwrap_or(Align::Start));
                        let content = cell.map(|cell| self.md_blocks(md, &cell.blocks, cell_width));
                        md.align = saved;
                        let mut d = div()
                            .flex_1()
                            .min_w(px(0.))
                            .px(t.em(0.6))
                            .py(t.em(0.35))
                            .border_r_1()
                            .border_b_1()
                            .border_color(t.line)
                            .when(cell.is_some_and(|c| c.header), |d| d.font_weight(FontWeight::BOLD));
                        if let Some(align) = align {
                            d = d.text_align(text_align(align));
                        }
                        r = r.child(d.children(content));
                    }
                    table = table.child(r);
                }
                table.into_any_element()
            }
            Block::Rule => div().h(px(1.)).bg(t.line).into_any_element(),
            Block::Details { index, open, summary, body } => {
                let (id, index, default) = (md.id, *index, *open);
                let open = self.interact.markdown.open.get(&(id, index)).copied().unwrap_or(default);
                let label = if summary.is_empty() {
                    "Details".into_any_element()
                } else {
                    self.md_blocks(md, summary, width).into_any_element()
                };
                let head = div()
                    .id(ElementId::Name(format!("karui-md-{id}-summary-{index}").into()))
                    .flex()
                    .cursor_pointer()
                    .child(div().flex_none().w(t.em(1.1)).text_color(t.muted).child(if open { "▾" } else { "▸" }))
                    .child(div().flex_1().min_w(px(0.)).child(label))
                    .on_click(self.cx.listener(move |this, _, _, cx| {
                        this.interact.markdown.toggle(id, index, default);
                        cx.notify();
                    }));
                let mut el = div().flex().flex_col().child(head);
                if open {
                    el = el.child(div().mt(t.em(0.5)).child(self.md_blocks(md, body, width)));
                }
                el.into_any_element()
            }
            Block::Align { align, blocks } => {
                let saved = std::mem::replace(&mut md.align, *align);
                let inner = self.md_blocks(md, blocks, width);
                md.align = saved;
                inner.text_align(text_align(*align)).into_any_element()
            }
        }
    }

    /// One text, selectable, its links clickable. `code_bg` is the background of code spans.
    fn md_text(&mut self, md: &mut Md, text: &Text, code_bg: Option<Hsla>) -> AnyElement {
        self.select_break();
        let source = (md.id, text.text.as_ptr() as usize, text.text.len());
        let runs = runs_for(text.spans.clone(), &md.theme, code_bg);
        let (el, layout, bounds) = self.rich_text_element(source, text.text.clone(), runs);
        md.drawn.texts.push(DrawnText {
            text: text.text.clone(),
            spans: text.spans.clone(),
            links: text.links.clone(),
            layout,
            bounds,
        });
        el
    }

    /// A row of images, wrapping, each at most the block's width.
    fn md_images(&mut self, md: &mut Md, images: &[Image], width: Option<f32>) -> AnyElement {
        let mut ids = Vec::new();
        let mut kids = Vec::new();
        for image in images {
            let id = image_id(md.id, image.index);
            let max_w = match (width, image.width) {
                (Some(w), Some(own)) => own.min(w),
                (Some(w), None) => w,
                (None, own) => own.unwrap_or(0.0),
            };
            let max_h = image.height.unwrap_or(f32::INFINITY);
            let cap = |v: f32| ((v * md.scale).ceil().max(1.0) as u32).min(IMAGE_CAP_PX);
            let fitted = width.map(|_| (cap(max_w), if max_h.is_finite() { cap(max_h) } else { IMAGE_CAP_PX }));
            let picture = loadable(&image.src).then(|| self.markdown_image(id, image.src.trim(), fitted, (max_w, max_h))).flatten();
            let el = match picture {
                Some(picture) => picture,
                None if !loadable(&image.src) || self.image_failed(id) => {
                    // Not loaded: its alt text, as a browser shows a broken image.
                    div().text_color(md.theme.muted).child(SharedString::from(image.alt.clone())).into_any_element()
                }
                // Not loaded yet: the box its size attributes give, else a dot (where it is
                // decides when it loads).
                None => div()
                    .w(px(image.width.map_or(1.0, |w| w.min(max_w.max(1.0)))))
                    .h(px(image.height.unwrap_or(1.0)))
                    .into_any_element(),
            };
            md.drawn.images.push(DrawnImage { id, src: image.src.clone(), link: image.link.clone() });
            ids.push(Some(id));
            kids.push(div().flex_none().when(image.link.is_some() && md.clickable, |d| d.cursor_pointer()).child(el));
        }
        let justify = match md.align {
            Align::Start => gpui::AlignContent::FlexStart,
            Align::Center => gpui::AlignContent::Center,
            Align::End => gpui::AlignContent::FlexEnd,
        };
        let mut row = div().flex().flex_wrap().items_end().gap(px(4.));
        row.style().justify_content = Some(justify);
        row.on_children_prepainted(self.recorder(ids, None)).children(kids).into_any_element()
    }
}

fn text_align(align: Align) -> TextAlign {
    match align {
        Align::Start => TextAlign::Left,
        Align::Center => TextAlign::Center,
        Align::End => TextAlign::Right,
    }
}

impl WindowView {
    /// The texts Markdown node `id` drew in the last frame, in order, with where.
    pub fn markdown_texts(&self, id: u64) -> Vec<(String, Option<Bounds<Pixels>>)> {
        let Some(drawn) = self.interact.markdown.drawn.get(&id) else { return Vec::new() };
        drawn.borrow().texts.iter().map(|t| (t.text.to_string(), t.bounds.get())).collect()
    }

    /// The styled runs of the texts Markdown node `id` drew in the last frame.
    pub fn markdown_runs(&self, id: u64) -> Vec<RunInfo> {
        let Some(drawn) = self.interact.markdown.drawn.get(&id) else { return Vec::new() };
        let link = self.markdown_link_color();
        drawn
            .borrow()
            .texts
            .iter()
            .flat_map(|t| {
                t.spans.iter().map(|(r, style)| RunInfo {
                    text: t.text[r.clone()].to_owned(),
                    style: *style,
                    color: style.link.then_some(link),
                })
            })
            .collect()
    }

    /// The images of Markdown node `id` in the last frame, as (image id, src): the id works with
    /// [`WindowView::bounds_of`] and [`WindowView::image_status`].
    pub fn markdown_images(&self, id: u64) -> Vec<(u64, String)> {
        let Some(drawn) = self.interact.markdown.drawn.get(&id) else { return Vec::new() };
        drawn.borrow().images.iter().map(|i| (i.id, i.src.clone())).collect()
    }

    /// A point inside each link drawn in Markdown node `id` in the last frame (on its first
    /// character), with its target. For tests.
    #[doc(hidden)]
    pub fn markdown_link_points(&self, id: u64) -> Vec<(String, Point<Pixels>)> {
        let Some(drawn) = self.interact.markdown.drawn.get(&id) else { return Vec::new() };
        let drawn = drawn.borrow();
        let mut out = Vec::new();
        for text in &drawn.texts {
            for (range, href) in text.links.iter() {
                let (Some(a), Some(b)) =
                    (text.layout.position_for_index(range.start), text.layout.position_for_index(range.start + 1))
                else {
                    continue;
                };
                let half_line = text.layout.line_height() / 2.;
                out.push((href.clone(), gpui::point((a.x + b.x) / 2., a.y + half_line)));
            }
        }
        out
    }

    fn markdown_link_color(&self) -> Hsla {
        let vars = self.core.try_borrow().ok().and_then(|core| core.tree(self.wc).map(|t| t.vars().clone())).unwrap_or_default();
        theme_color(&vars, "--color-teal", "#5fd4c0")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_and_attributes() {
        assert_eq!(decode_entities("a &amp; b &lt;c&gt; &#65;&#x42; &bogus; &"), "a & b <c> AB &bogus; &");
        assert_eq!(html_attr(r#" src="x.png" data-alt="no" alt='yes'"#, "alt").as_deref(), Some("yes"));
        assert_eq!(html_attr(r#" data-src="x.png""#, "src"), None);
        assert!(has_attr(" open", "open"));
        assert!(!has_attr(" opened", "open"));
        assert_eq!(leading_number("40px"), Some(40.0));
        assert_eq!(leading_number("50%"), None);
    }

    #[test]
    fn readme_html_shapes() {
        let source = concat!(
            "<p align=\"center\">\n  <img src=\"https://x.test/logo.png\" width=\"120\"\n    alt=\"logo\">\n</p>\n\n",
            "<div align=\"center\"><a href=\"https://x.test\"><img src=\"https://x.test/a.svg\"></a> ",
            "<img src=\"https://x.test/b.svg\"></div>\n\n",
            "<table><tr><th>Key</th><th>Action</th></tr><tr><td><code>F1</code></td><td>Menu</td></tr></table>\n\n",
            "<details><summary>Changelog</summary>\n\n- one\n- two\n\n</details>\n\n",
            "<pre>  keep   spaces\n<b>no</b> tags</pre>\n\n",
            "Unclosed <b>bold and <div>stray\n\n<!-- a comment -->\n\n<hr>\n\nx<br>y &amp; z\n",
        );
        let doc = parse(source);
        let mut kinds = Vec::new();
        for b in &doc.blocks {
            kinds.push(match b {
                Block::Align { align: Align::Center, blocks } => match blocks.as_slice() {
                    [Block::Para { segs, .. }] if matches!(segs.as_slice(), [Seg::Images(_)]) => "center-images",
                    _ => "center-other",
                },
                Block::Table { rows } if rows.len() == 2 && rows[0].iter().all(|c| c.header) => "table",
                Block::Details { summary, body, open: false, .. } if !summary.is_empty() && matches!(body.as_slice(), [Block::List { .. }]) => "details",
                Block::Code(t) if t.text.as_ref() == "  keep   spaces\nno tags" => "pre",
                Block::Rule => "rule",
                Block::Para { .. } => "para",
                _ => "other",
            });
        }
        assert_eq!(kinds, ["center-images", "center-images", "table", "details", "pre", "para", "para", "rule", "para"], "{doc:#?}");
        // The width attribute across a line break, and the link around a badge.
        let Block::Align { blocks, .. } = &doc.blocks[0] else { unreachable!() };
        let Block::Para { segs, .. } = &blocks[0] else { unreachable!() };
        let Seg::Images(images) = &segs[0] else { unreachable!() };
        assert_eq!((images[0].width, images[0].alt.as_str()), (Some(120.0), "logo"));
        let Block::Align { blocks, .. } = &doc.blocks[1] else { unreachable!() };
        let Block::Para { segs, .. } = &blocks[0] else { unreachable!() };
        let Seg::Images(images) = &segs[0] else { unreachable!() };
        assert_eq!(images.iter().map(|i| i.link.clone()).collect::<Vec<_>>(), [Some("https://x.test".into()), None]);
        let Block::Para { segs, .. } = doc.blocks.last().unwrap() else { unreachable!() };
        let Seg::Text(text) = &segs[0] else { unreachable!() };
        assert_eq!(text.text.as_ref(), "x\ny & z");
    }

    #[test]
    fn quoted_values_hide_names() {
        let attrs = r#" title=" href=https://evil" href="https://good" alt='a "q" b' open"#;
        assert_eq!(html_attr(attrs, "href").as_deref(), Some("https://good"));
        assert_eq!(html_attr(attrs, "title").as_deref(), Some(" href=https://evil"));
        assert_eq!(html_attr(attrs, "alt").as_deref(), Some(r#"a "q" b"#));
        assert!(has_attr(attrs, "open"));
        assert!(!has_attr(r#" data-open="1" title="open""#, "open"));
        assert_eq!(html_attr(r#" src=x.png width=40>"#, "width").as_deref(), Some("40"));
    }

    #[test]
    fn only_safe_hrefs_are_links() {
        for ok in ["https://x.test/a", "HTTP://x.test", "mailto:a@b.c", "docs/a.md", "../up", "#top", "?q=1", " https://x.test "] {
            assert!(safe_href(ok).is_some(), "{ok}");
        }
        for bad in [
            "javascript:alert(1)",
            " JaVaScRiPt:alert(1)",
            "java\tscript:alert(1)",
            "java\nscript:x",
            "\u{1}javascript:x",
            "data:text/html,<b>x</b>",
            "file:///etc/passwd",
            "vbscript:msgbox",
            "myapp://open",
            "app://x",
        ] {
            assert_eq!(safe_href(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn tag_scan_resumes_with_its_quote_state() {
        let s = r#"<a title="x>y" href=z>"#;
        assert_eq!(tag_scan(&s[..12], 1, None), Err(Some('"')));
        assert_eq!(tag_scan(s, 12, Some('"')), Ok(s.len() - 1));
    }

    #[test]
    fn image_ids_are_made_up() {
        let id = image_id(42, 3);
        assert!(is_image_id(id));
        assert!(!is_image_id(42));
        assert_ne!(image_id(42, 3), image_id(43, 3));
    }
}
