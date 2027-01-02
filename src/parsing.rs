use crate::Message;
use regex::Regex;
use std::sync::LazyLock;
use crate::api::MentionEntry;
use crate::message_kind::MessageKind;
use crate::components::cached_image::c_cached_gif;
use crate::components::inline_image::c_inline_image;
use crate::{style, utils};
use crate::widgets::circle::circle;
use crate::widgets::selectable_rich_text::selectable_rich_text;
use crate::widgets::selectable_text;
use crate::widgets::selectable_text::selectable_text;
use iced::Alignment;
use ::linkify::{LinkFinder, LinkKind};
use iced::border;
use iced::mouse;
use iced::padding;
use crate::widgets::click_area::click_area;
use iced::widget::space;
use iced::widget::span;
use iced::widget::{Row, column, container, hover, row, text};
use iced::Length;
use iced::{Element, Font, font};
use markdown_it::parser::block::{BlockRule, BlockState};
use markdown_it::parser::inline::InlineRule;
use markdown_it::parser::inline::InlineState;
use markdown_it::plugins::extra::linkify;
use markdown_it::plugins::extra::strikethrough;
use markdown_it::plugins::extra::tables;
use markdown_it::{MarkdownIt, Node, NodeValue, Renderer, plugins};
use scraper::{Html, Selector};
use std::collections::HashMap;
use xxhash_rust::xxh3::xxh3_64;

#[derive(Debug)]
pub struct BlockQuote(String);

impl NodeValue for BlockQuote {
    fn render(&self, _node: &Node, fmt: &mut dyn Renderer) {
        fmt.open("blockquote", &(vec![]));
        fmt.text(&self.0);
        fmt.close("blockquote");
    }
}

#[derive(Debug)]
pub struct BlockReply(String, String, Option<String>); // Content, Name, Id

impl NodeValue for BlockReply {
    fn render(&self, node: &Node, fmt: &mut dyn Renderer) {
        let id = self.2.clone().unwrap_or("0".to_string());

        let mut attrs_blockquote = node.attrs.clone();
        attrs_blockquote.push(("itemtype", "http://schema.skype.com/Reply".into()));
        attrs_blockquote.push(("itemid", id.clone().into()));

        let mut attrs_strong = node.attrs.clone();
        attrs_strong.push(("itemprop", "mri".into()));
        attrs_strong.push(("itemid", id.clone().into()));

        let mut attrs_span = node.attrs.clone();
        attrs_span.push(("itemprop", "time".into()));
        attrs_span.push(("itemid", id.clone().into()));

        let mut attrs_p = node.attrs.clone();
        attrs_p.push(("itemprop", "preview".into()));

        fmt.open("blockquote", &attrs_blockquote);
        fmt.open("strong", &attrs_strong);
        fmt.text(&self.1);
        fmt.close("strong");
        fmt.open("span", &attrs_span);
        fmt.close("span");
        fmt.open("p", &attrs_p);
        fmt.text(&self.0);
        fmt.close("p");

        fmt.close("blockquote");
    }
}

struct BlockQuoteScanner;

impl BlockRule for BlockQuoteScanner {
    fn run(state: &mut BlockState) -> Option<(Node, usize)> {
        let line = state.get_line(state.line).trim();
        if !line.starts_with(r#">"#) {
            return None;
        }

        let content = &line[1..line.len()];

        let cleaned = content.trim_start();

        if cleaned.starts_with('[') {
            if let Some(end) = cleaned.find(']') {
                let reply_name = cleaned[1..end].trim().to_string();
                let other_part = &cleaned[end + 1..cleaned.len()].trim();

                if other_part.starts_with('[') {
                    if let Some(end) = other_part.find(']') {
                        let reply_id = other_part[1..end].trim().to_string();
                        let other_part = &other_part[end + 1..other_part.len()].trim();
                        Some((
                            Node::new(BlockReply(
                                other_part.to_string(),
                                reply_name,
                                Some(reply_id),
                            )),
                            1,
                        ))
                    } else {
                        Some((
                            Node::new(BlockReply(other_part.to_string(), reply_name, None)),
                            1,
                        ))
                    }
                } else {
                    Some((
                        Node::new(BlockReply(other_part.to_string(), reply_name, None)),
                        1,
                    ))
                }
            } else {
                Some((Node::new(BlockQuote(cleaned.to_string())), 1))
            }
        } else {
            Some((Node::new(BlockQuote(cleaned.to_string())), 1))
        }
    }
}

#[derive(Debug)]
// This is a structure that represents your custom Node in AST.
pub struct NewlineParser;

// This defines how your custom node should be rendered.
impl NodeValue for NewlineParser {
    fn render(&self, _node: &Node, fmt: &mut dyn Renderer) {
        fmt.self_close("br", &(vec![] as Vec<(&str, String)>));
    }
}

// This is an extension for the inline subparser.
struct InlineNewlineScanner;

impl InlineRule for InlineNewlineScanner {
    const MARKER: char = '\n';

    fn run(state: &mut InlineState) -> Option<(Node, usize)> {
        let input = &state.src[state.pos..state.pos_max];

        if !input.starts_with("\n") {
            return None;
        }

        Some((Node::new(NewlineParser), 1))
    }
}

// Stands in for an empty line while markdown runs, since raw HTML is escaped
const BLANK_LINE: &str = "\u{E000}";

pub fn parse_message_markdown(text: String) -> String {
    let mut processed = String::new();
    let mut in_code_block = false;
    let mut in_list_block = false;

    // Preparse

    let lines: Vec<&str> = text.lines().collect();
    for (index, &line) in lines.iter().enumerate() {
        if line.is_empty() && !in_code_block {
            // The leading newline keeps it its own paragraph instead of joining the line above
            processed.push_str(&format!("\n{BLANK_LINE}\n\n"));
        } else if line.starts_with("- ") && line != "- " {
            processed.push_str(&format!("{}\n", line));
            in_list_block = true;
        } else if let Some(rest) = line.strip_prefix("```").filter(|_| !in_code_block) {
            let rest = rest.trim();
            if let Some(code) = rest.strip_suffix("```").map(str::trim).filter(|code| !code.is_empty()) {
                // ```code``` on one line
                processed.push_str(&format!("```\n{code}\n```\n"));
            } else if lines[index + 1..].iter().all(|line| line.trim_matches(['`', ' ']).is_empty()) && rest.trim_matches('`').is_empty() {
                // Nothing in it: an empty box says less than what was typed
                processed.push_str(&format!("\n{}\n\n", line.replace('`', "\\`")));
            } else {
                processed.push_str("```\n");
                // One word there names the language, unless there's no code after it
                if rest.contains(' ') || index + 1 == lines.len() {
                    processed.push_str(&format!("{rest}\n"));
                }
                in_code_block = true;
            }
        } else if let Some(code) = line.trim_end().strip_suffix("```").filter(|_| in_code_block) {
            if !code.trim().is_empty() {
                processed.push_str(&format!("{code}\n"));
            }
            processed.push_str("```\n");
            in_code_block = false;
        } else {
            if in_list_block {
                processed.push_str(&format!("\n{}\n", line));
                in_list_block = false;
            } else {
                processed.push_str(&format!("{}\n", line));
            }
        }
    }

    // Parse

    let mut md = MarkdownIt::new();
    md.block.add_rule::<BlockQuoteScanner>();
    md.inline.add_rule::<InlineNewlineScanner>();
    plugins::cmark::add(&mut md);
    linkify::add(&mut md);
    strikethrough::add(&mut md);
    tables::add(&mut md);

    let html = md.parse(&processed).render();

    html.replace(&format!("<p>{BLANK_LINE}</p>"), "<p>&nbsp;</p>")
        .replace(BLANK_LINE, "&nbsp;")
        // The underline button inserts <u></u>, which markdown has no syntax for
        .replace("&lt;u&gt;", "<u>")
        .replace("&lt;/u&gt;", "</u>")
}

// Lays content out the way a browser does: inline items (words, emoji, links, images) wrap
// along a line, while block children and <br> start a new one
struct Flow<T> {
    blocks: Vec<Block<T>>,
    line: Vec<T>,
}

#[derive(Debug, PartialEq)]
enum Block<T> {
    Line(Vec<T>),
    // A <br> on a line that has nothing on it yet
    Blank,
    Block(T),
}

impl<T> Flow<T> {
    fn new() -> Self {
        Flow { blocks: Vec::new(), line: Vec::new() }
    }

    fn inline(&mut self, item: T) {
        self.line.push(item);
    }

    fn block(&mut self, item: T) {
        self.end_line();
        self.blocks.push(Block::Block(item));
    }

    fn line_break(&mut self) {
        if self.line.is_empty() {
            self.blocks.push(Block::Blank);
        } else {
            self.end_line();
        }
    }

    fn at_line_start(&self) -> bool {
        self.line.is_empty()
    }

    fn end_line(&mut self) {
        if !self.line.is_empty() {
            self.blocks.push(Block::Line(std::mem::take(&mut self.line)));
        }
    }

    fn into_blocks(mut self) -> Vec<Block<T>> {
        self.end_line();
        self.blocks
    }
}

// Tags that stack vertically; anything else flows inline
fn is_block(tag: &str) -> bool {
    matches!(
        tag,
        "body" | "div" | "p" | "li" | "pre" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            | "table" | "thead" | "tbody" | "tfoot" | "tr" | "section" | "article"
            | "header" | "footer" | "figure" | "figcaption"
    )
}

// Browsers fold runs of spaces and newlines into one space, and drop it at the start of a line
fn collapse_whitespace(text: &str, at_line_start: bool) -> String {
    let mut collapsed = String::with_capacity(text.len());
    let mut in_space = at_line_start;
    for c in text.chars() {
        if c.is_ascii_whitespace() {
            if !in_space {
                collapsed.push(' ');
            }
            in_space = true;
        } else {
            collapsed.push(c);
            in_space = false;
        }
    }
    collapsed
}

fn transform_html<'a>(
    theme: &'a style::Theme,
    element: scraper::ElementRef<'a>,
    cascading_properties: HashMap<&'a str, String>,
) -> Element<'static, Message> {
    let mut flow = Flow::new();
    walk_html(theme, element, cascading_properties, &mut flow);

    column(flow.into_blocks().into_iter().map(|block| match block {
        Block::Line(items) => Row::with_children(items).wrap().into(),
        Block::Blank => text("\u{a0}").font(style::FONT).into(),
        Block::Block(element) => element,
    }))
    .into()
}

// What a message quotes, behind a line on its left
fn quoted(theme: &style::Theme, content: impl Into<Element<'static, Message>>) -> Element<'static, Message> {
    let color = theme.colors.line;
    row![
        container(space().width(3).height(Length::Fill)).style(move |_| container::Style {
            background: Some(color.into()),
            border: border::rounded(2),
            ..Default::default()
        }),
        content.into(),
    ]
    .spacing(11)
    .height(Length::Shrink)
    .into()
}

// The text cut before and after each http(s) address in it, with where that one leads. Not bare
// names like google.es, since file names such as draft.rs end in real country domains too.
fn split_links(text: &str) -> Vec<(&str, Option<String>)> {
    if !text.contains("://") {
        return vec![(text, None)];
    }
    let mut finder = LinkFinder::new();
    finder.kinds(&[LinkKind::Url]);
    let mut pieces = Vec::new();
    let mut done = 0;
    for link in finder.links(text) {
        let is_web = url::Url::parse(link.as_str()).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(|host| host.contains('.'))
        });
        if !is_web {
            continue;
        }
        if done < link.start() {
            pieces.push((&text[done..link.start()], None));
        }
        pieces.push((link.as_str(), Some(link.as_str().to_string())));
        done = link.end();
    }
    if done < text.len() {
        pieces.push((&text[done..], None));
    }
    pieces
}

pub fn has_link(text: &str) -> bool {
    split_links(text).iter().any(|(_, link)| link.is_some())
}

// Plain text as the message html that shows the same
pub fn text_to_html(text: &str) -> String {
    let escaped = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    escaped.replace("\r\n", "\n").replace('\n', "<br>")
}

// Adds the element's children to the flow it sits in
fn walk_html<'a>(
    theme: &'a style::Theme,
    element: scraper::ElementRef<'a>,
    mut cascading_properties: HashMap<&'a str, String>,
    flow: &mut Flow<Element<'static, Message>>,
) {
    let selection_color = theme.colors.text_selection;

    let element_tagname = element.value().name();

    if matches!(element_tagname, "strong" | "u" | "s" | "i" | "em") {
        cascading_properties.insert(element_tagname, element_tagname.to_string());
    } else if element_tagname == "span" {
        if let Some(attr) = element.attr("itemtype") {
            if attr == "http://schema.skype.com/Mention" {
                cascading_properties.insert("span", attr.to_string());
                // A person's mention opens the chat with them
                let person = element.attr("itemid").and_then(|itemid| {
                    cascading_properties.get("mentions")?.split(';').find_map(|entry| {
                        let (id, user) = entry.split_once('=')?;
                        (id == itemid).then(|| user.to_string())
                    })
                });
                if let Some(person) = person {
                    cascading_properties.insert("mention", person);
                }
            }
        }
    } else if element_tagname == "a" {
        if let Some(attr) = element.attr("href") {
            cascading_properties.insert("a", attr.to_string());
        }
    }

    for child in element.children() {
        if let Some(child_element) = scraper::ElementRef::wrap(child) {
            let element_name = child_element.value().name();
            if child.has_children()
                && element_name != "blockquote"
                && element_name != "code"
                && element_name != "ul"
                && element_name != "ol"
            {
                let cascading_properties = cascading_properties.clone();
                if is_block(element_name) {
                    flow.block(transform_html(theme, child_element, cascading_properties));
                } else if matches!(element_name, "td" | "th") {
                    // Cells sit side by side, each wrapping its own text
                    flow.inline(transform_html(theme, child_element, cascading_properties));
                } else {
                    walk_html(theme, child_element, cascading_properties, flow);
                }
            }
            // Special cases
            else if element_name == "br" {
                flow.line_break();
            } else if element_name == "img" {
                if let Some(itemtype) = child_element.attr("itemtype") {
                    if itemtype == "http://schema.skype.com/Emoji" {
                        if let Some(alt) = child_element.attr("alt") {
                            flow.inline(
                                selectable_rich_text(vec![span::<(), Font>(utils::strip_skin_tones(alt)).font(style::EMOJI_FONT)]).line_height(style::MESSAGE_LINE_HEIGHT)
                                    .style(move |_| selectable_text::Style {
                                        color: None,
                                        selection_color: selection_color,
                                    })
                                    .into(),
                            );
                        }
                    } else if itemtype == "http://schema.skype.com/AMSImage" {
                        let image_url = child_element.attr("src").unwrap_or_default();
                        let dimension = |name| child_element.attr(name).and_then(parse_dimension).unwrap_or(400.0);
                        flow.inline(c_inline_image(image_url, Some((dimension("width"), dimension("height")))));
                    } else if itemtype == "http://schema.skype.com/Giphy" {
                        if let Some(image_url) = child_element.attr("src") {
                            let identifier = xxh3_64(image_url.to_string().as_bytes()).to_string();

                            let mut image_width = 250.0;
                            let mut image_height = 250.0;

                            if let Some(width) = child_element.attr("width") {
                                if let Some(width) = parse_dimension(width) {
                                    image_width = width;
                                }
                            }

                            if let Some(height) = child_element.attr("height") {
                                if let Some(height) = parse_dimension(height) {
                                    image_height = height;
                                }
                            }
                            let team_picture = click_area(c_cached_gif(
                                identifier.clone(),
                                Message::DownloadImage(image_url.to_string(), identifier.clone()),
                                image_width,
                                image_height,
                            ))
                            .on_press(Message::ExpandImage(identifier, "gif".to_string()))
                            .interaction(mouse::Interaction::Pointer);
                            flow.inline(team_picture.into());
                        } else {
                            flow.inline(text!("Failed to load gif").into());
                        }
                    }
                }
            } else if element_name == "blockquote" {
                match quote_kind(child_element.attr("itemtype")) {
                    Quote::Reply => {
                        let mut name = "Unknown User".to_string();

                        if let Some(element) = child_element
                            .select(&Selector::parse("strong").unwrap())
                            .next()
                        {
                            name = element.text().collect::<String>();
                        }

                        if let Some(element) =
                            child_element.select(&Selector::parse("p").unwrap()).next()
                        {
                            let text = element.text().collect::<String>();

                            flow.block(
                                container(quoted(
                                    theme,
                                    column![
                                        text!("{}", name).color(theme.colors.demo_text).size(13),
                                        text!("{}", text)
                                            .color(theme.shades.quote_text)
                                            .line_height(style::MESSAGE_LINE_HEIGHT)
                                    ],
                                ))
                                .padding(padding::bottom(4))
                                .into(),
                            );
                        }
                    }
                    // A whole message (paragraphs, images, code) sits inside, so it renders in full
                    Quote::Forward => {
                        flow.block(
                            container(quoted(
                                theme,
                                column![
                                    text("Forwarded").color(theme.colors.demo_text).size(13),
                                    transform_html(
                                        theme,
                                        child_element,
                                        cascading_properties.clone()
                                    )
                                ],
                            ))
                            .padding(padding::vertical(4))
                            .into(),
                        );
                    }
                    Quote::Plain => {
                        flow.block(
                            quoted(theme, transform_html(theme, child_element, cascading_properties.clone())),
                        );
                    }
                }
            } else if element_name == "code" {
                let color = theme.colors.foreground_surface;
                // Read decoded text nodes; inner_html() would re-escape `>` as `&gt;` etc.
                let mut raw_code = String::new();
                for node in child_element.descendants() {
                    if let Some(text) = node.value().as_text() {
                        raw_code.push_str(&text.replace('\u{a0}', " "));
                    } else if node.value().as_element().is_some_and(|e| e.name() == "br") {
                        raw_code.push('\n');
                    }
                }

                let lines_count = raw_code.lines().count();
                // Teams sends a block as <pre><code>, even when it's a single line
                let is_block = lines_count > 1
                    || child_element
                        .parent()
                        .and_then(scraper::ElementRef::wrap)
                        .is_some_and(|parent| parent.value().name() == "pre");

                let lines: Vec<Element<Message>> = raw_code
                    .lines()
                    .map(|line| {
                        selectable_text(format!("{}", line.to_string()))
                            .line_height(style::MESSAGE_LINE_HEIGHT)
                            .font(Font::MONOSPACE)
                            .style(move |_| selectable_text::Style {
                                color: None,
                                selection_color: selection_color,
                            })
                            .into()
                    })
                    .collect();

                if is_block {
                    let block = container(column(lines)).width(Length::Fill).padding(10).style(move |_| {
                        container::Style {
                            background: Some(color.into()),
                            border: border::rounded(5),
                            ..Default::default()
                        }
                    });
                    // Shown while the block is hovered, copies the code as it reads
                    let button_color = theme.colors.foreground_button_nobg_selected;
                    let copy = container(
                        click_area(
                            container(style::icon(theme, "copy.svg").width(14).height(14))
                                .padding(5)
                                .style(move |_| container::Style {
                                    background: Some(button_color.into()),
                                    border: border::rounded(4),
                                    ..Default::default()
                                }),
                        )
                        .on_press(Message::CopyText(raw_code.trim_end_matches('\n').to_string()))
                        .interaction(mouse::Interaction::Pointer),
                    )
                    .align_right(Length::Fill)
                    .padding(6);
                    flow.block(
                        container(hover(block, copy)).padding(padding::vertical(6)).into(),
                    );
                } else {
                    flow.inline(
                        container(container(column(lines)).padding(3).style(move |_| {
                            container::Style {
                                background: Some(color.into()),
                                border: border::rounded(3),
                                ..Default::default()
                            }
                        }))
                        .into(),
                    );
                }
            } else if element_name == "ul" {
                let mut ul_list = column![].spacing(2);
                for li in child_element.select(&Selector::parse("li").unwrap()) {
                    ul_list = ul_list.push(
                        row![
                            space().width(1).height(1),
                            circle(3.0, theme.colors.text),
                            transform_html(theme, li, cascading_properties.clone())
                        ]
                        .spacing(10)
                        .align_y(Alignment::Center),
                    );
                }

                flow.block(ul_list.into())
            } else if element_name == "ol" {
                let mut ol_list = column![].spacing(2);
                for (i, li) in child_element
                    .select(&Selector::parse("li").unwrap())
                    .enumerate()
                {
                    ol_list = ol_list.push(
                        row![
                            space().width(10).height(1),
                            text!("{}. ", i + 1),
                            transform_html(theme, li, cascading_properties.clone())
                        ]
                        .align_y(Alignment::Center),
                    );
                }

                flow.block(ol_list.into())
            }
        } else if child.value().is_text() {
            let mut font_text = style::FONT;
            let mut color = theme.colors.text;
            let mut underline = false;
            let mut strikethrough = false;
            let mut link_href: Option<String> = None;

            if let Some(property) = cascading_properties.get("strong") {
                // check for consistency
                if property == "strong" {
                    font_text.weight = font::Weight::Bold;
                }
            }
            if let Some(property) = cascading_properties.get("u") {
                if property == "u" {
                    underline = true;
                }
            }
            if let Some(property) = cascading_properties.get("s") {
                if property == "s" {
                    strikethrough = true;
                }
            }
            if let Some(property) = cascading_properties.get("i") {
                if property == "i" {
                    font_text.style = font::Style::Italic;
                }
            }
            if let Some(property) = cascading_properties.get("em") {
                if property == "em" {
                    font_text.style = font::Style::Italic;
                }
            }
            if let Some(value) = cascading_properties.get("a") {
                link_href = Some(value.clone());
                color = theme.colors.text_link;
            }
            if let Some(property) = cascading_properties.get("span") {
                if property == "http://schema.skype.com/Mention" {
                    color = theme.colors.text_link;
                }
            }
            let mentioned = cascading_properties.get("mention").cloned();

            // Turn every word into its own rich text (not ideal but necessary to mantain correct wrapping)

            let text_content = utils::strip_skin_tones(&child.value().as_text().unwrap().text);
            let text_content = collapse_whitespace(&text_content, flow.at_line_start());

            // A link or mention stays one piece, so its underline and click cover all of it
            let pieces: Vec<&str> = if link_href.is_some() || mentioned.is_some() {
                vec![text_content.as_str()]
            } else {
                text_content.split_inclusive(" ").collect()
            };
            // An address typed without being made a link still opens
            let pieces = pieces.into_iter().flat_map(|piece| {
                if link_href.is_some() || mentioned.is_some() {
                    vec![(piece, link_href.clone())]
                } else {
                    split_links(piece)
                }
            });
            for (word, link_href) in pieces {
                let color = if link_href.is_some() { theme.colors.text_link } else { color };
                let spans = vec![if link_href.is_some() || mentioned.is_some() {
                    span::<(), Font>(word.to_string())
                        .font(font_text)
                        .color(color)
                        .link(())
                        .underline(underline)
                        .strikethrough(strikethrough)
                } else {
                    span::<(), Font>(word.to_string())
                        .font(font_text)
                        .color(color)
                        .underline(underline)
                        .strikethrough(strikethrough)
                }];

                if let Some(person) = mentioned.clone() {
                    flow.inline(
                        selectable_rich_text(spans).line_height(style::MESSAGE_LINE_HEIGHT)
                            .on_link(move |_| Message::OpenPersonChat(person.clone()))
                            .style(move |_| selectable_text::Style {
                                color: None,
                                selection_color: selection_color,
                            })
                            .into(),
                    );
                } else if let Some(href) = link_href.clone() {
                    flow.inline(
                        selectable_rich_text(spans).line_height(style::MESSAGE_LINE_HEIGHT)
                            .on_link(move |_| Message::LinkClicked(href.clone()))
                            .style(move |_| selectable_text::Style {
                                color: None,
                                selection_color: selection_color,
                            })
                            .into(),
                    );
                } else {
                    flow.inline(
                        selectable_rich_text(spans).line_height(style::MESSAGE_LINE_HEIGHT)
                            .style(move |_| selectable_text::Style {
                                color: None,
                                selection_color: selection_color,
                            })
                            .into(),
                    );
                }
            }
        }
    }

    if element_tagname == "a"
        && let Some(host) = element
            .attr("href")
            .and_then(|href| utils::hidden_link_host(href, &element.text().collect::<String>()))
    {
        flow.inline(text!(" ({})", host).color(theme.colors.demo_text).into());
    }
}

pub fn parse_message_html<'a>(
    theme: &style::Theme,
    content: String,
    mentions: &[MentionEntry],
) -> Result<Element<'a, Message>, String> {
    let content = content.trim_end().trim_end_matches("<p>&nbsp;</p>"); //Remove tailing space
    let content = join_split_mentions(content, mentions);
    let document = Html::parse_document(&content);

    // The people mentioned, as "itemid=user id;…", for the mention spans to look themselves up in.
    // A person is anyone with an 8:orgid: id, whether mentioned or a shared contact card
    // (mentionType "share-contact"); channels, teams and bots have other ids.
    let people: Vec<String> = mentions
        .iter()
        .filter_map(|mention| Some(format!("{}={}", mention.itemid, mention.mri.strip_prefix("8:orgid:")?)))
        .collect();
    let mut cascading_properties = HashMap::new();
    cascading_properties.insert("mentions", people.join(";"));

    let selector = Selector::parse("body").unwrap();
    if let Some(root_element) = document.select(&selector).next() {
        Ok(transform_html(theme, root_element, cascading_properties))
    } else {
        Err("Couldn't get body from message html".to_string())
    }
}

// Teams sends a mention as one span per word of the name, joined by &nbsp;, so a name can be
// shortened. Neighbouring pieces of the same person go back into one span, read as one name.
fn join_split_mentions(content: &str, mentions: &[MentionEntry]) -> String {
    static SPLIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"itemid="(\d+)">([^<]*)</span>((?:&nbsp;|\s)+)<span itemscope="" itemtype="http://schema\.skype\.com/Mention" itemid="(\d+)">"#,
        )
        .unwrap()
    });
    let person = |itemid: &str| {
        mentions
            .iter()
            .find(|mention| mention.itemid == itemid)
            .map(|mention| mention.mri.as_str())
    };
    let mut joined = content.to_string();
    // Each pass joins one pair per name, a three-word name takes two
    loop {
        let next = SPLIT
            .replace_all(&joined, |caps: &regex::Captures| {
                if person(&caps[1]).is_some() && person(&caps[1]) == person(&caps[4]) {
                    format!(r#"itemid="{}">{}{}"#, &caps[1], &caps[2], &caps[3])
                } else {
                    caps[0].to_string()
                }
            })
            .into_owned();
        if next == joined {
            return joined;
        }
        joined = next;
    }
}

// Message HTML comes from other users, so reject sizes that aren't usable
fn parse_dimension(value: &str) -> Option<f32> {
    value
        .parse::<f32>()
        .ok()
        .filter(|size| size.is_finite() && *size > 0.0)
}

#[derive(Debug, PartialEq)]
enum Quote {
    Reply,
    Forward,
    Plain,
}

// What a blockquote holds, by its itemtype; unknown ones still render as a plain quote
fn quote_kind(itemtype: Option<&str>) -> Quote {
    match itemtype {
        Some("http://schema.skype.com/Reply") => Quote::Reply,
        Some("http://schema.skype.com/Forward") => Quote::Forward,
        _ => Quote::Plain,
    }
}

pub fn get_html_preview(html: &str) -> String {
    let document = Html::parse_document(html);

    let preview = document
        .root_element()
        .text() // Iterator over all text nodes
        .map(|s| s.trim()) // Remove extra whitespace
        .filter(|s| !s.is_empty()) // Skip empty text
        .collect::<Vec<_>>()
        .join(" "); // Join with space
    utils::strip_skin_tones(&preview)
}

// What a message itself says, leaving out a reply or forward it quotes, for a reply's preview
pub fn message_text_without_quotes(message: &crate::api::Message) -> String {
    let Some(content) = message.content.as_deref() else {
        return String::new();
    };
    if MessageKind::of(message) != MessageKind::Html {
        return message_plain_text(message);
    }
    let document = Html::parse_document(content);
    let text: Vec<&str> = document
        .root_element()
        .descendants()
        .filter_map(|node| {
            let text = node.value().as_text()?;
            let quoted = node.ancestors().any(|ancestor| ancestor.value().as_element().is_some_and(|e| e.name() == "blockquote"));
            (!quoted).then(|| text.trim()).filter(|text| !text.is_empty())
        })
        .collect();
    utils::strip_skin_tones(&text.join(" "))
}

// What a message says as plain text, for copying and quoting
pub fn message_plain_text(message: &crate::api::Message) -> String {
    let Some(content) = message.content.as_deref() else {
        return String::new();
    };
    match MessageKind::of(message) {
        MessageKind::Html => get_html_preview(content),
        MessageKind::Card => crate::cards::parsed(content).plain_text(),
        _ => content.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Block, Flow, Quote, collapse_whitespace, parse_dimension, parse_message_markdown, quote_kind};

    #[test]
    fn fences_keep_their_code() {
        let html = |text: &str| parse_message_markdown(text.to_string());
        for text in ["```ls -la```", "```\nls -la\n```", "```sh\nls -la\n```", "```ls -la\n```", "```\nls -la```", "```ls -la"] {
            assert!(html(text).contains("<pre><code>ls -la\n</code></pre>"), "{text}: {}", html(text));
        }
        for text in ["```", "```\n```", "``````"] {
            assert!(!html(text).contains("<pre") && html(text).contains("```"), "{text}: {}", html(text));
        }
        assert!(html("```a```\nafter").contains("<p>after</p>"));
    }

    #[test]
    fn addresses_with_http_become_links() {
        let split = |text: &'static str| {
            super::split_links(text).into_iter().map(|(piece, link)| (piece, link.is_some())).collect::<Vec<_>>()
        };
        assert_eq!(split("https://asdf.anything "), [("https://asdf.anything", true), (" ", false)]);
        assert_eq!(split("(http://a.io/x?y=1)."), [("(", false), ("http://a.io/x?y=1", true), (").", false)]);
        for text in ["motionapp.com", "draft.rs", "https://localhost", "ftp://a.com/x", "https://", "a://b.c"] {
            assert_eq!(split(text), [(text, false)]);
        }
    }

    #[test]
    fn plain_text_stays_the_same_as_html() {
        assert_eq!(super::text_to_html("a <b> & c\nhttps://a.io"), "a &lt;b&gt; &amp; c<br>https://a.io");
    }

    #[test]
    fn typed_html_is_sent_as_text() {
        let html = super::parse_message_markdown("use Vec<String> here".to_string());
        assert!(html.contains("Vec&lt;String&gt;"), "{html}");

        let html = super::parse_message_markdown("x <script>y</script> z".to_string());
        assert!(!html.contains("<script>"), "{html}");
    }

    #[test]
    fn underline_and_blank_lines_survive() {
        let html = super::parse_message_markdown("<u>under</u>".to_string());
        assert!(html.contains("<u>under</u>"), "{html}");

        let html = super::parse_message_markdown("first\n\nsecond".to_string());
        assert!(html.contains("<p>&nbsp;</p>"), "{html}");
        assert!(!html.contains('\u{E000}'), "{html}");
    }

    #[test]
    fn a_name_split_in_mentions_is_joined_back() {
        let mention = |itemid: &str, mri: &str| crate::api::MentionEntry {
            itemid: itemid.to_string(),
            mri: mri.to_string(),
            mention_type: Some("person".to_string()),
        };
        let mentions = [mention("0", "8:orgid:a"), mention("1", "8:orgid:a"), mention("2", "8:orgid:a"), mention("3", "8:orgid:b")];
        let span = |itemid: &str, text: &str| {
            format!(r#"<span itemscope="" itemtype="http://schema.skype.com/Mention" itemid="{itemid}">{text}</span>"#)
        };
        let html = format!("<p>{}&nbsp;{}&nbsp;{}&nbsp;{}</p>", span("0", "Marta"), span("1", "Beatriz"), span("2", "Carles"), span("3", "Daniel"));
        assert_eq!(
            super::join_split_mentions(&html, &mentions),
            format!("<p>{}&nbsp;{}</p>", span("0", "Marta&nbsp;Beatriz&nbsp;Carles"), span("3", "Daniel"))
        );
    }

    #[test]
    fn a_reply_preview_leaves_out_the_quote_it_answers() {
        let message: crate::api::Message = serde_json::from_value(serde_json::json!({
            "content": r#"<blockquote itemtype="http://schema.skype.com/Reply"><strong>Bob</strong><p>original</p></blockquote><p>my answer</p>"#,
            "messagetype": "RichText/Html",
            "from": "8:orgid:1",
        }))
        .unwrap();
        assert_eq!(super::message_text_without_quotes(&message), "my answer");
    }

    #[test]
    fn invalid_image_sizes_are_ignored() {
        assert_eq!(parse_dimension("250"), Some(250.0));
        assert_eq!(parse_dimension("12.5"), Some(12.5));

        for bad in ["", "abc", "-5", "0", "inf", "NaN", "250px"] {
            assert_eq!(parse_dimension(bad), None, "{bad}");
        }
    }

    #[test]
    fn forwards_and_unknown_quotes_are_not_dropped() {
        assert_eq!(quote_kind(Some("http://schema.skype.com/Reply")), Quote::Reply);
        assert_eq!(quote_kind(Some("http://schema.skype.com/Forward")), Quote::Forward);
        assert_eq!(quote_kind(Some("http://schema.skype.com/Whatever")), Quote::Plain);
        assert_eq!(quote_kind(None), Quote::Plain);

        let html = "<p>look at this</p>\r\n<blockquote itemtype=\"http://schema.skype.com/Forward\">\r\n\
                    <p>original <strong>text</strong></p>\r\n<pre><code>a<br>b</code></pre>\r\n</blockquote>";
        assert!(super::parse_message_html(&crate::style::build_theme(crate::style::ThemeName::CrewsDark, None), html.to_string(), &[]).is_ok());
    }

    #[test]
    fn br_and_blocks_start_new_lines() {
        // <div>header</div><br>Any news on the release?
        let mut flow = Flow::new();
        flow.block("header");
        flow.line_break();
        flow.inline("Rejected ");
        flow.inline("jobs?");
        assert_eq!(
            flow.into_blocks(),
            vec![Block::Block("header"), Block::Blank, Block::Line(vec!["Rejected ", "jobs?"])]
        );

        // a<br>b<br><br>c
        let mut flow = Flow::new();
        flow.inline("a");
        flow.line_break();
        flow.inline("b");
        flow.line_break();
        flow.line_break();
        flow.inline("c");
        assert_eq!(
            flow.into_blocks(),
            vec![Block::Line(vec!["a"]), Block::Line(vec!["b"]), Block::Blank, Block::Line(vec!["c"])]
        );

        // A <br> that ends a line before a block adds no empty line
        let mut flow = Flow::new();
        flow.inline("a");
        flow.line_break();
        flow.block("div");
        assert_eq!(flow.into_blocks(), vec![Block::Line(vec!["a"]), Block::Block("div")]);
    }

    #[test]
    fn whitespace_collapses_like_a_browser() {
        assert_eq!(collapse_whitespace("\r\nWas just  expecting\n", true), "Was just expecting ");
        assert_eq!(collapse_whitespace("\n\n", true), "");
        assert_eq!(collapse_whitespace(" next", false), " next");
        assert_eq!(collapse_whitespace("\u{a0}", true), "\u{a0}");
    }

    #[test]
    fn div_and_bare_text_messages_parse() {
        let theme = crate::style::build_theme(crate::style::ThemeName::CrewsDark, None);
        for html in [
            "<div><small><strong>Originally posted by:&nbsp;A</strong></small></div><br>\r\nAny news on the release?",
            "<div><div>\n<div>\n<div>Hi team,</div>\n\n<div>&nbsp;</div>\n\n<div>We have an <strong>issue</strong>.</div>\n</div>\n</div>\n</div>",
            "<table><tr><td>a</td><td>b</td></tr></table><p>x<br><br>y</p>",
        ] {
            assert!(super::parse_message_html(&theme, html.to_string(), &[]).is_ok(), "{html}");
        }
    }
}
