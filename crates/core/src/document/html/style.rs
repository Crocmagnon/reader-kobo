use super::css::{AttributeOperator, Combinator, PseudoClass};
use super::css::{CssParser, Declaration, Rule, Selector, SimpleSelector};
use super::dom::NodeRef;
use rustc_hash::FxHashMap;

pub type PropertyMap = FxHashMap<String, String>;

#[derive(Debug, Clone)]
pub struct StyleSheet {
    pub rules: Vec<Rule>,
    /// Set when the book's CSS is ignored: where its rules start, after the reader's own.
    filtered_from: Option<usize>,
}

impl StyleSheet {
    pub fn new() -> Self {
        StyleSheet {
            rules: Vec::new(),
            filtered_from: None,
        }
    }

    /// Adds the book's rules. When its CSS is ignored, only its emphasis and what it hides
    /// are kept, here and in `style` attributes.
    pub fn append_book(&mut self, mut book: StyleSheet, ignored: bool) {
        if ignored {
            self.filtered_from = Some(self.rules.len());
            book.rules.retain(|rule| !rule.selector.first_letter);
            for rule in &mut book.rules {
                rule.declarations = keep_emphasis(std::mem::take(&mut rule.declarations));
            }
            // Matching them against every node costs a fifth of the layout time.
            book.rules.retain(|rule| !rule.declarations.is_empty());
        }
        self.append(&mut book, true);
    }

    pub fn ignores_book_css(&self) -> bool {
        self.filtered_from.is_some()
    }

    pub fn append(&mut self, other: &mut Self, sort: bool) {
        if sort {
            other.sort();
        }
        self.rules.append(&mut other.rules);
    }

    pub fn sort(&mut self) {
        self.rules
            .sort_by_cached_key(|rule| rule.selector.specificity());
    }
}

pub fn specified_values(node: NodeRef, stylesheet: &StyleSheet) -> PropertyMap {
    specified_values_for(node, stylesheet, false)
}

pub fn first_letter_values(node: NodeRef, stylesheet: &StyleSheet) -> PropertyMap {
    specified_values_for(node, stylesheet, true)
}

fn specified_values_for(node: NodeRef, stylesheet: &StyleSheet, first_letter: bool) -> PropertyMap {
    let mut style_attribute = node
        .attribute("style")
        .filter(|_| !first_letter)
        .map(|text| CssParser::new(text).parse_declarations())
        .unwrap_or_default();

    if stylesheet.ignores_book_css() {
        // Without the size its attribute gives, an image is drawn at its natural one.
        let sizes: Vec<_> = if is_image(node) {
            style_attribute
                .iter()
                .filter(|d| {
                    matches!(
                        d.name.as_str(),
                        "width" | "height" | "min-width" | "max-width" | "max-height"
                    )
                })
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        style_attribute = keep_emphasis(style_attribute);
        style_attribute.extend(sizes);
    }

    let mut props = cascade(node, &stylesheet.rules, &style_attribute, first_letter);

    if let Some(end) = stylesheet.filtered_from {
        let take_back = |props: &mut PropertyMap, name: &str| {
            match cascade(node, &stylesheet.rules[..end], &[], first_letter).remove(name) {
                Some(value) => props.insert(name.into(), value),
                None => props.remove(name),
            };
        };

        // The book takes back its own hiding: what the reader's sheets say applies again.
        for name in ["display", "visibility"] {
            if props.get(name).map(String::as_str) == Some(REVERT) {
                take_back(&mut props, name);
            }
        }

        // It raises and lowers text on a line only, not a block, a cell or an image.
        if props.contains_key("vertical-align")
            && (node.is_block()
                || is_image(node)
                || props.get("display").map(String::as_str) == Some("block"))
        {
            take_back(&mut props, "vertical-align");
        }
    }

    props
}

pub fn is_image(node: NodeRef) -> bool {
    matches!(node.tag_name(), Some("img" | "svg" | "image"))
}

const REVERT: &str = "revert";

/// The rule shared with reader-xteink for a book whose CSS is ignored (issue #243).
fn keep_emphasis(declarations: Vec<Declaration>) -> Vec<Declaration> {
    declarations
        .into_iter()
        .filter_map(|mut declaration| {
            let value = declaration.value.to_ascii_lowercase();
            declaration.value = match declaration.name.as_str() {
                "font-style" | "font-weight" | "text-decoration" | "text-decoration-line" => value,
                "display" | "visibility" => match value.as_str() {
                    "none" | "hidden" => value,
                    _ => REVERT.into(),
                },
                "font-variant" | "font-variant-caps" => {
                    declaration.name = "font-variant-caps".into();
                    let has = |name| value.split_whitespace().any(|token| token == name);
                    if has("all-small-caps") {
                        "all-small-caps".into()
                    } else if has("small-caps") {
                        "small-caps".into()
                    } else if value == "normal" || value == "none" {
                        "normal".into()
                    } else {
                        return None;
                    }
                }
                "vertical-align" => script(&value)?.into(),
                _ => return None,
            };
            Some(declaration)
        })
        .collect()
}

/// Superscript or subscript: the keyword, or the sign of a length or a percentage.
fn script(value: &str) -> Option<&'static str> {
    match value {
        "super" => Some("super"),
        "sub" => Some("sub"),
        _ => {
            let number = value
                .trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == '%')
                .parse::<f32>()
                .ok()?;
            if number > 0.0 {
                Some("super")
            } else if number < 0.0 {
                Some("sub")
            } else {
                None
            }
        }
    }
}

fn cascade(
    node: NodeRef,
    rules: &[Rule],
    style_attribute: &[Declaration],
    first_letter: bool,
) -> PropertyMap {
    let mut props = FxHashMap::default();
    let mut important = Vec::new();

    for rule in rules
        .iter()
        .filter(|rule| rule.selector.first_letter == first_letter && rule.selector.matches(node))
    {
        for declaration in &rule.declarations {
            if declaration.important {
                important.push([&declaration.name, &declaration.value]);
            } else {
                expand_and_insert(&declaration.name, &declaration.value, &mut props);
            }
        }
    }

    for declaration in style_attribute {
        expand_and_insert(&declaration.name, &declaration.value, &mut props);
    }

    for [name, value] in important {
        expand_and_insert(name, value, &mut props);
    }

    props
}

impl Selector {
    fn matches(&self, node: NodeRef) -> bool {
        let index = self.simple_selectors.len().saturating_sub(1);
        self.matches_rec(node, index)
    }

    fn matches_rec(&self, node: NodeRef, index: usize) -> bool {
        let comb = self.combinators[index];
        let selec = &self.simple_selectors[index];

        if !selec.matches(node) {
            return false;
        }

        match comb {
            Combinator::Child => {
                if let Some(parent) = node.parent_element() {
                    if self.matches_rec(parent, index - 1) {
                        return true;
                    }
                }
                false
            }
            Combinator::Descendant => {
                for anc in node.ancestor_elements() {
                    if self.matches_rec(anc, index - 1) {
                        return true;
                    }
                }
                false
            }
            Combinator::NextSibling => {
                if let Some(nsib) = node.previous_sibling_element() {
                    if self.matches_rec(nsib, index - 1) {
                        return true;
                    }
                }
                false
            }
            Combinator::SubsequentSibling => {
                for sib in node.previous_sibling_elements() {
                    if self.matches_rec(sib, index - 1) {
                        return true;
                    }
                }
                false
            }
            Combinator::None => true,
        }
    }
}

impl SimpleSelector {
    fn matches(&self, node: NodeRef) -> bool {
        if self
            .tag_name
            .iter()
            .any(|name| node.tag_name() != Some(name))
        {
            return false;
        }

        if self
            .classes
            .iter()
            .any(|class| node.classes().all(|c| c != class))
        {
            return false;
        }

        if self.id.iter().any(|id| node.id() != Some(id)) {
            return false;
        }

        if self.attributes.iter().any(|attr| {
            node.attribute(&attr.name)
                .map(|value| attr.operator.matches(value))
                != Some(true)
        }) {
            return false;
        }

        if self.pseudo_classes.iter().any(|pc| !pc.matches(node)) {
            return false;
        }

        true
    }
}

impl AttributeOperator {
    fn matches(&self, value: &str) -> bool {
        match self {
            AttributeOperator::Exists => true,
            AttributeOperator::Matches(v) => v == value,
            AttributeOperator::Contains(v) => value.split_whitespace().any(|value| value == v),
            AttributeOperator::StartsWith(v) => {
                v == value || (value.starts_with(v) && value[v.len()..].starts_with('-'))
            }
        }
    }
}

impl PseudoClass {
    fn matches(&self, node: NodeRef) -> bool {
        match self {
            PseudoClass::FirstChild => node.previous_sibling_element().is_none(),
            PseudoClass::LastChild => node.next_sibling_element().is_none(),
        }
    }
}

fn border_values(value: &str) -> Vec<&str> {
    let mut depth = 0;
    value
        .split(|c: char| {
            if c == '(' {
                depth += 1;
            }
            if c == ')' {
                depth -= 1;
            }
            c.is_whitespace() && depth == 0
        })
        .filter(|s| !s.is_empty())
        .collect()
}

fn expand_and_insert(name: &str, value: &str, props: &mut PropertyMap) {
    match name {
        "margin" | "padding" => {
            let values = value.split_whitespace().collect::<Vec<&str>>();
            match values.len() {
                1 => {
                    props.insert(format!("{}-top", name), value.to_string());
                    props.insert(format!("{}-right", name), value.to_string());
                    props.insert(format!("{}-bottom", name), value.to_string());
                    props.insert(format!("{}-left", name), value.to_string());
                }
                2 => {
                    let vertical = values[0];
                    let horizontal = values[1];
                    props.insert(format!("{}-top", name), vertical.to_string());
                    props.insert(format!("{}-right", name), horizontal.to_string());
                    props.insert(format!("{}-bottom", name), vertical.to_string());
                    props.insert(format!("{}-left", name), horizontal.to_string());
                }
                3 => {
                    let top = values[0];
                    let horizontal = values[1];
                    let bottom = values[2];
                    props.insert(format!("{}-top", name), top.to_string());
                    props.insert(format!("{}-right", name), horizontal.to_string());
                    props.insert(format!("{}-bottom", name), bottom.to_string());
                    props.insert(format!("{}-left", name), horizontal.to_string());
                }
                4 => {
                    let top = values[0];
                    let right = values[1];
                    let bottom = values[2];
                    let left = values[3];
                    props.insert(format!("{}-top", name), top.to_string());
                    props.insert(format!("{}-right", name), right.to_string());
                    props.insert(format!("{}-bottom", name), bottom.to_string());
                    props.insert(format!("{}-left", name), left.to_string());
                }
                _ => (),
            }
        }
        // The shorthand resets the line when it names none; colour and style are not drawn.
        "text-decoration" | "text-decoration-line" => {
            let lines: Vec<_> = value
                .split_whitespace()
                .map(str::to_ascii_lowercase)
                .filter(|token| token == "underline" || token == "line-through")
                .collect();
            props.insert("text-decoration-line".into(), lines.join(" "));
        }
        "background" => {
            // Color-only backgrounds; images and positioning are not rendered.
            props.insert("background-color".into(), value.into());
        }
        "border-width" | "border-style" | "border-color" => {
            let values = border_values(value);
            if (1..=4).contains(&values.len()) {
                let indices = match values.len() {
                    1 => [0, 0, 0, 0],
                    2 => [0, 1, 0, 1],
                    3 => [0, 1, 2, 1],
                    _ => [0, 1, 2, 3],
                };
                for (side, index) in ["top", "right", "bottom", "left"]
                    .iter()
                    .zip(indices.iter())
                {
                    props.insert(
                        format!("border-{}-{}", side, &name[7..]),
                        values[*index].into(),
                    );
                }
            }
        }
        "border" | "border-top" | "border-right" | "border-bottom" | "border-left" => {
            let mut width = "medium";
            let mut style = "none";
            let mut color = "currentColor";
            // Keep functional colors (including spaces) together.
            for token in border_values(value) {
                match token {
                    "none" | "hidden" | "solid" | "dotted" | "dashed" | "double" | "groove"
                    | "ridge" | "inset" | "outset" => style = token,
                    "thin" | "medium" | "thick" => width = token,
                    _ if token.starts_with(|c: char| c.is_ascii_digit() || c == '.') => {
                        width = token
                    }
                    _ => color = token,
                }
            }
            for side in ["top", "right", "bottom", "left"] {
                if name == "border" || name == format!("border-{}", side) {
                    for (property, value) in [("width", width), ("style", style), ("color", color)]
                    {
                        props.insert(format!("border-{}-{}", side, property), value.into());
                    }
                }
            }
        }
        _ => {
            props.insert(name.to_string(), value.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::css::CssParser;
    use super::super::xml::XmlParser;
    use super::specified_values;

    #[test]
    fn border_shorthands_follow_declaration_order_and_reset_omitted_parts() {
        let xml = XmlParser::new("<p style='border: 4px dotted red; border-width:1px 2px 3px 4px; border-left:solid; background:red; background-color:blue'/>").parse();
        let props = specified_values(
            xml.root().first_child().unwrap(),
            &CssParser::new("").parse(),
        );
        assert_eq!(props["border-top-width"], "1px");
        assert_eq!(props["border-right-width"], "2px");
        assert_eq!(props["border-bottom-width"], "3px");
        assert_eq!(props["border-left-width"], "medium");
        assert_eq!(props["border-left-color"], "currentColor");
        assert_eq!(props["border-left-style"], "solid");
        assert_eq!(props["background-color"], "blue");
    }

    #[test]
    fn simple_style() {
        let xml1 = XmlParser::new("<a class='c x y' style='c: 7'/>").parse();
        let xml2 = XmlParser::new("<a id='e' class='x y'/>").parse();
        let mut css = CssParser::new(
            "a { b: 23 }\
                                      .c.x.y { b: 6; c: 3 }\
                                      #e { b: 5 }\
                                      .y { b: 2 }",
        )
        .parse();
        css.sort();
        let n1 = xml1.root().first_child().unwrap();
        let n2 = xml2.root().first_child().unwrap();
        assert_eq!(
            specified_values(n1, &css),
            [
                ("b".to_string(), "6".to_string()),
                ("c".to_string(), "7".to_string())
            ]
            .iter()
            .cloned()
            .collect()
        );
        assert_eq!(
            specified_values(n2, &css),
            [("b".to_string(), "5".to_string())]
                .iter()
                .cloned()
                .collect()
        );
    }

    #[test]
    fn stylesheet_cut_inside_a_selector_is_ignored_from_there() {
        let xml = XmlParser::new("<div><p/></div>").parse();
        let p = xml.root().first_child().unwrap().first_child().unwrap();
        for cut in ["p", "div p", "h1, ", "h1,\n  /* trunc", "p::first-letter"] {
            let css = CssParser::new(&format!("p {{ color: red }} {cut}")).parse();
            assert_eq!(specified_values(p, &css)["color"], "red", "{cut:?}");
            super::first_letter_values(p, &css);
        }
    }
}
