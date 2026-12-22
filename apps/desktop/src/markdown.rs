//! Markdown source projection for the desktop editor.
//!
//! The vault's canonical content stays ProseMirror JSON; this module converts
//! that document to Markdown for the source/export dialog and parses edited
//! Markdown back into a valid block document. It covers the block types and
//! inline marks the native editor renders today; unknown constructs stay text.

use crate::editor::{ProseMirrorDoc, ProseMirrorMark, ProseMirrorNode};

/// Render a document as Markdown suitable for copying or editing.
pub fn to_markdown(doc: &ProseMirrorDoc) -> String {
    let mut out = String::new();
    for node in &doc.content {
        write_block(node, 0, &mut out);
    }
    out.trim_end().to_owned()
}

/// Parse Markdown into a validated-shape document. An empty input becomes one
/// empty paragraph so the editor always has a caret target.
pub fn from_markdown(source: &str) -> ProseMirrorDoc {
    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.lines().collect();
    let (content, _) = parse_blocks(&lines, 0);
    let content = if content.is_empty() {
        vec![ProseMirrorNode::paragraph(Vec::new())]
    } else {
        content
    };
    ProseMirrorDoc {
        node_type: "doc".to_owned(),
        content,
    }
}

fn write_block(node: &ProseMirrorNode, depth: usize, out: &mut String) {
    match node.node_type.as_str() {
        "heading" => {
            let level = node
                .attrs
                .as_ref()
                .and_then(|attrs| attrs.get("level"))
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(1)
                .clamp(1, 6) as usize;
            out.push_str(&"#".repeat(level));
            out.push(' ');
            out.push_str(&inline_markdown(node));
            out.push_str("\n\n");
        }
        "paragraph" => {
            out.push_str(&inline_markdown(node));
            out.push_str("\n\n");
        }
        "codeBlock" => {
            let language = sanitize_code_language(&attr_text(node, "language"));
            out.push_str("```");
            out.push_str(&language);
            out.push('\n');
            out.push_str(&node.inline_text());
            if !node.inline_text().is_empty() {
                out.push('\n');
            }
            out.push_str("```\n\n");
        }
        "bulletList" | "orderedList" | "taskList" => write_list(node, depth, out),
        "toggleBlock" => {
            let summary = node
                .children()
                .first()
                .map(inline_markdown)
                .unwrap_or_default();
            let collapsed = node
                .attrs
                .as_ref()
                .and_then(|attrs| attrs.get("collapsed"))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            out.push_str("<details");
            if collapsed {
                out.push_str(" data-collapsed=\"true\"");
            }
            out.push_str(">\n<summary>");
            out.push_str(&summary);
            out.push_str("</summary>\n\n");
            for child in node.children().iter().skip(1) {
                write_block(child, depth, out);
            }
            out.push_str("</details>\n\n");
        }
        "database" => {
            let Some(database) = attr_text(node, "data")
                .is_empty()
                .then_some(())
                .and(None)
                .or_else(|| {
                    let raw = attr_text(node, "data");
                    crate::database::parse(&raw)
                })
            else {
                return;
            };
            if database.columns.is_empty() {
                return;
            }
            let clean = |value: String| value.replace('|', "\\|").replace('\n', " ");
            out.push('|');
            for column in &database.columns {
                out.push(' ');
                out.push_str(&clean(if column.name.trim().is_empty() {
                    "Column".to_owned()
                } else {
                    column.name.clone()
                }));
                out.push_str(" |");
            }
            out.push('\n');
            out.push('|');
            for _ in &database.columns {
                out.push_str(" --- |");
            }
            out.push('\n');
            for row in &database.rows {
                out.push('|');
                for column in &database.columns {
                    let value = row.cells.get(&column.id);
                    let text = if crate::database::is_checkbox(column) {
                        if crate::database::cell_checked(value) {
                            "x".to_owned()
                        } else {
                            String::new()
                        }
                    } else {
                        crate::database::cell_text(value)
                    };
                    out.push(' ');
                    out.push_str(&clean(text));
                    out.push_str(" |");
                }
                out.push('\n');
            }
            out.push('\n');
        }
        "pageEmbed" => {
            let title = attr_text(node, "title");
            out.push_str("[[");
            out.push_str(if title.trim().is_empty() {
                "Untitled"
            } else {
                title.trim()
            });
            out.push_str("]]\n\n");
        }
        "video" => {
            let url = attr_text(node, "url");
            let title = attr_text(node, "title");
            let label = if title.trim().is_empty() {
                "▶ Video".to_owned()
            } else {
                format!("▶ {}", title.trim().replace(['[', ']'], ""))
            };
            out.push('[');
            out.push_str(&label);
            out.push_str("](");
            out.push_str(&url);
            out.push_str(")\n\n");
        }
        "bookmark" => {
            let url = attr_text(node, "url");
            let title = attr_text(node, "title");
            let title = if title.trim().is_empty() {
                url.clone()
            } else {
                title
            };
            out.push('[');
            out.push_str(&title);
            out.push_str("](");
            out.push_str(&url);
            out.push_str(")\n\n");
        }
        "callout" => {
            let kind = attr_text(node, "type");
            let kind = match kind.to_lowercase().as_str() {
                "tip" => "TIP",
                "warning" => "WARNING",
                "danger" => "DANGER",
                _ => "INFO",
            };
            out.push_str("> [!");
            out.push_str(kind);
            out.push_str("]\n");
            let mut inner = String::new();
            for child in node.children() {
                write_block(child, depth, &mut inner);
            }
            for line in inner.trim_end().lines() {
                out.push_str("> ");
                out.push_str(line);
                out.push('\n');
            }
            out.push('\n');
        }
        "blockquote" => {
            let mut inner = String::new();
            for child in node.children() {
                write_block(child, depth, &mut inner);
            }
            for line in inner.trim_end().lines() {
                out.push_str("> ");
                out.push_str(line);
                out.push('\n');
            }
            if !inner.trim_end().is_empty() {
                out.push('\n');
            }
        }
        "horizontalRule" => out.push_str("---\n\n"),
        "table" => write_table(node, out),
        "image" => {
            let alt = attr_text(node, "alt");
            let src = attr_text(node, "src");
            out.push_str("![");
            out.push_str(&alt);
            out.push_str("](");
            out.push_str(&src);
            out.push_str(")\n\n");
        }
        "file" => {
            let name = attr_text(node, "name");
            let name = if name.trim().is_empty() {
                "Attached file".to_owned()
            } else {
                name.replace(['[', ']'], "")
            };
            let path = export_attachment_path(&attr_text(node, "path"));
            out.push('[');
            out.push_str(&name);
            out.push_str("](");
            out.push_str(&markdown_link_destination(&path));
            out.push_str(")\n\n");
        }
        _ => {
            let text = inline_markdown(node);
            if !text.is_empty() {
                out.push_str(&text);
                out.push_str("\n\n");
            } else {
                for child in node.children() {
                    write_block(child, depth, out);
                }
            }
        }
    }
}

/// Render a document as a complete, self-contained HTML page for export.

// ── Clipboard HTML → Markdown ───────────────────────────────────────────────

#[derive(Debug)]
enum HtmlNode {
    Text(String),
    Element {
        name: String,
        attrs: Vec<(String, String)>,
        children: Vec<HtmlNode>,
    },
}

impl HtmlNode {
    fn attr(&self, key: &str) -> Option<&str> {
        match self {
            HtmlNode::Element { attrs, .. } => attrs
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.as_str()),
            HtmlNode::Text(_) => None,
        }
    }
}

fn html_tag_end(input: &str) -> Option<usize> {
    let mut quote = None;
    for (index, ch) in input.char_indices().skip(1) {
        match ch {
            '"' | '\'' if quote == Some(ch) => quote = None,
            '"' | '\'' if quote.is_none() => quote = Some(ch),
            '>' if quote.is_none() => return Some(index),
            _ => {}
        }
    }
    None
}

fn html_split_tag(tag: &str) -> (String, &str) {
    let tag = tag.trim();
    match tag.find(char::is_whitespace) {
        Some(index) => (tag[..index].to_ascii_lowercase(), &tag[index..]),
        None => (tag.to_ascii_lowercase(), ""),
    }
}

fn html_parse_attrs(text: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let mut rest = text;
    loop {
        let rest_trimmed = rest.trim_start();
        if rest_trimmed.is_empty() {
            break;
        }
        let name_end = rest_trimmed
            .find(|ch: char| ch.is_whitespace() || ch == '=')
            .unwrap_or(rest_trimmed.len());
        if name_end == 0 {
            rest = &rest_trimmed[1..];
            continue;
        }
        let name = rest_trimmed[..name_end].to_ascii_lowercase();
        rest = rest_trimmed[name_end..].trim_start();
        let mut value = String::new();
        if let Some(after_eq) = rest.strip_prefix('=') {
            let after_eq = after_eq.trim_start();
            if let Some(quote) = after_eq
                .chars()
                .next()
                .filter(|ch| *ch == '"' || *ch == '\'')
            {
                let body = &after_eq[1..];
                if let Some(end) = body.find(quote) {
                    value = decode_html_entities(&body[..end]);
                    rest = &body[end + 1..];
                } else {
                    value = decode_html_entities(body);
                    rest = "";
                }
            } else {
                let end = after_eq
                    .find(|ch: char| ch.is_whitespace())
                    .unwrap_or(after_eq.len());
                value = decode_html_entities(&after_eq[..end]);
                rest = &after_eq[end..];
            }
        }
        if !name.is_empty() {
            attrs.push((name, value));
        }
    }
    attrs
}

fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(index) = rest.find('&') {
        out.push_str(&rest[..index]);
        rest = &rest[index..];
        let decoded = rest.find(';').filter(|end| *end <= 10).and_then(|end| {
            let name = &rest[1..end];
            let ch = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => name
                    .strip_prefix("#x")
                    .or_else(|| name.strip_prefix("#X"))
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| {
                        name.strip_prefix('#')
                            .and_then(|dec| dec.parse::<u32>().ok())
                    })
                    .and_then(char::from_u32),
            }?;
            Some((ch, end))
        });
        if let Some((ch, end)) = decoded {
            out.push(ch);
            rest = &rest[end + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

type HtmlOpenTag = (String, Vec<(String, String)>, Vec<HtmlNode>);

fn push_html_node(stack: &mut [HtmlOpenTag], root: &mut Vec<HtmlNode>, node: HtmlNode) {
    if let Some((_, _, children)) = stack.last_mut() {
        children.push(node);
    } else {
        root.push(node);
    }
}

fn parse_html(html: &str) -> Vec<HtmlNode> {
    const SKIP_TAGS: [&str; 8] = [
        "script", "style", "head", "title", "noscript", "template", "svg", "iframe",
    ];
    const VOID_TAGS: [&str; 10] = [
        "br", "img", "hr", "input", "meta", "link", "source", "area", "base", "wbr",
    ];
    let mut root = Vec::new();
    let mut stack: Vec<HtmlOpenTag> = Vec::new();
    let mut rest = html;
    loop {
        let Some(lt) = rest.find('<') else {
            let pending = decode_html_entities(rest);
            if !pending.is_empty() {
                push_html_node(&mut stack, &mut root, HtmlNode::Text(pending));
            }
            break;
        };
        if lt > 0 {
            let pending = decode_html_entities(&rest[..lt]);
            if !pending.is_empty() {
                push_html_node(&mut stack, &mut root, HtmlNode::Text(pending));
            }
        }
        let after = &rest[lt..];
        if let Some(comment) = after.strip_prefix("<!--") {
            rest = comment
                .find("-->")
                .map(|end| &comment[end + 3..])
                .unwrap_or("");
            continue;
        }
        if after.starts_with("<!") || after.starts_with("<?") {
            rest = after.find('>').map(|end| &after[end + 1..]).unwrap_or("");
            continue;
        }
        let Some(gt) = html_tag_end(after) else {
            let pending = decode_html_entities(after);
            push_html_node(&mut stack, &mut root, HtmlNode::Text(pending));
            break;
        };
        let tag = &after[1..gt];
        rest = &after[gt + 1..];
        let trimmed = tag.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(closing) = trimmed.strip_prefix('/') {
            let name = closing
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if let Some(position) = stack.iter().rposition(|(open, _, _)| *open == name) {
                while stack.len() > position {
                    let (open, attrs, children) = stack.pop().expect("matched");
                    push_html_node(
                        &mut stack,
                        &mut root,
                        HtmlNode::Element {
                            name: open,
                            attrs,
                            children,
                        },
                    );
                }
            }
            continue;
        }
        let self_closing = trimmed.ends_with('/');
        let inner = trimmed.trim_end_matches('/').trim();
        let (name, attr_text) = html_split_tag(inner);
        let attrs = html_parse_attrs(attr_text);
        if SKIP_TAGS.contains(&name.as_str()) {
            if self_closing {
                continue;
            }
            let close_prefix = format!("</{name}");
            let lower = rest.to_ascii_lowercase();
            if let Some(position) = lower.find(&close_prefix) {
                rest = rest[position..]
                    .find('>')
                    .map(|end| &rest[position + end + 1..])
                    .unwrap_or("");
            } else {
                rest = "";
            }
            continue;
        }
        if self_closing || VOID_TAGS.contains(&name.as_str()) {
            push_html_node(
                &mut stack,
                &mut root,
                HtmlNode::Element {
                    name,
                    attrs,
                    children: Vec::new(),
                },
            );
            continue;
        }
        stack.push((name, attrs, Vec::new()));
    }
    while let Some((name, attrs, children)) = stack.pop() {
        push_html_node(
            &mut stack,
            &mut root,
            HtmlNode::Element {
                name,
                attrs,
                children,
            },
        );
    }
    root
}

fn collapse_html_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !in_space {
                out.push(' ');
                in_space = true;
            }
        } else {
            out.push(ch);
            in_space = false;
        }
    }
    out
}

fn html_text_content(nodes: &[HtmlNode]) -> String {
    let mut out = String::new();
    for node in nodes {
        match node {
            HtmlNode::Text(text) => out.push_str(text),
            HtmlNode::Element { children, .. } => out.push_str(&html_text_content(children)),
        }
    }
    out
}

fn safe_markdown_url(raw: &str) -> Option<String> {
    let url = raw.trim();
    if url.is_empty()
        || url.len() > 2048
        || url
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, ' ' | '"' | '\'' | '<' | '>' | '`' | '\\'))
    {
        return None;
    }
    let lower = url.to_ascii_lowercase();
    let safe = lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || (url.starts_with('/') && !url.starts_with("//"))
        || url.starts_with('#')
        || (!url.contains(':') && !url.starts_with("//"));
    safe.then(|| url.replace('(', "%28").replace(')', "%29"))
}

fn html_is_block(node: &HtmlNode) -> bool {
    match node {
        HtmlNode::Element { name, .. } => matches!(
            name.as_str(),
            "p" | "div"
                | "html"
                | "body"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "ul"
                | "ol"
                | "blockquote"
                | "pre"
                | "table"
                | "hr"
                | "section"
                | "article"
                | "header"
                | "footer"
                | "main"
                | "aside"
                | "figure"
                | "figcaption"
        ),
        HtmlNode::Text(_) => false,
    }
}

fn html_inline(node: &HtmlNode) -> String {
    match node {
        HtmlNode::Text(text) => collapse_html_text(text),
        HtmlNode::Element { name, children, .. } => match name.as_str() {
            "br" => "\n".to_owned(),
            "strong" | "b" => {
                let inner = html_inline_children(children);
                let trimmed = inner.trim();
                if trimmed.is_empty() {
                    inner
                } else {
                    format!("**{trimmed}**")
                }
            }
            "em" | "i" => {
                let inner = html_inline_children(children);
                let trimmed = inner.trim();
                if trimmed.is_empty() {
                    inner
                } else {
                    format!("*{trimmed}*")
                }
            }
            "s" | "strike" | "del" => {
                let inner = html_inline_children(children);
                let trimmed = inner.trim();
                if trimmed.is_empty() {
                    inner
                } else {
                    format!("~~{trimmed}~~")
                }
            }
            "code" => format!("`{}`", html_text_content(children).replace('`', "'")),
            "a" => {
                let inner = html_inline_children(children);
                let href = node.attr("href").and_then(safe_markdown_url);
                match href {
                    Some(href) if !inner.trim().is_empty() => {
                        format!("[{}]({href})", inner.trim())
                    }
                    _ => inner,
                }
            }
            "img" => {
                let alt = node.attr("alt").unwrap_or("").trim();
                if alt.is_empty() {
                    String::new()
                } else {
                    format!("[{alt}]")
                }
            }
            "p" | "div" => {
                let inner = html_inline_children(children);
                if inner.trim().is_empty() {
                    String::new()
                } else {
                    format!("{} ", inner.trim())
                }
            }
            _ => html_inline_children(children),
        },
    }
}

fn html_inline_children(children: &[HtmlNode]) -> String {
    let mut out = String::new();
    for child in children {
        out.push_str(&html_inline(child));
    }
    out
}

fn html_render_list(node: &HtmlNode, out: &mut String, ordered: bool, depth: usize) {
    let HtmlNode::Element { children, .. } = node else {
        return;
    };
    let mut number = node
        .attr("start")
        .and_then(|value| value.trim().parse::<i64>().ok())
        .unwrap_or(1);
    let indent = "  ".repeat(depth);
    for child in children {
        let HtmlNode::Element {
            name,
            children: item_children,
            ..
        } = child
        else {
            continue;
        };
        if name != "li" {
            continue;
        }
        let mut inline = String::new();
        let mut nested = Vec::new();
        for sub in item_children {
            if matches!(sub, HtmlNode::Element { name, .. } if name == "ul" || name == "ol") {
                nested.push(sub);
            } else {
                inline.push_str(&html_inline(sub));
            }
        }
        let marker = if ordered {
            format!("{number}.")
        } else {
            "-".to_owned()
        };
        number += 1;
        out.push_str(&format!("{indent}{marker} {}\n", inline.trim()));
        for sub in nested {
            if let HtmlNode::Element { name, .. } = sub {
                html_render_list(sub, out, name == "ol", depth + 1);
            }
        }
    }
    if depth == 0 {
        out.push('\n');
    }
}

fn html_render_table(node: &HtmlNode, out: &mut String) {
    let HtmlNode::Element { children, .. } = node else {
        return;
    };
    fn collect_rows(nodes: &[HtmlNode], rows: &mut Vec<Vec<String>>) {
        for node in nodes {
            if let HtmlNode::Element { name, children, .. } = node {
                if name == "tr" {
                    let cells = children
                        .iter()
                        .filter(|cell| {
                            matches!(cell, HtmlNode::Element { name, .. } if name == "th" || name == "td")
                        })
                        .map(|cell| {
                            let HtmlNode::Element { children, .. } = cell else {
                                return String::new();
                            };
                            html_inline_children(children)
                                .trim()
                                .replace('|', "\\|")
                                .replace('\n', " ")
                        })
                        .collect();
                    rows.push(cells);
                } else {
                    collect_rows(children, rows);
                }
            }
        }
    }
    let mut rows: Vec<Vec<String>> = Vec::new();
    collect_rows(children, &mut rows);
    if rows.is_empty() {
        return;
    }
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    for (index, row) in rows.iter().enumerate() {
        out.push('|');
        for column in 0..columns {
            out.push(' ');
            out.push_str(row.get(column).map(String::as_str).unwrap_or(""));
            out.push_str(" |");
        }
        out.push('\n');
        if index == 0 {
            out.push('|');
            for _ in 0..columns {
                out.push_str(" --- |");
            }
            out.push('\n');
        }
    }
    out.push('\n');
}

fn html_render_blocks(nodes: &[HtmlNode], out: &mut String) {
    let mut index = 0;
    while index < nodes.len() {
        if !html_is_block(&nodes[index]) {
            let mut inline = String::new();
            while index < nodes.len() && !html_is_block(&nodes[index]) {
                inline.push_str(&html_inline(&nodes[index]));
                index += 1;
            }
            let trimmed = inline.trim();
            if !trimmed.is_empty() {
                out.push_str(trimmed);
                out.push_str("\n\n");
            }
            continue;
        }
        match &nodes[index] {
            HtmlNode::Element { name, children, .. } => match name.as_str() {
                "p" | "div" | "html" | "body" | "section" | "article" | "header" | "footer"
                | "main" | "aside" | "figure" | "figcaption" => {
                    if children.iter().any(html_is_block) {
                        html_render_blocks(children, out);
                    } else {
                        let text = html_inline_children(children);
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            out.push_str(trimmed);
                            out.push_str("\n\n");
                        }
                    }
                }
                "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                    let level = name[1..].parse::<usize>().unwrap_or(1).clamp(1, 6);
                    let text = html_inline_children(children);
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        out.push_str(&"#".repeat(level));
                        out.push(' ');
                        out.push_str(trimmed);
                        out.push_str("\n\n");
                    }
                }
                "ul" => html_render_list(&nodes[index], out, false, 0),
                "ol" => html_render_list(&nodes[index], out, true, 0),
                "blockquote" => {
                    let mut inner = String::new();
                    html_render_blocks(children, &mut inner);
                    let inner = inner.trim_end();
                    if !inner.is_empty() {
                        for line in inner.lines() {
                            if line.is_empty() {
                                out.push_str(">\n");
                            } else {
                                out.push_str("> ");
                                out.push_str(line);
                                out.push('\n');
                            }
                        }
                        out.push('\n');
                    }
                }
                "pre" => {
                    let mut text = html_text_content(children);
                    if text.ends_with('\n') {
                        text.pop();
                    }
                    if !text.trim().is_empty() {
                        let fence = if text.contains("```") { "~~~" } else { "```" };
                        out.push_str(fence);
                        out.push('\n');
                        out.push_str(&text);
                        out.push('\n');
                        out.push_str(fence);
                        out.push_str("\n\n");
                    }
                }
                "hr" => out.push_str("---\n\n"),
                "table" => html_render_table(&nodes[index], out),
                _ => {
                    let text = html_inline(&nodes[index]);
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        out.push_str(trimmed);
                        out.push_str("\n\n");
                    }
                }
            },
            HtmlNode::Text(_) => unreachable!("text nodes are handled as inline runs"),
        }
        index += 1;
    }
}

fn tidy_markdown(markdown: &str) -> String {
    let mut out = String::new();
    let mut blank = 0usize;
    for line in markdown.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            if blank <= 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            blank = 0;
            out.push_str(line);
            out.push('\n');
        }
    }
    out.trim().to_owned()
}

/// Convert clipboard HTML into sanitized Markdown. Raw tags/attributes are
/// never emitted; scripts, styles and unsafe link schemes are dropped.
pub fn html_to_markdown(html: &str) -> String {
    let nodes = parse_html(html);
    let mut out = String::new();
    html_render_blocks(&nodes, &mut out);
    tidy_markdown(&out)
}

/// Convert clipboard HTML straight to a ProseMirror document.
#[allow(dead_code)]
pub fn from_html(html: &str) -> ProseMirrorDoc {
    from_markdown(&html_to_markdown(html))
}

/// Untrusted text is escaped and link/image URLs are restricted to safe
/// schemes; unsupported nodes degrade to their text or child blocks.
pub fn to_html(doc: &ProseMirrorDoc, title: &str) -> String {
    let mut body = String::new();
    for node in &doc.content {
        write_html_block(node, &mut body);
    }
    let title_text = if title.trim().is_empty() {
        "Untitled"
    } else {
        title.trim()
    };
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{}</title>\n<style>{}</style>\n</head>\n<body>\n<article>\n{}</article>\n\
         </body>\n</html>\n",
        html_escape(title_text),
        HTML_EXPORT_CSS,
        body
    )
}

const HTML_EXPORT_CSS: &str = "\
body{margin:0;background:#fff;color:#1d1d1f;font:16px/1.65 system-ui,-apple-system,'Segoe UI',sans-serif}\
article{max-width:760px;margin:2.5rem auto;padding:0 1.25rem}\
h1,h2,h3,h4,h5,h6{line-height:1.25;margin:1.6em 0 .5em}\
p{margin:.75em 0}code{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;font-size:.92em;background:#f2f2f4;padding:.1em .3em;border-radius:4px}\
pre{background:#f2f2f4;padding:1rem;border-radius:8px;overflow:auto}pre code{background:none;padding:0}\
blockquote{border-left:3px solid #c9c9cf;margin:1em 0;padding:.1em 1em;color:#4b4b52}\
.callout{border:1px solid #d7d7de;border-left:4px solid #8b7cf6;border-radius:8px;padding:.75em 1em;margin:1em 0;background:#fafafd}\
.callout-tip{border-left-color:#3b9d6b}.callout-warning{border-left-color:#c6912e}.callout-danger{border-left-color:#c64a46}\
table{border-collapse:collapse;width:100%;margin:1em 0}th,td{border:1px solid #d7d7de;padding:.4em .6em;text-align:left;vertical-align:top}\
th{background:#f5f5f7}hr{border:0;border-top:1px solid #d7d7de;margin:2em 0}\
ul.task-list{list-style:none;padding-left:1.2em}li.done{color:#6b6b72}\
details{margin:1em 0}summary{cursor:pointer;font-weight:600}\
figure{margin:1em 0}img{max-width:100%;height:auto;border-radius:8px}\
.page-embed,.bookmark{font-size:.95em}.page-embed{color:#55555e}\
";

fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Only http(s), mailto, fragment and relative URLs survive into export HTML.
fn safe_html_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.len() > 4096
        || trimmed
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
        || trimmed.contains('\\')
    {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let safe = lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:")
        || lower.starts_with('#')
        || (!lower.contains(':') && !lower.starts_with("//"))
        || safe_data_image_uri(trimmed);
    safe.then(|| html_escape(trimmed))
}

/// Inline base64 raster images the desktop embeds (no SVG or remote data).
fn safe_data_image_uri(raw: &str) -> bool {
    let Some(rest) = raw.strip_prefix("data:") else {
        return false;
    };
    let Some((meta, data)) = rest.split_once(',') else {
        return false;
    };
    matches!(
        meta,
        "image/png;base64" | "image/jpeg;base64" | "image/gif;base64" | "image/webp;base64"
    ) && !data.is_empty()
        && data
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '/' | '='))
}

fn html_attr(node: &ProseMirrorNode, key: &str) -> String {
    attr_text(node, key)
}

/// Attachment nodes store a host-local absolute path so the app can open the
/// file, but exports must not leak user directories. Vault-managed paths export
/// relative to the app data root (`attachments/<doc>/<name>`); any other
/// absolute path degrades to its basename.
fn export_attachment_path(path: &str) -> String {
    let normalized = path.trim().replace('\\', "/");
    if normalized.is_empty() {
        return normalized;
    }
    if normalized.starts_with("attachments/") {
        return normalized;
    }
    if let Some(index) = normalized.find("/attachments/") {
        return normalized[index + 1..].to_owned();
    }
    let absolute =
        normalized.starts_with('/') || (normalized.len() >= 2 && normalized.as_bytes()[1] == b':');
    if absolute {
        normalized
            .rsplit('/')
            .find(|part| !part.is_empty())
            .unwrap_or("")
            .to_owned()
    } else {
        normalized
    }
}

/// Markdown link destination for a local attachment path. Paths with spaces
/// or parentheses are wrapped in angle brackets so the link stays valid.
fn markdown_link_destination(path: &str) -> String {
    if path
        .chars()
        .any(|ch| ch.is_whitespace() || matches!(ch, '(' | ')' | '<' | '>'))
    {
        format!("<{}>", path.replace('<', "%3C").replace('>', "%3E"))
    } else {
        path.to_owned()
    }
}

/// Attachment paths are local filesystem paths, not web URLs. Allow paths that
/// `safe_html_url` rejects only for their whitespace/backslashes, while still
/// refusing control characters, attribute breakouts and script schemes.
fn safe_file_href(path: &str) -> Option<String> {
    if let Some(safe) = safe_html_url(path) {
        return Some(safe);
    }
    let trimmed = path.trim();
    let lower = trimmed.to_ascii_lowercase();
    let unsafe_scheme = ["javascript:", "data:", "vbscript:", "blob:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme));
    let valid = !trimmed.is_empty()
        && trimmed.len() <= 4096
        && !unsafe_scheme
        && !trimmed
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '"' | '\'' | '<' | '>'));
    valid.then(|| html_escape(trimmed))
}

fn inline_html(node: &ProseMirrorNode) -> String {
    let mut out = String::new();
    for child in node.children() {
        if let Some(text) = &child.text {
            let mut piece = html_escape(text);
            let marks = child.marks.as_deref().unwrap_or(&[]);
            let has = |kind: &str| marks.iter().any(|mark| mark.mark_type == kind);
            if has("code") {
                piece = format!("<code>{piece}</code>");
            }
            if has("strike") {
                piece = format!("<s>{piece}</s>");
            }
            if has("italic") {
                piece = format!("<em>{piece}</em>");
            }
            if has("bold") {
                piece = format!("<strong>{piece}</strong>");
            }
            if let Some(href) = marks
                .iter()
                .find(|mark| mark.mark_type == "link")
                .and_then(|mark| mark.attrs.as_ref())
                .and_then(|attrs| attrs.get("href"))
                .and_then(serde_json::Value::as_str)
                .and_then(safe_html_url)
            {
                piece = format!("<a href=\"{href}\">{piece}</a>");
            }
            out.push_str(&piece);
        } else if child.node_type == "hardBreak" {
            out.push_str("<br>\n");
        } else {
            out.push_str(&inline_html(child));
        }
    }
    out
}

fn write_html_block(node: &ProseMirrorNode, out: &mut String) {
    match node.node_type.as_str() {
        "heading" => {
            let level = node
                .attrs
                .as_ref()
                .and_then(|attrs| attrs.get("level"))
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(1)
                .clamp(1, 6) as usize;
            out.push_str(&format!("<h{level}>"));
            out.push_str(&inline_html(node));
            out.push_str(&format!("</h{level}>\n"));
        }
        "paragraph" => {
            out.push_str("<p>");
            out.push_str(&inline_html(node));
            out.push_str("</p>\n");
        }
        "codeBlock" => {
            let language = sanitize_code_language(&attr_text(node, "language"));
            if language.is_empty() {
                out.push_str("<pre><code>");
            } else {
                out.push_str(&format!("<pre><code class=\"language-{language}\">"));
            }
            out.push_str(&html_escape(&node.inline_text()));
            out.push_str("</code></pre>\n");
        }
        "bulletList" | "orderedList" | "taskList" => write_html_list(node, out),
        "blockquote" => {
            out.push_str("<blockquote>\n");
            for child in node.children() {
                write_html_block(child, out);
            }
            out.push_str("</blockquote>\n");
        }
        "callout" => {
            let kind = match attr_text(node, "type").to_lowercase().as_str() {
                "tip" => "tip",
                "warning" => "warning",
                "danger" => "danger",
                _ => "info",
            };
            out.push_str(&format!("<aside class=\"callout callout-{kind}\">\n"));
            for child in node.children() {
                write_html_block(child, out);
            }
            out.push_str("</aside>\n");
        }
        "toggleBlock" => {
            let summary = node
                .children()
                .iter()
                .find(|child| child.node_type == "toggleSummary")
                .or_else(|| node.children().first());
            let collapsed = node
                .attrs
                .as_ref()
                .and_then(|attrs| attrs.get("collapsed"))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            out.push_str("<details");
            if !collapsed {
                out.push_str(" open");
            }
            out.push_str(">\n<summary>");
            if let Some(summary) = summary {
                out.push_str(&inline_html(summary));
            }
            out.push_str("</summary>\n");
            for child in node.children() {
                if child.node_type != "toggleSummary" {
                    write_html_block(child, out);
                }
            }
            out.push_str("</details>\n");
        }
        "horizontalRule" => out.push_str("<hr>\n"),
        "table" => write_html_table(node, out),
        "database" => write_html_database(node, out),
        "pageEmbed" => {
            let title = attr_text(node, "title");
            let title = if title.trim().is_empty() {
                "Untitled"
            } else {
                title.trim()
            };
            out.push_str("<p class=\"page-embed\">[[");
            out.push_str(&html_escape(title));
            out.push_str("]]</p>\n");
        }
        "video" => {
            let url = attr_text(node, "url");
            let title = attr_text(node, "title");
            let label = if title.trim().is_empty() {
                "Video".to_owned()
            } else {
                title.trim().to_owned()
            };
            out.push_str("<figure class=\"video\">");
            if let Some(href) = safe_html_url(&url) {
                out.push_str(&format!("<a href=\"{href}\">▶ {}</a>", html_escape(&label)));
            } else {
                out.push_str(&format!("▶ {}", html_escape(&label)));
            }
            out.push_str("</figure>\n");
        }
        "bookmark" => {
            let url = attr_text(node, "url");
            let title = attr_text(node, "title");
            let title = if title.trim().is_empty() {
                url.clone()
            } else {
                title
            };
            out.push_str("<p class=\"bookmark\">");
            if let Some(href) = safe_html_url(&url) {
                out.push_str(&format!("<a href=\"{href}\">{}</a>", html_escape(&title)));
            } else {
                out.push_str(&html_escape(&title));
            }
            out.push_str("</p>\n");
        }
        "image" => {
            let alt = html_attr(node, "alt");
            let src = html_attr(node, "src");
            if let Some(src) = safe_html_url(&src) {
                out.push_str(&format!(
                    "<figure><img src=\"{src}\" alt=\"{}\" loading=\"lazy\"></figure>\n",
                    html_escape(&alt)
                ));
            } else {
                out.push_str(&format!("<p>[Image: {}]</p>\n", html_escape(&alt)));
            }
        }
        "file" => {
            let name = html_attr(node, "name");
            let name = if name.trim().is_empty() {
                "Attached file".to_owned()
            } else {
                name
            };
            let path = export_attachment_path(&html_attr(node, "path"));
            out.push_str("<div data-file=\"\">");
            if let Some(href) = safe_file_href(&path) {
                out.push_str(&format!("<a href=\"{href}\">📎 {}</a>", html_escape(&name)));
            } else {
                out.push_str(&format!("📎 {}", html_escape(&name)));
            }
            out.push_str("</div>\n");
        }
        _ => {
            if node.children().is_empty() {
                let text = inline_html(node);
                if !text.is_empty() {
                    out.push_str("<p>");
                    out.push_str(&text);
                    out.push_str("</p>\n");
                }
            } else {
                for child in node.children() {
                    write_html_block(child, out);
                }
            }
        }
    }
}

fn write_html_list(node: &ProseMirrorNode, out: &mut String) {
    let ordered = node.node_type == "orderedList";
    let task = node.node_type == "taskList";
    if ordered {
        let start = node
            .attrs
            .as_ref()
            .and_then(|attrs| attrs.get("start"))
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(1);
        if start != 1 {
            out.push_str(&format!("<ol start=\"{start}\">\n"));
        } else {
            out.push_str("<ol>\n");
        }
    } else if task {
        out.push_str("<ul class=\"task-list\">\n");
    } else {
        out.push_str("<ul>\n");
    }
    for item in node.children() {
        let checked = item
            .attrs
            .as_ref()
            .and_then(|attrs| attrs.get("checked"))
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        if task {
            out.push_str(if checked {
                "<li class=\"done\">"
            } else {
                "<li>"
            });
            out.push_str(if checked {
                "<input type=\"checkbox\" disabled checked> "
            } else {
                "<input type=\"checkbox\" disabled> "
            });
        } else {
            out.push_str("<li>");
        }
        for child in item.children() {
            if child.is_text_block() {
                out.push_str(&inline_html(child));
            } else if matches!(
                child.node_type.as_str(),
                "bulletList" | "orderedList" | "taskList"
            ) {
                out.push('\n');
                write_html_list(child, out);
            } else {
                out.push('\n');
                write_html_block(child, out);
            }
        }
        out.push_str("</li>\n");
    }
    out.push_str(if ordered { "</ol>\n" } else { "</ul>\n" });
}

fn write_html_table(node: &ProseMirrorNode, out: &mut String) {
    out.push_str("<table>\n");
    for (row_index, row) in node.children().iter().enumerate() {
        out.push_str("<tr>");
        for cell in row.children() {
            let tag = if row_index == 0 || cell.node_type == "tableHeader" {
                "th"
            } else {
                "td"
            };
            out.push('<');
            out.push_str(tag);
            out.push('>');
            for child in cell.children() {
                if child.is_text_block() {
                    out.push_str(&inline_html(child));
                } else {
                    write_html_block(child, out);
                }
            }
            out.push_str("</");
            out.push_str(tag);
            out.push('>');
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</table>\n");
}

fn write_html_database(node: &ProseMirrorNode, out: &mut String) {
    let Some(database) = crate::database::parse(&attr_text(node, "data")) else {
        return;
    };
    if database.columns.is_empty() {
        return;
    }
    out.push_str("<table class=\"database\">\n<thead><tr>");
    for column in &database.columns {
        out.push_str("<th>");
        out.push_str(&html_escape(if column.name.trim().is_empty() {
            "Column"
        } else {
            column.name.trim()
        }));
        out.push_str("</th>");
    }
    out.push_str("</tr></thead>\n<tbody>\n");
    for row in &database.rows {
        out.push_str("<tr>");
        for column in &database.columns {
            let value = row.cells.get(&column.id);
            out.push_str("<td>");
            if crate::database::is_checkbox(column) {
                if crate::database::cell_checked(value) {
                    out.push_str("<input type=\"checkbox\" disabled checked>");
                } else {
                    out.push_str("<input type=\"checkbox\" disabled>");
                }
            } else {
                out.push_str(&html_escape(&crate::database::cell_text(value)));
            }
            out.push_str("</td>");
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</tbody>\n</table>\n");
}

fn write_list(node: &ProseMirrorNode, depth: usize, out: &mut String) {
    let ordered = node.node_type == "orderedList";
    let task = node.node_type == "taskList";
    let indent = "  ".repeat(depth);
    for (index, item) in node.children().iter().enumerate() {
        let marker = if task {
            let checked = item
                .attrs
                .as_ref()
                .and_then(|attrs| attrs.get("checked"))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            if checked { "- [x] " } else { "- [ ] " }.to_owned()
        } else if ordered {
            format!("{}. ", index + 1)
        } else {
            "- ".to_owned()
        };
        let mut text = String::new();
        let mut nested = Vec::new();
        for child in item.children() {
            if child.is_text_block() {
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(&inline_markdown(child));
            } else {
                nested.push(child);
            }
        }
        out.push_str(&indent);
        out.push_str(&marker);
        out.push_str(&text);
        out.push('\n');
        for child in nested {
            if matches!(
                child.node_type.as_str(),
                "bulletList" | "orderedList" | "taskList"
            ) {
                write_list(child, depth + 1, out);
            } else {
                write_block(child, depth + 1, out);
            }
        }
    }
    if depth == 0 {
        out.push('\n');
    }
}

fn write_table(node: &ProseMirrorNode, out: &mut String) {
    let rows: Vec<Vec<String>> = node
        .children()
        .iter()
        .map(|row| {
            row.children()
                .iter()
                .map(|cell| {
                    cell.children()
                        .iter()
                        .map(inline_markdown)
                        .collect::<Vec<_>>()
                        .join(" ")
                        .replace('\n', " ")
                        .trim()
                        .to_owned()
                })
                .collect()
        })
        .collect();
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if columns == 0 {
        return;
    }
    for (row_index, row) in rows.iter().enumerate() {
        out.push('|');
        for column in 0..columns {
            out.push(' ');
            out.push_str(row.get(column).map(String::as_str).unwrap_or(""));
            out.push_str(" |");
        }
        out.push('\n');
        if row_index == 0 {
            out.push('|');
            for _ in 0..columns {
                out.push_str(" --- |");
            }
            out.push('\n');
        }
    }
    out.push('\n');
}

fn inline_markdown(node: &ProseMirrorNode) -> String {
    let mut out = String::new();
    for child in node.children() {
        if let Some(text) = &child.text {
            let marks = child.marks.as_deref().unwrap_or(&[]);
            let has = |kind: &str| marks.iter().any(|mark| mark.mark_type == kind);
            if has("code") {
                out.push('`');
                out.push_str(text);
                out.push('`');
                continue;
            }
            let href = marks
                .iter()
                .find(|mark| mark.mark_type == "link")
                .and_then(|mark| mark.attrs.as_ref())
                .and_then(|attrs| attrs.get("href"))
                .and_then(serde_json::Value::as_str);
            let mut piece = text.clone();
            if has("strike") {
                piece = format!("~~{piece}~~");
            }
            if has("bold") {
                piece = format!("**{piece}**");
            }
            if has("italic") {
                piece = format!("*{piece}*");
            }
            if let Some(href) = href {
                piece = format!("[{piece}]({href})");
            }
            out.push_str(&piece);
        } else if child.node_type == "hardBreak" {
            out.push('\n');
        } else {
            out.push_str(&inline_markdown(child));
        }
    }
    out
}

fn attr_text(node: &ProseMirrorNode, key: &str) -> String {
    node.attrs
        .as_ref()
        .and_then(|attrs| attrs.get(key))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned()
}

fn heading_level(line: &str) -> Option<(u8, &str)> {
    let trimmed = line.trim_start();
    let hashes = trimmed.chars().take_while(|ch| *ch == '#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = trimmed[hashes..].strip_prefix(' ')?;
    Some((hashes as u8, rest))
}

fn is_rule(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed == "---" || trimmed == "***" || trimmed == "___"
}

fn bullet_text(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    for prefix in ["- ", "* ", "+ "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return Some(rest);
        }
    }
    None
}

fn ordered_text(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let digits = trimmed.chars().take_while(|ch| ch.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    trimmed[digits..].strip_prefix(". ")
}

fn task_state(text: &str) -> Option<(bool, &str)> {
    if let Some(rest) = text.strip_prefix("[ ] ") {
        return Some((false, rest));
    }
    if let Some(rest) = text
        .strip_prefix("[x] ")
        .or_else(|| text.strip_prefix("[X] "))
    {
        return Some((true, rest));
    }
    None
}

/// Normalise a code-block language for fences and the HTML `language-*`
/// class: first token only, lowercase, ASCII letters/digits plus `+ # - _ .`,
/// capped at 24 chars. Empty means plain text (no info string).
fn sanitize_code_language(raw: &str) -> String {
    raw.split_whitespace()
        .next()
        .unwrap_or("")
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '#' | '-' | '_' | '.'))
        .take(24)
        .collect::<String>()
        .to_ascii_lowercase()
}

fn table_row(line: &str) -> Vec<String> {
    line.trim()
        .trim_start_matches('|')
        .trim_end_matches('|')
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect()
}

fn is_table_separator(line: &str) -> bool {
    let trimmed = line.trim();
    if !trimmed.contains('-') {
        return false;
    }
    trimmed
        .chars()
        .all(|ch| matches!(ch, '|' | '-' | ':' | ' '))
}

fn starts_block(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.is_empty()
        || trimmed.starts_with("```")
        || heading_level(line).is_some()
        || is_rule(line)
        || trimmed.starts_with('>')
        || trimmed.starts_with("<details")
        || bullet_text(line).is_some()
        || ordered_text(line).is_some()
        || trimmed.starts_with('|')
        || (trimmed.starts_with("![") && trimmed.contains("](") && trimmed.ends_with(')'))
}

fn table_node_row(cells: Vec<String>, header: bool) -> ProseMirrorNode {
    ProseMirrorNode {
        node_type: "tableRow".to_owned(),
        attrs: None,
        content: Some(
            cells
                .into_iter()
                .map(|cell| ProseMirrorNode {
                    node_type: if header {
                        "tableHeader".to_owned()
                    } else {
                        "tableCell".to_owned()
                    },
                    attrs: None,
                    content: Some(vec![ProseMirrorNode {
                        node_type: "paragraph".to_owned(),
                        attrs: None,
                        content: Some(parse_inline(&cell)),
                        marks: None,
                        text: None,
                    }]),
                    marks: None,
                    text: None,
                })
                .collect(),
        ),
        marks: None,
        text: None,
    }
}

fn parse_blocks(lines: &[&str], depth: usize) -> (Vec<ProseMirrorNode>, usize) {
    let mut content = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            index += 1;
            continue;
        }
        if trimmed.starts_with("```") {
            let language = sanitize_code_language(trimmed.trim_start_matches("```"));
            index += 1;
            let mut code = String::new();
            while index < lines.len() && !lines[index].trim_start().starts_with("```") {
                if !code.is_empty() {
                    code.push('\n');
                }
                code.push_str(lines[index]);
                index += 1;
            }
            if index < lines.len() {
                index += 1;
            }
            let node = ProseMirrorNode {
                node_type: "codeBlock".to_owned(),
                attrs: (!language.is_empty()).then(|| serde_json::json!({ "language": language })),
                content: (!code.is_empty()).then(|| vec![ProseMirrorNode::text_node(code, None)]),
                marks: None,
                text: None,
            };
            content.push(node);
            continue;
        }
        if let Some((level, text)) = heading_level(line) {
            content.push(ProseMirrorNode {
                node_type: "heading".to_owned(),
                attrs: Some(serde_json::json!({ "level": level })),
                content: Some(parse_inline(text)),
                marks: None,
                text: None,
            });
            index += 1;
            continue;
        }
        if is_rule(line) {
            content.push(ProseMirrorNode {
                node_type: "horizontalRule".to_owned(),
                attrs: None,
                content: None,
                marks: None,
                text: None,
            });
            index += 1;
            continue;
        }
        if trimmed.starts_with("<details") {
            let collapsed = trimmed.to_lowercase().contains("data-collapsed=\"true\"")
                || trimmed.to_lowercase().contains("data-collapsed='true'");
            index += 1;
            let mut summary = String::new();
            if index < lines.len() {
                let candidate = lines[index].trim();
                if let Some(rest) = candidate.strip_prefix("<summary>") {
                    if let Some(text) = rest.strip_suffix("</summary>") {
                        summary = text.to_owned();
                        index += 1;
                    }
                }
            }
            let mut inner = Vec::new();
            while index < lines.len() {
                let line = lines[index];
                if line.trim().starts_with("</details") {
                    index += 1;
                    break;
                }
                inner.push(line);
                index += 1;
            }
            let mut children = if depth < 16 {
                parse_blocks(&inner, depth + 1).0
            } else {
                vec![ProseMirrorNode {
                    node_type: "paragraph".to_owned(),
                    attrs: None,
                    content: Some(parse_inline(&inner.join(" "))),
                    marks: None,
                    text: None,
                }]
            };
            if children.is_empty() {
                children.push(ProseMirrorNode::paragraph(Vec::new()));
            }
            let mut content_nodes = vec![ProseMirrorNode {
                node_type: "toggleSummary".to_owned(),
                attrs: None,
                content: Some(parse_inline(&summary)),
                marks: None,
                text: None,
            }];
            content_nodes.extend(children);
            content.push(ProseMirrorNode {
                node_type: "toggleBlock".to_owned(),
                attrs: Some(serde_json::json!({ "collapsed": collapsed })),
                content: Some(content_nodes),
                marks: None,
                text: None,
            });
            continue;
        }
        if trimmed.starts_with('>') {
            let mut inner = Vec::new();
            while index < lines.len() {
                let quote = lines[index].trim_start();
                let Some(rest) = quote.strip_prefix('>') else {
                    break;
                };
                inner.push(rest.strip_prefix(' ').unwrap_or(rest));
                index += 1;
            }
            let marker = inner
                .first()
                .map(|line| line.trim())
                .and_then(|line| line.strip_prefix("[!"))
                .and_then(|line| line.strip_suffix(']'))
                .map(|kind| match kind.to_lowercase().as_str() {
                    "tip" => "tip",
                    "warning" => "warning",
                    "danger" => "danger",
                    _ => "info",
                });
            let body_lines: &[&str] = if marker.is_some() && !inner.is_empty() {
                &inner[1..]
            } else {
                &inner
            };
            let mut children = if depth < 16 {
                parse_blocks(body_lines, depth + 1).0
            } else {
                vec![ProseMirrorNode {
                    node_type: "paragraph".to_owned(),
                    attrs: None,
                    content: Some(parse_inline(&body_lines.join(" "))),
                    marks: None,
                    text: None,
                }]
            };
            if children.is_empty() {
                children.push(ProseMirrorNode::paragraph(Vec::new()));
            }
            content.push(if let Some(kind) = marker {
                ProseMirrorNode {
                    node_type: "callout".to_owned(),
                    attrs: Some(serde_json::json!({ "type": kind })),
                    content: Some(children),
                    marks: None,
                    text: None,
                }
            } else {
                ProseMirrorNode {
                    node_type: "blockquote".to_owned(),
                    attrs: None,
                    content: Some(children),
                    marks: None,
                    text: None,
                }
            });
            continue;
        }
        if trimmed.starts_with('|')
            && index + 1 < lines.len()
            && is_table_separator(lines[index + 1])
        {
            let mut rows = vec![table_node_row(table_row(trimmed), true)];
            index += 2;
            while index < lines.len() {
                let row_line = lines[index].trim();
                if !row_line.starts_with('|') || is_table_separator(row_line) {
                    break;
                }
                rows.push(table_node_row(table_row(row_line), false));
                index += 1;
            }
            content.push(ProseMirrorNode {
                node_type: "table".to_owned(),
                attrs: None,
                content: Some(rows),
                marks: None,
                text: None,
            });
            continue;
        }
        if trimmed.starts_with("![") && trimmed.contains("](") && trimmed.ends_with(')') {
            let close = trimmed.find("](").unwrap_or(0);
            let alt = &trimmed[2..close];
            let src = &trimmed[close + 2..trimmed.len() - 1];
            content.push(ProseMirrorNode {
                node_type: "image".to_owned(),
                attrs: Some(serde_json::json!({ "alt": alt, "src": src })),
                content: None,
                marks: None,
                text: None,
            });
            index += 1;
            continue;
        }
        if let Some(entry) = list_line(line) {
            if let Some(list) = parse_list(lines, &mut index, entry.indent) {
                content.push(list);
                continue;
            }
        }
        // Paragraph: join soft-wrapped lines until the next block or blank line.
        let mut paragraph = trimmed.to_owned();
        index += 1;
        while index < lines.len() && !starts_block(lines[index]) {
            paragraph.push(' ');
            paragraph.push_str(lines[index].trim());
            index += 1;
        }
        content.push(ProseMirrorNode {
            node_type: "paragraph".to_owned(),
            attrs: None,
            content: Some(parse_inline(&paragraph)),
            marks: None,
            text: None,
        });
    }
    (content, index)
}

#[derive(Clone, Copy)]
struct ListLine<'a> {
    indent: usize,
    kind: &'static str,
    checked: bool,
    text: &'a str,
}

/// Recognise one task/bullet/ordered list line and count its leading indent
/// (spaces count 1, tabs count 2) so nested lists round-trip.
fn list_line<'a>(line: &'a str) -> Option<ListLine<'a>> {
    let indent: usize = line
        .chars()
        .take_while(|ch| *ch == ' ' || *ch == '\t')
        .map(|ch| if ch == '\t' { 2 } else { 1 })
        .sum();
    if let Some(text) = bullet_text(line) {
        if let Some((checked, rest)) = task_state(text) {
            return Some(ListLine {
                indent,
                kind: "taskList",
                checked,
                text: rest,
            });
        }
        return Some(ListLine {
            indent,
            kind: "bulletList",
            checked: false,
            text,
        });
    }
    ordered_text(line).map(|text| ListLine {
        indent,
        kind: "orderedList",
        checked: false,
        text,
    })
}

/// Parse one list at `indent`, including nested lists at deeper indentation
/// as children of the preceding item. Kinds may change per nesting level.
fn parse_list(lines: &[&str], index: &mut usize, indent: usize) -> Option<ProseMirrorNode> {
    let first = list_line(lines.get(*index)?)?;
    if first.indent != indent {
        return None;
    }
    let kind = first.kind;
    let task = kind == "taskList";
    let mut items = Vec::new();
    while *index < lines.len() {
        let Some(entry) = list_line(lines[*index]) else {
            break;
        };
        if entry.indent != indent || entry.kind != kind {
            break;
        }
        *index += 1;
        let mut children = vec![ProseMirrorNode {
            node_type: "paragraph".to_owned(),
            attrs: None,
            content: Some(parse_inline(entry.text)),
            marks: None,
            text: None,
        }];
        while *index < lines.len() {
            let Some(next) = list_line(lines[*index]) else {
                break;
            };
            if next.indent <= indent {
                break;
            }
            let Some(nested) = parse_list(lines, index, next.indent) else {
                break;
            };
            children.push(nested);
        }
        items.push(ProseMirrorNode {
            node_type: if task { "taskItem" } else { "listItem" }.to_owned(),
            attrs: task.then(|| serde_json::json!({ "checked": entry.checked })),
            content: Some(children),
            marks: None,
            text: None,
        });
    }
    Some(ProseMirrorNode {
        node_type: kind.to_owned(),
        attrs: None,
        content: Some(items),
        marks: None,
        text: None,
    })
}

fn parse_inline(text: &str) -> Vec<ProseMirrorNode> {
    let mut out = Vec::new();
    parse_inline_into(text, &[], &mut out);
    out
}

fn mark_with(marks: &[ProseMirrorMark], kind: &str) -> Vec<ProseMirrorMark> {
    let mut active = marks.to_vec();
    active.push(ProseMirrorMark::new(kind));
    active
}

fn parse_inline_into(text: &str, marks: &[ProseMirrorMark], out: &mut Vec<ProseMirrorNode>) {
    parse_inline_depth(text, marks, out, 0);
}

fn parse_inline_depth(
    text: &str,
    marks: &[ProseMirrorMark],
    out: &mut Vec<ProseMirrorNode>,
    depth: usize,
) {
    if depth >= 24 {
        let mut literal = text.to_owned();
        flush_plain(&mut literal, marks, out);
        return;
    }
    let mut index = 0;
    let mut plain = String::new();
    while index < text.len() {
        let rest = &text[index..];
        if let Some(after) = rest.strip_prefix('`') {
            if let Some(close) = after.find('`') {
                flush_plain(&mut plain, marks, out);
                let inner = &after[..close];
                let mut active = marks.to_vec();
                if !active.iter().any(|mark| mark.mark_type == "code") {
                    active.push(ProseMirrorMark::new("code"));
                }
                out.push(ProseMirrorNode::text_node(inner, Some(active)));
                index += 1 + close + 1;
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix('[') {
            if let Some(close_label) = after.find("](") {
                let after_link = &after[close_label + 2..];
                if let Some(close_url) = after_link.find(')') {
                    let label = &after[..close_label];
                    let href = &after_link[..close_url];
                    flush_plain(&mut plain, marks, out);
                    let mut active = marks.to_vec();
                    active.push(ProseMirrorMark::with_attrs(
                        "link",
                        serde_json::json!({ "href": href }),
                    ));
                    parse_inline_depth(label, &active, out, depth + 1);
                    index += 1 + close_label + 2 + close_url + 1;
                    continue;
                }
            }
        }
        if let Some(after) = rest.strip_prefix("~~") {
            if let Some(close) = after.find("~~") {
                flush_plain(&mut plain, marks, out);
                parse_inline_depth(&after[..close], &mark_with(marks, "strike"), out, depth + 1);
                index += 2 + close + 2;
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix("***") {
            if let Some(close) = after.find("***") {
                flush_plain(&mut plain, marks, out);
                let mut active = mark_with(marks, "bold");
                active.push(ProseMirrorMark::new("italic"));
                parse_inline_depth(&after[..close], &active, out, depth + 1);
                index += 3 + close + 3;
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix("**") {
            if let Some(close) = after.find("**") {
                flush_plain(&mut plain, marks, out);
                parse_inline_depth(&after[..close], &mark_with(marks, "bold"), out, depth + 1);
                index += 2 + close + 2;
                continue;
            }
        }
        let italic = rest
            .strip_prefix('*')
            .map(|after| (after, "*"))
            .or_else(|| rest.strip_prefix('_').map(|after| (after, "_")));
        if let Some((after, delimiter)) = italic {
            if let Some(close) = after.find(delimiter) {
                flush_plain(&mut plain, marks, out);
                parse_inline_depth(&after[..close], &mark_with(marks, "italic"), out, depth + 1);
                index += 1 + close + 1;
                continue;
            }
        }
        let ch = rest.chars().next().expect("non-empty remainder");
        plain.push(ch);
        index += ch.len_utf8();
    }
    flush_plain(&mut plain, marks, out);
}

fn flush_plain(plain: &mut String, marks: &[ProseMirrorMark], out: &mut Vec<ProseMirrorNode>) {
    if plain.is_empty() {
        return;
    }
    let text = std::mem::take(plain);
    out.push(ProseMirrorNode::text_node(
        text,
        (!marks.is_empty()).then(|| marks.to_vec()),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_blocks_and_marks_as_markdown() {
        let doc = from_markdown(
            "# Title\n\nHello **bold** and *soft* with ~~old~~ and `code`.\n\n- one\n- two\n\n1. first\n2. second\n\n- [ ] todo\n- [x] done\n\n> quoted\n\n```\nlet x = 1;\n```\n\n---\n",
        );
        let markdown = to_markdown(&doc);
        assert!(markdown.starts_with("# Title\n\n"));
        assert!(markdown.contains("Hello **bold** and *soft* with ~~old~~ and `code`."));
        assert!(markdown.contains("- one\n- two"));
        assert!(markdown.contains("1. first\n2. second"));
        assert!(markdown.contains("- [ ] todo\n- [x] done"));
        assert!(markdown.contains("> quoted"));
        assert!(markdown.contains("```\nlet x = 1;\n```"));
        assert!(markdown.contains("---"));
        let nested = from_markdown("***both***");
        assert_eq!(to_markdown(&nested), "***both***");
        let text = &nested.content[0].children()[0];
        let marks = text.marks.as_deref().expect("nested marks");
        assert!(marks.iter().any(|mark| mark.mark_type == "bold"));
        assert!(marks.iter().any(|mark| mark.mark_type == "italic"));

        let bookmark = ProseMirrorDoc {
            node_type: "doc".to_owned(),
            content: vec![ProseMirrorNode {
                node_type: "bookmark".to_owned(),
                attrs: Some(serde_json::json!({
                    "url": "https://example.com",
                    "title": "Example"
                })),
                content: None,
                marks: None,
                text: None,
            }],
        };
        assert_eq!(to_markdown(&bookmark), "[Example](https://example.com)");

        let embed = ProseMirrorDoc {
            node_type: "doc".to_owned(),
            content: vec![ProseMirrorNode {
                node_type: "pageEmbed".to_owned(),
                attrs: Some(serde_json::json!({
                    "docId": "doc-1",
                    "title": "Linked page"
                })),
                content: None,
                marks: None,
                text: None,
            }],
        };
        assert_eq!(to_markdown(&embed), "[[Linked page]]");

        let database = ProseMirrorNode {
            node_type: "database".to_owned(),
            attrs: Some(serde_json::json!({
                "data": r#"{"columns":[{"id":"c1","name":"Name","type":"text"},{"id":"c2","name":"Done","type":"checkbox"}],"rows":[{"id":"r1","cells":{"c1":"Ship it","c2":true}}]}"#,
                "sourceId": ""
            })),
            content: None,
            marks: None,
            text: None,
        };
        let exported = to_markdown(&ProseMirrorDoc {
            node_type: "doc".to_owned(),
            content: vec![database],
        });
        assert!(exported.contains("| Name | Done |"));
        assert!(exported.contains("| Ship it | x |"));
    }

    #[test]
    fn round_trips_headings_lists_tables_and_links() {
        let source = "# Heading\n\n- [ ] task\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n\n[site](https://example.com)";
        let doc = from_markdown(source);
        let markdown = to_markdown(&doc);
        let again = from_markdown(&markdown);
        assert_eq!(to_markdown(&again), markdown);
        assert!(markdown.contains("| A | B |"));
        assert!(markdown.contains("[site](https://example.com)"));

        let callout = from_markdown("> [!WARNING]\n> Careful **now**\n>\n> - step");
        assert_eq!(callout.content[0].node_type, "callout");
        assert_eq!(
            callout.content[0]
                .attrs
                .as_ref()
                .and_then(|attrs| attrs.get("type"))
                .and_then(serde_json::Value::as_str),
            Some("warning")
        );
        let rendered = to_markdown(&callout);
        assert!(rendered.starts_with("> [!WARNING]\n"));
        assert_eq!(from_markdown(&rendered).content[0].node_type, "callout");

        let toggle = from_markdown(
            "<details data-collapsed=\"true\">\n<summary>Details</summary>\n\nBody **bold**\n</details>",
        );
        assert_eq!(toggle.content[0].node_type, "toggleBlock");
        assert_eq!(
            toggle.content[0]
                .attrs
                .as_ref()
                .and_then(|attrs| attrs.get("collapsed"))
                .and_then(serde_json::Value::as_bool),
            Some(true)
        );
        assert_eq!(toggle.content[0].children()[0].node_type, "toggleSummary");
        let rendered_toggle = to_markdown(&toggle);
        assert!(rendered_toggle.contains("<details data-collapsed=\"true\">"));
        assert!(rendered_toggle.contains("<summary>Details</summary>"));
        assert_eq!(
            from_markdown(&rendered_toggle).content[0].node_type,
            "toggleBlock"
        );
    }

    #[test]
    fn deeply_nested_markup_does_not_overflow() {
        let stars = "*".repeat(4000);
        let doc = from_markdown(&stars);
        assert_eq!(doc.content.len(), 1);
        let quotes = format!("{} deep", "> ".repeat(400));
        let doc = from_markdown(&quotes);
        assert_eq!(doc.content.len(), 1);
        assert!(!to_markdown(&doc).is_empty());
    }

    #[test]
    fn html_allows_only_embedded_raster_data_uris() {
        for uri in [
            "data:image/png;base64,AAAA",
            "data:image/jpeg;base64,AAAA",
            "data:image/gif;base64,AAAA",
            "data:image/webp;base64,AAAA",
        ] {
            assert!(safe_data_image_uri(uri), "{uri}");
        }
        for uri in [
            "data:image/svg+xml;base64,AAAA",
            "data:text/html;base64,AAAA",
            "data:image/png;base64,",
            "data:image/png;base64,AA AA",
            "data:image/bmp;base64,AAAA",
        ] {
            assert!(!safe_data_image_uri(uri), "{uri}");
        }
    }

    #[test]
    fn exports_html_with_escaping_and_safe_links() {
        let mut doc = from_markdown(
            "# Title <x>\n\nHello **bold** and *soft* and `code` and [link](https://example.com/a?x=1&y=2).\n\n- one\n\n- [ ] todo\n- [x] done\n\n```\n<script>alert(1)</script>\n```\n\n---\n",
        );
        let extra = ProseMirrorDoc::from_json_str(
            r#"{"type":"doc","content":[
                {"type":"bookmark","attrs":{"url":"https://example.com/a?x=1&y=2","title":"Site <b>"}},
                {"type":"bookmark","attrs":{"url":"javascript:alert(1)","title":"Bad"}},
                {"type":"pageEmbed","attrs":{"docId":"d","title":"Linked & page"}},
                {"type":"callout","attrs":{"type":"warning"},"content":[{"type":"paragraph","content":[{"type":"text","text":"Careful"}]}]},
                {"type":"toggleBlock","attrs":{"collapsed":true},"content":[
                    {"type":"toggleSummary","content":[{"type":"text","text":"More"}]},
                    {"type":"paragraph","content":[{"type":"text","text":"Inside"}]}
                ]},
                {"type":"table","content":[
                    {"type":"tableRow","content":[
                        {"type":"tableHeader","content":[{"type":"paragraph","content":[{"type":"text","text":"A"}]}]},
                        {"type":"tableHeader","content":[{"type":"paragraph","content":[{"type":"text","text":"B"}]}]}
                    ]},
                    {"type":"tableRow","content":[
                        {"type":"tableCell","content":[{"type":"paragraph","content":[{"type":"text","text":"1"}]}]},
                        {"type":"tableCell","content":[{"type":"paragraph","content":[{"type":"text","text":"2"}]}]}
                    ]}
                ]}
            ]}"#,
        )
        .expect("extra nodes");
        doc.content.extend(extra.content);

        let html = to_html(&doc, "A <Title>");
        assert!(html.starts_with("<!doctype html>"));
        assert!(html.contains("<title>A &lt;Title&gt;</title>"));
        assert!(html.contains("<h1>Title &lt;x&gt;</h1>"));
        assert!(html.contains("<strong>bold</strong>"));
        assert!(html.contains("<em>soft</em>"));
        assert!(html.contains("<code>code</code>"));
        assert!(html.contains("<a href=\"https://example.com/a?x=1&amp;y=2\">link</a>"));
        assert!(html.contains("<li>one</li>"));
        assert!(html.contains("<ul class=\"task-list\">"));
        assert!(html.contains("<li class=\"done\"><input type=\"checkbox\" disabled checked> done"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!html.contains("<script>"));
        assert!(html.contains("<hr>"));
        assert!(html.contains("<p class=\"bookmark\"><a href=\"https://example.com/a?x=1&amp;y=2\">Site &lt;b&gt;</a></p>"));
        assert!(html.contains("<p class=\"bookmark\">Bad</p>"));
        assert!(!html.contains("javascript:"));
        assert!(html.contains("<p class=\"page-embed\">[[Linked &amp; page]]</p>"));
        assert!(html.contains("<aside class=\"callout callout-warning\">"));
        assert!(html.contains("<details>\n<summary>More</summary>"));
        assert!(html.contains("<th>A</th>"));
        assert!(html.contains("<td>1</td>"));
    }

    #[test]
    fn file_attachments_export_to_markdown_and_safe_html() {
        let doc = ProseMirrorDoc::from_json_str(
            r#"{"type":"doc","content":[
                {"type":"file","attrs":{"path":"/vault/attachments/d1/Report Q3.pdf","name":"Report Q3.pdf"}},
                {"type":"file","attrs":{"path":"javascript:alert(1)","name":"Bad <file>"}},
                {"type":"file","attrs":{"path":"relative/plain.pdf","name":"Plain"}},
                {"type":"file","attrs":{"path":"C:\\Users\\me\\AppData\\attachments\\d2\\Photo 1.png","name":"Photo 1.png"}},
                {"type":"file","attrs":{"path":"/private/tmp/secret/note.txt","name":"Note"}}
            ]}"#,
        )
        .expect("file nodes");
        let markdown = to_markdown(&doc);
        assert!(markdown.contains("[Report Q3.pdf](<attachments/d1/Report Q3.pdf>)"));
        assert!(markdown.contains("[Plain](relative/plain.pdf)"));
        assert!(markdown.contains("[Photo 1.png](<attachments/d2/Photo 1.png>)"));
        assert!(markdown.contains("[Note](note.txt)"));
        assert!(!markdown.contains("/vault/"), "host paths are not exported");
        assert!(!markdown.contains("C:\\"));
        assert!(!markdown.contains("/private/tmp"));
        let html = to_html(&doc, "Files");
        assert!(html.contains(
            "<div data-file=\"\"><a href=\"attachments/d1/Report Q3.pdf\">📎 Report Q3.pdf</a></div>"
        ));
        assert!(html.contains("<div data-file=\"\">📎 Bad &lt;file&gt;</div>"));
        assert!(
            html.contains("<div data-file=\"\"><a href=\"relative/plain.pdf\">📎 Plain</a></div>")
        );
        assert!(html.contains(
            "<div data-file=\"\"><a href=\"attachments/d2/Photo 1.png\">📎 Photo 1.png</a></div>"
        ));
        assert!(html.contains("<div data-file=\"\"><a href=\"note.txt\">📎 Note</a></div>"));
        assert!(!html.contains("/vault/"));
        assert!(!html.contains("/private/tmp"));
        assert!(!html.contains("javascript:"));
    }

    #[test]
    fn code_fences_keep_their_language_and_sanitize_it() {
        let doc = from_markdown("```rust\nfn main() {}\n```\n");
        assert_eq!(doc.content.len(), 1);
        assert_eq!(doc.content[0].node_type, "codeBlock");
        assert_eq!(attr_text(&doc.content[0], "language"), "rust");
        let markdown = to_markdown(&doc);
        assert!(markdown.starts_with("```rust\nfn main() {}\n```"));
        let html = to_html(&doc, "Code");
        assert!(html.contains("<pre><code class=\"language-rust\">fn main() {}</code></pre>"));

        let plain = from_markdown("```\nplain\n```\n");
        assert!(plain.content[0].attrs.is_none());
        assert!(to_markdown(&plain).starts_with("```\nplain\n```"));
        assert!(to_html(&plain, "Code").contains("<pre><code>plain</code></pre>"));

        // A hostile info string cannot break the fence or the class attribute.
        let dirty = from_markdown("```<img src=x onerror=alert(1)> rest\ncode\n```\n");
        assert_eq!(attr_text(&dirty.content[0], "language"), "img");
        let html = to_html(&dirty, "Code");
        assert!(html.contains("class=\"language-img\""));
        assert!(!html.contains("onerror"));
    }

    #[test]
    fn nested_lists_round_trip_with_indentation() {
        let markdown =
            "- Parent\n  - Child\n    1. Nested\n- Second\n\n- [x] Done\n  - [ ] Subtask\n";
        let parsed = from_markdown(markdown);
        assert_eq!(to_markdown(&parsed), markdown.trim_end());
        assert_eq!(parsed.content.len(), 2);
        let bullets = &parsed.content[0];
        assert_eq!(bullets.node_type, "bulletList");
        assert_eq!(bullets.children().len(), 2);
        let parent = &bullets.children()[0];
        assert_eq!(parent.children()[0].inline_text(), "Parent");
        let child_list = parent
            .children()
            .iter()
            .find(|node| node.node_type == "bulletList")
            .expect("nested bullet list hangs off the parent item");
        let child = &child_list.children()[0];
        assert_eq!(child.children()[0].inline_text(), "Child");
        let ordered = child
            .children()
            .iter()
            .find(|node| node.node_type == "orderedList")
            .expect("ordered list nested two levels deep");
        assert_eq!(ordered.children()[0].children()[0].inline_text(), "Nested");
        assert_eq!(bullets.children()[1].children()[0].inline_text(), "Second");

        let tasks = &parsed.content[1];
        assert_eq!(tasks.node_type, "taskList");
        let done = &tasks.children()[0];
        assert_eq!(
            done.attrs.as_ref().unwrap()["checked"],
            serde_json::json!(true)
        );
        let subtasks = done
            .children()
            .iter()
            .find(|node| node.node_type == "taskList")
            .expect("nested task list");
        assert_eq!(
            subtasks.children()[0].attrs.as_ref().unwrap()["checked"],
            serde_json::json!(false)
        );
        assert_eq!(
            subtasks.children()[0].children()[0].inline_text(),
            "Subtask"
        );

        // A mixed top-level list remains a separate list after a blank line.
        let mixed = from_markdown("- one\n- two\n\n1. first\n2. second\n");
        assert_eq!(mixed.content.len(), 2);
        assert_eq!(mixed.content[0].node_type, "bulletList");
        assert_eq!(mixed.content[1].node_type, "orderedList");
    }

    #[test]
    fn video_links_export_to_markdown_and_safe_html() {
        let doc = ProseMirrorDoc::from_json_str(
            r#"{"type":"doc","content":[
                {"type":"video","attrs":{"url":"https://youtu.be/abc","title":"Talk [1]"}},
                {"type":"video","attrs":{"url":"javascript:alert(1)","title":"Bad"}}
            ]}"#,
        )
        .expect("video nodes");
        let markdown = to_markdown(&doc);
        assert!(markdown.contains("[▶ Talk 1](https://youtu.be/abc)"));
        assert!(
            markdown.contains("[▶ Bad](javascript:alert(1))"),
            "markdown is literal text"
        );
        let html = to_html(&doc, "Videos");
        assert!(html.contains(
            "<figure class=\"video\"><a href=\"https://youtu.be/abc\">▶ Talk [1]</a></figure>"
        ));
        assert!(html.contains("<figure class=\"video\">▶ Bad</figure>"));
        assert!(!html.contains("javascript:"));
    }

    #[test]
    fn html_clipboard_converts_to_sanitized_markdown_and_blocks() {
        let html = r#"<html><head><style>body{color:red}</style></head><body>
<h1>Title &amp; more</h1>
<p>Hello <strong>bold</strong> and <em>soft</em> with <code>code()</code> and
<a href="https://example.com/a?x=1&amp;y=2">safe</a>
<a href="javascript:alert(1)">bad</a>.<br>Next line</p>
<script>alert('injected')</script>
<ul><li>one</li><li>two<ul><li>nested</li></ul></li></ul>
<ol start="3"><li>third</li><li>fourth</li></ol>
<blockquote><p>quoted</p></blockquote>
<pre><code>let x = 1 &lt; 2;</code></pre>
<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>
</body></html>"#;
        let markdown = html_to_markdown(html);
        assert!(markdown.contains("# Title & more"), "{markdown}");
        assert!(markdown.contains("**bold**"), "{markdown}");
        assert!(markdown.contains("*soft*"), "{markdown}");
        assert!(markdown.contains("`code()`"), "{markdown}");
        assert!(
            markdown.contains("[safe](https://example.com/a?x=1&y=2)"),
            "{markdown}"
        );
        assert!(markdown.contains("bad"), "{markdown}");
        assert!(!markdown.contains("javascript:"), "{markdown}");
        assert!(!markdown.contains("color:red"), "{markdown}");
        assert!(!markdown.contains("injected"), "{markdown}");
        assert!(markdown.contains("- one"), "{markdown}");
        assert!(markdown.contains("  - nested"), "{markdown}");
        assert!(markdown.contains("3. third"), "{markdown}");
        assert!(markdown.contains("> quoted"), "{markdown}");
        assert!(markdown.contains("let x = 1 < 2;"), "{markdown}");
        assert!(markdown.contains("| A | B |"), "{markdown}");

        let doc = from_html(html);
        assert!(doc.content.iter().any(|node| node.node_type == "heading"));
        let rendered = to_html(&doc, "Pasted");
        assert!(!rendered.contains("javascript:"));
        assert!(!rendered.contains("<script"));
        assert!(!rendered.contains("injected"));

        // Text-only / malformed HTML is safe and never hangs.
        assert_eq!(html_to_markdown("just text &lt;ok&gt;"), "just text <ok>");
        assert!(html_to_markdown("<p>unclosed").contains("unclosed"));
        assert!(html_to_markdown("<!-- comment --><p>x</p>").trim() == "x");
        assert!(html_to_markdown("<a href=\"data:text/html,x\">x</a>").trim() == "x");
    }

    #[test]
    fn empty_markdown_becomes_one_empty_paragraph() {
        let doc = from_markdown("   \n\n");
        assert_eq!(doc.content.len(), 1);
        assert_eq!(doc.content[0].node_type, "paragraph");
        assert!(doc.content[0].inline_text().is_empty());
        assert_eq!(to_markdown(&doc), "");
    }
}
