use crate::model::{Block, Ir, Run};
#[cfg(test)]
mod emphasis_tests;
pub(crate) mod table;

pub(crate) fn escape_text(value: &str) -> String {
    let mut output = String::new();
    for ch in value.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '\\' | '`' | '*' | '_' | '{' | '}' | '[' | ']' | '(' | ')' | '#' | '+' | '-' | '.'
            | '!' | '|' | '~' => {
                output.push('\\');
                output.push(ch);
            }
            _ => output.push(ch),
        }
    }
    output
}

fn destination(value: &str) -> String {
    let mut output = String::from("<");
    for ch in value.chars() {
        match ch {
            '<' => output.push_str("%3C"),
            '>' => output.push_str("%3E"),
            ' ' => output.push_str("%20"),
            '\\' => output.push_str("%5C"),
            '&' => output.push_str("&amp;"),
            _ => output.push(ch),
        }
    }
    output.push('>');
    output
}

fn wrap_markdown_emphasis(text: &str, marker: &str) -> String {
    let trimmed_start = text.trim_start_matches(char::is_whitespace);
    let lead = &text[..text.len() - trimmed_start.len()];
    let core = trimmed_start.trim_end_matches(char::is_whitespace);
    let trail = &trimmed_start[core.len()..];
    if core.is_empty() {
        text.to_string()
    } else {
        format!("{lead}{marker}{core}{marker}{trail}")
    }
}

fn run_markdown_with(run: &Run, strip_inline_html: bool) -> String {
    if run.line_break {
        return if strip_inline_html {
            "\n".into()
        } else {
            "<br>\n".into()
        };
    }
    if let Some(src) = &run.image {
        if !crate::safety::safe_url(src, true) {
            return String::new();
        }
        let alt = run
            .image_attributes
            .as_ref()
            .and_then(|attrs| attrs.alt.as_deref())
            .unwrap_or("");
        let image = format!("![{}]({})", escape_text(alt), destination(src));
        return match &run.link {
            Some(href) if crate::safety::safe_url(href, false) => {
                format!("[{image}]({})", destination(href))
            }
            _ => image,
        };
    }
    if !strip_inline_html
        && (run.font_family.is_some()
            || run.font_size.is_some()
            || run.color.is_some()
            || run.background_color.is_some())
    {
        return crate::renderer::run_html(run);
    }
    if !strip_inline_html
        && (run.bold || run.italic || run.strike)
        && (run.text.starts_with(char::is_whitespace)
            || run.text.ends_with(char::is_whitespace)
            || run.text.is_empty())
    {
        return crate::renderer::run_html(run);
    }
    let mut text = match run.inline_kind {
        Some(crate::model::InlineKind::Code) if !run.text.contains(['\n', '\r']) => {
            let fence = "`".repeat(
                run.text
                    .split(|ch| ch != '`')
                    .map(str::len)
                    .max()
                    .unwrap_or(0)
                    + 1,
            );
            let pad = if run.text.starts_with('`')
                || run.text.ends_with('`')
                || (run.text.starts_with(' ')
                    && run.text.ends_with(' ')
                    && !run.text.chars().all(|ch| ch == ' '))
            {
                " "
            } else {
                ""
            };
            format!("{fence}{pad}{}{pad}{fence}", run.text)
        }
        Some(_) => {
            if strip_inline_html {
                escape_text(&run.text)
            } else {
                return crate::renderer::run_html(run);
            }
        }
        None => escape_text(&run.text),
    };
    if let Some(href) = &run.link {
        if crate::safety::safe_url(href, false) {
            text = format!("[{text}]({})", destination(href));
        }
    }
    if run.strike {
        text = if strip_inline_html {
            wrap_markdown_emphasis(&text, "~~")
        } else {
            format!("~~{text}~~")
        };
    }
    if run.underline && !strip_inline_html {
        text = format!("<u>{text}</u>");
    }
    if run.italic {
        text = if strip_inline_html {
            wrap_markdown_emphasis(&text, "*")
        } else {
            format!("*{text}*")
        };
    }
    if run.bold {
        text = if strip_inline_html {
            wrap_markdown_emphasis(&text, "**")
        } else {
            format!("**{text}**")
        };
    }
    if !strip_inline_html && run.vertical_align.as_deref() == Some("super") {
        text = format!("<sup>{text}</sup>");
    }
    if !strip_inline_html && run.vertical_align.as_deref() == Some("sub") {
        text = format!("<sub>{text}</sub>");
    }
    text
}

fn runs_markdown(runs: &[Run]) -> String {
    runs_markdown_with(runs, false)
}

fn runs_markdown_with(runs: &[Run], strip_inline_html: bool) -> String {
    let runs = crate::output_runs::coalesce(runs);
    let rendered: Vec<_> = runs
        .iter()
        .enumerate()
        .map(|(index, run)| {
            let adjacent_code = run.inline_kind == Some(crate::model::InlineKind::Code)
                && [
                    index.checked_sub(1).and_then(|i| runs.get(i)),
                    runs.get(index + 1),
                ]
                .into_iter()
                .flatten()
                .any(|next| next.inline_kind == Some(crate::model::InlineKind::Code));
            if adjacent_code && !strip_inline_html {
                crate::renderer::run_html(run)
            } else {
                run_markdown_with(run, strip_inline_html)
            }
        })
        .collect();
    rendered
        .iter()
        .enumerate()
        .map(|(index, text)| {
            let touches = |left: &str, right: &str| {
                ['*', '~']
                    .iter()
                    .any(|marker| left.ends_with(*marker) && right.starts_with(*marker))
            };
            let collision = index
                .checked_sub(1)
                .is_some_and(|i| touches(&rendered[i], text))
                || rendered
                    .get(index + 1)
                    .is_some_and(|next| touches(text, next));
            let punctuation = |ch: char| !ch.is_alphanumeric() && !ch.is_whitespace();
            let opening = text.starts_with('*')
                && text.trim_start_matches('*').starts_with(punctuation)
                && index
                    .checked_sub(1)
                    .is_some_and(|i| rendered[i].ends_with(char::is_alphanumeric));
            let closing = text.ends_with('*')
                && text.trim_end_matches('*').ends_with(punctuation)
                && rendered
                    .get(index + 1)
                    .is_some_and(|next| next.starts_with(char::is_alphanumeric));
            if !strip_inline_html && (collision || opening || closing) {
                crate::renderer::run_html(&runs[index])
            } else {
                text.clone()
            }
        })
        .collect()
}

fn block_markdown(block: &Block) -> String {
    block_markdown_with(block, false, false)
}

fn block_markdown_with(block: &Block, flatten_tables: bool, strip_inline_html: bool) -> String {
    let content = runs_markdown_with(&block.runs, strip_inline_html);
    match block.kind.as_str() {
        "definition_list" | "definition_term" | "definition_description" => {
            if strip_inline_html {
                let mut parts = Vec::new();
                if !content.is_empty() {
                    parts.push(content);
                }
                parts.extend(
                    block
                        .children
                        .iter()
                        .map(|c| block_markdown_with(c, flatten_tables, true)),
                );
                parts.join("\n\n")
            } else {
                crate::renderer::block_html(block)
            }
        }
        "horizontal_rule" => "---".into(),
        "code_block" => {
            let fence = "`".repeat(
                block
                    .text
                    .split(|ch| ch != '`')
                    .map(str::len)
                    .max()
                    .unwrap_or(0)
                    .max(2)
                    + 1,
            );
            let language = block
                .code_language
                .as_deref()
                .filter(|lang| crate::code::valid_language(lang))
                .unwrap_or("");
            format!("{fence}{language}\n{}\n{fence}", block.text)
        }
        "quote" => block
            .children
            .iter()
            .map(|c| block_markdown_with(c, flatten_tables, strip_inline_html))
            .collect::<Vec<_>>()
            .join("\n\n")
            .split('\n')
            .map(|line| format!("> {line}"))
            .collect::<Vec<_>>()
            .join("\n"),
        "heading" => format!("{} {content}", "#".repeat(block.heading_level())),
        "list_item" => format!("- {content}"),
        "table" => {
            if flatten_tables || strip_inline_html {
                table::render_with(block, flatten_tables, strip_inline_html)
            } else {
                table::html(block)
            }
        }
        "list" => {
            if strip_inline_html {
                let ordered = block.list.as_ref().is_some_and(|l| l.ordered);
                let start = block.list.as_ref().and_then(|l| l.start).unwrap_or(1);
                block
                    .children
                    .iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let marker = if ordered {
                            format!("{}. ", start as i128 + i as i128)
                        } else {
                            "- ".into()
                        };
                        let mut parts = Vec::new();
                        if !item.runs.is_empty() {
                            parts.push(runs_markdown_with(&item.runs, true));
                        }
                        parts.extend(
                            item.children
                                .iter()
                                .map(|c| block_markdown_with(c, flatten_tables, true)),
                        );
                        format!("{marker}{}", parts.join("\n"))
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                crate::renderer::block_html(block)
            }
        }
        _ => content,
    }
}

pub fn render(ir: &Ir) -> String {
    ir.blocks
        .iter()
        .map(block_markdown)
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// 对可表达的结构生成便于直接编辑的 Markdown（默认不启用实验性展平/剥离）。
#[cfg(test)]
pub fn render_editable(ir: &Ir) -> String {
    render_editable_with(ir, crate::profile::Settings::default())
}

/// 按输出设置生成便于编辑或检索的 Markdown。
pub fn render_editable_with(ir: &Ir, settings: crate::profile::Settings) -> String {
    ir.blocks
        .iter()
        .map(|block| editable_block_with(block, settings.flatten_complex_tables, settings.strip_inline_html))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn editable_block_with(block: &Block, flatten_tables: bool, strip_inline_html: bool) -> String {
    if block.kind == "definition_list" {
        return block
            .children
            .iter()
            .map(|child| {
                let mut term;
                let child = if child.kind == "definition_term" {
                    term = child.clone();
                    term.visit_runs_mut(&mut |run| run.bold = true);
                    &term
                } else {
                    child
                };
                let text = format!(
                    "{}{}",
                    runs_markdown_with(&child.runs, strip_inline_html),
                    child
                        .children
                        .iter()
                        .map(|c| editable_block_with(c, flatten_tables, strip_inline_html))
                        .collect::<Vec<_>>()
                        .join("\n\n")
                );
                match child.kind.as_str() {
                    "definition_term" => text,
                    "definition_description" => text
                        .lines()
                        .map(|line| format!("> {line}"))
                        .collect::<Vec<_>>()
                        .join("\n"),
                    _ => editable_block_with(child, flatten_tables, strip_inline_html),
                }
            })
            .collect::<Vec<_>>()
            .join("\n\n");
    }
    if block.kind == "quote" {
        return block
            .children
            .iter()
            .map(|c| editable_block_with(c, flatten_tables, strip_inline_html))
            .collect::<Vec<_>>()
            .join("\n\n")
            .split('\n')
            .map(|line| format!("> {line}"))
            .collect::<Vec<_>>()
            .join("\n");
    }
    if block.kind == "list" {
        let Some(list) = &block.list else {
            return block_markdown_with(block, flatten_tables, strip_inline_html);
        };
        let start = list.start.unwrap_or(1);
        let representable = strip_inline_html
            || (!list.reversed
                && list.custom_style.is_none()
                && (!list.ordered
                    || (start > 0
                        && list.style.as_deref().is_none_or(|style| style == "decimal")))
                && block.children.iter().enumerate().all(|(index, item)| {
                    item.kind == "list_item"
                        && item
                            .list_value
                            .is_none_or(|value| value as i128 == start as i128 + index as i128)
                }));
        if !representable {
            return block_markdown_with(block, flatten_tables, strip_inline_html);
        }
        return block
            .children
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let marker = if list.ordered {
                    format!("{}. ", start as i128 + index as i128)
                } else {
                    "- ".into()
                };
                let mut parts = Vec::new();
                if !item.runs.is_empty() {
                    parts.push(runs_markdown_with(&item.runs, strip_inline_html));
                }
                parts.extend(
                    item.children
                        .iter()
                        .map(|c| editable_block_with(c, flatten_tables, strip_inline_html)),
                );
                let body = parts.join("\n\n");
                let indent = " ".repeat(marker.len());
                let mut lines = body.split('\n');
                let mut result = format!("{marker}{}", lines.next().unwrap_or(""));
                for line in lines {
                    result.push_str(&format!("\n{indent}{line}"));
                }
                result
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    if block.kind == "table" {
        return table::render_with(block, flatten_tables, strip_inline_html);
    }
    block_markdown_with(block, flatten_tables, strip_inline_html)
}

#[cfg(test)]
mod tests {
    #[test]
    fn escapes_content_and_destinations_and_rejects_unsafe_links() {
        let document = scraper::Html::parse_document("<div class='Article_Content'><p># 标题 [链接] *文本* &lt;script&gt; &amp;copy;</p><p><a \
            href='https://example.org/a(b)?x=1&amp;y=2'>[名称]</a><a href='javascript:alert(1)'>保留文字</a><img \
            src='data:text/html,bad'></p><p><span style='color:red'>[红字]</span></p></div>");
        let ir = crate::parser::parse(&document, ".Article_Content", false, None).unwrap();
        let output = super::render(&ir);
        assert!(output.contains(r"\# 标题 \[链接\] \*文本\* &lt;script&gt; &amp;copy;"));
        assert!(output.contains(r"[\[名称\]](<https://example.org/a(b)?x=1&amp;y=2>)"));
        assert!(output.contains("保留文字"));
        assert!(!output.contains("javascript:"));
        assert!(!output.contains("data:text"));
        assert!(output.contains("<span style=\"color:red\">[红字]</span>"));
    }
}
