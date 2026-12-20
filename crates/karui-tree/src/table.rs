//! The Tailwind style table: candidate class -> (variant, order, decl), and per-string resolution.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde::Deserialize;

use crate::{Decl, TreeError};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Variant {
    Base,
    Hover,
    GroupHover,
    Focus,
    FocusVisible,
    Active,
    Disabled,
    DisabledHover,
    Placeholder,
}

#[derive(Debug, Deserialize)]
struct Entry {
    variant: Variant,
    order: u32,
    decl: Decl,
    #[serde(default)]
    group: bool,
}

#[derive(Debug, Deserialize)]
struct TableJson {
    classes: HashMap<String, Entry>,
    #[serde(default)]
    root: Decl,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ResolvedStyle {
    pub base: Decl,
    pub hover: Option<Decl>,
    pub group_hover: Option<Decl>,
    pub focus: Option<Decl>,
    pub focus_visible: Option<Decl>,
    pub active: Option<Decl>,
    pub disabled: Option<Decl>,
    pub disabled_hover: Option<Decl>,
    pub placeholder: Option<Decl>,
    pub is_group: bool,
}

impl ResolvedStyle {
    fn slot(&mut self, v: Variant) -> &mut Decl {
        let opt = match v {
            Variant::Base => return &mut self.base,
            Variant::Hover => &mut self.hover,
            Variant::GroupHover => &mut self.group_hover,
            Variant::Focus => &mut self.focus,
            Variant::FocusVisible => &mut self.focus_visible,
            Variant::Active => &mut self.active,
            Variant::Disabled => &mut self.disabled,
            Variant::DisabledHover => &mut self.disabled_hover,
            Variant::Placeholder => &mut self.placeholder,
        };
        opt.get_or_insert_with(Decl::default)
    }
}

#[derive(Debug)]
pub struct StyleTable {
    classes: HashMap<String, Entry>,
    root: Decl,
    cache: HashMap<String, Arc<ResolvedStyle>>,
    seen_unknown: HashSet<String>,
    new_unknown: Vec<String>,
}

impl StyleTable {
    pub fn from_json(json: &str) -> Result<StyleTable, TreeError> {
        let t: TableJson = serde_json::from_str(json).map_err(|e| TreeError::Table(e.to_string()))?;
        Ok(StyleTable {
            classes: t.classes,
            root: t.root,
            cache: HashMap::new(),
            seen_unknown: HashSet::new(),
            new_unknown: Vec::new(),
        })
    }

    /// Resolves a whole className string, cached per string. Within each variant, decls merge in
    /// ascending `order` (Tailwind's CSS order), not className order. Unknown classes are skipped.
    pub fn resolve(&mut self, class_name: &str) -> Arc<ResolvedStyle> {
        if let Some(hit) = self.cache.get(class_name) {
            return hit.clone();
        }
        let mut found: Vec<&Entry> = Vec::new();
        for class in class_name.split_whitespace() {
            match self.classes.get(class) {
                Some(e) => found.push(e),
                None => {
                    if self.seen_unknown.insert(class.to_owned()) {
                        self.new_unknown.push(class.to_owned());
                    }
                }
            }
        }
        found.sort_by_key(|e| e.order); // stable: ties keep className order
        let mut out = ResolvedStyle::default();
        for e in found {
            out.slot(e.variant).merge_from(&e.decl);
            out.is_group |= e.group;
        }
        let out = Arc::new(out);
        self.cache.insert(class_name.to_owned(), out.clone());
        out
    }

    /// Classes found unknown since the last call; each unknown class is returned once ever.
    pub fn take_unknown(&mut self) -> Vec<String> {
        std::mem::take(&mut self.new_unknown)
    }

    pub fn root(&self) -> &Decl {
        &self.root
    }
}
