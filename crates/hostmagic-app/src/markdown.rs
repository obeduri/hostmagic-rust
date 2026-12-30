//! Concrete-styled CommonMark + GitHub Flavored Markdown parser and `egui` renderer.
//!
//! Designed primarily for rendering GitHub release notes (headings, inline emphasis,
//! inline code, clickable links & bare URLs, GFM tables, lists, task lists, fenced
//! code blocks, blockquotes/alerts, and horizontal rules) using Hostmagic's
//! [`ConcretePalette`] and square architectural styling.

use crate::theme::{ConcretePalette, body_font, display_font, mono_font};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, FontId, Frame, Galley, Id, Margin, Pos2, Rect,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd,
};
use std::sync::Arc;

/// Parsed Markdown document represented as a sequence of Concrete-renderable blocks.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MarkdownDoc {
    pub blocks: Vec<Block>,
}

/// GitHub-style alert callout kind inside a blockquote (`> [!NOTE]`, `> [!WARNING]`, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

impl AlertKind {
    fn from_cmark(kind: BlockQuoteKind) -> Self {
        match kind {
            BlockQuoteKind::Note => Self::Note,
            BlockQuoteKind::Tip => Self::Tip,
            BlockQuoteKind::Important => Self::Important,
            BlockQuoteKind::Warning => Self::Warning,
            BlockQuoteKind::Caution => Self::Caution,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Note => "NOTE",
            Self::Tip => "TIP",
            Self::Important => "IMPORTANT",
            Self::Warning => "WARNING",
            Self::Caution => "CAUTION",
        }
    }
}

/// Top-level or nested Markdown block element.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        inlines: Vec<Inline>,
    },
    Paragraph(Vec<Inline>),
    CodeBlock {
        language: Option<String>,
        code: String,
    },
    BlockQuote {
        alert: Option<AlertKind>,
        blocks: Vec<Block>,
    },
    List {
        ordered: bool,
        start: u64,
        items: Vec<ListItem>,
    },
    Table(MarkdownTable),
    ThematicBreak,
}

/// Single list entry supporting nested blocks and optional GFM task-list checkbox state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
}

/// Column horizontal text alignment for GFM tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnAlign {
    Left,
    Center,
    Right,
}

/// Parsed GFM table with column alignments, header cells, and body rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownTable {
    pub alignments: Vec<ColumnAlign>,
    pub header: Vec<Vec<Inline>>,
    pub rows: Vec<Vec<Vec<Inline>>>,
}

/// Inline formatting flags active on a text run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InlineStyle {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub code: bool,
}

/// Inline content run inside a paragraph, heading, list item, or table cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Span {
        text: String,
        style: InlineStyle,
        link: Option<String>,
    },
    SoftBreak,
    HardBreak,
}

/// Returns `true` if a Markdown link URL uses an allowed external scheme
/// (`https://`, `http://`, or `mailto:`).
pub fn is_safe_markdown_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://") || lower.starts_with("mailto:")
}

/// Parses CommonMark + GFM Markdown text into a structured [`MarkdownDoc`].
pub fn parse_markdown(src: &str) -> MarkdownDoc {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_FOOTNOTES;

    let parser = Parser::new_ext(src, options);
    let mut builder = DocBuilder::new();
    for event in parser {
        builder.handle_event(event);
    }
    builder.finish()
}

/// Renders Markdown text into `ui` using Hostmagic's Concrete design tokens.
///
/// Parsed ASTs are cached in `egui`'s temporary context storage keyed by `id_salt`
/// so repeated frames avoid re-parsing unchanged release notes.
pub fn render_markdown(ui: &mut Ui, id_salt: impl egui::AsIdSalt, src: &str, p: &ConcretePalette) {
    render_markdown_with_link_handler(ui, id_salt, src, p, |url| {
        if is_safe_markdown_url(url) {
            let _ = open::that(url);
        }
    });
}

/// Renders Markdown text into `ui` and invokes `on_link_click` when a safe link is clicked.
///
/// Exposed for deterministic UI tests without triggering OS browser launches.
pub fn render_markdown_with_link_handler(
    ui: &mut Ui,
    id_salt: impl egui::AsIdSalt,
    src: &str,
    p: &ConcretePalette,
    mut on_link_click: impl FnMut(&str),
) {
    let base_id = ui.scope_id().with(id_salt);
    let doc = cached_parse(ui.ctx(), base_id.with("ast"), src);
    let mut renderer = MarkdownRenderer {
        palette: p,
        base_id,
        table_counter: 0,
        code_counter: 0,
        on_link_click: &mut on_link_click,
    };
    renderer.render_blocks(ui, &doc.blocks, SurfaceTone::SurfaceAlt, 0);
}

fn cached_parse(ctx: &egui::Context, cache_id: Id, src: &str) -> Arc<MarkdownDoc> {
    ctx.data_mut(|d| {
        if let Some((cached_src, doc)) = d.get_temp::<(String, Arc<MarkdownDoc>)>(cache_id)
            && cached_src == src
        {
            return doc;
        }
        let doc = Arc::new(parse_markdown(src));
        d.insert_temp(cache_id, (src.to_string(), Arc::clone(&doc)));
        doc
    })
}

// ---------------------------------------------------------------------------
// Parser -> AST builder
// ---------------------------------------------------------------------------

enum Container {
    Document(Vec<Block>),
    BlockQuote {
        alert: Option<AlertKind>,
        blocks: Vec<Block>,
    },
    List {
        ordered: bool,
        start: u64,
        items: Vec<ListItem>,
    },
    ListItem {
        task: Option<bool>,
        blocks: Vec<Block>,
        pending_inlines: Vec<Inline>,
    },
    FootnoteDef {
        label: String,
        blocks: Vec<Block>,
    },
    Paragraph(Vec<Inline>),
    Heading {
        level: u8,
        inlines: Vec<Inline>,
    },
    CodeBlock {
        language: Option<String>,
        code: String,
    },
    HtmlBlock(String),
    Table {
        alignments: Vec<ColumnAlign>,
        header: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
        in_head: bool,
        current_row: Vec<Vec<Inline>>,
    },
    TableCell(Vec<Inline>),
    Image {
        url: String,
        alt: String,
    },
}

struct DocBuilder {
    stack: Vec<Container>,
    pending_text: String,
    bold_depth: usize,
    italic_depth: usize,
    strike_depth: usize,
    code_depth: usize,
    link_stack: Vec<Option<String>>,
}

impl DocBuilder {
    fn new() -> Self {
        Self {
            stack: vec![Container::Document(Vec::new())],
            pending_text: String::new(),
            bold_depth: 0,
            italic_depth: 0,
            strike_depth: 0,
            code_depth: 0,
            link_stack: Vec::new(),
        }
    }

    fn flush_pending_text(&mut self) {
        if self.pending_text.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.pending_text);
        self.push_text(&text);
    }

    fn current_style(&self) -> InlineStyle {
        InlineStyle {
            bold: self.bold_depth > 0,
            italic: self.italic_depth > 0,
            strikethrough: self.strike_depth > 0,
            code: self.code_depth > 0,
        }
    }

    fn current_link(&self) -> Option<String> {
        self.link_stack
            .iter()
            .rev()
            .find_map(|opt| opt.as_ref().cloned())
    }

    fn flush_top_list_item_inlines(&mut self) {
        if let Some(Container::ListItem {
            blocks,
            pending_inlines,
            ..
        }) = self.stack.last_mut()
            && !pending_inlines.is_empty()
        {
            let inlines = std::mem::take(pending_inlines);
            blocks.push(Block::Paragraph(inlines));
        }
    }

    fn push_block(&mut self, block: Block) {
        self.flush_top_list_item_inlines();
        for container in self.stack.iter_mut().rev() {
            match container {
                Container::Document(blocks)
                | Container::BlockQuote { blocks, .. }
                | Container::ListItem { blocks, .. }
                | Container::FootnoteDef { blocks, .. } => {
                    blocks.push(block);
                    return;
                }
                _ => {}
            }
        }
    }

    fn push_inline(&mut self, inline: Inline) {
        for container in self.stack.iter_mut().rev() {
            match container {
                Container::Paragraph(inlines)
                | Container::Heading { inlines, .. }
                | Container::TableCell(inlines)
                | Container::ListItem {
                    pending_inlines: inlines,
                    ..
                } => {
                    inlines.push(inline);
                    return;
                }
                Container::Image { alt, .. } => {
                    if let Inline::Span { text, .. } = inline {
                        alt.push_str(&text);
                    }
                    return;
                }
                Container::CodeBlock { code, .. } => {
                    if let Inline::Span { text, .. } = inline {
                        code.push_str(&text);
                    }
                    return;
                }
                _ => {}
            }
        }
    }

    fn push_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if let Some(Container::CodeBlock { code, .. }) = self.stack.last_mut() {
            code.push_str(text);
            return;
        }
        if let Some(Container::Image { alt, .. }) = self.stack.last_mut() {
            alt.push_str(text);
            return;
        }
        if let Some(Container::HtmlBlock(buf)) = self.stack.last_mut() {
            buf.push_str(text);
            return;
        }

        let style = self.current_style();
        let active_link = self.current_link();
        if active_link.is_some() || style.code {
            self.push_inline(Inline::Span {
                text: text.to_string(),
                style,
                link: active_link,
            });
        } else {
            // Linkify bare http(s):// URLs common in GitHub release notes.
            for (seg, url) in split_bare_urls(text) {
                self.push_inline(Inline::Span {
                    text: seg.to_string(),
                    style,
                    link: url.map(str::to_string),
                });
            }
        }
    }

    fn handle_inline_html(&mut self, raw: &str) {
        let trimmed = raw.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("<!--") {
            return;
        }
        if matches!(lower.as_str(), "<br>" | "<br/>" | "<br />") {
            self.push_inline(Inline::HardBreak);
        } else if matches!(lower.as_str(), "<b>" | "<strong>") {
            self.bold_depth += 1;
        } else if matches!(lower.as_str(), "</b>" | "</strong>") {
            self.bold_depth = self.bold_depth.saturating_sub(1);
        } else if matches!(lower.as_str(), "<i>" | "<em>") {
            self.italic_depth += 1;
        } else if matches!(lower.as_str(), "</i>" | "</em>") {
            self.italic_depth = self.italic_depth.saturating_sub(1);
        } else if matches!(lower.as_str(), "<s>" | "<del>") {
            self.strike_depth += 1;
        } else if matches!(lower.as_str(), "</s>" | "</del>") {
            self.strike_depth = self.strike_depth.saturating_sub(1);
        } else if lower == "<code>" {
            self.code_depth += 1;
        } else if lower == "</code>" {
            self.code_depth = self.code_depth.saturating_sub(1);
        } else if matches!(lower.as_str(), "<hr>" | "<hr/>" | "<hr />") {
            self.push_block(Block::ThematicBreak);
        }
    }

    fn handle_event(&mut self, event: Event<'_>) {
        if let Event::Text(text) = event {
            self.pending_text.push_str(&text);
            return;
        }
        self.flush_pending_text();

        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    self.flush_top_list_item_inlines();
                    self.stack.push(Container::Paragraph(Vec::new()));
                }
                Tag::Heading { level, .. } => {
                    self.flush_top_list_item_inlines();
                    let lvl = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    };
                    self.stack.push(Container::Heading {
                        level: lvl,
                        inlines: Vec::new(),
                    });
                }
                Tag::BlockQuote(kind) => {
                    self.flush_top_list_item_inlines();
                    self.stack.push(Container::BlockQuote {
                        alert: kind.map(AlertKind::from_cmark),
                        blocks: Vec::new(),
                    });
                }
                Tag::CodeBlock(kind) => {
                    self.flush_top_list_item_inlines();
                    let language = match kind {
                        CodeBlockKind::Fenced(info) => {
                            let lang = info.split_whitespace().next().unwrap_or("").trim();
                            (!lang.is_empty()).then(|| lang.to_string())
                        }
                        CodeBlockKind::Indented => None,
                    };
                    self.stack.push(Container::CodeBlock {
                        language,
                        code: String::new(),
                    });
                }
                Tag::HtmlBlock => {
                    self.flush_top_list_item_inlines();
                    self.stack.push(Container::HtmlBlock(String::new()));
                }
                Tag::List(start_opt) => {
                    self.flush_top_list_item_inlines();
                    self.stack.push(Container::List {
                        ordered: start_opt.is_some(),
                        start: start_opt.unwrap_or(1),
                        items: Vec::new(),
                    });
                }
                Tag::Item => {
                    self.stack.push(Container::ListItem {
                        task: None,
                        blocks: Vec::new(),
                        pending_inlines: Vec::new(),
                    });
                }
                Tag::FootnoteDefinition(label) => {
                    self.flush_top_list_item_inlines();
                    self.stack.push(Container::FootnoteDef {
                        label: label.to_string(),
                        blocks: Vec::new(),
                    });
                }
                Tag::Table(aligns) => {
                    self.flush_top_list_item_inlines();
                    let alignments = aligns
                        .into_iter()
                        .map(|a| match a {
                            Alignment::Center => ColumnAlign::Center,
                            Alignment::Right => ColumnAlign::Right,
                            Alignment::None | Alignment::Left => ColumnAlign::Left,
                        })
                        .collect();
                    self.stack.push(Container::Table {
                        alignments,
                        header: Vec::new(),
                        rows: Vec::new(),
                        in_head: false,
                        current_row: Vec::new(),
                    });
                }
                Tag::TableHead => {
                    if let Some(Container::Table {
                        in_head,
                        current_row,
                        ..
                    }) = self.stack.last_mut()
                    {
                        *in_head = true;
                        current_row.clear();
                    }
                }
                Tag::TableRow => {
                    if let Some(Container::Table { current_row, .. }) = self.stack.last_mut() {
                        current_row.clear();
                    }
                }
                Tag::TableCell => {
                    self.stack.push(Container::TableCell(Vec::new()));
                }
                Tag::Strong => self.bold_depth += 1,
                Tag::Emphasis => self.italic_depth += 1,
                Tag::Strikethrough => self.strike_depth += 1,
                Tag::Link { dest_url, .. } => {
                    let safe = is_safe_markdown_url(&dest_url).then(|| dest_url.trim().to_string());
                    self.link_stack.push(safe);
                }
                Tag::Image { dest_url, .. } => {
                    self.stack.push(Container::Image {
                        url: dest_url.trim().to_string(),
                        alt: String::new(),
                    });
                }
                Tag::DefinitionList
                | Tag::DefinitionListTitle
                | Tag::DefinitionListDefinition
                | Tag::Superscript
                | Tag::Subscript
                | Tag::MetadataBlock(_) => {}
            },
            Event::End(tag_end) => match tag_end {
                TagEnd::Paragraph => {
                    if let Some(Container::Paragraph(inlines)) = self.stack.pop()
                        && !inlines.is_empty()
                    {
                        self.push_block(Block::Paragraph(inlines));
                    }
                }
                TagEnd::Heading(_) => {
                    if let Some(Container::Heading { level, inlines }) = self.stack.pop() {
                        self.push_block(Block::Heading { level, inlines });
                    }
                }
                TagEnd::BlockQuote(_) => {
                    if let Some(Container::BlockQuote { alert, blocks }) = self.stack.pop() {
                        self.push_block(Block::BlockQuote { alert, blocks });
                    }
                }
                TagEnd::CodeBlock => {
                    if let Some(Container::CodeBlock { language, mut code }) = self.stack.pop() {
                        if code.ends_with('\n') {
                            code.pop();
                        }
                        if code.ends_with('\r') {
                            code.pop();
                        }
                        self.push_block(Block::CodeBlock { language, code });
                    }
                }
                TagEnd::HtmlBlock => {
                    if let Some(Container::HtmlBlock(raw)) = self.stack.pop() {
                        self.finalize_html_block(&raw);
                    }
                }
                TagEnd::List(_) => {
                    if let Some(Container::List {
                        ordered,
                        start,
                        items,
                    }) = self.stack.pop()
                    {
                        self.push_block(Block::List {
                            ordered,
                            start,
                            items,
                        });
                    }
                }
                TagEnd::Item => {
                    if let Some(Container::ListItem {
                        task,
                        mut blocks,
                        pending_inlines,
                    }) = self.stack.pop()
                    {
                        if !pending_inlines.is_empty() {
                            blocks.push(Block::Paragraph(pending_inlines));
                        }
                        if let Some(Container::List { items, .. }) = self.stack.last_mut() {
                            items.push(ListItem { task, blocks });
                        }
                    }
                }
                TagEnd::FootnoteDefinition => {
                    if let Some(Container::FootnoteDef { label, mut blocks }) = self.stack.pop() {
                        // Prefix the first paragraph with the footnote label for clean display.
                        let prefix = Inline::Span {
                            text: format!("[^{label}]: "),
                            style: InlineStyle {
                                bold: true,
                                ..Default::default()
                            },
                            link: None,
                        };
                        if let Some(Block::Paragraph(inlines)) = blocks.first_mut() {
                            inlines.insert(0, prefix);
                        } else {
                            blocks.insert(0, Block::Paragraph(vec![prefix]));
                        }
                        self.push_block(Block::BlockQuote {
                            alert: None,
                            blocks,
                        });
                    }
                }
                TagEnd::TableCell => {
                    if let Some(Container::TableCell(cell)) = self.stack.pop()
                        && let Some(Container::Table { current_row, .. }) = self.stack.last_mut()
                    {
                        current_row.push(cell);
                    }
                }
                TagEnd::TableHead => {
                    if let Some(Container::Table {
                        header,
                        in_head,
                        current_row,
                        ..
                    }) = self.stack.last_mut()
                    {
                        if !current_row.is_empty() {
                            *header = std::mem::take(current_row);
                        }
                        *in_head = false;
                    }
                }
                TagEnd::TableRow => {
                    if let Some(Container::Table {
                        header,
                        rows,
                        in_head,
                        current_row,
                        ..
                    }) = self.stack.last_mut()
                    {
                        let row = std::mem::take(current_row);
                        if !row.is_empty() {
                            if *in_head {
                                *header = row;
                            } else {
                                rows.push(row);
                            }
                        }
                    }
                }
                TagEnd::Table => {
                    if let Some(Container::Table {
                        alignments,
                        header,
                        rows,
                        ..
                    }) = self.stack.pop()
                    {
                        self.push_block(Block::Table(MarkdownTable {
                            alignments,
                            header,
                            rows,
                        }));
                    }
                }
                TagEnd::Strong => self.bold_depth = self.bold_depth.saturating_sub(1),
                TagEnd::Emphasis => self.italic_depth = self.italic_depth.saturating_sub(1),
                TagEnd::Strikethrough => self.strike_depth = self.strike_depth.saturating_sub(1),
                TagEnd::Link => {
                    self.link_stack.pop();
                }
                TagEnd::Image => {
                    if let Some(Container::Image { url, alt }) = self.stack.pop() {
                        let label = if alt.trim().is_empty() {
                            "[image]".to_string()
                        } else {
                            format!("[image: {}]", alt.trim())
                        };
                        let link = self
                            .current_link()
                            .or_else(|| is_safe_markdown_url(&url).then_some(url));
                        let mut style = self.current_style();
                        style.italic = true;
                        self.push_inline(Inline::Span {
                            text: label,
                            style,
                            link,
                        });
                    }
                }
                TagEnd::DefinitionList
                | TagEnd::DefinitionListTitle
                | TagEnd::DefinitionListDefinition
                | TagEnd::Superscript
                | TagEnd::Subscript
                | TagEnd::MetadataBlock(_) => {}
            },
            Event::Text(_) => unreachable!("Event::Text is coalesced before dispatch"),
            Event::Code(code) => {
                let mut style = self.current_style();
                style.code = true;
                let link = self.current_link();
                self.push_inline(Inline::Span {
                    text: code.to_string(),
                    style,
                    link,
                });
            }
            Event::InlineMath(math) => {
                let mut style = self.current_style();
                style.code = true;
                self.push_inline(Inline::Span {
                    text: math.to_string(),
                    style,
                    link: self.current_link(),
                });
            }
            Event::DisplayMath(math) => {
                self.push_block(Block::CodeBlock {
                    language: Some("math".to_string()),
                    code: math.to_string(),
                });
            }
            Event::Html(html) => {
                if let Some(Container::HtmlBlock(buf)) = self.stack.last_mut() {
                    buf.push_str(&html);
                } else {
                    self.handle_inline_html(&html);
                }
            }
            Event::InlineHtml(html) => self.handle_inline_html(&html),
            Event::FootnoteReference(label) => {
                let mut style = self.current_style();
                style.code = true;
                self.push_inline(Inline::Span {
                    text: format!("[{label}]"),
                    style,
                    link: None,
                });
            }
            Event::SoftBreak => {
                if let Some(Container::CodeBlock { code, .. }) = self.stack.last_mut() {
                    code.push('\n');
                } else {
                    self.push_inline(Inline::SoftBreak);
                }
            }
            Event::HardBreak => {
                if let Some(Container::CodeBlock { code, .. }) = self.stack.last_mut() {
                    code.push('\n');
                } else {
                    self.push_inline(Inline::HardBreak);
                }
            }
            Event::Rule => self.push_block(Block::ThematicBreak),
            Event::TaskListMarker(checked) => {
                for container in self.stack.iter_mut().rev() {
                    if let Container::ListItem { task, .. } = container {
                        *task = Some(checked);
                        break;
                    }
                }
            }
        }
    }

    fn finalize_html_block(&mut self, raw: &str) {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.starts_with("<!--") {
            return;
        }
        if lower.starts_with("<hr") {
            self.push_block(Block::ThematicBreak);
            return;
        }
        let cleaned = strip_html_tags_and_comments(raw);
        let text = cleaned.trim();
        if !text.is_empty() {
            let mut inlines = Vec::new();
            for (seg, url) in split_bare_urls(text) {
                inlines.push(Inline::Span {
                    text: seg.to_string(),
                    style: InlineStyle::default(),
                    link: url.map(str::to_string),
                });
            }
            self.push_block(Block::Paragraph(inlines));
        }
    }

    fn finish(mut self) -> MarkdownDoc {
        self.flush_pending_text();
        while self.stack.len() > 1 {
            if let Some(top) = self.stack.pop() {
                match top {
                    Container::Paragraph(inlines) if !inlines.is_empty() => {
                        self.push_block(Block::Paragraph(inlines));
                    }
                    Container::Heading { level, inlines } => {
                        self.push_block(Block::Heading { level, inlines });
                    }
                    Container::CodeBlock { language, code } => {
                        self.push_block(Block::CodeBlock { language, code });
                    }
                    Container::BlockQuote { alert, blocks } => {
                        self.push_block(Block::BlockQuote { alert, blocks });
                    }
                    Container::List {
                        ordered,
                        start,
                        items,
                    } => {
                        self.push_block(Block::List {
                            ordered,
                            start,
                            items,
                        });
                    }
                    Container::Table {
                        alignments,
                        header,
                        rows,
                        ..
                    } => {
                        self.push_block(Block::Table(MarkdownTable {
                            alignments,
                            header,
                            rows,
                        }));
                    }
                    _ => {}
                }
            }
        }
        match self.stack.pop() {
            Some(Container::Document(blocks)) => MarkdownDoc { blocks },
            _ => MarkdownDoc::default(),
        }
    }
}

/// Strips HTML comments (`<!-- ... -->`) and angle-bracket tags from fallback HTML blocks,
/// preserving inner text (such as `<summary>Details</summary>`).
fn strip_html_tags_and_comments(raw: &str) -> String {
    let mut no_comments = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("<!--") {
        no_comments.push_str(&rest[..start]);
        let after = &rest[start + 4..];
        if let Some(end) = after.find("-->") {
            rest = &after[end + 3..];
        } else {
            rest = "";
            break;
        }
    }
    no_comments.push_str(rest);

    let mut out = String::with_capacity(no_comments.len());
    let mut in_tag = false;
    for ch in no_comments.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Splits plain text into alternating plain segments and bare `http://`/`https://` URLs,
/// trimming trailing sentence punctuation and unmatched closing brackets.
fn split_bare_urls(text: &str) -> Vec<(&str, Option<&str>)> {
    let mut out = Vec::new();
    let mut cursor = 0;

    while cursor < text.len() {
        let slice = &text[cursor..];
        let next_https = slice.find("https://");
        let next_http = slice.find("http://");
        let rel_start = match (next_https, next_http) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => {
                out.push((slice, None));
                break;
            }
        };

        let abs_start = cursor + rel_start;
        // Require start-of-string or a safe boundary char before the URL.
        let valid_boundary = abs_start == 0
            || text[..abs_start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace() || matches!(c, '(' | '[' | '{' | '<' | ':'));

        if !valid_boundary {
            let step = abs_start + 4;
            out.push((&text[cursor..step], None));
            cursor = step;
            continue;
        }

        if abs_start > cursor {
            out.push((&text[cursor..abs_start], None));
        }

        let after_start = &text[abs_start..];
        let raw_len = after_start
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\''))
            .unwrap_or(after_start.len());
        let raw_url = &after_start[..raw_len];
        let trimmed_url = trim_trailing_url_punctuation(raw_url);

        let scheme_len = if trimmed_url.starts_with("https://") {
            8
        } else {
            7
        };
        if trimmed_url.len() > scheme_len {
            out.push((trimmed_url, Some(trimmed_url)));
            cursor = abs_start + trimmed_url.len();
        } else {
            out.push((raw_url, None));
            cursor = abs_start + raw_len;
        }
    }

    if out.is_empty() && !text.is_empty() {
        out.push((text, None));
    }
    out
}

fn trim_trailing_url_punctuation(mut url: &str) -> &str {
    loop {
        if let Some(stripped) = url.strip_suffix(['.', ',', ';', ':', '!', '?']) {
            url = stripped;
            continue;
        }
        if let Some(stripped) = url.strip_suffix(')') {
            let opens = stripped.chars().filter(|&c| c == '(').count();
            let closes = stripped.chars().filter(|&c| c == ')').count();
            if closes >= opens {
                url = stripped;
                continue;
            }
        }
        if let Some(stripped) = url.strip_suffix(']') {
            let opens = stripped.chars().filter(|&c| c == '[').count();
            let closes = stripped.chars().filter(|&c| c == ']').count();
            if closes >= opens {
                url = stripped;
                continue;
            }
        }
        break;
    }
    url
}

// ---------------------------------------------------------------------------
// Layout & Concrete egui renderer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
enum SurfaceTone {
    Surface,
    SurfaceAlt,
    SurfaceHover,
}

impl SurfaceTone {
    fn code_chip_bg(self, p: &ConcretePalette) -> Color32 {
        match self {
            Self::Surface | Self::SurfaceHover => p.surface_alt,
            Self::SurfaceAlt => p.surface,
        }
    }
}

#[derive(Debug, Clone)]
struct LinkHitSpan {
    char_start: usize,
    char_end: usize,
    url: String,
}

#[derive(Debug, Clone)]
struct InlineRunSpec {
    font_size: f32,
    code_size: f32,
    line_height: Option<f32>,
    base_color: Color32,
    strong_color: Color32,
    force_bold: bool,
    use_display_font: bool,
    code_bg: Color32,
}

impl InlineRunSpec {
    fn body(p: &ConcretePalette, surface: SurfaceTone) -> Self {
        Self {
            font_size: 12.0,
            code_size: 11.0,
            line_height: Some(17.0),
            base_color: p.ink_secondary,
            strong_color: p.ink,
            force_bold: false,
            use_display_font: false,
            code_bg: surface.code_chip_bg(p),
        }
    }

    fn heading(level: u8, p: &ConcretePalette, surface: SurfaceTone) -> Self {
        let (font_size, code_size, use_display, color) = match level {
            1 => (21.0, 14.0, true, p.ink),
            2 => (18.5, 13.0, true, p.ink),
            3 => (16.5, 12.0, true, p.ink),
            4 => (14.5, 11.5, true, p.ink),
            5 => (12.5, 11.0, false, p.ink),
            _ => (11.5, 10.5, false, p.ink_muted),
        };
        Self {
            font_size,
            code_size,
            line_height: None,
            base_color: color,
            strong_color: p.ink,
            force_bold: true,
            use_display_font: use_display,
            code_bg: surface.code_chip_bg(p),
        }
    }

    fn table_header(p: &ConcretePalette) -> Self {
        Self {
            font_size: 11.5,
            code_size: 10.5,
            line_height: Some(15.5),
            base_color: p.ink,
            strong_color: p.ink,
            force_bold: true,
            use_display_font: false,
            code_bg: SurfaceTone::SurfaceHover.code_chip_bg(p),
        }
    }

    fn table_cell(p: &ConcretePalette, surface: SurfaceTone) -> Self {
        Self {
            font_size: 11.5,
            code_size: 10.5,
            line_height: Some(16.0),
            base_color: p.ink_secondary,
            strong_color: p.ink,
            force_bold: false,
            use_display_font: false,
            code_bg: surface.code_chip_bg(p),
        }
    }
}

/// Builds an `egui::text::LayoutJob` and associated clickable link spans from parsed inlines.
fn build_inline_layout_job(
    inlines: &[Inline],
    spec: &InlineRunSpec,
    p: &ConcretePalette,
    wrap_width: f32,
) -> (LayoutJob, Vec<LinkHitSpan>) {
    let mut job = LayoutJob {
        wrap: egui::text::TextWrapping {
            max_width: wrap_width.max(1.0),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut links: Vec<LinkHitSpan> = Vec::new();
    let mut char_count: usize = 0;

    for inline in inlines {
        match inline {
            Inline::SoftBreak => {
                let fmt = TextFormat {
                    font_id: if spec.use_display_font {
                        display_font(spec.font_size)
                    } else {
                        body_font(spec.font_size)
                    },
                    line_height: spec.line_height,
                    color: spec.base_color,
                    ..Default::default()
                };
                job.append(" ", 0.0, fmt);
                char_count += 1;
            }
            Inline::HardBreak => {
                let fmt = TextFormat {
                    font_id: if spec.use_display_font {
                        display_font(spec.font_size)
                    } else {
                        body_font(spec.font_size)
                    },
                    line_height: spec.line_height,
                    color: spec.base_color,
                    ..Default::default()
                };
                job.append("\n", 0.0, fmt);
                char_count += 1;
            }
            Inline::Span { text, style, link } => {
                if text.is_empty() {
                    continue;
                }
                let is_bold = style.bold || spec.force_bold;
                let font_id: FontId = if style.code {
                    mono_font(spec.code_size)
                } else if spec.use_display_font {
                    display_font(spec.font_size)
                } else {
                    body_font(spec.font_size)
                };

                let color = if link.is_some() {
                    p.accent
                } else if style.strikethrough {
                    p.ink_muted
                } else if style.code {
                    p.ink
                } else if is_bold {
                    spec.strong_color
                } else {
                    spec.base_color
                };

                let background = if style.code {
                    spec.code_bg
                } else {
                    Color32::TRANSPARENT
                };

                let underline = if link.is_some() {
                    Stroke::new(1.0, p.accent)
                } else {
                    Stroke::NONE
                };

                let strikethrough = if style.strikethrough {
                    Stroke::new(1.0, p.ink_muted)
                } else {
                    Stroke::NONE
                };

                let fmt = TextFormat {
                    font_id,
                    line_height: spec.line_height,
                    color,
                    background,
                    expand_bg: if style.code { 1.5 } else { 0.0 },
                    italics: style.italic,
                    underline,
                    strikethrough,
                    valign: Align::Center,
                    ..Default::default()
                };

                let start_char = char_count;
                let span_chars = text.chars().count();
                job.append(text, 0.0, fmt);
                char_count += span_chars;

                if let Some(url) = link {
                    if let Some(prev) = links.last_mut()
                        && prev.char_end == start_char
                        && prev.url == *url
                    {
                        prev.char_end = char_count;
                    } else {
                        links.push(LinkHitSpan {
                            char_start: start_char,
                            char_end: char_count,
                            url: url.clone(),
                        });
                    }
                }
            }
        }
    }

    (job, links)
}

/// Returns the link URL under `pointer` within a painted `galley` at `origin`, if any.
fn link_at_pointer<'a>(
    galley: &Galley,
    links: &'a [LinkHitSpan],
    origin: Pos2,
    pointer: Pos2,
) -> Option<&'a str> {
    if links.is_empty() {
        return None;
    }
    let local = pointer - origin;
    let in_row = galley
        .rows
        .iter()
        .any(|row| row.rect().contains(local.to_pos2()));
    if !in_row {
        return None;
    }
    let cursor = galley.cursor_from_pos(local);
    let caret = galley.pos_from_cursor(cursor);
    let mut idx = cursor.index.0;
    if local.x < caret.left() && idx > 0 {
        idx -= 1;
    }
    links
        .iter()
        .find(|link| idx >= link.char_start && idx < link.char_end)
        .map(|link| link.url.as_str())
}

/// Computes Concrete table column widths and whether horizontal scrolling is needed.
///
/// Returns `(column_widths, needs_horizontal_scroll)`.
pub fn compute_table_column_widths(
    header_natural: &[f32],
    body_natural: &[f32],
    unbreakable_min: &[f32],
    avail_width: f32,
    cell_pad_x: f32,
) -> (Vec<f32>, bool) {
    const MIN_COL_W: f32 = 64.0;
    const MAX_COL_W: f32 = 260.0;
    const MAX_FLOOR_W: f32 = 240.0;

    let n = header_natural
        .len()
        .max(body_natural.len())
        .max(unbreakable_min.len());
    if n == 0 {
        return (Vec::new(), false);
    }

    let pad = 2.0 * cell_pad_x;
    let mut natural = Vec::with_capacity(n);
    let mut floor = Vec::with_capacity(n);

    for i in 0..n {
        let h = header_natural.get(i).copied().unwrap_or(0.0);
        let b = body_natural.get(i).copied().unwrap_or(0.0);
        let u = unbreakable_min.get(i).copied().unwrap_or(0.0);

        let nat = (h.max(b) + pad).clamp(MIN_COL_W, MAX_COL_W);
        let flr = (h.max(u) + pad).clamp(MIN_COL_W, MAX_FLOOR_W).min(nat);
        natural.push(nat);
        floor.push(flr);
    }

    let target = avail_width.max(120.0);
    let sum_natural: f32 = natural.iter().sum();
    if sum_natural <= target {
        let extra = target - sum_natural;
        if sum_natural > 0.0 && extra > 0.5 {
            for w in &mut natural {
                *w += extra * (*w / sum_natural);
            }
        }
        return (natural, false);
    }

    let sum_floor: f32 = floor.iter().sum();
    if sum_floor <= target {
        let slack_total: f32 = natural
            .iter()
            .zip(floor.iter())
            .map(|(nat, flr)| (nat - flr).max(0.0))
            .sum();
        let excess = sum_natural - target;
        if slack_total > 0.0 {
            for (nat, flr) in natural.iter_mut().zip(floor.iter()) {
                let slack = (*nat - *flr).max(0.0);
                *nat -= excess * (slack / slack_total);
            }
        }
        return (natural, false);
    }

    // Even comfortable minimums exceed available width: keep natural readable widths
    // and let the caller wrap the table in a horizontal ScrollArea.
    (natural, true)
}

struct MarkdownRenderer<'a, F: FnMut(&str)> {
    palette: &'a ConcretePalette,
    base_id: Id,
    table_counter: usize,
    code_counter: usize,
    on_link_click: &'a mut F,
}

impl<F: FnMut(&str)> MarkdownRenderer<'_, F> {
    fn render_blocks(
        &mut self,
        ui: &mut Ui,
        blocks: &[Block],
        surface: SurfaceTone,
        list_depth: usize,
    ) {
        let p = self.palette;
        for (idx, block) in blocks.iter().enumerate() {
            if idx > 0 {
                let gap = match block {
                    Block::Heading { level: 1 | 2, .. } => 10.0,
                    Block::Heading { .. } => 8.0,
                    Block::ThematicBreak => 6.0,
                    _ => 6.0,
                };
                ui.add_space(gap);
            }

            match block {
                Block::Heading { level, inlines } => {
                    let spec = InlineRunSpec::heading(*level, p, surface);
                    self.render_inlines(ui, inlines, &spec, ui.available_width());
                    if *level <= 2 {
                        ui.add_space(2.0);
                        paint_rule(ui, 1.0, p.border_rule);
                    }
                }
                Block::Paragraph(inlines) => {
                    let spec = InlineRunSpec::body(p, surface);
                    self.render_inlines(ui, inlines, &spec, ui.available_width());
                }
                Block::CodeBlock { language, code } => {
                    self.render_code_block(ui, language.as_deref(), code);
                }
                Block::BlockQuote { alert, blocks } => {
                    self.render_blockquote(ui, *alert, blocks, surface, list_depth);
                }
                Block::List {
                    ordered,
                    start,
                    items,
                } => {
                    self.render_list(ui, *ordered, *start, items, surface, list_depth);
                }
                Block::Table(table) => {
                    self.render_table(ui, table);
                }
                Block::ThematicBreak => {
                    ui.add_space(2.0);
                    paint_rule(ui, 1.0, p.border_rule);
                    ui.add_space(2.0);
                }
            }
        }
    }

    fn render_inlines(
        &mut self,
        ui: &mut Ui,
        inlines: &[Inline],
        spec: &InlineRunSpec,
        wrap_width: f32,
    ) {
        let p = self.palette;
        let (job, links) = build_inline_layout_job(inlines, spec, p, wrap_width);
        let galley = ui.painter().layout_job(job);
        let size = galley.size().max(vec2(1.0, 1.0));
        let sense = if links.is_empty() {
            Sense::hover()
        } else {
            Sense::click()
        };
        let (rect, resp) = ui.allocate_exact_size(size, sense);
        ui.painter().galley(rect.min, Arc::clone(&galley), p.ink);

        if !links.is_empty() {
            let hovered_url = resp
                .hover_pos()
                .and_then(|pos| link_at_pointer(&galley, &links, rect.min, pos))
                .map(str::to_string);

            if let Some(ref url) = hovered_url {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                resp.clone().on_hover_text_at_pointer(url);
            }

            if resp.clicked()
                && let Some(pos) = resp.interact_pointer_pos()
                && let Some(url) = link_at_pointer(&galley, &links, rect.min, pos)
            {
                (self.on_link_click)(url);
            }
        }
    }

    fn render_code_block(&mut self, ui: &mut Ui, language: Option<&str>, code: &str) {
        let p = self.palette;
        let id = self.base_id.with(("code_block", self.code_counter));
        self.code_counter += 1;

        Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.border_strong))
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(Margin::ZERO)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(lang) = language {
                    Frame::new()
                        .fill(p.surface_hover)
                        .corner_radius(CornerRadius::ZERO)
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                egui::RichText::new(lang.to_ascii_uppercase())
                                    .font(mono_font(10.0))
                                    .color(p.ink_muted),
                            );
                        });
                    paint_rule(ui, 1.0, p.border_rule);
                }

                Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ScrollArea::horizontal().id_salt(id).show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(code).font(mono_font(11.5)).color(p.ink),
                                )
                                .extend(),
                            );
                        });
                    });
            });
    }

    fn render_blockquote(
        &mut self,
        ui: &mut Ui,
        alert: Option<AlertKind>,
        blocks: &[Block],
        parent_surface: SurfaceTone,
        list_depth: usize,
    ) {
        let p = self.palette;
        let (fill, bar_color, title_color, inner_surface) = match alert {
            Some(AlertKind::Note) => (p.fe_bg, p.fe_ink, p.fe_ink, SurfaceTone::Surface),
            Some(AlertKind::Tip) => (p.live_bg, p.live_ink, p.live_ink, SurfaceTone::Surface),
            Some(AlertKind::Important) => (p.surface, p.accent, p.accent, SurfaceTone::Surface),
            Some(AlertKind::Warning) => (p.warn_bg, p.warn_ink, p.warn_ink, SurfaceTone::Surface),
            Some(AlertKind::Caution) => (p.danger_bg, p.danger, p.danger, SurfaceTone::Surface),
            None => (Color32::TRANSPARENT, p.border_strong, p.ink, parent_surface),
        };

        let frame_stroke = if alert.is_some() {
            Stroke::new(1.0, p.border_rule)
        } else {
            Stroke::NONE
        };
        let resp = Frame::new()
            .fill(fill)
            .stroke(frame_stroke)
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(Margin {
                left: 12,
                right: 8,
                top: if alert.is_some() { 6 } else { 2 },
                bottom: if alert.is_some() { 6 } else { 2 },
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(kind) = alert {
                    ui.label(
                        egui::RichText::new(kind.label())
                            .font(mono_font(10.5))
                            .strong()
                            .color(title_color),
                    );
                    ui.add_space(3.0);
                }
                self.render_blocks(ui, blocks, inner_surface, list_depth);
            });

        let bar_rect = Rect::from_min_max(
            resp.response.rect.min,
            pos2(resp.response.rect.min.x + 3.0, resp.response.rect.max.y),
        );
        ui.painter().rect_filled(bar_rect, 0.0, bar_color);
    }

    fn render_list(
        &mut self,
        ui: &mut Ui,
        ordered: bool,
        start: u64,
        items: &[ListItem],
        surface: SurfaceTone,
        list_depth: usize,
    ) {
        let p = self.palette;
        let marker_w = if ordered { 22.0 } else { 16.0 };

        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                ui.add_space(3.5);
            }
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(4.0, 0.0);

                let (marker_rect, _) = ui.allocate_exact_size(vec2(marker_w, 17.0), Sense::hover());

                if let Some(checked) = item.task {
                    paint_task_checkbox(ui, marker_rect, checked, p);
                } else if ordered {
                    let num = start.saturating_add(i as u64);
                    let galley = ui.painter().layout_no_wrap(
                        format!("{num}."),
                        mono_font(11.0),
                        p.ink_muted,
                    );
                    let x = (marker_rect.right() - galley.size().x - 2.0).max(marker_rect.left());
                    let y = marker_rect.center().y - galley.size().y * 0.5;
                    ui.painter().galley(pos2(x, y), galley, p.ink_muted);
                } else {
                    let sq_size = if list_depth == 0 { 4.5 } else { 3.5 };
                    let color = if list_depth == 0 {
                        p.accent
                    } else {
                        p.ink_muted
                    };
                    let sq = Rect::from_center_size(marker_rect.center(), Vec2::splat(sq_size));
                    if list_depth.is_multiple_of(2) {
                        ui.painter().rect_filled(sq, 0.0, color);
                    } else {
                        ui.painter().rect_stroke(
                            sq,
                            0.0,
                            Stroke::new(1.0, color),
                            StrokeKind::Inside,
                        );
                    }
                }

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(0.0, 4.0);
                    let content_w = ui.available_width().max(40.0);
                    ui.set_width(content_w);
                    self.render_blocks(ui, &item.blocks, surface, list_depth + 1);
                });
            });
        }
    }

    fn render_table(&mut self, ui: &mut Ui, table: &MarkdownTable) {
        let num_cols = table
            .header
            .len()
            .max(table.rows.iter().map(Vec::len).max().unwrap_or(0));
        if num_cols == 0 {
            return;
        }

        let p = self.palette;
        let cell_pad_x = 8.0;
        let cell_pad_y = 5.0;
        let header_spec = InlineRunSpec::table_header(p);
        let body_spec = InlineRunSpec::table_cell(p, SurfaceTone::Surface);

        let mut header_natural = vec![0.0_f32; num_cols];
        let mut body_natural = vec![0.0_f32; num_cols];
        let mut unbreakable_min = vec![0.0_f32; num_cols];

        for (c, cell) in table.header.iter().enumerate() {
            let (job, _) = build_inline_layout_job(cell, &header_spec, p, f32::INFINITY);
            let w = ui.painter().layout_job(job).size().x;
            header_natural[c] = w;
            unbreakable_min[c] =
                unbreakable_min[c].max(measure_longest_token(ui, cell, &header_spec));
        }

        for row in &table.rows {
            for (c, cell) in row.iter().enumerate().take(num_cols) {
                let (job, _) = build_inline_layout_job(cell, &body_spec, p, f32::INFINITY);
                let w = ui.painter().layout_job(job).size().x;
                body_natural[c] = body_natural[c].max(w);
                unbreakable_min[c] =
                    unbreakable_min[c].max(measure_longest_token(ui, cell, &body_spec));
            }
        }

        let avail_w = (ui.available_width() - 2.0).max(120.0);
        let (col_widths, needs_hscroll) = compute_table_column_widths(
            &header_natural,
            &body_natural,
            &unbreakable_min,
            avail_w,
            cell_pad_x,
        );

        let table_id = self.base_id.with(("table", self.table_counter));
        self.table_counter += 1;

        if needs_hscroll {
            ScrollArea::horizontal().id_salt(table_id).show(ui, |ui| {
                self.paint_table_grid(ui, table, &col_widths, cell_pad_x, cell_pad_y);
                ui.add_space(6.0);
            });
        } else {
            self.paint_table_grid(ui, table, &col_widths, cell_pad_x, cell_pad_y);
        }
    }

    fn paint_table_grid(
        &mut self,
        ui: &mut Ui,
        table: &MarkdownTable,
        col_widths: &[f32],
        cell_pad_x: f32,
        cell_pad_y: f32,
    ) {
        let p = self.palette;
        let total_w: f32 = col_widths.iter().sum();

        Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.border_strong))
            .corner_radius(CornerRadius::ZERO)
            .inner_margin(Margin::ZERO)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.set_width(total_w);

                if !table.header.is_empty() {
                    let spec = InlineRunSpec::table_header(p);
                    self.paint_table_row(
                        ui,
                        &table.header,
                        &table.alignments,
                        col_widths,
                        &spec,
                        p.surface_hover,
                        Stroke::new(1.5, p.border_strong),
                        cell_pad_x,
                        cell_pad_y,
                    );
                }

                for (row_idx, row) in table.rows.iter().enumerate() {
                    let tone = if row_idx.is_multiple_of(2) {
                        SurfaceTone::Surface
                    } else {
                        SurfaceTone::SurfaceAlt
                    };
                    let fill = match tone {
                        SurfaceTone::Surface => p.surface,
                        SurfaceTone::SurfaceAlt => p.surface_alt,
                        SurfaceTone::SurfaceHover => p.surface_hover,
                    };
                    let spec = InlineRunSpec::table_cell(p, tone);
                    let bottom_stroke = if row_idx + 1 < table.rows.len() {
                        Stroke::new(1.0, p.border_rule)
                    } else {
                        Stroke::NONE
                    };
                    self.paint_table_row(
                        ui,
                        row,
                        &table.alignments,
                        col_widths,
                        &spec,
                        fill,
                        bottom_stroke,
                        cell_pad_x,
                        cell_pad_y,
                    );
                }
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_table_row(
        &mut self,
        ui: &mut Ui,
        cells: &[Vec<Inline>],
        alignments: &[ColumnAlign],
        col_widths: &[f32],
        spec: &InlineRunSpec,
        row_fill: Color32,
        bottom_stroke: Stroke,
        cell_pad_x: f32,
        cell_pad_y: f32,
    ) {
        let p = self.palette;
        let total_w: f32 = col_widths.iter().sum();

        let mut laid_out: Vec<(Arc<Galley>, Vec<LinkHitSpan>)> =
            Vec::with_capacity(col_widths.len());
        let mut max_h: f32 = 15.0;
        let mut has_links = false;

        for (c, &col_w) in col_widths.iter().enumerate() {
            let inner_w = (col_w - 2.0 * cell_pad_x).max(16.0);
            let cell_inlines = cells.get(c).map(Vec::as_slice).unwrap_or(&[]);
            let (job, links) = build_inline_layout_job(cell_inlines, spec, p, inner_w);
            if !links.is_empty() {
                has_links = true;
            }
            let galley = ui.painter().layout_job(job);
            max_h = max_h.max(galley.size().y);
            laid_out.push((galley, links));
        }

        let row_h = max_h + 2.0 * cell_pad_y;
        let sense = if has_links {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (row_rect, resp) = ui.allocate_exact_size(vec2(total_w, row_h), sense);
        ui.painter().rect_filled(row_rect, 0.0, row_fill);

        let mut x = row_rect.left();
        let mut hovered_url: Option<String> = None;
        let mut clicked_url: Option<String> = None;

        for (c, (&col_w, (galley, links))) in col_widths.iter().zip(laid_out.iter()).enumerate() {
            if c > 0 {
                ui.painter().line_segment(
                    [pos2(x, row_rect.top()), pos2(x, row_rect.bottom())],
                    Stroke::new(1.0, p.border_rule),
                );
            }

            let align = alignments.get(c).copied().unwrap_or(ColumnAlign::Left);
            let inner_w = (col_w - 2.0 * cell_pad_x).max(0.0);
            let text_x = match align {
                ColumnAlign::Left => x + cell_pad_x,
                ColumnAlign::Center => {
                    x + cell_pad_x + ((inner_w - galley.size().x) * 0.5).max(0.0)
                }
                ColumnAlign::Right => x + cell_pad_x + (inner_w - galley.size().x).max(0.0),
            };
            let text_origin = pos2(text_x, row_rect.top() + cell_pad_y);
            ui.painter().galley(text_origin, Arc::clone(galley), p.ink);

            if !links.is_empty() {
                if let Some(pos) = resp.hover_pos()
                    && hovered_url.is_none()
                    && let Some(url) = link_at_pointer(galley, links, text_origin, pos)
                {
                    hovered_url = Some(url.to_string());
                }
                if resp.clicked()
                    && clicked_url.is_none()
                    && let Some(pos) = resp.interact_pointer_pos()
                    && let Some(url) = link_at_pointer(galley, links, text_origin, pos)
                {
                    clicked_url = Some(url.to_string());
                }
            }

            x += col_w;
        }

        if bottom_stroke != Stroke::NONE {
            ui.painter().line_segment(
                [
                    pos2(row_rect.left(), row_rect.bottom()),
                    pos2(row_rect.right(), row_rect.bottom()),
                ],
                bottom_stroke,
            );
        }

        if let Some(ref url) = hovered_url {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            resp.clone().on_hover_text_at_pointer(url);
        }
        if let Some(url) = clicked_url {
            (self.on_link_click)(&url);
        }
    }
}

fn measure_longest_token(ui: &Ui, inlines: &[Inline], spec: &InlineRunSpec) -> f32 {
    let mut best: f32 = 0.0;
    for inline in inlines {
        if let Inline::Span { text, style, .. } = inline {
            let font = if style.code {
                mono_font(spec.code_size)
            } else {
                body_font(spec.font_size)
            };
            for tok in text.split_whitespace() {
                let w = ui
                    .painter()
                    .layout_no_wrap(tok.to_string(), font.clone(), spec.base_color)
                    .size()
                    .x;
                best = best.max(w);
            }
        }
    }
    best
}

fn paint_rule(ui: &mut Ui, thickness: f32, color: Color32) {
    let width = ui.available_width().max(1.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, thickness), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, color);
}

fn paint_task_checkbox(ui: &Ui, marker_rect: Rect, checked: bool, p: &ConcretePalette) {
    let box_rect = Rect::from_center_size(marker_rect.center(), Vec2::splat(11.0));
    if checked {
        ui.painter().rect_filled(box_rect, 0.0, p.live_bg);
        ui.painter().rect_stroke(
            box_rect,
            0.0,
            Stroke::new(1.0, p.live_border),
            StrokeKind::Inside,
        );
        let p0 = pos2(box_rect.left() + 2.5, box_rect.center().y + 0.3);
        let p1 = pos2(box_rect.center().x - 0.6, box_rect.bottom() - 2.6);
        let p2 = pos2(box_rect.right() - 2.2, box_rect.top() + 2.8);
        let stroke = Stroke::new(1.6, p.live_ink);
        ui.painter().line_segment([p0, p1], stroke);
        ui.painter().line_segment([p1, p2], stroke);
    } else {
        ui.painter().rect_filled(box_rect, 0.0, p.surface);
        ui.painter().rect_stroke(
            box_rect,
            0.0,
            Stroke::new(1.0, p.border_strong),
            StrokeKind::Inside,
        );
    }
}
