//! Places a box can have on the page, for tests that expect the same of it in each. GPUI
//! prepaints a raised box (fixed, or with a `z-index`) after the page, and one inside another
//! after that.

const RAISED: &str = r#"{"style":{"position":"absolute","zIndex":20,"top":30,"left":20,"width":400,"height":400}}"#;
const FIXED: &str = r#"{"style":{"position":"fixed","top":40,"left":30,"width":400,"height":400}}"#;
const SCROLLS: &str = r#"{"style":{"width":300,"height":300,"overflowY":"auto"}}"#;
const PLAIN: &str = "{}";
/// Its children are list items, each a cached piece.
const LIST: &str = "list";

/// The boxes around it, outermost first.
const PLACES: [(&str, &[&str]); 11] = [
    ("in the page", &[]),
    ("in a list", &[LIST]),
    ("raised", &[RAISED]),
    ("fixed", &[FIXED]),
    ("raised in raised", &[RAISED, RAISED]),
    ("raised in fixed", &[FIXED, RAISED]),
    ("raised in a scroll box", &[SCROLLS, RAISED]),
    ("raised in a scroll box in fixed", &[FIXED, SCROLLS, RAISED]),
    ("raised in a list", &[LIST, RAISED]),
    ("in a list in fixed", &[FIXED, LIST]),
    ("deep in raised", &[RAISED, PLAIN, PLAIN]),
];

/// The outermost box around the subject (none in the page).
#[allow(dead_code)]
pub const OUTER: u64 = 900;

/// Each place's name and the ops that put node `id` there (nodes from 900 on are the place's).
pub fn places(id: u64) -> impl Iterator<Item = (&'static str, String)> {
    PLACES.into_iter().map(move |(name, around)| {
        let (mut ops, mut inner) = (Vec::new(), id);
        for (i, props) in around.iter().enumerate().rev() {
            let outer = OUTER + i as u64;
            if *props == LIST {
                let (item, others) = (920 + i as u64, 1000 + 100 * i as u64);
                ops.push(format!(r#"["c",{outer},"div",{{}}],["c",{item},"div",{{}}],["a",{item},{inner}],["a",{outer},{item}]"#));
                ops.extend((others..others + 24).map(|n| format!(r#"["c",{n},"div",{{}}],["a",{outer},{n}]"#)));
            } else {
                ops.push(format!(r#"["c",{outer},"div",{props}],["a",{outer},{inner}]"#));
            }
            inner = outer;
        }
        ops.push(format!(r#"["a",0,{inner}]"#));
        (name, ops.join(","))
    })
}
