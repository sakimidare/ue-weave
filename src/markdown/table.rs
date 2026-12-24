//! 生成 GFM 表格，合并单元格和嵌套结构使用 HTML 表达。
use super::{block_markdown, block_markdown_with, runs_markdown, runs_markdown_with};
use crate::model::{Block, TableCell};

const MAX_FLATTEN_COLS: usize = 200;
const MAX_FLATTEN_SPAN: usize = 200;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Header {
    Original,
    Empty,
}

pub(crate) fn header(block: &Block) -> Option<Header> {
    let first = block.rows.first()?;
    if first.is_empty()
        || !block.rows.iter().all(|row| {
            row.len() == first.len()
                && row.iter().all(|cell| {
                    cell.colspan == 1
                        && cell.rowspan == 1
                        && cell.blocks.iter().all(|b| {
                            b.kind == "paragraph" && b.children.is_empty() && b.rows.is_empty()
                        })
                })
        })
    {
        return None;
    }
    if block.rows.iter().flatten().all(|cell| !cell.header) {
        Some(Header::Empty)
    } else if first.iter().all(|cell| cell.header)
        && block.rows.iter().skip(1).flatten().all(|cell| !cell.header)
    {
        Some(Header::Original)
    } else {
        None
    }
}

fn cell_with(cell: &TableCell, strip_inline_html: bool) -> String {
    let mut parts = Vec::new();
    if !cell.runs.is_empty() {
        parts.push(if strip_inline_html {
            runs_markdown_with(&cell.runs, true)
        } else {
            runs_markdown(&cell.runs)
        });
    }
    if strip_inline_html {
        parts.extend(
            cell.blocks
                .iter()
                .map(|b| block_markdown_with(b, true, true)),
        );
        parts
            .join(" ")
            .replace("\\|", "&#124;")
            .replace('|', "\\|")
            .replace("\r\n", " ")
            .replace(['\n', '\r'], " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        parts.extend(cell.blocks.iter().map(block_markdown));
        parts
            .join("<br><br>")
            .replace("\\|", "&#124;")
            .replace('|', "&#124;")
            .replace("<br>\n", "<br>")
            .replace("\r\n", "\n")
            .replace(['\n', '\r'], "<br>")
    }
}

fn row(cells: impl IntoIterator<Item = String>) -> String {
    format!("| {} |", cells.into_iter().collect::<Vec<_>>().join(" | "))
}

fn render_flattened(block: &Block, strip_inline_html: bool) -> String {
    let mut grid: Vec<Vec<Option<String>>> = Vec::new();
    for (r_idx, cells) in block.rows.iter().enumerate() {
        if grid.len() <= r_idx {
            grid.resize_with(r_idx + 1, Vec::new);
        }
        let mut c_idx = 0usize;
        for cell_item in cells {
            while c_idx < grid[r_idx].len() && grid[r_idx][c_idx].is_some() {
                c_idx += 1;
            }
            if c_idx >= MAX_FLATTEN_COLS {
                break;
            }
            let text = cell_with(cell_item, strip_inline_html);
            let rowspan = cell_item.rowspan.clamp(1, MAX_FLATTEN_SPAN);
            let colspan = cell_item.colspan.clamp(1, MAX_FLATTEN_SPAN);
            for dr in 0..rowspan {
                let target_r = r_idx + dr;
                if target_r >= grid.len() {
                    grid.resize_with(target_r + 1, Vec::new);
                }
                for dc in 0..colspan {
                    let target_c = c_idx + dc;
                    if target_c >= MAX_FLATTEN_COLS {
                        break;
                    }
                    if grid[target_r].len() <= target_c {
                        grid[target_r].resize(target_c + 1, None);
                    }
                    if grid[target_r][target_c].is_none() {
                        // Repeat rowspan vertically for RAG row self-containment; leave trailing colspan cells blank.
                        grid[target_r][target_c] = Some(if dc == 0 {
                            text.clone()
                        } else {
                            String::new()
                        });
                    }
                }
            }
            c_idx += colspan;
        }
    }

    let rows: Vec<Vec<String>> = grid
        .into_iter()
        .map(|r| {
            r.into_iter()
                .map(|slot| slot.unwrap_or_default().trim().to_string())
                .collect::<Vec<_>>()
        })
        .filter(|r| r.iter().any(|v| !v.is_empty()))
        .collect();
    let Some(max_cols) = rows.iter().map(Vec::len).max().filter(|&n| n > 0) else {
        return String::new();
    };

    let mut lines = Vec::new();
    if let Some(caption) = &block.caption {
        let cap = if strip_inline_html {
            runs_markdown_with(caption, true)
        } else {
            runs_markdown(caption)
        };
        if !cap.trim().is_empty() {
            lines.push(cap);
            lines.push(String::new());
        }
    }
    for (index, mut r) in rows.into_iter().enumerate() {
        r.resize(max_cols, String::new());
        lines.push(row(r));
        if index == 0 {
            lines.push(row(vec!["---".into(); max_cols]));
        }
    }
    lines.join("\n")
}

pub(super) fn render_with(block: &Block, flatten: bool, strip_inline_html: bool) -> String {
    if flatten {
        return render_flattened(block, strip_inline_html);
    }
    let Some(header) = header(block) else {
        return if strip_inline_html {
            render_flattened(block, true)
        } else {
            html(block)
        };
    };
    let columns = block.rows[0].len();
    let separator = row(vec!["---".into(); columns]);
    let mut lines = Vec::new();
    if let Some(caption) = &block.caption {
        lines.push(if strip_inline_html {
            runs_markdown_with(caption, true)
        } else {
            runs_markdown(caption)
        });
        lines.push(String::new());
    }
    if header == Header::Empty {
        lines.push(row(vec![String::new(); columns]));
        lines.push(separator.clone());
    }
    for (index, cells) in block.rows.iter().enumerate() {
        lines.push(row(cells.iter().map(|c| cell_with(c, strip_inline_html))));
        if index == 0 && header == Header::Original {
            lines.push(separator.clone());
        }
    }
    lines.join("\n")
}

pub(super) fn render(block: &Block) -> String {
    render_with(block, false, false)
}

pub(super) fn html(block: &Block) -> String {
    crate::renderer::block_html(block)
        .replace("<tr", "\n<tr")
        .replace("</tr>", "</tr>\n")
        .replace("\n\n", "\n")
}

#[cfg(test)]
mod tests {
    fn export(body: &str) -> String {
        let document =
            scraper::Html::parse_document(&format!("<div class='Article_Content'>{body}</div>"));
        let ir = crate::parser::parse(&document, ".Article_Content", true, None).unwrap();
        super::render(&ir.blocks[0])
    }

    #[test]
    fn headerless_table_preserves_first_row_and_inline_content() {
        let output = export("<table><caption>说明</caption><tr><td></td><td><b>机器人</b></td></tr><tr><td><p>报名</p><p>条件</p>\
            </td><td>A|B<br><a href='https://example.org'>链接</a><img src='a.png'></td></tr></table>");
        assert!(output.starts_with("说明\n\n|  |  |\n| --- | --- |\n|  | **机器人** |"));
        assert!(output.contains("报名<br><br>条件"));
        assert!(
            output.contains("A&#124;B<br>[链接](<https://example.org/>)")
                || output.contains("A&#124;B<br>[链接](<https://example.org>)")
        );
        assert!(!output.contains("A&#124;B<br><br>"));
        assert!(output.contains("![](<a.png>)"));
        assert_eq!(
            output.lines().filter(|line| line.starts_with('|')).count(),
            4
        );
    }

    #[test]
    fn explicit_header_and_complex_tables_keep_their_structure() {
        assert_eq!(
            export(
                "<table><tr><th>名称</th><th>数量</th></tr><tr><td>A</td><td>2</td></tr></table>"
            ),
            "| 名称 | 数量 |\n| --- | --- |\n| A | 2 |"
        );
        for body in [
            "<table><tr><td rowspan='2'>A</td><td>B</td></tr><tr><td>C</td></tr></table>",
            "<table><tr><th>A</th><td>B</td></tr></table>",
            "<table><tr><td><table><tr><td>嵌套</td></tr></table></td></tr></table>",
            "<table><tr><td><pre>  A\n  B</pre></td></tr></table>",
        ] {
            let output = export(body);
            assert!(output.starts_with("<table>"), "{output}");
            assert!(output.contains("\n<tr>"));
            let before = scraper::Html::parse_fragment(body);
            let after = scraper::Html::parse_fragment(&output);
            for tag in ["table", "tr", "td", "th", "pre"] {
                let selector = scraper::Selector::parse(tag).unwrap();
                assert_eq!(
                    before.select(&selector).count(),
                    after.select(&selector).count()
                );
            }
        }
    }
}
